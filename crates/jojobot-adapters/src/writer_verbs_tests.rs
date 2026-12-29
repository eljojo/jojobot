//! What a write verb does to the log and to the heartbeat home, over the one writer.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use jiff::Timestamp;
use jojobot_domain::actor::Actor;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::log::claims::job;
use jojobot_domain::log::claims::lease_home::LeaseHome;
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::log::{LogStore, Position};
use jojobot_domain::memory::bot_request::{DESIRED, GENERATION, MODEL, TARGET_BOT};
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::{
    EntityId, FactAddress, Guarded, MemoryError, NewEntity, NewFact, REPORTS_TO,
};
use jojobot_domain::request::{Request, RequestId, Scope, within};
use jojobot_domain::session::role_write::RoleWrite;
use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER};
use jojobot_domain::testing::*;

use crate::testing::log_harness::{LogHarness, MapLeaseHome};

const CLAIMED: &str = "2026-11-25T01:00:00Z";
const RENEWED: &str = "2026-11-25T01:30:00Z";

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 11, 25)
}

fn id(handle: &str) -> EntityId {
    EntityId(handle.into())
}

async fn batches(log: &InMemoryLog) -> usize {
    let read = log.read_from(Position(0), 1_000).await;
    read.expect("the log reads").len()
}

async fn add(writes: &Writes, handle: &str, name: &str, parent: Option<&str>) {
    let new = NewEntity {
        parent: parent.map(id),
        ..NewEntity::new(id(handle), name, "fixture")
    };
    let made = writes.add_entity(new).await.expect("the thing is added");
    assert!(made.written().is_some(), "{handle} is written");
}

/// A booted log holding a bot and a person.
async fn world() -> LogHarness {
    let world = LogHarness::boot(&Provisions::default(), &[]).await;
    add(&world.writes, "bot:homer", "Homer", None).await;
    add(&world.writes, "person:lisa", "Lisa", None).await;
    world
}

async fn say(writes: &Writes, subject: &str, words: &str) -> FactAddress {
    let fact = build_new_fact(id(subject), words, day());
    let written = writes.capture(fact).await.expect("the claim answers");
    written.written().expect("the claim is written").address()
}

fn stating(subject: &str, pairs: &[(&str, &str)], words: &str) -> NewFact {
    let mut fact = build_new_fact(id(subject), words, day());
    fact.fields = pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    fact.sets = fact.fields.keys().cloned().collect();
    fact
}

fn a_call(name: &str, verb: &str) -> Arc<Scope> {
    Scope::new(Request {
        bot: id("bot:homer"),
        id: RequestId::parse(name).expect("an id"),
        verb: verb.into(),
        digest: "the-same-call".into(),
    })
}

/// **A verb appends one batch**, with the receipt of the call inside it when the call has an id.
macro_rules! one_batch {
    ($world:ident, $verb:literal, $call:expr) => {{
        let before = batches($world.log()).await;
        let scope = a_call($verb, $verb);
        let answer = within(scope.clone(), $call)
            .await
            .unwrap_or_else(|error| panic!("{}: {error:?}", $verb));
        assert!(scope.spent().is_some(), "{}: the id is spent", $verb);
        assert_eq!(batches($world.log()).await, before + 1, "{}", $verb);
        answer
    }};
}

#[tokio::test]
async fn each_write_verb_appends_one_batch_with_the_receipt_of_its_call() {
    let world = world().await;
    let writes = &world.writes;
    let lisa = id("person:lisa");
    let caller = id("bot:homer");

    one_batch!(
        world,
        "add_entity",
        writes.add_entity(NewEntity::new(id("person:nelson"), "Nelson", "fixture"))
    );
    one_batch!(
        world,
        "set_prose",
        writes.set_prose(&lisa, "Lisa keeps bees.", None)
    );
    let fact = one_batch!(
        world,
        "capture",
        writes.capture(build_new_fact(lisa.clone(), "plays the sax", day()))
    )
    .written()
    .expect("the claim is written");
    one_batch!(
        world,
        "update_fact",
        writes.update_fact(
            &fact.address(),
            build_fact_patch()
                .with_content(Some("plays the baritone".into()))
                .with_provenance(Some(fact.provenance)),
            &caller,
        )
    );
    one_batch!(
        world,
        "retract",
        writes.retract(&fact.address(), Some("it was Bart"), day(), &caller, None)
    );
    one_batch!(
        world,
        "rename_entity",
        writes.rename_entity(
            &id("person:nelson"),
            &id("person:milhouse"),
            None,
            day(),
            Default::default(),
            None,
        )
    );
    one_batch!(
        world,
        "merge",
        writes.merge(&id("person:milhouse"), &lisa, None, day(), &caller, None)
    );
}

