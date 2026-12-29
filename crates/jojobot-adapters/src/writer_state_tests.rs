//! What the memory holds after a write and after the next start, over the one writer.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use jojobot_domain::log::claims::ClaimEvent;
use jojobot_domain::log::claims::import::live;
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::log::{
    Append, BatchId, LogError, LogStore, Position, SealedBatch, ValidatedSnapshot, Validity,
};
use jojobot_domain::memory::types::{DeclaredType, Field};
use jojobot_domain::memory::{
    EntityId, EntityKind, FactAddress, MemoryError, NewEntity, NewFact, Override, Provenance,
};
use jojobot_domain::request::{Request, RequestId, Scope, within};
use jojobot_domain::testing::*;

use crate::testing::log_harness::LogHarness;

fn id(handle: &str) -> EntityId {
    EntityId(handle.into())
}

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 9, 1)
}

async fn add(world: &LogHarness, handle: &str, name: &str) {
    let made = world
        .writes
        .add_entity(NewEntity::new(id(handle), name, "fixture"))
        .await
        .expect("the thing is added");
    assert!(made.written().is_some(), "{handle} is written");
}

async fn world() -> LogHarness {
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    let world = LogHarness::boot(&Default::default(), &shipped).await;
    add(&world, "bot:sigma", "Sigma").await;
    add(&world, "person:homer", "Homer").await;
    world
}

/// A claim of `about` that keeps `kept`.
fn said(about: &str, what: &str, kept: &[(&str, &str)]) -> NewFact {
    let mut fact = build_new_fact(id(about), what, day());
    fact.provenance = Provenance::Inference;
    fact.fields = kept
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    fact.sets = fact.fields.keys().cloned().collect();
    fact
}

async fn captured(world: &LogHarness, fact: NewFact) -> FactAddress {
    let written = world.writes.capture(fact).await.expect("the claim answers");
    written.written().expect("the claim is written").address()
}

async fn rewritten(world: &LogHarness, at: &FactAddress, mood: &str) {
    let patch = build_fact_patch()
        .with_fields([("mood".to_string(), mood.to_string())].into())
        .with_sets(["mood".to_string()].into())
        .with_provenance(Some(Provenance::Inference));
    let written = world.writes.update_fact(at, patch, &id("bot:sigma")).await;
    let written = written.expect("the edit answers");
    assert!(written.written().is_some(), "{mood} is written");
}

fn held(world: &LogHarness, key: &str) -> Option<String> {
    let fields = world.reads.fields(&id("person:homer")).expect("the values");
    fields.get(key).cloned()
}

fn backer(world: &LogHarness, key: &str) -> jojobot_domain::memory::FactId {
    let backing = world.reads.backing(&id("person:homer"));
    backing.expect("the backing")[key].fact.clone()
}

/// **A merge and the writes after it**: the folded thing's writes take their places among the
/// survivor's, and a write after the merge to a claim of either side is the newest one.
#[tokio::test]
async fn a_merge_and_the_writes_after_it_hold_the_newest_write_of_each_key() {
    let world = world().await;
    add(&world, "person:marge", "Marge").await;
    captured(&world, said("person:homer", "eats", &[("mood", "happy")])).await;
    let kept = [("mood", "calm"), ("hat", "red")];
    let calm = captured(&world, said("person:marge", "keeps house", &kept)).await;
    let grumpy = said("person:homer", "is grumpy", &[("mood", "grumpy")]);
    let grumpy = captured(&world, grumpy).await;

    world
        .writes
        .merge(
            &id("person:marge"),
            &id("person:homer"),
            Some("filed twice"),
            day(),
            &id("bot:sigma"),
            None,
        )
        .await
        .expect("the fold lands");

    assert_eq!(held(&world, "mood").as_deref(), Some("grumpy"));
    assert_eq!(held(&world, "hat").as_deref(), Some("red"));
    assert_eq!(backer(&world, "mood"), grumpy.local);
    let moved = world
        .reads
        .moved_address(&calm)
        .expect("reads")
        .expect("the merge mapped the claim")
        .local;
    rewritten(&world, &grumpy, "restless").await;
    assert_eq!(held(&world, "mood").as_deref(), Some("restless"));
    let moved_at = FactAddress::new(id("person:homer"), moved.clone());
    rewritten(&world, &moved_at, "serene").await;
    assert_eq!(held(&world, "mood").as_deref(), Some("serene"));
    assert_eq!(backer(&world, "mood"), moved);
}

