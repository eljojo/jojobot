//! A claim write adds its events to the writer's one batch, so the claims State
//! the seam holds answers what the store answers for the claim it touched.

use jiff::civil::date;
use jojobot_domain::log::Position;
use jojobot_domain::memory::{EntityId, FactId, FieldBacking, NewEntity, Provenance, Standing};
use jojobot_domain::request::{self, Request, RequestId, Scope};
use jojobot_domain::testing::*;

use crate::dolt::Dolt;
use crate::dolt::lease_note::HeartbeatHome;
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
async fn world(name: &str) -> (Scratch, Dolt, Writer, sqlx::MySqlPool) {
    let scratch = Scratch::new(name);
    let server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    crate::testing::begin_fresh_log(&pool).await;
    crate::testing::declare_shipped_kinds_in_the_log(&pool).await;
    // The thing is added by the writer, so the State holds it: an edit is decided
    // over the State and finds nothing a bare add left behind.

    let writer = crate::testing::writer_over(&pool).await;
    let adding = writer.writes(jojobot_domain::clock::Clock::Real);
    async move {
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
    }
    .await;
    (scratch, server, writer, pool)
}

#[derive(Clone)]
struct Store {
    _folded: std::sync::Arc<crate::writer::Writer>,
    writes: jojobot_domain::log::claims::Writes,
    reads: jojobot_domain::log::claims::Reads,
}

async fn store_world(name: &str) -> (Scratch, Dolt, Store, Writer, sqlx::MySqlPool) {
    let (scratch, server, writer, pool) = world(name).await;
    let home = HeartbeatHome::open(pool.clone());
    let folded = std::sync::Arc::new(writer.clone());
    let store = Store {
        writes: writer
            .writes(jojobot_domain::clock::Clock::Real)
            .with_lease_home(std::sync::Arc::new(home)),
        reads: folded.reads(),
        _folded: folded,
    };
    (scratch, server, store, writer, pool)
}

async fn as_request<T: Send + 'static>(
    id: &str,
    job: impl std::future::Future<Output = T> + Send + 'static,
) -> T {
    let scope = scope(id);
    async move { request::within(scope, job).await }.await
}