#[tokio::test]
async fn a_refused_write_appends_nothing() {
    let world = world().await;
    let writes = &world.writes;
    let caller = id("bot:homer");
    let nobody = id("person:maggie");
    let no_claim = FactAddress::parse("person:lisa#f9").expect("an address");
    let held = batches(world.log()).await;

    let page = writes.set_prose(&nobody, "words", None).await;
    assert!(page.is_err(), "a page for no thing: {page:?}");
    let claim = writes
        .capture(build_new_fact(nobody.clone(), "words", day()))
        .await;
    assert!(
        !matches!(claim, Ok(Guarded::Written(_))),
        "a claim of no thing: {claim:?}"
    );
    let patch = build_fact_patch().with_details(Some("words".into()));
    let edit = writes.update_fact(&no_claim, patch, &caller).await;
    assert!(
        !matches!(edit, Ok(Guarded::Written(_))),
        "an edit of no claim: {edit:?}"
    );
    let taken_back = writes.retract(&no_claim, None, day(), &caller, None).await;
    assert!(
        taken_back.is_err(),
        "a retraction of no claim: {taken_back:?}"
    );
    let near = writes
        .add_entity(NewEntity::new(id("person:patty"), "Lisa", "fixture"))
        .await;
    assert!(
        matches!(near, Ok(Guarded::Blocked { .. })),
        "a name that is held: {near:?}"
    );
    add(writes, "person:bart", "Bart", None).await;
    let held = held + 1;
    let renamed = writes
        .rename_entity(
            &id("person:bart"),
            &id("person:lisa"),
            None,
            day(),
            Default::default(),
            None,
        )
        .await;
    assert!(
        !matches!(renamed, Ok(Guarded::Written(_))),
        "a rename onto a held handle: {renamed:?}"
    );

    assert_eq!(batches(world.log()).await, held);
}

/// **A call whose answer was lost, sent again to the next server, is told that it landed** and
/// writes nothing.
#[tokio::test]
async fn a_write_with_a_lost_answer_is_not_written_again_after_the_next_start() {
    let world = world().await;
    let log = world.log().clone();
    let fact = || build_new_fact(id("person:lisa"), "plays the sax", day());

    log.inject(Fault::LandedWithNoFence).await;
    let first = a_call("alpha", "capture");
    let lost = within(first.clone(), world.writes.capture(fact())).await;
    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert!(first.spent().is_none(), "the lost call spent nothing");
    let held = batches(&log).await;

    let next = LogHarness::boot_over(log.clone(), &Provisions::default(), &[]).await;
    let resent = within(a_call("alpha", "capture"), next.writes.capture(fact())).await;
    assert!(matches!(resent, Err(MemoryError::Conflict)), "{resent:?}");
    let spent = next
        .writes
        .spent(&id("bot:homer"), &first.request().id)
        .await
        .expect("the receipt reads");
    assert!(spent.is_some(), "the id is held with what landed");
    assert_eq!(batches(&log).await, held);
}