/// **A bare name under a key that points at one kind is refused with the handle it needs**, and
/// nothing is written. The full handle lands and is found from its target.
#[tokio::test]
async fn a_bare_name_under_a_key_of_one_kind_is_refused_with_the_handle_it_needs() {
    let world = world().await;
    let line = vec![Field::pointing_at("line", EntityKind::BOT)];
    world
        .writes
        .declare_type(DeclaredType::new("dispatch", line), None)
        .await
        .expect("declared");
    add(&world, "work:alpha", "alpha").await;
    let named = |value: &str| said("work:alpha", "assigned a line", &[("line", value)]);

    let refused = world.writes.capture(named("sigma")).await;

    let Err(MemoryError::InvalidFact(why)) = refused else {
        panic!("{refused:?}");
    };
    assert!(why.contains("bot:sigma") && why.contains("line"), "{why}");
    let work = id("work:alpha");
    assert!(world.reads.recall(&work).expect("records").is_empty());
    let at = captured(&world, named("bot:sigma")).await;
    let pointing = world.reads.referring_to(&id("bot:sigma")).expect("links");
    let pointing: Vec<_> = pointing.iter().map(|fact| fact.address()).collect();
    assert_eq!(pointing, vec![at]);
}

/// **A page is the thing's**: a rename keeps it under the new handle, and so does a write made
/// after it.
#[tokio::test]
async fn a_page_survives_two_renames_and_the_writes_after_each() {
    let world = world().await;
    let page = |handle: &str| {
        let scan = world.reads.scan_entity(&id(handle));
        scan.map(|scan| scan.prose)
    };
    let rename = async |from: &str, to: &str| {
        let renamed = world
            .writes
            .rename_entity(&id(from), &id(to), None, day(), Override::none(), None)
            .await
            .expect("the rename answers");
        assert!(renamed.written().is_some(), "{from} is renamed");
    };
    let write = async |handle: &str, words: &str| {
        let written = world.writes.set_prose(&id(handle), words, None).await;
        written.expect("the page is written");
    };
    write("person:homer", "A line of prose.").await;

    rename("person:homer", "person:marge").await;
    assert_eq!(page("person:marge").as_deref(), Some("A line of prose."));
    let patch = build_entity_patch().with_name(Some("Marge B".into()));
    let edited = world.writes.update_entity(&id("person:marge"), patch).await;
    edited.expect("the edit answers");
    assert_eq!(page("person:marge").as_deref(), Some("A line of prose."));

    write("person:marge", "Another line.").await;
    rename("person:marge", "person:lisa").await;
    assert_eq!(page("person:lisa").as_deref(), Some("Another line."));
    captured(&world, said("person:lisa", "plays", &[])).await;
    assert_eq!(page("person:lisa").as_deref(), Some("Another line."));
}

fn a_call(name: &str) -> Arc<Scope> {
    Scope::new(Request {
        bot: id("bot:sigma"),
        id: RequestId::parse(name).expect("an id"),
        verb: "add_entity".into(),
        digest: name.into(),
    })
}

/// The position of the member of the last batch that made a thing, and the thing.
async fn made_at(log: &InMemoryLog) -> (Position, jojobot_domain::log::ObjectId) {
    let batches = log.read_from(Position(0), 1_000).await.expect("reads");
    let batch = batches.last().expect("a batch");
    let found = batch.members().iter().enumerate().find_map(|(at, bytes)| {
        let event = crate::codec::decode_own::<ClaimEvent>(bytes).expect("decodes");
        match event?.payload {
            ClaimEvent::ObjectCreated { object, .. } => Some((at, object)),
            _ => None,
        }
    });
    let (at, object) = found.expect("the batch makes a thing");
    assert!(at > 0, "a member of another family comes first");
    (Position(batch.range().first.0 + at as u64), object)
}

