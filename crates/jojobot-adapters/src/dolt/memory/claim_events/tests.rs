//! A claim write adds its events to the writer's one batch, so the claims State
//! the seam holds answers what the store answers for the claim it touched.

use jiff::civil::date;
use jojobot_domain::log::claims::import::record_id;
use jojobot_domain::log::{ObjectId, Position};
use jojobot_domain::memory::{EntityId, FactPatch, Memory, NewEntity, NewFact, Provenance};
use jojobot_domain::request::{self, Request, RequestId, Scope};

use crate::dolt::Dolt;
use crate::dolt::memory::DoltMemory;
use crate::testing::{Scratch, free_port, migrated_database};
use crate::writer::Writer;

fn scope(id: &str) -> std::sync::Arc<Scope> {
    Scope::new(Request {
        bot: EntityId("person:homer".into()),
        id: RequestId::parse(id).expect("a valid request id"),
        verb: "update_fact".into(),
        digest: format!("digest-{id}"),
    })
}

/// A store with one thing, and the claim writes that follow it run as the
/// writer's jobs, one request each.
async fn world(name: &str) -> (Scratch, Dolt, DoltMemory, Writer, sqlx::MySqlPool) {
    let scratch = Scratch::new(name);
    let server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    crate::testing::begin_fresh_log(&pool).await;
    let memory = DoltMemory::open(pool.clone());
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("the kinds are seeded");
    // The thing is added by the writer, so the State holds it: an edit is decided
    // over the State and finds nothing a bare add left behind.
    let memory = memory.journaled();
    let writer = Writer::default();
    let adding = memory.clone();
    writer
        .run(async move {
            adding
                .add_entity(NewEntity::new(
                    EntityId("person:homer".into()),
                    "Homer",
                    "fixture",
                ))
                .await
                .expect("add")
                .written()
                .expect("written");
        })
        .await;
    (scratch, server, memory, writer, pool)
}

async fn as_request<T: Send + 'static>(
    writer: &Writer,
    id: &str,
    job: impl std::future::Future<Output = T> + Send + 'static,
) -> T {
    let scope = scope(id);
    writer
        .run(async move { request::within(scope, request::armed(job)).await })
        .await
}

/// **A claim's own label, changed by a rewrite, is changed in the State**: a
/// starred claim that is rewritten with `starred: false` is no longer starred
/// there, so the seats it held are free to a capture decided over the State.
#[tokio::test]
async fn a_label_changed_by_a_rewrite_is_changed_in_the_state() {
    let (_scratch, mut server, memory, writer, pool) = world("claim-events-label").await;
    let homer = EntityId("person:homer".into());

    let made = {
        let (memory, homer) = (memory.clone(), homer.clone());
        as_request(&writer, "alpha", async move {
            let mut fact = NewFact::about(homer, "keep every reply short", date(2026, 9, 1));
            fact.fields = [("starred".to_string(), "true".to_string())].into();
            memory
                .capture(fact)
                .await
                .expect("capture")
                .written()
                .expect("not blocked")
                .address()
        })
        .await
    };
    let key = ObjectId(
        sqlx::query_scalar::<_, Option<String>>("SELECT badge FROM entity WHERE id = ?")
            .bind(homer.as_str())
            .fetch_one(&pool)
            .await
            .expect("the entity row")
            .unwrap_or_else(|| homer.to_string()),
    );
    let seam = writer.seam().expect("the seam opened with the first begin");
    let seats = |seam: &std::sync::Arc<crate::ledger_seam::Seam>| {
        seam.read_claims(|state| state.starred_rules(&key).len())
    };
    assert_eq!(seats(&seam), 1, "the captured claim is starred");
    {
        let (memory, made) = (memory.clone(), made.clone());
        as_request(&writer, "beta", async move {
            memory
                .update_fact(
                    &made,
                    FactPatch {
                        fields: [("starred".to_string(), "false".to_string())].into(),
                        ..Default::default()
                    },
                    &EntityId("bot:sigma".into()),
                )
                .await
                .expect("the claim is rewritten")
                .written()
                .expect("not blocked");
        })
        .await;
    }
    assert_eq!(seats(&seam), 0, "the rewritten claim is no longer starred");
    writer.drain().await;
    server.stop().await;
}