/// **The number a merge gives a bot request rides on the account of the fold**, in the batch of
/// the merge, dated by the day the caller names and not by the day of the batch.
#[tokio::test]
async fn a_merge_into_a_bot_request_numbers_it_on_the_account_in_one_batch() {
    let batch_day = jiff::civil::date(2026, 11, 26);
    let world = world().await;
    let writes = world.writes_over(world.port(), Clock::stating(batch_day));
    let request = "bot-request:alpha";
    add(&writes, "bot:marge", "Marge", None).await;
    add(&writes, request, "alpha", None).await;
    add(&writes, "topic:gamma", "gamma", None).await;
    for fact in [
        stating("bot:marge", &[(REPORTS_TO, "bot:homer")], "reports"),
        stating(
            request,
            &[(TARGET_BOT, "bot:marge"), (DESIRED, "running")],
            "a spec",
        ),
        stating("topic:gamma", &[(MODEL, "model-b")], "a model"),
    ] {
        let written = writes.capture(fact).await.expect("captured");
        written.written().expect("admitted");
    }
    let held = batches(world.log()).await;

    let merged = writes
        .merge(
            &id("topic:gamma"),
            &id(request),
            None,
            day(),
            &id("bot:homer"),
            None,
        )
        .await
        .expect("the merge commits");

    assert_eq!(batches(world.log()).await, held + 1);
    assert_eq!(merged.record.recorded_at, day());
    let numbered: Vec<_> = world
        .reads
        .recall(&id(request))
        .expect("the State reads")
        .into_iter()
        .filter(|fact| fact.fields.get(GENERATION).is_some_and(|n| n == "2"))
        .map(|fact| fact.id)
        .collect();
    assert_eq!(numbered, vec![merged.record.id]);
}

/// The heartbeat home of a harness, with the faults a case turns on and the calls it was given.
#[derive(Default)]
struct Faulty {
    home: MapLeaseHome,
    told: std::sync::Mutex<Vec<&'static str>>,
    clear_fails: AtomicBool,
    keep_fails: AtomicBool,
    renewal_is_lost: AtomicBool,
    renewal_answer_is_lost: AtomicBool,
    row_is_unreadable: AtomicBool,
}

impl Faulty {
    fn told(&self) -> Vec<&'static str> {
        self.told.lock().expect("the calls").clone()
    }

    fn note(&self, call: &'static str) {
        self.told.lock().expect("the calls").push(call);
    }
}

fn lost(what: &str) -> MemoryError {
    MemoryError::Store(what.into())
}

#[async_trait::async_trait]
impl LeaseHome for Faulty {
    async fn renewal(&self, role: &EntityId) -> Result<Option<(String, Timestamp)>, MemoryError> {
        if self.row_is_unreadable.load(Ordering::SeqCst) {
            return Err(lost("the row was not read"));
        }
        self.home.renewal(role).await
    }

    async fn keep(&self, role: &EntityId, moment: &str) -> Result<Timestamp, MemoryError> {
        self.note("keep");
        if self.keep_fails.load(Ordering::SeqCst) {
            return Err(lost("the moment was not kept"));
        }
        self.home.keep(role, moment).await
    }

    async fn keep_in_place(
        &self,
        role: &EntityId,
        handle: &EntityId,
        moment: &str,
        session: Option<&str>,
    ) -> Result<Timestamp, MemoryError> {
        self.note("keep_in_place");
        if self.renewal_is_lost.load(Ordering::SeqCst) {
            return Err(lost("the renewal write failed"));
        }
        let kept = self.home.keep_in_place(role, handle, moment, session).await;
        if self.renewal_answer_is_lost.load(Ordering::SeqCst) {
            return Err(lost("the renewal answer was lost"));
        }
        kept
    }

    async fn clear(&self, role: &EntityId) -> Result<(), MemoryError> {
        self.note("clear");
        if self.clear_fails.load(Ordering::SeqCst) {
            return Err(lost("the row was not cleared"));
        }
        self.home.clear(role).await
    }
}

/// A booted log holding a role, with write verbs over a home the case can fault.
async fn a_role() -> (LogHarness, Writes, Arc<Faulty>) {
    let world = world().await;
    add(&world.writes, "role:alpha", "alpha", Some("bot:homer")).await;
    let home = Arc::new(Faulty::default());
    let writes = Writes::over_log(world.port(), Clock::Real).with_lease_home(home.clone());
    (world, writes, home)
}