/// **A claims member keeps its own place in the log** behind a member of another family, and a
/// start from a snapshot and the batches after it holds what the live memory holds.
#[tokio::test]
async fn a_claims_member_keeps_its_place_and_a_snapshot_start_holds_the_same() {
    let world = world().await;
    let log = world.log().clone();
    let add_in = async |call: &str, handle: &str| {
        within(a_call(call), add(&world, handle, call)).await;
        made_at(&log).await
    };
    let first = add_in("delta", "person:delta").await;
    crate::log_snapshot::take_snapshot(&log, jiff::Timestamp::now())
        .await
        .expect("the snapshot is taken");
    let second = add_in("gamma", "person:gamma").await;

    let next = LogHarness::boot_over(log.clone(), &Default::default(), &[]).await;

    for (position, object) in [first, second] {
        let places = next.read_claims(|state| {
            let versions = state.entity_versions(&object);
            versions.iter().map(|one| one.position).collect::<Vec<_>>()
        });
        assert_eq!(places, vec![position]);
    }
    let live = world.read_claims(Clone::clone);
    assert!(next.read_claims(Clone::clone) == live, "the start differs");
}

async fn append(log: &InMemoryLog, name: &str, members: Vec<Vec<u8>>) {
    let batches = log.read_from(Position(0), 1_000).await.expect("reads");
    let head = batches.last().expect("a batch").range().last;
    let batch = SealedBatch::seal(
        BatchId(name.into()),
        head,
        jiff::Timestamp::now(),
        1,
        members,
    )
    .expect("a batch");
    log.append(head, &batch).await.expect("it appends");
}

/// **A log that binds one handle twice still starts, and says so once**: an older build could
/// write it. The handle the thing held before still finds it.
#[tokio::test]
async fn a_handle_bound_twice_in_the_log_is_read_as_a_former_one_and_warned_once() {
    let sink = crate::log_capture::log_sink();
    let world = world().await;
    let log = world.log().clone();
    let object = world
        .read_claims(|state| state.resolve("person:homer").cloned())
        .expect("held");
    let bound = |second: i64| {
        let event = ClaimEvent::AddressBound {
            object: object.clone(),
            address: "person:lisa".into(),
        };
        let at = jiff::Timestamp::from_second(second).expect("a moment");
        crate::codec::encode_own(&live(event, at, None))
    };
    append(&log, "twice", vec![bound(1), bound(2)]).await;

    let next = LogHarness::boot_over(log, &Default::default(), &[]).await;

    next.read_claims(|state| {
        assert_eq!(state.handle(&object), Some(id("person:lisa")));
        let former = state.canonical_handle("person:homer");
        assert_eq!(former, Some(id("person:lisa")));
        assert_eq!(state.duplicate_handle_bindings(), 1);
    });
    let logged = sink.text();
    let warned: Vec<_> = logged
        .lines()
        .filter(|line| line.contains("WARN") && line.contains(&format!("object={}", object.0)))
        .collect();
    assert_eq!(warned.len(), 1, "{warned:?}");
    for told in ["person:homer", "person:lisa", "duplicate_handle_bindings=1"] {
        assert!(warned[0].contains(told), "{told}: {}", warned[0]);
    }
}

/// **No snapshot is taken over a claims member this build cannot read**, and the last one stays.
#[tokio::test]
async fn no_snapshot_is_taken_over_a_claims_member_this_build_cannot_read() {
    let world = world().await;
    let log = world.log().clone();
    crate::log_snapshot::take_snapshot(&log, jiff::Timestamp::now())
        .await
        .expect("the snapshot is taken");
    let before = log.load_snapshot().await.expect("loads");
    let unknown = br#"{"event_kind":"ClaimsSomethingNew","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{"shape":"SomethingNew"}}"#;
    append(&log, "unknown", vec![unknown.to_vec()]).await;

    let taken = crate::log_snapshot::take_snapshot(&log, jiff::Timestamp::now()).await;

    assert!(taken.is_err(), "{taken:?}");
    assert_eq!(log.load_snapshot().await.expect("loads"), before);
}