/// **A claim's own label, changed by a rewrite, is changed in the State**: a
/// starred claim that is rewritten with `starred: false` is no longer starred
/// there, so the seats it held are free to a capture decided over the State.
#[tokio::test]
async fn a_label_changed_by_a_rewrite_is_changed_in_the_state() {
    let (_scratch, mut server, memory, writer, _pool) = store_world("claim-events-label").await;
    let homer = EntityId("person:homer".into());

    let made = {
        let (memory, homer) = (memory.clone(), homer.clone());
        as_request(
            "alpha",
            Box::pin(async move {
                let mut fact = build_new_fact(homer, "keep every reply short", date(2026, 9, 1));
                fact.fields = [("starred".to_string(), "true".to_string())].into();
                memory
                    .writes
                    .capture(fact)
                    .await
                    .expect("capture")
                    .written()
                    .expect("not blocked")
                    .address()
            }),
        )
        .await
    };
    // The thing was filed by the log, so the State names its object.
    let key = writer
        .read_claims(|state| state.resolve(homer.as_str()).cloned())
        .expect("the State holds the thing");
    let seam = writer.clone();
    let seats = |seam: &Writer| seam.read_claims(|state| state.starred_rules(&key).len());
    assert_eq!(seats(&seam), 1, "the captured claim is starred");
    {
        let (memory, made) = (memory.clone(), made.clone());
        as_request(
            "beta",
            Box::pin(async move {
                memory
                    .writes
                    .update_fact(
                        &made,
                        build_fact_patch()
                            .with_fields([("starred".to_string(), "false".to_string())].into()),
                        &EntityId("bot:sigma".into()),
                    )
                    .await
                    .expect("the claim is rewritten")
                    .written()
                    .expect("not blocked");
            }),
        )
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
    let (_scratch, mut server, memory, writer, _pool) = store_world("claim-events-revised").await;
    let homer = EntityId("person:homer".into());

    let made = {
        let (memory, homer) = (memory.clone(), homer.clone());
        as_request(
            "alpha",
            Box::pin(async move {
                let mut fact = build_new_fact(homer, "eats donuts", date(2026, 9, 1));
                fact.provenance = Provenance::Inference;
                memory
                    .writes
                    .capture(fact)
                    .await
                    .expect("capture")
                    .written()
                    .expect("not blocked")
                    .address()
            }),
        )
        .await
    };
    {
        let (memory, made) = (memory.clone(), made.clone());
        as_request(
            "beta",
            Box::pin(async move {
                memory
                    .writes
                    .update_fact(
                        &made,
                        build_fact_patch()
                            .with_content(Some("eats donuts daily".into()))
                            .with_provenance(Some(Provenance::Inference)),
                        &EntityId("bot:sigma".into()),
                    )
                    .await
                    .expect("the claim is rewritten")
                    .written()
                    .expect("not blocked");
            }),
        )
        .await;
    }

    let seam = writer.clone();
    let (content, revisions) = seam.read_claims(|state| {
        let located = state
            .claim_at(&made.to_string())
            .expect("the State holds the claim at its address");
        let held = state
            .record(&located.record)
            .expect("the State holds the record");
        (held.claim.content.clone(), held.revisions)
    });
    assert_eq!(content, "eats donuts daily");
    assert_eq!(revisions, 1, "the second write revised the record");
    let batches = writer.log().read_from(Position(0), 10).await.unwrap();
    // The import the world opened with, which holds what the build ships, the thing
    // the world added, and one batch for each request.
    assert_eq!(batches.len(), 4, "one batch for each request");
    writer.drain().await;
    server.stop().await;
}

/// **The keys a claim sets are the keys the State holds**: after a capture and
/// a rewrite that set keys, the State gives the values, and each key it holds has
/// an age and a backing.
#[tokio::test]
async fn the_keys_a_claim_sets_are_held_by_the_state() {
    let (_scratch, mut server, memory, writer, _pool) = store_world("claim-events-keys").await;
    let homer = EntityId("person:homer".into());

    let made = {
        let (memory, homer) = (memory.clone(), homer.clone());
        as_request(
            "alpha",
            Box::pin(async move {
                let mut fact = build_new_fact(homer, "eats donuts", date(2026, 9, 1));
                fact.provenance = Provenance::Inference;
                fact.fields = [("mood", "happy"), ("hair", "none")]
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect();
                fact.sets = fact.fields.keys().cloned().collect();
                memory
                    .writes
                    .capture(fact)
                    .await
                    .expect("capture")
                    .written()
                    .expect("not blocked")
                    .address()
            }),
        )
        .await
    };
    {
        let (memory, made) = (memory.clone(), made.clone());
        as_request(
            "beta",
            Box::pin(async move {
                memory
                    .writes
                    .update_fact(
                        &made,
                        build_fact_patch()
                            .with_fields(
                                [("mood".to_string(), "grumpy".to_string())]
                                    .into_iter()
                                    .collect(),
                            )
                            .with_sets(["mood".to_string()].into_iter().collect())
                            .with_provenance(Some(Provenance::Inference)),
                        &EntityId("bot:sigma".into()),
                    )
                    .await
                    .expect("the claim is rewritten")
                    .written()
                    .expect("not blocked");
            }),
        )
        .await;
    }

    // The thing was filed by the log, so the State names its object.
    let key = writer
        .read_claims(|state| state.resolve(homer.as_str()).cloned())
        .expect("the State holds the thing");
    let declared = memory.reads.declared_types();
    let (held, ages, backing) = writer.read_claims(|state| {
        (
            state.fields(&key, &declared),
            state.held_since(&key, &declared),
            state.backing(&key, &declared),
        )
    });
    assert_eq!(held["mood"], "grumpy", "the later write holds the key");
    assert_eq!(held["hair"], "none");
    for key in ["mood", "hair"] {
        assert!(ages.contains_key(key), "{key} is held and has an age");
        assert!(backing.contains_key(key), "{key} is held and has a backing");
    }
    writer.drain().await;
    server.stop().await;
}

/// The fixture's held values, checked against its expected winning claims and
/// the sealed key writes, without a second projection supplying the oracle.
async fn agrees(
    memory: &Store,
    writer: &Writer,
    thing: &EntityId,
    expected: &[(&str, &str, &FactId)],
) -> std::collections::BTreeMap<String, String> {
    use jojobot_domain::log::claims::{ClaimEvent, FieldValue};

    let key = writer
        .read_claims(|state| state.resolve(thing.as_str()).cloned())
        .expect("the State holds the thing");
    let declared = memory.reads.declared_types();
    let (held, ages, backing) = writer.read_claims(|state| {
        (
            state.fields(&key, &declared),
            state.held_since(&key, &declared),
            state.backing(&key, &declared),
        )
    });
    let served_fields = memory.reads.fields(thing).expect("the served values");
    let served = memory.reads.field_ages(thing).expect("the served ages");
    let served_backing = memory.reads.backing(thing).expect("the served backing");
    let events: Vec<_> = writer
        .log()
        .read_from(Position(0), 100)
        .await
        .expect("the sealed log reads")
        .iter()
        .flat_map(|batch| batch.members().to_vec())
        .filter_map(|bytes| crate::codec::decode_own(&bytes).ok().flatten())
        .collect();
    for key in ["mood", "hat"] {
        let wanted = expected.iter().find(|(named, _, _)| *named == key);
        assert_eq!(
            held.get(key).map(String::as_str),
            wanted.map(|(_, value, _)| *value),
            "the fixture's expected value for {key}"
        );
        assert_eq!(
            served_fields.get(key).map(String::as_str),
            wanted.map(|(_, value, _)| *value),
            "the served fixture value for {key}"
        );
        let age = wanted.map(|(_, value, _)| {
            events
                .iter()
                .rev()
                .find_map(|event| match &event.payload {
                    ClaimEvent::FieldWritten {
                        key: written,
                        write: FieldValue::Set(kept),
                        ..
                    } if written.0 == key && kept.as_str() == *value => event.written_at,
                    _ => None,
                })
                .expect("the expected value has a sealed write moment")
        });
        assert_eq!(ages.get(key).copied(), age, "the State age of {key}");
        assert_eq!(
            served.keys.get(key).copied(),
            age,
            "the served age of {key}"
        );
        let source = wanted.map(|(_, _, fact)| FieldBacking {
            fact: (**fact).clone(),
            provenance: Provenance::Inference,
            standing: Standing::Open,
            note: None,
            recorded_by: None,
        });
        assert_eq!(
            backing.get(key),
            source.as_ref(),
            "the State backer of {key}"
        );
        assert_eq!(
            served_backing.get(key),
            source.as_ref(),
            "the served backer of {key}"
        );
    }
    // Every held key needs an age and a backer, including the engine's keys.
    for key in held.keys() {
        assert!(ages.contains_key(key), "{key} is held and has no age");
        assert!(
            backing.contains_key(key),
            "{key} is held and has no backing"
        );
    }
    held
}

/// **A merge and the writes after it are held by the State**: the folded thing's
/// writes take their places among the survivor's, the survivor's own writes
/// move on, and a write made after the merge, to a claim of either side, lands
/// where the survivor serves it. The claim the merge moved wears its new id.
#[tokio::test]
async fn a_merge_and_the_writes_after_it_are_held_by_the_state_as_the_store_holds_them() {
    let (_scratch, mut server, memory, writer, _pool) = store_world("claim-events-merge").await;
    let homer = EntityId("person:homer".into());
    let marge = EntityId("person:marge".into());
    let (adding, new) = (
        memory.clone(),
        NewEntity::new(marge.clone(), "Marge", "fixture"),
    );
    async move { adding.writes.add_entity(new).await }
        .await
        .expect("add")
        .written()
        .expect("written");

    // Marge's write falls between Homer's two, so the merge places it between
    // them and moves Homer's later write on.
    let said =
        |about: EntityId, what: &'static str, kept: &'static [(&'static str, &'static str)]| {
            let memory = memory.clone();
            Box::pin(async move {
                let mut fact = build_new_fact(about, what, date(2026, 9, 1));
                fact.provenance = Provenance::Inference;
                fact.fields = kept
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect();
                fact.sets = fact.fields.keys().cloned().collect();
                memory
                    .writes
                    .capture(fact)
                    .await
                    .expect("capture")
                    .written()
                    .expect("not blocked")
                    .address()
            })
        };
    let _happy = as_request(
        "alpha",
        said(homer.clone(), "eats donuts", &[("mood", "happy")]),
    )
    .await;
    let calm = as_request(
        "beta",
        said(
            marge.clone(),
            "keeps the house",
            &[("mood", "calm"), ("hat", "red")],
        ),
    )
    .await;
    let grumpy = as_request(
        "gamma",
        said(homer.clone(), "is grumpy", &[("mood", "grumpy")]),
    )
    .await;
    {
        let (memory, marge, homer) = (memory.clone(), marge.clone(), homer.clone());
        as_request(
            "delta",
            Box::pin(async move {
                memory
                    .writes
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
            }),
        )
        .await;
    }
    // The merge names the bot that made it as its actor.
    let merged_by: Vec<Option<jojobot_domain::actor::Actor>> = writer
        .log()
        .read_from(Position(0), 100)
        .await
        .unwrap()
        .iter()
        .flat_map(|batch| batch.members().to_vec())
        .filter_map(|bytes| crate::codec::decode_own(&bytes).ok().flatten())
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
    let held = agrees(
        &memory,
        &writer,
        &homer,
        &[
            ("mood", "grumpy", &grumpy.local),
            ("hat", "red", &FactId("f3".into())),
        ],
    )
    .await;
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
        .reads
        .moved_address(&calm)
        .expect("reads")
        .expect("the merge mapped the claim")
        .local;
    let rewrite = |at: jojobot_domain::memory::FactAddress, mood: &'static str| {
        let memory = memory.clone();
        Box::pin(async move {
            memory
                .writes
                .update_fact(
                    &at,
                    build_fact_patch()
                        .with_fields([("mood".to_string(), mood.to_string())].into())
                        .with_sets(["mood".to_string()].into())
                        .with_provenance(Some(Provenance::Inference)),
                    &EntityId("bot:sigma".into()),
                )
                .await
                .expect("the claim is rewritten")
                .written()
                .expect("not blocked");
        })
    };
    as_request("epsilon", rewrite(grumpy.clone(), "restless")).await;
    as_request(
        "zeta",
        rewrite(
            jojobot_domain::memory::FactAddress::new(homer.clone(), moved.clone()),
            "serene",
        ),
    )
    .await;

    let held = agrees(
        &memory,
        &writer,
        &homer,
        &[("mood", "serene", &moved), ("hat", "red", &moved)],
    )
    .await;
    assert_eq!(held["mood"], "serene", "the newest write holds the key");
    writer.drain().await;
    server.stop().await;
}