fn a_claim() -> NewFact {
    let mut fact = build_new_fact(id("role:alpha"), "alpha claims the role", day());
    fact.fields = BTreeMap::from([
        (ROLE_HOLDER.to_string(), "alpha".to_string()),
        (ROLE_CLAIMED_AT.to_string(), CLAIMED.to_string()),
    ]);
    fact.derived = fact.fields.keys().cloned().collect();
    fact
}

async fn claim(writes: &Writes) -> FactAddress {
    let written = writes.capture(a_claim()).await.expect("the claim answers");
    written.written().expect("the claim is written").address()
}

fn moment(world: &LogHarness) -> Option<String> {
    let fields = world
        .reads
        .fields(&id("role:alpha"))
        .expect("the role reads");
    fields.get(ROLE_CLAIMED_AT).cloned()
}

fn renewal() -> jojobot_domain::memory::FactPatch {
    let at = RENEWED.parse().expect("a moment");
    let claimant = "alpha";
    RoleWrite::Renew { claimant, at }.patch("alpha")
}

/// **A home that cannot be cleared after the claim landed does not fail the call.**
#[tokio::test]
async fn a_claim_lands_when_the_heartbeat_home_cannot_be_cleared() {
    let (world, writes, home) = a_role().await;
    home.clear_fails.store(true, Ordering::SeqCst);

    claim(&writes).await;

    assert_eq!(home.told(), ["clear"], "the home was tried");
    assert_eq!(moment(&world).as_deref(), Some(CLAIMED));
}

/// **A claim whose answer was lost tells the home nothing**: it may not have landed.
#[tokio::test]
async fn a_claim_with_a_lost_answer_tells_the_heartbeat_home_nothing() {
    let (world, writes, home) = a_role().await;

    world.log().inject(Fault::LandedWithNoFence).await;
    let unknown = writes.capture(a_claim()).await;

    assert!(
        matches!(unknown, Err(MemoryError::Indeterminate)),
        "{unknown:?}"
    );
    assert!(home.told().is_empty(), "{:?}", home.told());
}

/// **A merge that is refused tells the home nothing**: the row of the role stays.
#[tokio::test]
async fn a_refused_merge_of_a_role_tells_the_heartbeat_home_nothing() {
    let (_world, writes, home) = a_role().await;
    claim(&writes).await;
    let told = home.told();

    let refused = writes
        .merge(
            &id("role:alpha"),
            &id("role:beta"),
            None,
            day(),
            &id("bot:homer"),
            None,
        )
        .await;

    assert!(refused.is_err(), "there is no role:beta: {refused:?}");
    assert_eq!(home.told(), told);
}

/// **The claim of a seat is not retracted**, and the home is told nothing. Another claim of the
/// role is retracted as any claim is.
#[tokio::test]
async fn the_claim_of_a_seat_cannot_be_retracted_and_an_ordinary_one_of_the_role_can() {
    let (world, writes, home) = a_role().await;
    let seat = claim(&writes).await;
    let note = say(&writes, "role:alpha", "was handed over by mail").await;
    let (held, told) = (batches(world.log()).await, home.told());
    let caller = id("bot:homer");

    writes
        .retract(&note, Some("it did not happen"), day(), &caller, None)
        .await
        .expect("an ordinary claim of a role is retracted");
    let refused = writes
        .retract(&seat, Some("clear the way"), day(), &caller, None)
        .await;

    assert!(refused.says_no("RoleFieldGuarded", &[]), "{refused:?}");
    assert_eq!(batches(world.log()).await, held + 1);
    assert_eq!(home.told(), told);
}