/// **A claim captured and then rewritten is one record with two writes in the
/// State**, as it is in the store: the first write creates it and the second
/// revises it.
#[tokio::test]
async fn a_claim_rewritten_is_one_record_revised_in_the_state() {
    let (_scratch, mut server, memory, writer, pool) = world("claim-events-revised").await;
    let homer = EntityId("person:homer".into());

    let made = {
        let (memory, homer) = (memory.clone(), homer.clone());
        as_request(&writer, "alpha", async move {
            let mut fact = NewFact::about(homer, "eats donuts", date(2026, 9, 1));
            fact.provenance = Provenance::Inference;
            memory
                .capture(fact)
                .await
                .expect("capture")
                .written()
                .expect("not blocked")
                .address()
        })
        .await
    };
    {
        let (memory, made) = (memory.clone(), made.clone());
        as_request(&writer, "beta", async move {
            memory
                .update_fact(
                    &made,
                    FactPatch {
                        content: Some("eats donuts daily".into()),
                        provenance: Some(Provenance::Inference),
                        ..Default::default()
                    },
                    &EntityId("bot:sigma".into()),
                )
                .await
                .expect("the claim is rewritten")
                .written()
                .expect("not blocked");
        })
        .await;
    }

    let key = ObjectId(
        sqlx::query_scalar::<_, Option<String>>("SELECT badge FROM entity WHERE id = ?")
            .bind(homer.as_str())
            .fetch_one(&pool)
            .await
            .expect("the entity row")
            .unwrap_or_else(|| homer.to_string()),
    );
    let record = record_id(&key, made.local.as_str());
    let seam = writer.seam().expect("the seam opened with the first begin");
    let (content, revisions) = seam.read_claims(|state| {
        let held = state.record(&record).expect("the State holds the record");
        (held.claim.content.clone(), held.revisions)
    });
    assert_eq!(content, "eats donuts daily");
    assert_eq!(revisions, 1, "the second write revised the record");
    let batches = writer
        .shared_log(&pool)
        .read_from(Position(0), 10)
        .await
        .unwrap();
    // The import the world opened with, the thing the world added, and one batch
    // for each request.
    assert_eq!(batches.len(), 4, "one batch for each request");
    writer.drain().await;
    server.stop().await;
}

/// **The keys a claim sets are the keys the State holds**: after a capture and
/// a rewrite that set and take off keys, the State gives the values, the ages
/// and the backing the store gives for the thing (the witness of rule
/// 9.3.3-d (b)).
#[tokio::test]
async fn the_keys_a_claim_sets_are_held_by_the_state_as_the_store_holds_them() {
    let (_scratch, mut server, memory, writer, pool) = world("claim-events-keys").await;
    let homer = EntityId("person:homer".into());

    let made = {
        let (memory, homer) = (memory.clone(), homer.clone());
        as_request(&writer, "alpha", async move {
            let mut fact = NewFact::about(homer, "eats donuts", date(2026, 9, 1));
            fact.provenance = Provenance::Inference;
            fact.fields = [("mood", "happy"), ("hair", "none")]
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect();
            fact.sets = fact.fields.keys().cloned().collect();
            memory
                .capture(fact)
                .await
                .expect("capture")
                .written()
                .expect("not blocked")
                .address()
        })
        .await
    };
    {
        let (memory, made) = (memory.clone(), made.clone());
        as_request(&writer, "beta", async move {
            memory
                .update_fact(
                    &made,
                    FactPatch {
                        fields: [("mood".to_string(), "grumpy".to_string())]
                            .into_iter()
                            .collect(),
                        sets: ["mood".to_string()].into_iter().collect(),
                        provenance: Some(Provenance::Inference),
                        ..Default::default()
                    },
                    &EntityId("bot:sigma".into()),
                )
                .await
                .expect("the claim is rewritten")
                .written()
                .expect("not blocked");
        })
        .await;
    }

    let key = ObjectId(
        sqlx::query_scalar::<_, Option<String>>("SELECT badge FROM entity WHERE id = ?")
            .bind(homer.as_str())
            .fetch_one(&pool)
            .await
            .expect("the entity row")
            .unwrap_or_else(|| homer.to_string()),
    );
    let declared = memory.declared_types().await.expect("declarations");
    let seam = writer.seam().expect("the seam opened with the first begin");
    let (held, ages, backing) = seam.read_claims(|state| {
        (
            state.fields(&key, &declared),
            state.held_since(&key, &declared),
            state.backing(&key, &declared),
        )
    });
    let stored = memory.field_ages(&homer).await.expect("the store's ages");
    assert_eq!(held["mood"], "grumpy", "the later write holds the key");
    assert_eq!(held["hair"], "none");
    assert_eq!(
        ages, stored.keys,
        "the moment each key's value was taken in"
    );
    assert_eq!(
        backing,
        memory.backing(&homer).await.expect("the store's backing"),
        "who backs each key"
    );
    writer.drain().await;
    server.stop().await;
}

/// **What the State holds for a thing, after asserting it is what the store
/// holds**: the moment each key's value was taken in and who backs each key.
/// Returns the values the State holds.
async fn agrees(
    memory: &DoltMemory,
    writer: &Writer,
    pool: &sqlx::MySqlPool,
    thing: &EntityId,
) -> std::collections::BTreeMap<String, String> {
    let key = ObjectId(
        sqlx::query_scalar::<_, Option<String>>("SELECT badge FROM entity WHERE id = ?")
            .bind(thing.as_str())
            .fetch_one(pool)
            .await
            .expect("the entity row")
            .unwrap_or_else(|| thing.to_string()),
    );
    let declared = memory.declared_types().await.expect("declarations");
    let seam = writer.seam().expect("the seam opened with the first begin");
    let (held, ages, backing) = seam.read_claims(|state| {
        (
            state.fields(&key, &declared),
            state.held_since(&key, &declared),
            state.backing(&key, &declared),
        )
    });
    let stored = memory.field_ages(thing).await.expect("the store's ages");
    assert_eq!(
        ages, stored.keys,
        "the moment each key's value was taken in"
    );
    assert_eq!(
        backing,
        memory.backing(thing).await.expect("the store's backing"),
        "who backs each key"
    );
    held
}