/// Open the log of `pool`, once the writer that held it has let it go.
async fn opened(pool: &sqlx::MySqlPool) -> crate::dolt_log::DoltLog {
    for _ in 0..100 {
        match crate::dolt_log::DoltLog::open(pool.clone()).await {
            Ok(log) => return log,
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(50)).await,
        }
    }
    panic!("the log stays held");
}

/// **A store with no snapshot table starts from its log alone**, keeps what was written across
/// two starts, and puts no table back. A recording older than the table is such a store.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_store_with_no_snapshot_table_starts_from_its_log() {
    use crate::testing::{Scratch, free_port, migrated_database};
    let scratch = Scratch::new("no-snapshot-table");
    let mut server = crate::dolt::Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store");
    let pool = migrated_database(&server, "alpha").await.expect("schema");
    crate::testing::begin_fresh_log(&pool).await;
    sqlx::query("DROP TABLE log_snapshot")
        .execute(&pool)
        .await
        .expect("the table goes");

    for (before, added) in [
        (&[][..], "person:homer"),
        (&["person:homer"], "person:lisa"),
    ] {
        let world = LogHarness::bare_over_store(Arc::new(opened(&pool).await)).await;
        for handle in before {
            let known = world.reads.list_entities(None);
            assert!(known.iter().any(|thing| thing.id.0 == *handle), "{handle}");
        }
        add(&world, added, added).await;
    }

    let log = opened(&pool).await;
    crate::log_snapshot::take_snapshot(&log, jiff::Timestamp::now())
        .await
        .expect("the take reports success");
    assert_eq!(log.load_snapshot().await.expect("loads"), None);
    drop(log);
    server.stop().await;
}

/// A log that counts its appends and, once armed, the calls of any other kind.
#[derive(Default)]
struct Counting {
    inner: InMemoryLog,
    armed: AtomicBool,
    appends: AtomicUsize,
    other: AtomicUsize,
}

impl Counting {
    fn other_call(&self) {
        if self.armed.load(Ordering::SeqCst) {
            self.other.fetch_add(1, Ordering::SeqCst);
        }
    }
}

#[async_trait::async_trait]
impl LogStore for Counting {
    async fn validity(&self) -> Result<Validity, LogError> {
        self.other_call();
        self.inner.validity().await
    }

    async fn append(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        if self.armed.load(Ordering::SeqCst) {
            self.appends.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.append(head, batch).await
    }

    async fn read_from(&self, from: Position, bound: usize) -> Result<Vec<SealedBatch>, LogError> {
        self.other_call();
        self.inner.read_from(from, bound).await
    }

    async fn load_snapshot(&self) -> Result<Option<ValidatedSnapshot>, LogError> {
        self.other_call();
        self.inner.load_snapshot().await
    }

    async fn store_snapshot(&self, snapshot: &ValidatedSnapshot) -> Result<(), LogError> {
        self.other_call();
        self.inner.store_snapshot(snapshot).await
    }
}

/// **A capture after the start asks the log for one thing, its append.** It is decided over the
/// memory.
#[tokio::test]
async fn a_capture_after_the_start_only_appends_to_the_log() {
    let log = Arc::new(Counting::default());
    let world = LogHarness::bare_over_store(log.clone()).await;
    add(&world, "person:homer", "Homer").await;
    log.armed.store(true, Ordering::SeqCst);

    captured(&world, said("person:homer", "eats", &[("mood", "happy")])).await;

    assert_eq!(log.appends.load(Ordering::SeqCst), 1);
    assert_eq!(log.other.load(Ordering::SeqCst), 0);
    assert_eq!(held(&world, "mood").as_deref(), Some("happy"));
}