/// **A renewal that carries more than the lease lands when the home cannot keep its moment**:
/// the log holds the moment, and the next start serves it.
#[tokio::test]
async fn a_renewal_in_the_log_needs_no_row_in_the_heartbeat_home() {
    let (world, writes, home) = a_role().await;
    let seat = claim(&writes).await;
    home.keep_fails.store(true, Ordering::SeqCst);

    let mut patch = renewal();
    patch.details = Some("renewed with a note".into());
    let engine = job::test_job(&Actor::System("role".into()));
    let caller = id("bot:homer");
    let renewed = job::within(engine, writes.update_fact(&seat, patch, &caller))
        .await
        .expect("the call answers");

    assert!(renewed.written().is_some());
    assert_eq!(home.told().last(), Some(&"keep"), "the home was tried");
    let next = LogHarness::boot_over(world.log().clone(), &Provisions::default(), &[]).await;
    assert_eq!(moment(&next).as_deref(), Some(RENEWED));
}

/// **A renewal in place is judged by what the home holds**, because that row is the whole write:
/// one whose answer was lost after the row landed is written. One that left no row, or whose row
/// cannot be read, fails and serves what was held.
#[tokio::test]
async fn a_renewal_with_a_failed_answer_is_written_only_when_the_row_holds_it() {
    for (landed, readable) in [(true, true), (false, true), (true, false)] {
        let written = landed && readable;
        let (world, writes, home) = a_role().await;
        let seat = claim(&writes).await;
        let held = batches(world.log()).await;
        home.renewal_answer_is_lost.store(landed, Ordering::SeqCst);
        home.renewal_is_lost.store(!landed, Ordering::SeqCst);
        home.row_is_unreadable.store(!readable, Ordering::SeqCst);

        let renewed = writes.update_fact(&seat, renewal(), &id("bot:homer")).await;

        assert_eq!(home.told().last(), Some(&"keep_in_place"));
        if written {
            let renewed = renewed.expect("the row is there").written();
            assert_eq!(renewed.expect("written").fields[ROLE_CLAIMED_AT], RENEWED);
        } else {
            assert!(matches!(renewed, Err(MemoryError::Store(_))), "{renewed:?}");
        }
        let served = if written { RENEWED } else { CLAIMED };
        assert_eq!(
            moment(&world).as_deref(),
            Some(served),
            "landed={landed} readable={readable}"
        );
        assert_eq!(batches(world.log()).await, held, "nothing is appended");
    }
}

/// **A claim made after the renewal of a previous holder is served after the next start**, when
/// the home still holds the row of that renewal: the home could not be cleared.
#[tokio::test]
async fn a_stale_renewal_of_a_previous_holder_is_not_served_after_the_next_start() {
    let (world, writes, home) = a_role().await;
    let seat = claim(&writes).await;
    let caller = id("bot:homer");
    let kept = writes.update_fact(&seat, renewal(), &caller).await;
    kept.expect("the renewal answers")
        .written()
        .expect("kept in the home");
    home.clear_fails.store(true, Ordering::SeqCst);

    let claimant = "alpha";
    let release = RoleWrite::Release { claimant }.patch("alpha");
    let engine = job::test_job(&Actor::System("role".into()));
    let released = job::within(engine, writes.update_fact(&seat, release, &caller)).await;
    released
        .expect("the release answers")
        .written()
        .expect("released");
    let mut next_claim = a_claim();
    next_claim.fields.insert(ROLE_HOLDER.into(), "beta".into());
    let later = "2026-11-25T02:00:00Z";
    next_claim
        .fields
        .insert(ROLE_CLAIMED_AT.into(), later.into());
    let claimed = writes.capture(next_claim).await.expect("the claim answers");
    claimed.written().expect("claimed");
    let rows = home.home.rows();
    assert_eq!(rows[0].moment, RENEWED, "the old row is still in the home");

    // The next start lays the rows of the home over the State that the log holds.
    let next = LogHarness::boot_over(world.log().clone(), &Provisions::default(), &[]).await;
    next.read_claims(|state| {
        state.load_leases(rows.iter().map(|row| {
            let (key, moment) = (row.key.as_str(), row.moment.as_str());
            (key, moment, row.kept_at, row.changed_at)
        }))
    });

    assert_eq!(moment(&next).as_deref(), Some(later));
}