/// **A merge in the State is the merge in the store**: the folded thing's
/// writes take their places among the survivor's, the survivor's own writes
/// move on, and a write made after the merge, to a claim of either side, lands
/// where the store serves it. The claim the merge moved wears its new id.
#[tokio::test]
async fn a_merge_and_the_writes_after_it_are_held_by_the_state_as_the_store_holds_them() {
    let (_scratch, mut server, memory, writer, pool) = world("claim-events-merge").await;
    let homer = EntityId("person:homer".into());
    let marge = EntityId("person:marge".into());
    let (adding, new) = (
        memory.clone(),
        NewEntity::new(marge.clone(), "Marge", "fixture"),
    );
    writer
        .run(async move { adding.add_entity(new).await })
        .await
        .expect("add")
        .written()
        .expect("written");

    // Marge's write falls between Homer's two, so the merge places it between
    // them and moves Homer's later write on.
    let said =
        |about: EntityId, what: &'static str, kept: &'static [(&'static str, &'static str)]| {
            let memory = memory.clone();
            async move {
                let mut fact = NewFact::about(about, what, date(2026, 9, 1));
                fact.provenance = Provenance::Inference;
                fact.fields = kept
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect();
                fact.sets = fact.fields.keys().cloned().collect();
                memory
                    .capture(fact)
                    .await
                    .expect("capture")
                    .written()
                    .expect("not blocked")
                    .address()
            }
        };
    let _happy = as_request(
        &writer,
        "alpha",
        said(homer.clone(), "eats donuts", &[("mood", "happy")]),
    )
    .await;
    let calm = as_request(
        &writer,
        "beta",
        said(
            marge.clone(),
            "keeps the house",
            &[("mood", "calm"), ("hat", "red")],
        ),
    )
    .await;
    let grumpy = as_request(
        &writer,
        "gamma",
        said(homer.clone(), "is grumpy", &[("mood", "grumpy")]),
    )
    .await;
    {
        let (memory, marge, homer) = (memory.clone(), marge.clone(), homer.clone());
        as_request(&writer, "delta", async move {
            memory
                .merge(
                    &marge,
                    &homer,
                    Some("filed twice"),
                    date(2026, 9, 3),
                    &EntityId("bot:sigma".into()),
                    Some("run-a"),
                )
                .await
                .expect("the fold lands");
        })
        .await;
    }
    // The merge names the bot that made it as its actor.
    let merged_by: Vec<Option<jojobot_domain::actor::Actor>> = writer
        .shared_log(&pool)
        .read_from(Position(0), 100)
        .await
        .unwrap()
        .iter()
        .flat_map(|batch| batch.members().to_vec())
        .filter_map(|bytes| crate::claims_log::codec::decode_own(&bytes).ok().flatten())
        .filter(|event| {
            matches!(
                event.payload,
                jojobot_domain::log::claims::ClaimEvent::ObjectsMerged { .. }
            )
        })
        .map(|event| event.actor)
        .collect();
    assert_eq!(
        merged_by,
        vec![Some(jojobot_domain::actor::Actor::Bot(EntityId(
            "bot:sigma".into()
        )))],
        "the merge event names its bot"
    );
    let held = agrees(&memory, &writer, &pool, &homer).await;
    assert_eq!(
        held["mood"], "grumpy",
        "the fold's write sits between the survivor's, which keep their order"
    );
    assert_eq!(
        held["hat"], "red",
        "the survivor holds a key only the fold held"
    );
    // Both sides' claims are written again after the merge. The moved claim is
    // named by the id the merge gave it.
    let moved = memory
        .merge_events(None)
        .await
        .expect("the merge events")
        .into_iter()
        .flat_map(|event| event.claims)
        .find(|(was, _)| *was == calm.local)
        .map(|(_, now)| now)
        .expect("the merge mapped the claim");
    let rewrite = |at: jojobot_domain::memory::FactAddress, mood: &'static str| {
        let memory = memory.clone();
        async move {
            memory
                .update_fact(
                    &at,
                    FactPatch {
                        fields: [("mood".to_string(), mood.to_string())].into(),
                        sets: ["mood".to_string()].into(),
                        provenance: Some(Provenance::Inference),
                        ..Default::default()
                    },
                    &EntityId("bot:sigma".into()),
                )
                .await
                .expect("the claim is rewritten")
                .written()
                .expect("not blocked");
        }
    };
    as_request(&writer, "epsilon", rewrite(grumpy.clone(), "restless")).await;
    as_request(
        &writer,
        "zeta",
        rewrite(
            jojobot_domain::memory::FactAddress::new(homer.clone(), moved.clone()),
            "serene",
        ),
    )
    .await;

    let held = agrees(&memory, &writer, &pool, &homer).await;
    assert_eq!(held["mood"], "serene", "the newest write holds the key");
    writer.drain().await;
    server.stop().await;
}