/// **A claim that cites a merged-in claim by the id the merge gave it names the
/// record that claim is stored in**: the State holds the record under its stored
/// identity, so a pointer to the served id would name a record that is not there.
#[tokio::test]
async fn a_claim_citing_a_merged_claim_names_the_record_it_is_stored_in() {
    let (_scratch, mut server, memory, writer, _pool) = store_world("claim-events-pointer").await;
    let homer = EntityId("person:homer".into());
    let marge = EntityId("person:marge".into());
    let (adding, new) = (
        memory.clone(),
        NewEntity::new(marge.clone(), "Marge", "fixture"),
    );
    async move { adding.writes.add_entity(new).await }
        .await
        .expect("add")
        .written()
        .expect("written");

    let source = {
        let (memory, marge) = (memory.clone(), marge.clone());
        as_request(
            "alpha",
            Box::pin(async move {
                let mut fact = build_new_fact(marge, "keeps the house", date(2026, 9, 1));
                fact.provenance = Provenance::Inference;
                memory
                    .writes
                    .capture(fact)
                    .await
                    .expect("capture")
                    .written()
                    .expect("not blocked")
                    .address()
            }),
        )
        .await
    };
    {
        let (memory, marge, homer) = (memory.clone(), marge.clone(), homer.clone());
        as_request(
            "beta",
            Box::pin(async move {
                memory
                    .writes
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
            }),
        )
        .await;
    }
    // The claim now wears an id on Homer; a new claim cites it by that id.
    let served = memory
        .reads
        .moved_address(&source)
        .expect("reads")
        .expect("the merge mapped the claim")
        .local;
    let served = jojobot_domain::memory::FactAddress::new(homer.clone(), served);
    let citing = {
        let (memory, homer, served) = (memory.clone(), homer.clone(), served.clone());
        as_request(
            "gamma",
            Box::pin(async move {
                let mut fact = build_new_fact(homer, "is reminded of the house", date(2026, 9, 4));
                fact.provenance = Provenance::Inference;
                fact.derived_from = Some(served);
                memory
                    .writes
                    .capture(fact)
                    .await
                    .expect("capture")
                    .written()
                    .expect("not blocked")
                    .address()
            }),
        )
        .await
    };
    {
        let (memory, citing, served) = (memory.clone(), citing.clone(), served.clone());
        as_request(
            "delta",
            Box::pin(async move {
                memory
                    .writes
                    .update_fact(
                        &citing,
                        build_fact_patch()
                            .with_stands_for(Some(vec![served]))
                            .with_provenance(Some(Provenance::Inference)),
                        &EntityId("bot:sigma".into()),
                    )
                    .await
                    .expect("the mark is set")
                    .written()
                    .expect("not blocked");
            }),
        )
        .await;
    }

    let seam = writer.clone();
    let stored = seam
        .read_claims(|state| state.claim_at(&source.to_string()))
        .expect("the State holds the source at its address")
        .record;
    let (derived, stands, source_held) = seam.read_claims(|state| {
        let located = state
            .claim_at(&citing.to_string())
            .expect("the citing claim is held");
        let citing = state
            .record(&located.record)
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

/// **A clear is held by the State**: sent to a claim that does not hold the key it
/// withdraws that claim's write and the thing keeps its value; sent to the claim
/// that holds the key it takes the key off the thing, and the older claim's value
/// does not return. The State is the only holder of the values, ages and backing.
#[tokio::test]
async fn a_clear_is_held_by_the_state_as_the_store_holds_it() {
    let (_scratch, mut server, memory, writer, _pool) = store_world("claim-events-clear").await;
    let homer = EntityId("person:homer".into());

    let said = |what: &'static str, mood: &'static str| {
        let (memory, homer) = (memory.clone(), homer.clone());
        Box::pin(async move {
            let mut fact = build_new_fact(homer, what, date(2026, 9, 1));
            fact.provenance = Provenance::Inference;
            fact.fields = [("mood".to_string(), mood.to_string())].into();
            fact.sets = fact.fields.keys().cloned().collect();
            memory
                .writes
                .capture(fact)
                .await
                .expect("capture")
                .written()
                .expect("not blocked")
                .address()
        })
    };
    let clear = |at: jojobot_domain::memory::FactAddress| {
        let memory = memory.clone();
        Box::pin(async move {
            memory
                .writes
                .update_fact(
                    &at,
                    build_fact_patch()
                        .with_clear_fields(vec!["mood".to_string()])
                        .with_provenance(Some(Provenance::Inference)),
                    &EntityId("bot:sigma".into()),
                )
                .await
                .expect("the clear lands")
                .written()
                .expect("not blocked");
        })
    };
    let older = as_request("alpha", said("felt content", "content")).await;
    let newer = as_request("beta", said("felt queasy", "queasy")).await;

    as_request("gamma", clear(older)).await;
    let held = agrees(
        &memory,
        &writer,
        &homer,
        &[("mood", "queasy", &newer.local)],
    )
    .await;
    assert_eq!(
        held["mood"], "queasy",
        "the clear on the older claim leaves the value"
    );

    as_request("delta", clear(newer)).await;
    let held = agrees(&memory, &writer, &homer, &[]).await;
    assert!(
        !held.contains_key("mood"),
        "the clear on the holder takes the key off, and nothing older returns: {held:?}"
    );
    writer.drain().await;
    server.stop().await;
}

/// **A retraction is held by the State**: a retracted claim's writes stop counting,
/// so the key it held leaves the thing.
#[tokio::test]
async fn a_retraction_is_held_by_the_state() {
    let (_scratch, mut server, memory, writer, _pool) = store_world("claim-events-retract").await;
    let homer = EntityId("person:homer".into());

    let made = {
        let (memory, homer) = (memory.clone(), homer.clone());
        as_request(
            "alpha",
            Box::pin(async move {
                let mut fact = build_new_fact(homer, "felt giddy", date(2026, 9, 1));
                fact.provenance = Provenance::Inference;
                fact.fields = [("mood".to_string(), "giddy".to_string())].into();
                fact.sets = fact.fields.keys().cloned().collect();
                memory
                    .writes
                    .capture(fact)
                    .await
                    .expect("capture")
                    .written()
                    .expect("not blocked")
                    .address()
            }),
        )
        .await
    };
    let held = agrees(&memory, &writer, &homer, &[("mood", "giddy", &made.local)]).await;
    assert_eq!(held["mood"], "giddy");

    {
        let memory = memory.clone();
        as_request(
            "beta",
            Box::pin(async move {
                memory
                    .writes
                    .retract(
                        &made,
                        Some("a mistake"),
                        date(2026, 9, 5),
                        &EntityId("bot:sigma".into()),
                        None,
                    )
                    .await
                    .expect("the claim is retracted");
            }),
        )
        .await;
    }
    let held = agrees(&memory, &writer, &homer, &[]).await;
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
    let (_scratch, mut server, memory, writer, _pool) = store_world("claim-events-actor").await;
    let homer = EntityId("person:homer".into());
    let sigma = EntityId("bot:sigma".into());

    let made = {
        let (memory, homer, sigma) = (memory.clone(), homer.clone(), sigma.clone());
        as_request(
            "alpha",
            Box::pin(async move {
                let mut fact = build_new_fact(homer, "felt giddy", date(2026, 9, 1));
                fact.provenance = Provenance::Inference;
                fact.written_by_bot = Some(sigma);
                memory
                    .writes
                    .capture(fact)
                    .await
                    .expect("capture")
                    .written()
                    .expect("not blocked")
                    .address()
            }),
        )
        .await
    };
    {
        let (memory, made, sigma) = (memory.clone(), made.clone(), sigma.clone());
        as_request(
            "beta",
            Box::pin(async move {
                memory
                    .writes
                    .update_fact(
                        &made,
                        build_fact_patch()
                            .with_content(Some("felt giddy all day".into()))
                            .with_provenance(Some(Provenance::Inference)),
                        &sigma,
                    )
                    .await
                    .expect("the claim is rewritten")
                    .written()
                    .expect("not blocked");
            }),
        )
        .await;
    }
    {
        let (memory, made, sigma) = (memory.clone(), made.clone(), sigma.clone());
        as_request(
            "gamma",
            Box::pin(async move {
                memory
                    .writes
                    .retract(&made, Some("a mistake"), date(2026, 9, 5), &sigma, None)
                    .await
                    .expect("the claim is retracted");
            }),
        )
        .await;
    }

    let by_sigma = Some(jojobot_domain::actor::Actor::Bot(sigma));
    let records: Vec<jojobot_domain::log::RecordId> = writer
        .log()
        .read_from(Position(0), 100)
        .await
        .unwrap()
        .iter()
        .flat_map(|batch| batch.members().to_vec())
        .filter_map(|bytes| crate::codec::decode_own(&bytes).ok().flatten())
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
    let seam = writer.clone();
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
    let (_scratch, mut server, memory, writer, _pool) =
        store_world("claim-events-merge-actor").await;
    let homer = EntityId("person:homer".into());
    let marge = EntityId("person:marge".into());
    let sigma = EntityId("bot:sigma".into());
    let (adding, new) = (
        memory.clone(),
        NewEntity::new(marge.clone(), "Marge", "fixture"),
    );
    async move { adding.writes.add_entity(new).await }
        .await
        .expect("add")
        .written()
        .expect("written");

    for (id, about, what) in [
        ("alpha", homer.clone(), "eats donuts"),
        ("beta", marge.clone(), "keeps the house"),
    ] {
        let (memory, sigma) = (memory.clone(), sigma.clone());
        as_request(
            id,
            Box::pin(async move {
                let mut fact = build_new_fact(about, what, date(2026, 9, 1));
                fact.provenance = Provenance::Inference;
                fact.written_by_bot = Some(sigma);
                memory
                    .writes
                    .capture(fact)
                    .await
                    .expect("capture")
                    .written()
                    .expect("not blocked");
            }),
        )
        .await;
    }
    {
        let (memory, homer, marge, sigma) =
            (memory.clone(), homer.clone(), marge.clone(), sigma.clone());
        as_request(
            "gamma",
            Box::pin(async move {
                memory
                    .writes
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
            }),
        )
        .await;
    }

    let by_sigma = Some(jojobot_domain::actor::Actor::Bot(sigma));
    let records: Vec<jojobot_domain::log::RecordId> = writer
        .log()
        .read_from(Position(0), 100)
        .await
        .unwrap()
        .iter()
        .flat_map(|batch| batch.members().to_vec())
        .filter_map(|bytes| crate::codec::decode_own(&bytes).ok().flatten())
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
    let seam = writer.clone();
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