/// **A claim keeps its words and its details as they were sent**, through an edit and in its
/// history. The words are one line: more are refused and append nothing.
#[tokio::test]
async fn a_claim_keeps_its_words_and_details_and_refuses_words_of_two_lines() {
    let world = world().await;
    let lisa = id("person:lisa");
    let words = r#"reads a|b and c:\dir \"so\" café and a trailing \"#;
    let first = "Why.\n\n    an indented line\n\nWhat instead.";
    let mut fact = build_new_fact(lisa.clone(), format!("  {words}  "), day());
    fact.details = Some(first.into());
    let written = world.writes.capture(fact).await.expect("the claim answers");
    let written = written.written().expect("the claim is written");
    assert_eq!(written.content, words);
    assert_eq!(written.details.as_deref(), Some(first));

    let second = "Edited.\r\n\r\nA break above.";
    let patch = build_fact_patch().with_details(Some(format!("{second}\n")));
    let edited = world
        .writes
        .update_fact(&written.address(), patch, &id("bot:homer"))
        .await
        .expect("the edit answers");
    let edited = edited.written().expect("the edit is written");
    assert_eq!(edited.content, words);
    assert_eq!(edited.details.as_deref(), Some(second));

    let history = world
        .reads
        .claim_history(&written.address())
        .expect("the history reads");
    let details: Vec<_> = history
        .iter()
        .map(|write| write.details.as_deref())
        .collect();
    assert_eq!(details, vec![Some(first), Some(second)]);
    let held = batches(world.log()).await;
    let two_lines = world
        .writes
        .capture(build_new_fact(lisa, "a headline\nin two lines", day()))
        .await;
    assert!(
        matches!(two_lines, Err(MemoryError::InvalidFact(_))),
        "{two_lines:?}"
    );
    assert_eq!(batches(world.log()).await, held);
}

/// **A fill that the operator wrote inside a bot's run makes that bot a writer of the thread**, so
/// the bot may not raise the thread's ceiling and its manager may.
#[tokio::test]
async fn a_fill_written_inside_a_run_counts_the_runs_bot_among_the_writers() {
    use jojobot_domain::actor::Actor;
    use jojobot_domain::log::claims::job;
    use jojobot_domain::testing::SaysNo;

    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    let world = LogHarness::boot(&Provisions::default(), &shipped).await;
    for handle in ["bot:marge", "bot:otto", "thread:milhouse-moves"] {
        let made = NewEntity::new(EntityId(handle.into()), handle, "fixture");
        let made = world.writes.add_entity(made).await.expect("added");
        assert!(made.written().is_some(), "{handle} is written");
    }
    let day = jiff::civil::date(2026, 12, 5);
    let as_operator = async |about: &str, key: &str, value: &str, run: Option<&str>| {
        let mut fact = build_new_fact(EntityId(about.into()), "a note", day);
        if !key.is_empty() {
            fact.fields = [(key.to_string(), value.to_string())].into();
            fact.sets = [key.to_string()].into();
        }
        fact.session = run.map(str::to_string);
        let capture = world.writes.capture(fact);
        let written = job::within(job::test_job(&Actor::Operator), capture).await;
        let written = written.expect("the capture lands").written();
        written.expect("not blocked").address()
    };
    as_operator("bot:marge", "reports_to", "bot:otto", None).await;
    let thread = "thread:milhouse-moves";
    let ceiling = as_operator(thread, "record_capacity", "3", None).await;
    crate::testing::start_run(&world.writer(), "run-marge", "bot:marge").await;
    as_operator(thread, "", "", Some("run-marge")).await;

    let raise = || {
        build_fact_patch()
            .with_fields([("record_capacity".to_string(), "50".to_string())].into())
            .with_sets(["record_capacity".to_string()].into())
    };
    let marge = EntityId("bot:marge".into());
    let refused = world.writes.update_fact(&ceiling, raise(), &marge).await;
    assert!(
        refused.says_no("KeyNotYours", &["record_capacity", "bot:otto"]),
        "{refused:?}"
    );
    let otto = EntityId("bot:otto".into());
    let admitted = world.writes.update_fact(&ceiling, raise(), &otto).await;
    assert!(admitted.is_ok(), "{admitted:?}");
}