/// **A claim that cites a merged-in claim by the id the merge gave it names the
/// record that claim is stored in**: the State holds the record under its stored
/// identity, so a pointer to the served id would name a record that is not there.
#[tokio::test]
async fn a_claim_citing_a_merged_claim_names_the_record_it_is_stored_in() {
    let (_scratch, mut server, memory, writer, pool) = world("claim-events-pointer").await;
    let homer = EntityId("person:homer".into());
    let marge = EntityId("person:marge".into());
    let (adding, new) = (
        memory.clone(),
        NewEntity::new(marge.clone(), "Marge", "fixture"),
    );
    writer
        .run(async move { adding.add_entity(new).await })
        .await
        .expect("add")
        .written()
        .expect("written");

    let source = {
        let (memory, marge) = (memory.clone(), marge.clone());
        as_request(&writer, "alpha", async move {
            let mut fact = NewFact::about(marge, "keeps the house", date(2026, 9, 1));
            fact.provenance = Provenance::Inference;
            memory
                .capture(fact)
                .await
                .expect("capture")
                .written()
                .expect("not blocked")
                .address()
        })
        .await
    };
    {
        let (memory, marge, homer) = (memory.clone(), marge.clone(), homer.clone());
        as_request(&writer, "beta", async move {
            memory
                .merge(
                    &marge,
                    &homer,
                    Some("filed twice"),
                    date(2026, 9, 3),
                    &EntityId("bot:sigma".into()),
                    Some("run-a"),
                )
                .await
                .expect("the fold lands");
        })
        .await;
    }
    // The claim now wears an id on Homer; a new claim cites it by that id.
    let served = memory
        .merge_events(None)
        .await
        .expect("the merge events")
        .into_iter()
        .flat_map(|event| event.claims)
        .find(|(was, _)| *was == source.local)
        .map(|(_, now)| now)
        .expect("the merge mapped the claim");
    let served = jojobot_domain::memory::FactAddress::new(homer.clone(), served);
    let citing = {
        let (memory, homer, served) = (memory.clone(), homer.clone(), served.clone());
        as_request(&writer, "gamma", async move {
            let mut fact = NewFact::about(homer, "is reminded of the house", date(2026, 9, 4));
            fact.provenance = Provenance::Inference;
            fact.derived_from = Some(served);
            memory
                .capture(fact)
                .await
                .expect("capture")
                .written()
                .expect("not blocked")
                .address()
        })
        .await
    };
    {
        let (memory, citing, served) = (memory.clone(), citing.clone(), served.clone());
        as_request(&writer, "delta", async move {
            memory
                .update_fact(
                    &citing,
                    FactPatch {
                        stands_for: Some(vec![served]),
                        provenance: Some(Provenance::Inference),
                        ..Default::default()
                    },
                    &EntityId("bot:sigma".into()),
                )
                .await
                .expect("the mark is set")
                .written()
                .expect("not blocked");
        })
        .await;
    }

    let key_of = |thing: EntityId| {
        let pool = pool.clone();
        async move {
            ObjectId(
                sqlx::query_scalar::<_, Option<String>>("SELECT badge FROM entity WHERE id = ?")
                    .bind(thing.as_str())
                    .fetch_one(&pool)
                    .await
                    .expect("the entity row")
                    .unwrap_or_else(|| thing.to_string()),
            )
        }
    };
    let (homer_key, marge_key) = (key_of(homer).await, key_of(marge).await);
    let stored = record_id(&marge_key, source.local.as_str());
    let seam = writer.seam().expect("the seam opened with the first begin");
    let (derived, stands, source_held) = seam.read_claims(|state| {
        let citing = state
            .record(&record_id(&homer_key, citing.local.as_str()))
            .expect("the citing claim is held");
        (
            citing.claim.derived_from.clone(),
            citing.claim.stands_for.clone(),
            state.record(&stored).is_some(),
        )
    });
    assert!(
        source_held,
        "the State holds the source under its stored record"
    );
    assert_eq!(
        derived,
        Some(stored.clone()),
        "derived_from names the stored record"
    );
    assert_eq!(stands, vec![stored], "stands_for names the stored record");
    writer.drain().await;
    server.stop().await;
}

/// **A role that claims its seat through the capture job clears its heartbeat home.**
/// The claim writes `claimed_at` and the heartbeat row must not keep the moment of a
/// previous claimant. The note is made from the events the decision admitted.
#[tokio::test]
async fn a_claim_of_a_seat_through_the_job_clears_the_heartbeat_home_of_the_role() {
    use jojobot_domain::session::ROLE_CLAIMED_AT;

    let (_scratch, mut server, memory, writer, pool) = world("claim-events-lease-note").await;
    let role = EntityId("role:delta".into());
    {
        let (memory, role) = (memory.clone(), role.clone());
        writer
            .run(async move {
                memory
                    .add_entity(NewEntity::new(role, "Delta", "fixture"))
                    .await
                    .expect("add")
                    .written()
                    .expect("written");
            })
            .await;
    }
    // The heartbeat home is keyed as the store files the role object.
    let filed: String = sqlx::query_scalar("SELECT COALESCE(badge, id) FROM entity WHERE id = ?")
        .bind(role.as_str())
        .fetch_one(&pool)
        .await
        .expect("the role is filed");
    sqlx::query("INSERT INTO role_lease_heartbeat (role, moment, written_at) VALUES (?, ?, ?)")
        .bind(&filed)
        .bind("2026-04-21T10:00:00Z")
        .bind("2026-04-21T10:00:00Z")
        .execute(&pool)
        .await
        .expect("a heartbeat is held");
    let held = || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM role_lease_heartbeat WHERE role = ?")
            .bind(&filed)
            .fetch_one(&pool)
            .await
            .expect("the heartbeat rows count")
    };
    assert_eq!(held().await, 1, "the control: the role holds a heartbeat");

    let mut claimed = NewFact::about(role, "the seat is claimed", date(2026, 4, 22));
    claimed.fields = [(
        ROLE_CLAIMED_AT.to_string(),
        "2026-04-22T10:00:00Z".to_string(),
    )]
    .into();
    claimed.sets = [ROLE_CLAIMED_AT.to_string()].into();
    claimed.derived = [ROLE_CLAIMED_AT.to_string()].into();
    let job = jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::System(
        "jojobot".into(),
    ));
    let capturing = memory.clone();
    writer
        .run(async move {
            Box::pin(jojobot_domain::log::claims::job::within(job, async move {
                capturing
                    .capture(claimed)
                    .await
                    .expect("capture")
                    .written()
                    .expect("not blocked");
            }))
            .await;
        })
        .await;
    assert_eq!(
        held().await,
        0,
        "a claim of the seat clears the heartbeat home"
    );
    writer.drain().await;
    server.stop().await;
}

/// **The events of an entity write carry the moment the decision was made at.** The
/// version row the store keeps is stamped by a later clock read, so the two moments
/// differ, and the event is the one that is the decision's.
#[tokio::test]
async fn the_events_of_an_entity_write_carry_the_decisions_moment_and_not_the_version_rows() {
    let (_scratch, mut server, memory, writer, pool) = world("claim-events-entity-moment").await;
    let marge = EntityId("person:marge".into());
    {
        let (memory, marge) = (memory.clone(), marge.clone());
        writer
            .run(async move {
                memory
                    .add_entity(NewEntity::new(marge, "Marge", "fixture"))
                    .await
                    .expect("add")
                    .written()
                    .expect("written");
            })
            .await;
    }
    writer.drain().await;
    let stamped: String = sqlx::query_scalar(
        "SELECT written_at FROM entity_write WHERE entity = ? ORDER BY ordinal DESC LIMIT 1",
    )
    .bind(marge.as_str())
    .fetch_one(&pool)
    .await
    .expect("the version row");
    let row: jiff::Timestamp = stamped.parse().expect("the stamp parses");
    let decided: Vec<jiff::Timestamp> = writer
        .shared_log(&pool)
        .read_from(Position(0), 1000)
        .await
        .expect("the log reads")
        .iter()
        .flat_map(|batch| batch.members().to_vec())
        .filter_map(|bytes| crate::claims_log::codec::decode_own(&bytes).ok().flatten())
        .filter(|event| {
            matches!(
                &event.payload,
                jojobot_domain::log::claims::ClaimEvent::ObjectCreated { body, .. }
                    if body.name == "Marge"
            )
        })
        .filter_map(|event| event.written_at)
        .collect();
    assert_eq!(decided.len(), 1, "one creation event: {decided:?}");
    assert!(
        decided[0] < row,
        "the event's moment {} is the decision's, taken before the version row's {row}",
        decided[0]
    );
    server.stop().await;
}

/// **A clear in the State is the clear in the store**: sent to a claim that does
/// not hold the key it withdraws that claim's write and the thing keeps its
/// value; sent to the claim that holds the key it takes the key off the thing,
/// and the older claim's value does not return. After each, the State gives the
/// store's values, ages and backing.
#[tokio::test]
async fn a_clear_is_held_by_the_state_as_the_store_holds_it() {
    let (_scratch, mut server, memory, writer, pool) = world("claim-events-clear").await;
    let homer = EntityId("person:homer".into());

    let said = |what: &'static str, mood: &'static str| {
        let (memory, homer) = (memory.clone(), homer.clone());
        async move {
            let mut fact = NewFact::about(homer, what, date(2026, 9, 1));
            fact.provenance = Provenance::Inference;
            fact.fields = [("mood".to_string(), mood.to_string())].into();
            fact.sets = fact.fields.keys().cloned().collect();
            memory
                .capture(fact)
                .await
                .expect("capture")
                .written()
                .expect("not blocked")
                .address()
        }
    };
    let clear = |at: jojobot_domain::memory::FactAddress| {
        let memory = memory.clone();
        async move {
            memory
                .update_fact(
                    &at,
                    FactPatch {
                        clear_fields: vec!["mood".to_string()],
                        provenance: Some(Provenance::Inference),
                        ..Default::default()
                    },
                    &EntityId("bot:sigma".into()),
                )
                .await
                .expect("the clear lands")
                .written()
                .expect("not blocked");
        }
    };
    let older = as_request(&writer, "alpha", said("felt content", "content")).await;
    let newer = as_request(&writer, "beta", said("felt queasy", "queasy")).await;

    as_request(&writer, "gamma", clear(older)).await;
    let held = agrees(&memory, &writer, &pool, &homer).await;
    assert_eq!(
        held["mood"], "queasy",
        "the clear on the older claim leaves the value"
    );

    as_request(&writer, "delta", clear(newer)).await;
    let held = agrees(&memory, &writer, &pool, &homer).await;
    assert!(
        !held.contains_key("mood"),
        "the clear on the holder takes the key off, and nothing older returns: {held:?}"
    );
    writer.drain().await;
    server.stop().await;
}

/// **A retraction in the State is the retraction in the store**: a retracted
/// claim's writes stop counting, so the key it held leaves the thing, and the
/// State gives the store's values, ages and backing.
#[tokio::test]
async fn a_retraction_is_held_by_the_state_as_the_store_holds_it() {
    let (_scratch, mut server, memory, writer, pool) = world("claim-events-retract").await;
    let homer = EntityId("person:homer".into());

    let made = {
        let (memory, homer) = (memory.clone(), homer.clone());
        as_request(&writer, "alpha", async move {
            let mut fact = NewFact::about(homer, "felt giddy", date(2026, 9, 1));
            fact.provenance = Provenance::Inference;
            fact.fields = [("mood".to_string(), "giddy".to_string())].into();
            fact.sets = fact.fields.keys().cloned().collect();
            memory
                .capture(fact)
                .await
                .expect("capture")
                .written()
                .expect("not blocked")
                .address()
        })
        .await
    };
    let held = agrees(&memory, &writer, &pool, &homer).await;
    assert_eq!(held["mood"], "giddy");

    {
        let memory = memory.clone();
        as_request(&writer, "beta", async move {
            memory
                .retract(
                    &made,
                    Some("a mistake"),
                    date(2026, 9, 5),
                    &EntityId("bot:sigma".into()),
                    None,
                )
                .await
                .expect("the claim is retracted");
        })
        .await;
    }
    let held = agrees(&memory, &writer, &pool, &homer).await;
    assert!(
        !held.contains_key("mood"),
        "the retracted claim's write stopped counting: {held:?}"
    );
    writer.drain().await;
    server.stop().await;
}

/// **The bot that wrote is the actor of every write of a claim**, with no session
/// to say so: a capture, an update and a retraction each name their bot, and the
/// record a write creates is first written by it.
#[tokio::test]
async fn the_bot_that_wrote_is_the_actor_of_every_claim_write() {
    let (_scratch, mut server, memory, writer, pool) = world("claim-events-actor").await;
    let homer = EntityId("person:homer".into());
    let sigma = EntityId("bot:sigma".into());

    let made = {
        let (memory, homer, sigma) = (memory.clone(), homer.clone(), sigma.clone());
        as_request(&writer, "alpha", async move {
            let mut fact = NewFact::about(homer, "felt giddy", date(2026, 9, 1));
            fact.provenance = Provenance::Inference;
            fact.written_by_bot = Some(sigma);
            memory
                .capture(fact)
                .await
                .expect("capture")
                .written()
                .expect("not blocked")
                .address()
        })
        .await
    };
    {
        let (memory, made, sigma) = (memory.clone(), made.clone(), sigma.clone());
        as_request(&writer, "beta", async move {
            memory
                .update_fact(
                    &made,
                    FactPatch {
                        content: Some("felt giddy all day".into()),
                        provenance: Some(Provenance::Inference),
                        ..Default::default()
                    },
                    &sigma,
                )
                .await
                .expect("the claim is rewritten")
                .written()
                .expect("not blocked");
        })
        .await;
    }
    {
        let (memory, made, sigma) = (memory.clone(), made.clone(), sigma.clone());
        as_request(&writer, "gamma", async move {
            memory
                .retract(&made, Some("a mistake"), date(2026, 9, 5), &sigma, None)
                .await
                .expect("the claim is retracted");
        })
        .await;
    }

    let by_sigma = Some(jojobot_domain::actor::Actor::Bot(sigma));
    let records: Vec<jojobot_domain::log::RecordId> = writer
        .shared_log(&pool)
        .read_from(Position(0), 100)
        .await
        .unwrap()
        .iter()
        .flat_map(|batch| batch.members().to_vec())
        .filter_map(|bytes| crate::claims_log::codec::decode_own(&bytes).ok().flatten())
        .filter_map(|event| match event.payload {
            jojobot_domain::log::claims::ClaimEvent::RecordCreated { record, .. } => Some(record),
            _ => None,
        })
        .collect();
    assert_eq!(
        records.len(),
        2,
        "the claim and the record of its retraction"
    );
    let seam = writer.seam().expect("the seam opened with the first begin");
    for record in &records {
        let (first, history) = seam.read_claims(|state| {
            let held = state.record(record).expect("the State holds the record");
            (
                held.first_writer.clone(),
                held.history
                    .iter()
                    .map(|write| write.actor.clone())
                    .collect::<Vec<_>>(),
            )
        });
        assert_eq!(
            first, by_sigma,
            "{record:?}: the record is first written by the bot"
        );
        assert!(
            history.iter().all(|actor| *actor == by_sigma),
            "{record:?}: every write names its bot: {history:?}"
        );
    }
    writer.drain().await;
    server.stop().await;
}

/// **The bot that merged is the actor of the claim the merge writes**, with no
/// session to say so: the record of the fold is first written by it, and every
/// write of every record on the survivor names it.
#[tokio::test]
async fn the_bot_that_merged_is_the_actor_of_the_claim_the_merge_writes() {
    let (_scratch, mut server, memory, writer, pool) = world("claim-events-merge-actor").await;
    let homer = EntityId("person:homer".into());
    let marge = EntityId("person:marge".into());
    let sigma = EntityId("bot:sigma".into());
    let (adding, new) = (
        memory.clone(),
        NewEntity::new(marge.clone(), "Marge", "fixture"),
    );
    writer
        .run(async move { adding.add_entity(new).await })
        .await
        .expect("add")
        .written()
        .expect("written");

    for (id, about, what) in [
        ("alpha", homer.clone(), "eats donuts"),
        ("beta", marge.clone(), "keeps the house"),
    ] {
        let (memory, sigma) = (memory.clone(), sigma.clone());
        as_request(&writer, id, async move {
            let mut fact = NewFact::about(about, what, date(2026, 9, 1));
            fact.provenance = Provenance::Inference;
            fact.written_by_bot = Some(sigma);
            memory
                .capture(fact)
                .await
                .expect("capture")
                .written()
                .expect("not blocked");
        })
        .await;
    }
    {
        let (memory, homer, marge, sigma) =
            (memory.clone(), homer.clone(), marge.clone(), sigma.clone());
        as_request(&writer, "gamma", async move {
            memory
                .merge(
                    &marge,
                    &homer,
                    Some("filed twice"),
                    date(2026, 9, 3),
                    &sigma,
                    None,
                )
                .await
                .expect("the fold lands");
        })
        .await;
    }

    let by_sigma = Some(jojobot_domain::actor::Actor::Bot(sigma));
    let records: Vec<jojobot_domain::log::RecordId> = writer
        .shared_log(&pool)
        .read_from(Position(0), 100)
        .await
        .unwrap()
        .iter()
        .flat_map(|batch| batch.members().to_vec())
        .filter_map(|bytes| crate::claims_log::codec::decode_own(&bytes).ok().flatten())
        .filter_map(|event| match event.payload {
            jojobot_domain::log::claims::ClaimEvent::RecordCreated { record, .. } => Some(record),
            _ => None,
        })
        .collect();
    assert_eq!(
        records.len(),
        3,
        "Homer's claim, Marge's claim and the record of the fold"
    );
    let seam = writer.seam().expect("the seam opened with the first begin");
    for record in &records {
        let (first, history) = seam.read_claims(|state| {
            let held = state.record(record).expect("the State holds the record");
            (
                held.first_writer.clone(),
                held.history
                    .iter()
                    .map(|write| write.actor.clone())
                    .collect::<Vec<_>>(),
            )
        });
        assert_eq!(first, by_sigma, "{record:?}: first written by the bot");
        assert!(
            history.iter().all(|actor| *actor == by_sigma),
            "{record:?}: every write names its bot: {history:?}"
        );
    }
    writer.drain().await;
    server.stop().await;
}

/// **A journaled store refuses a claim write that reaches it with no writer
/// job**, and the refused write leaves no row: the transaction is dropped. The
/// store the server serves is journaled, so no claim write of it is lost with
/// the log never told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_journaled_store_refuses_a_claim_write_with_no_writer_job() {
    let (_scratch, mut server, memory, writer, pool) =
        world("claim-events-journaled-refuses").await;
    let homer = EntityId("person:homer".into());
    let refused = memory
        .capture(NewFact::about(homer, "likes donuts", date(2026, 9, 1)))
        .await;
    assert!(refused.is_err(), "the claim write went through with no job");
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM fact")
        .fetch_one(&pool)
        .await
        .expect("the count reads");
    assert_eq!(rows, 0, "the refused write left a claim row");
    writer.drain().await;
    server.stop().await;
}

/// **Inside a writer job, a bare store still emits nothing and a journaled store
/// emits its claim write**: the mode is the store's, not the job's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn inside_a_job_a_bare_store_emits_nothing_and_a_journaled_store_emits() {
    let (_scratch, mut server, journaled, writer, pool) = world("claim-events-in-a-job").await;
    let homer = EntityId("person:homer".into());
    let claims_in_the_log = || async {
        writer
            .shared_log(&pool)
            .read_from(Position(0), 100)
            .await
            .expect("the log reads")
            .iter()
            .flat_map(|batch| batch.members().to_vec())
            .filter(|member| {
                crate::claims_log::codec::decode_own(member)
                    .ok()
                    .flatten()
                    .is_some()
            })
            .count()
    };
    let before = claims_in_the_log().await;
    let (bare, fact) = (
        DoltMemory::open(pool.clone()),
        NewFact::about(homer.clone(), "a bare claim", date(2026, 9, 1)),
    );
    writer
        .run(async move { bare.capture(fact).await })
        .await
        .expect("a bare store writes in a job");
    assert_eq!(
        claims_in_the_log().await,
        before,
        "a bare store emits nothing, in a job too"
    );
    let fact = NewFact::about(homer, "a journaled claim", date(2026, 9, 1));
    writer
        .run(async move { journaled.capture(fact).await })
        .await
        .expect("a journaled store writes in a job");
    assert!(
        claims_in_the_log().await > before,
        "a journaled store emits its claim write"
    );
    writer.drain().await;
    server.stop().await;
}

/// **A bare store writes the same claim and emits nothing**: it is what the boot
/// passes, the seeds and the direct-store cases use, and the log stays as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bare_store_commits_a_claim_write_and_emits_nothing() {
    let (_scratch, mut server, _journaled, writer, pool) = world("claim-events-bare-commits").await;
    let homer = EntityId("person:homer".into());
    let members_in_the_log = || async {
        writer
            .shared_log(&pool)
            .read_from(Position(0), 100)
            .await
            .expect("the log reads")
            .iter()
            .map(|batch| batch.members().len())
            .sum::<usize>()
    };
    // The world opened with an import; the bare write adds nothing to it.
    let before = members_in_the_log().await;
    DoltMemory::open(pool.clone())
        .capture(NewFact::about(homer, "likes donuts", date(2026, 9, 1)))
        .await
        .expect("a bare store takes the write")
        .written()
        .expect("not blocked");
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM fact")
        .fetch_one(&pool)
        .await
        .expect("the count reads");
    assert_eq!(rows, 1, "the bare store did not commit");
    assert_eq!(
        members_in_the_log().await,
        before,
        "the bare store put something in the log"
    );
    writer.drain().await;
    server.stop().await;
}

/// **A renewal's companion claim reaches the log, though the renewal itself
/// does not.** A role's lease renewal spends no request id and commits
/// natively; the claim written beside it in the same transaction is ordinary
/// durable data, so its events must be sealed with the rows, or the log and the
/// claims State would lack a claim the store holds.
#[tokio::test]
async fn a_renewals_companion_claim_is_in_the_log_with_its_rows() {
    use jojobot_domain::memory::Guarded;
    use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER, RoleMove, RoleMoveKind};

    let (_scratch, mut server, memory, writer, pool) = world("claim-events-renewal").await;
    let bot = EntityId("bot:sigma".into());
    let role = EntityId("role:contract-lease-version".into());
    let t0 = jiff::Timestamp::now() - jiff::SignedDuration::from_mins(10);
    let fields_at = |at: jiff::Timestamp| {
        std::collections::BTreeMap::from([
            (ROLE_HOLDER.to_string(), "delta".to_string()),
            (ROLE_CLAIMED_AT.to_string(), at.to_string()),
        ])
    };
    let claimed = {
        let (memory, bot, role, fields) =
            (memory.clone(), bot.clone(), role.clone(), fields_at(t0));
        writer
            .run(async move {
                memory
                    .add_entity(NewEntity::new(bot.clone(), "Sigma", "user-named"))
                    .await
                    .expect("add")
                    .written()
                    .expect("written");
                memory
                    .add_entity(NewEntity {
                        parent: Some(bot),
                        ..NewEntity::new(role.clone(), "lease-version", "fixture")
                    })
                    .await
                    .expect("add")
                    .written()
                    .expect("written");
                let mut fact = NewFact::about(role, "delta claims the role", date(2026, 9, 1));
                fact.derived = fields.keys().cloned().collect();
                fact.fields = fields;
                memory
                    .capture(fact)
                    .await
                    .expect("capture")
                    .written()
                    .expect("written")
                    .address()
            })
            .await
    };
    let members_in_the_log = || async {
        writer
            .shared_log(&pool)
            .read_from(Position(0), 1000)
            .await
            .expect("the log reads")
            .iter()
            .map(|batch| batch.members().len())
            .sum::<usize>()
    };
    writer.drain().await;
    let before = members_in_the_log().await;
    let landed = {
        let (memory, bot, role, fields) = (
            memory.clone(),
            bot.clone(),
            role.clone(),
            fields_at(t0 + jiff::SignedDuration::from_mins(5)),
        );
        writer
            .run(async move {
                let mut patch = FactPatch {
                    fields,
                    role_move: Some(RoleMove {
                        kind: RoleMoveKind::Renew,
                        role: "lease-version".into(),
                        claimant: "delta".into(),
                    }),
                    ..Default::default()
                };
                patch.derived = patch.fields.keys().cloned().collect();
                let job = jojobot_domain::log::claims::job::test_job(
                    &jojobot_domain::actor::Actor::System("jojobot".into()),
                );
                jojobot_domain::log::claims::job::within(
                    job,
                    memory.update_fact_with_claim(
                        &claimed,
                        patch,
                        &bot,
                        NewFact::about(role, "delta renews the role", date(2026, 9, 1)),
                    ),
                )
                .await
            })
            .await
    };
    assert!(
        matches!(landed, Ok(Guarded::Written(_))),
        "the renewal with its companion lands: {landed:?}"
    );
    writer.drain().await;
    let companions: Vec<String> = writer
        .shared_log(&pool)
        .read_from(Position(0), 1000)
        .await
        .expect("the log reads")
        .iter()
        .flat_map(|batch| batch.members().to_vec())
        .filter_map(|bytes| crate::claims_log::codec::decode_own(&bytes).ok().flatten())
        .filter_map(|event| match event.payload {
            jojobot_domain::log::claims::ClaimEvent::RecordCreated { claim, .. } => {
                Some(claim.content)
            }
            _ => None,
        })
        .filter(|content| content == "delta renews the role")
        .collect();
    assert_eq!(
        companions.len(),
        1,
        "the companion claim is stored, so its creation is in the log once; \
         {before} members before, {} after",
        members_in_the_log().await
    );
    server.stop().await;
}
