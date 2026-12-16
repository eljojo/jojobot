//! **The memory verbs of the writer over the log**: damage a loop of merges leaves, the
//! draw of a badge, and who a claim names as its writer after a merge.

use crate::dolt::migrate;
use crate::testing::shared_database;
use jiff::civil::date;
use jojobot_domain::memory::{
    Edge, EdgeShape, EntityId, FactAddress, FactId, FactPatch, MemoryError, NewEntity, NewFact,
    Provenance,
};

mod bare_merge;
mod merge_numbering;

#[tokio::test]
async fn a_pointer_into_a_loop_of_merged_things_is_an_error_and_not_an_answer() {
    let merged = LoopWorld::make().await;
    assert!(
        merged.harness.reads.recall(&merged.pointing).await.is_ok(),
        "the read answers while the merges end"
    );

    merged.event(&merged.survivor, &merged.folded).await;

    let pointing = merged.harness.reads.recall(&merged.pointing).await;
    let what = damage_of(pointing, "a pointer into a loop is damage");
    assert!(
        what.contains(merged.folded.as_str()) && what.contains(merged.survivor.as_str()),
        "the loop names its things: {what}"
    );
}

#[tokio::test]
async fn things_folded_into_each_other_are_damage_and_not_an_empty_thing() {
    let merged = LoopWorld::make().await;
    let held = merged
        .harness
        .reads
        .recall(&merged.survivor)
        .await
        .expect("the survivor reads while the merges end");
    assert!(!held.is_empty(), "the survivor holds its claims");

    merged.event(&merged.survivor, &merged.folded).await;

    let what = damage_of(
        merged.harness.reads.recall(&merged.survivor).await,
        "a pair folded into each other is damage",
    );
    assert!(
        what.contains(merged.folded.as_str()) && what.contains(merged.survivor.as_str()),
        "the loop names its things: {what}"
    );
}

#[tokio::test]
async fn a_loop_beneath_a_survivor_is_damage_naming_the_things_in_it() {
    let merged = LoopWorld::make().await;
    let held = merged
        .harness
        .reads
        .recall(&merged.survivor)
        .await
        .expect("the survivor reads while the merges end");
    assert!(!held.is_empty(), "the survivor holds its claims");

    merged.event(&merged.pointing, &merged.folded).await;
    merged.event(&merged.folded, &merged.pointing).await;

    let what = damage_of(
        merged.harness.reads.recall(&merged.survivor).await,
        "a loop beneath a survivor is damage",
    );
    assert!(
        what.contains(merged.folded.as_str()) && what.contains(merged.pointing.as_str()),
        "the loop names the things in it: {what}"
    );
    assert!(
        !what.contains(merged.survivor.as_str()),
        "and not the survivor, which is in none of it: {what}"
    );
}

struct LoopWorld {
    harness: crate::testing::log_harness::LogHarness,
    survivor: EntityId,
    folded: EntityId,
    pointing: EntityId,
}

impl LoopWorld {
    async fn make() -> Self {
        let harness = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
        let survivor = EntityId::person("person:homer");
        let folded = EntityId::person("person:apu");
        let pointing = EntityId("bot:moe".into());
        for (handle, name) in [(&survivor, "Homer"), (&folded, "Apu"), (&pointing, "Moe")] {
            harness
                .writes
                .add_entity(NewEntity::new(handle.clone(), name, "fixture"))
                .await
                .expect("add")
                .written()
                .expect("allowed");
        }
        harness
            .writes
            .capture(NewFact::about(
                survivor.clone(),
                "keeps bees",
                date(2026, 9, 1),
            ))
            .await
            .expect("capture")
            .written()
            .expect("allowed");
        let claim = harness
            .writes
            .capture(NewFact::about(
                folded.clone(),
                "runs the store",
                date(2026, 9, 1),
            ))
            .await
            .expect("capture")
            .written()
            .expect("allowed")
            .address();
        let mut pointer = NewFact::about(pointing.clone(), "knows the grocer", date(2026, 9, 1));
        pointer.edge = Some(Edge::new(EdgeShape::Connection, folded.clone()));
        pointer.refs = vec![folded.clone()];
        pointer.derived_from = Some(claim.clone());
        pointer.fields.insert("friend".into(), folded.to_string());
        pointer.sets.insert("friend".into());
        let address = harness
            .writes
            .capture(pointer)
            .await
            .expect("pointer")
            .written()
            .expect("allowed")
            .address();
        harness
            .writes
            .update_fact(
                &address,
                FactPatch {
                    stands_for: Some(vec![claim]),
                    ..Default::default()
                },
                &EntityId("bot:sigma".into()),
            )
            .await
            .expect("mark")
            .written()
            .expect("allowed");
        harness
            .writes
            .merge(
                &folded,
                &survivor,
                Some("filed twice"),
                date(2026, 9, 2),
                &EntityId(jojobot_domain::memory::ASSISTANT.into()),
                Some("run-a"),
            )
            .await
            .expect("the fold lands");
        Self {
            harness,
            survivor,
            folded,
            pointing,
        }
    }

    async fn event(&self, folded: &EntityId, survivor: &EntityId) {
        use jojobot_domain::log::{Event, claims::ClaimEvent};
        let (folded, survivor) = self.harness.read_claims(|state| {
            (
                state.wearer_of(folded.as_str()).expect("folded").clone(),
                state
                    .wearer_of(survivor.as_str())
                    .expect("survivor")
                    .clone(),
            )
        });
        self.harness
            .submit_events(vec![Event {
                event_kind: String::new(),
                meaning_version: 1,
                actor: None,
                run: None,
                session_card: None,
                request: None,
                part: None,
                occurred_at: None,
                written_at: Some(jiff::Timestamp::now()),
                imported_source_time: None,
                payload: ClaimEvent::ObjectsMerged {
                    folded,
                    survivor,
                    records: vec![],
                    writes: vec![],
                },
            }])
            .await;
    }
}

#[tokio::test]
async fn two_events_for_one_claim_serve_it_where_the_walk_says_it_went() {
    use jojobot_domain::log::Event;
    use jojobot_domain::log::claims::{ClaimEvent, MovedRecord};
    let harness = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let survivor = EntityId::person("person:homer");
    let folded = EntityId::person("person:apu");
    for (handle, name) in [(&survivor, "Homer"), (&folded, "Apu")] {
        harness
            .writes
            .add_entity(NewEntity::new(handle.clone(), name, "fixture"))
            .await
            .expect("add")
            .written()
            .expect("allowed");
    }
    for text in ["keeps bees", "keeps a car"] {
        harness
            .writes
            .capture(NewFact::about(survivor.clone(), text, date(2026, 9, 1)))
            .await
            .expect("capture")
            .written()
            .expect("allowed");
    }
    let mut claims = Vec::new();
    for text in ["runs the store", "closes at night"] {
        claims.push(
            harness
                .writes
                .capture(NewFact::about(folded.clone(), text, date(2026, 9, 1)))
                .await
                .expect("capture")
                .written()
                .expect("allowed")
                .address(),
        );
    }
    harness
        .writes
        .update_fact(
            &claims[1],
            FactPatch {
                content: Some("closes at midnight".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("edit")
        .written()
        .expect("allowed");
    let (folded_key, survivor_key, record) = harness.read_claims(|state| {
        (
            state.resolve(folded.as_str()).expect("folded").clone(),
            state.resolve(survivor.as_str()).expect("survivor").clone(),
            state
                .claim_at(&claims[0].to_string())
                .expect("first claim")
                .record
                .clone(),
        )
    });
    harness
        .writes
        .merge(
            &folded,
            &survivor,
            Some("filed twice"),
            date(2026, 9, 2),
            &EntityId(jojobot_domain::memory::ASSISTANT.into()),
            Some("run-a"),
        )
        .await
        .expect("the fold lands");
    let moved = harness
        .reads
        .merge_events(Some(&survivor))
        .await
        .expect("events read")
        .pop()
        .expect("the merge left an event")
        .claims;
    let (first_was, first_now) = (moved[0].0.to_string(), moved[0].1.to_string());
    let (second_was, second_now) = (moved[1].0.to_string(), moved[1].1.to_string());
    // The stored event gives the same permanent record a second served label.
    harness
        .submit_events(vec![Event {
            event_kind: String::new(),
            meaning_version: 1,
            actor: None,
            run: None,
            session_card: None,
            request: None,
            part: None,
            occurred_at: None,
            written_at: Some(jiff::Timestamp::now()),
            imported_source_time: None,
            payload: ClaimEvent::ObjectsMerged {
                folded: folded_key,
                survivor: survivor_key,
                records: vec![MovedRecord {
                    record,
                    label: "f77".into(),
                }],
                writes: vec![],
            },
        }])
        .await;
    let old = FactAddress::new(folded.clone(), FactId(first_was.clone()));
    let went_to = harness
        .reads
        .moved_address(&old)
        .await
        .expect("reads")
        .expect("the address moved");
    assert_eq!(went_to.local.as_str(), "f77", "the newest event decides");
    let listed = harness.reads.recall(&survivor).await.expect("recall reads");
    assert!(
        listed
            .iter()
            .any(|fact| fact.id.as_str() == "f77" && fact.content == "runs the store"),
        "the survivor serves the claim where the walk says it went: {listed:?}"
    );
    assert!(
        listed.iter().all(|fact| fact.id.as_str() != first_now),
        "and not at the id the older event gave it: {listed:?}"
    );
    assert!(
        listed
            .iter()
            .any(|fact| fact.id.as_str() == second_now && fact.content == "closes at midnight"),
        "the claim the second event does not name keeps its id ({second_was}): {listed:?}"
    );
}

/// Where a candidate badge comes from, as the writer takes it.
type Draw = std::sync::Arc<dyn Fn() -> String + Send + Sync>;

/// **The collision path, actually watched.** The writer takes a draw, so a
/// test can supply one that collides on demand — entropy will not produce a
/// collision on its own.
///
/// A rigged draw hands back an already-taken badge for its first two
/// calls, then a fresh one. The second entity must still land, must wear
/// a badge distinct from the one it collided with, and the draw must
/// have been asked more than once — proving retry happened rather than
/// merely being possible.
#[tokio::test]
async fn a_drawn_badge_that_collides_retries_until_one_is_free() {
    let pool = shared_database("badgecollisionretry")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");

    let first = EntityId::person("person:contract-badge-collision-holder");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().family_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    let taken = writes
        .add_entity(NewEntity::new(first.clone(), "First", "contract-fixture"))
        .await
        .expect("the first row is seeded")
        .written()
        .expect("the first entity is admitted")
        .badge
        .expect("the first entity was badged");

    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let rigged: Draw = {
        let calls = calls.clone();
        let taken = taken.clone();
        std::sync::Arc::new(move || {
            let n = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if n < 2 {
                taken.clone()
            } else {
                jojobot_domain::handle::draw(6)
            }
        })
    };

    let colliding = writes.drawing(rigged);
    let second = EntityId::person("person:contract-badge-collision-retried");
    colliding
        .add_entity(NewEntity::new(second.clone(), "Second", "contract-fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");

    assert!(
        calls.load(std::sync::atomic::Ordering::SeqCst) >= 3,
        "the draw must be asked again after each collision, not just once"
    );

    let known = memory
        .reads()
        .list_entities(None)
        .await
        .expect("the known rows read");
    let landed = known
        .iter()
        .find(|e| e.id == second)
        .and_then(|e| e.badge.clone())
        .expect("the second entity was badged");
    assert_ne!(
        landed, taken,
        "a collision must never leave two rows wearing the same badge"
    );
}

/// **The other half of the same path: giving up.** A draw that always
/// collides must not hang and must not silently mint a duplicate — it
/// spends every attempt and the write comes back an error.
#[tokio::test]
async fn a_badge_draw_that_never_frees_gives_up_rather_than_duplicating() {
    let pool = shared_database("badgecollisiongiveup")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");

    let first = EntityId::person("person:contract-badge-collision-blocker");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().family_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    let taken = writes
        .add_entity(NewEntity::new(first.clone(), "First", "contract-fixture"))
        .await
        .expect("the first row is seeded")
        .written()
        .expect("the first entity is admitted")
        .badge
        .expect("the first entity was badged");

    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let never_frees: Draw = {
        let calls = calls.clone();
        let taken = taken.clone();
        std::sync::Arc::new(move || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            taken.clone()
        })
    };

    let stuck = writes.drawing(never_frees);
    let second = EntityId::person("person:contract-badge-collision-stuck");
    let result = stuck
        .add_entity(NewEntity::new(second.clone(), "Second", "contract-fixture"))
        .await;
    assert!(
        result.is_err(),
        "a draw that never finds a free badge must fail the write, not hang or duplicate: \
             {result:?}"
    );
    assert!(
        calls.load(std::sync::atomic::Ordering::SeqCst) >= 64,
        "giving up must mean every attempt was spent, not a premature bailout"
    );
}

/// **The account of stored damage in an answer**, or a failure of the test that says
/// what came back instead. Damage is not an outage: it is its own error, and the
/// outage's error is not it.
fn damage_of<T: std::fmt::Debug>(answer: Result<T, MemoryError>, what_it_is: &str) -> String {
    match answer {
        Err(MemoryError::StoredDamage { what, .. }) => what,
        other => panic!("{what_it_is}, and is answered as stored damage: {other:?}"),
    }
}

/// **A thought dropped by a capture is archived by the session that captured**,
/// on the real store.
#[tokio::test]
async fn a_dropped_thought_is_archived_by_the_capturing_session_in_the_real_store() {
    let pool = shared_database("drop_session")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    use jojobot_domain::memory::THOUGHT_CAPACITY;
    use jojobot_domain::memory::{Edge, EdgeShape};
    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().family_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    let reads = memory.reads();
    async fn add(
        store: &jojobot_domain::log::claims::Writes,
        new: NewEntity,
    ) -> jojobot_domain::memory::Entity {
        let id = new.id.clone();
        let first = store
            .add_entity(new.clone())
            .await
            .expect("add_entity should succeed");
        let written = match first {
            jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } if candidates
                .iter()
                .all(|m| m.reason == jojobot_domain::memory::guard::MatchReason::SharedWord) =>
            {
                store
                    .add_entity(NewEntity {
                        override_token: Some(jojobot_domain::memory::guard::override_token(
                            &attempted,
                            &candidates,
                        )),
                        override_reason: Some("a fixture of the same family".into()),
                        ..new
                    })
                    .await
                    .expect("add_entity should succeed")
                    .written()
            }
            other => other.written(),
        };
        written.unwrap_or_else(|| panic!("the guard must not block {id}"))
    }

    fn state(mut fact: NewFact) -> NewFact {
        fact.sets = fact.fields.keys().cloned().collect();
        fact
    }
    async fn capture(
        writes: &jojobot_domain::log::claims::Writes,
        fact: NewFact,
    ) -> jojobot_domain::memory::Fact {
        writes
            .capture(fact)
            .await
            .expect("capture should succeed")
            .written()
            .expect("the guard must not block the fixture")
    }
    let bot = EntityId("bot:contract-drop-session".into());
    let object = EntityId("thing:contract-drop-session-object".into());
    add(
        &writes,
        NewEntity::new(bot.clone(), bot.slug(), "contract-fixture"),
    )
    .await;
    add(
        &writes,
        NewEntity::new(object.clone(), object.slug(), "contract-fixture"),
    )
    .await;
    capture(
        &writes,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is two", date(2026, 10, 8))
        }),
    )
    .await;
    let kept = capture(
        &writes,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
            session: Some("session-wrote".to_string()),
            written_by_bot: Some(bot.clone()),
            ..NewFact::about(bot.clone(), "the first thought", date(2026, 10, 8))
        },
    )
    .await;
    capture(
        &writes,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
            ..NewFact::about(bot.clone(), "the second thought", date(2026, 10, 8))
        },
    )
    .await;
    capture(
        &writes,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
            drop: Some(kept.address()),
            drop_because: Some("the third thought replaces it".into()),
            session: Some("session-dropped".to_string()),
            written_by_bot: Some(bot.clone()),
            ..NewFact::about(bot.clone(), "the third thought", date(2026, 10, 9))
        },
    )
    .await;

    let history = reads
        .claim_history(&kept.address())
        .await
        .expect("the history reads");
    let sessions: Vec<Option<&str>> = history.iter().map(|w| w.session.as_deref()).collect();
    assert_eq!(
        sessions,
        vec![Some("session-wrote"), Some("session-dropped")],
        "the archive names the run that dropped the thought: {history:?}"
    );
    let bots: Vec<Option<&EntityId>> = history.iter().map(|w| w.bot.as_ref()).collect();
    assert_eq!(
        bots,
        vec![Some(&bot), Some(&bot)],
        "the archive names the bot that dropped the thought"
    );
}

/// **A foreign thought keeps its author through a chain of merges**, on the
/// real store: the claim sits under the key it was made under while it is served
/// under another, and the survivor's cap is judged against who wrote it.
#[tokio::test]
async fn a_nested_merge_keeps_a_foreign_thoughts_author_in_the_real_store() {
    let pool = shared_database("nested_merge_author")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    use jojobot_domain::memory::{Edge, EdgeShape, MemoryError, THOUGHT_BODY_CAP};
    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().family_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    async fn add(
        store: &jojobot_domain::log::claims::Writes,
        new: NewEntity,
    ) -> jojobot_domain::memory::Entity {
        let id = new.id.clone();
        let first = store
            .add_entity(new.clone())
            .await
            .expect("add_entity should succeed");
        let written = match first {
            jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } if candidates
                .iter()
                .all(|m| m.reason == jojobot_domain::memory::guard::MatchReason::SharedWord) =>
            {
                store
                    .add_entity(NewEntity {
                        override_token: Some(jojobot_domain::memory::guard::override_token(
                            &attempted,
                            &candidates,
                        )),
                        override_reason: Some("a fixture of the same family".into()),
                        ..new
                    })
                    .await
                    .expect("add_entity should succeed")
                    .written()
            }
            other => other.written(),
        };
        written.unwrap_or_else(|| panic!("the guard must not block {id}"))
    }

    fn state(mut fact: NewFact) -> NewFact {
        fact.sets = fact.fields.keys().cloned().collect();
        fact
    }
    async fn capture(
        writes: &jojobot_domain::log::claims::Writes,
        fact: NewFact,
    ) -> jojobot_domain::memory::Fact {
        writes
            .capture(fact)
            .await
            .expect("capture should succeed")
            .written()
            .expect("the guard must not block the fixture")
    }
    let author = EntityId("bot:contract-nested-author".into());
    let middle = EntityId("bot:contract-nested-middle".into());
    let direct = EntityId("bot:contract-nested-direct".into());
    let survivor = EntityId("bot:contract-nested-survivor".into());
    let object = EntityId("thing:contract-nested-object".into());
    let own = EntityId("thing:contract-nested-own".into());
    for id in [&author, &middle, &direct, &survivor, &object, &own] {
        add(
            &writes,
            NewEntity::new(id.clone(), id.slug(), "contract-fixture"),
        )
        .await;
    }
    capture(
        &writes,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "5".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(survivor.clone(), "cap is five", date(2026, 10, 10))
        }),
    )
    .await;
    let thought = |home: &EntityId, writer: &EntityId| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
        written_by_bot: Some(writer.clone()),
        ..NewFact::about(home.clone(), "abcdefgh", date(2026, 10, 10))
    };
    capture(&writes, thought(&author, &author)).await;
    capture(&writes, thought(&direct, &direct)).await;
    capture(&writes, thought(&own, &survivor)).await;

    // The pair: a foreign thought of eight characters lands directly, and lands
    // after it was merged into a second thing first.
    writes
        .merge(
            &direct,
            &survivor,
            None,
            date(2026, 10, 11),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("a foreign thought is ordinary on the survivor, whatever its length");
    writes
        .merge(
            &author,
            &middle,
            None,
            date(2026, 10, 12),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("the first merge lands");
    writes
        .merge(
            &middle,
            &survivor,
            None,
            date(2026, 10, 13),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("a foreign thought merged in earlier is still ordinary on the survivor");

    // The control: a thought the survivor wrote itself is still judged by the cap.
    let refused = writes
        .merge(
            &own,
            &survivor,
            None,
            date(2026, 10, 14),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect_err("a thought the survivor wrote is held to its cap");
    assert!(
        matches!(
            refused,
            MemoryError::MergeThoughtTooLong { len: 8, cap: 5, .. }
        ),
        "expected MergeThoughtTooLong, got {refused:?}"
    );
}

/// **A bot folded into another reads as the survivor in a claim's history**,
/// on the real store: the write holds the folded bot's id, and the reader
/// follows the fold to the survivor.
#[tokio::test]
async fn a_bot_folded_into_another_reads_as_the_survivor_in_the_real_stores_history() {
    let pool = shared_database("folded_writer")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().family_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    let reads = memory.reads();
    async fn add(
        store: &jojobot_domain::log::claims::Writes,
        new: NewEntity,
    ) -> jojobot_domain::memory::Entity {
        let id = new.id.clone();
        let first = store
            .add_entity(new.clone())
            .await
            .expect("add_entity should succeed");
        let written = match first {
            jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } if candidates
                .iter()
                .all(|m| m.reason == jojobot_domain::memory::guard::MatchReason::SharedWord) =>
            {
                store
                    .add_entity(NewEntity {
                        override_token: Some(jojobot_domain::memory::guard::override_token(
                            &attempted,
                            &candidates,
                        )),
                        override_reason: Some("a fixture of the same family".into()),
                        ..new
                    })
                    .await
                    .expect("add_entity should succeed")
                    .written()
            }
            other => other.written(),
        };
        written.unwrap_or_else(|| panic!("the guard must not block {id}"))
    }

    let folded = EntityId("bot:contract-identity-folded".into());
    let survivor = EntityId("bot:contract-identity-survivor".into());
    let other = EntityId("bot:contract-identity-bystander".into());
    let home = EntityId("thing:contract-identity-folded-home".into());
    for id in [&folded, &survivor, &other, &home] {
        add(
            &writes,
            NewEntity::new(id.clone(), id.slug(), "contract-fixture"),
        )
        .await;
    }
    let by_folded = writes
        .capture(NewFact {
            written_by_bot: Some(folded.clone()),
            ..NewFact::about(home.clone(), "the folded bot wrote this", date(2026, 10, 8))
        })
        .await
        .expect("capture should succeed")
        .written()
        .expect("the guard must not block the fixture");
    let by_other = writes
        .capture(NewFact {
            written_by_bot: Some(other.clone()),
            ..NewFact::about(home.clone(), "the bystander wrote this", date(2026, 10, 8))
        })
        .await
        .expect("capture should succeed")
        .written()
        .expect("the guard must not block the fixture");
    writes
        .merge(
            &folded,
            &survivor,
            None,
            date(2026, 10, 9),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("the bots fold into one");

    let history = reads
        .claim_history(&by_folded.address())
        .await
        .expect("the history reads");
    assert_eq!(
        history[0].bot,
        Some(survivor.clone()),
        "the first write names the folded bot, not the bot it was folded into"
    );
    let history = reads
        .claim_history(&by_other.address())
        .await
        .expect("the history reads");
    assert_eq!(
        history[0].bot,
        Some(other),
        "another bot's write is untouched"
    );
}

/// **A record filed by a bot that was folded into another makes the survivor a
/// writer of the thread**, on the real store.
#[tokio::test]
async fn a_record_filed_by_a_folded_bot_makes_its_survivor_a_writer_in_the_real_store() {
    let pool = shared_database("folded_filler")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    use jojobot_domain::memory::MemoryError;
    use jojobot_domain::memory::capacity::RECORD_CAPACITY;
    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().family_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    async fn add(
        store: &jojobot_domain::log::claims::Writes,
        new: NewEntity,
    ) -> jojobot_domain::memory::Entity {
        let id = new.id.clone();
        let first = store
            .add_entity(new.clone())
            .await
            .expect("add_entity should succeed");
        let written = match first {
            jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } if candidates
                .iter()
                .all(|m| m.reason == jojobot_domain::memory::guard::MatchReason::SharedWord) =>
            {
                store
                    .add_entity(NewEntity {
                        override_token: Some(jojobot_domain::memory::guard::override_token(
                            &attempted,
                            &candidates,
                        )),
                        override_reason: Some("a fixture of the same family".into()),
                        ..new
                    })
                    .await
                    .expect("add_entity should succeed")
                    .written()
            }
            other => other.written(),
        };
        written.unwrap_or_else(|| panic!("the guard must not block {id}"))
    }

    fn state(mut fact: NewFact) -> NewFact {
        fact.sets = fact.fields.keys().cloned().collect();
        fact
    }
    async fn capture(
        writes: &jojobot_domain::log::claims::Writes,
        fact: NewFact,
    ) -> jojobot_domain::memory::Fact {
        writes
            .capture(fact)
            .await
            .expect("capture should succeed")
            .written()
            .expect("the guard must not block the fixture")
    }
    fn state_patch(mut patch: FactPatch) -> FactPatch {
        patch.sets = patch.fields.keys().cloned().collect();
        patch
    }

    let thread = EntityId("thread:contract-folded-filled".into());
    let filler = EntityId("bot:contract-folded-filler".into());
    let heir = EntityId("bot:contract-folded-heir".into());
    let boss = EntityId("bot:contract-folded-boss".into());
    let outsider = EntityId("bot:contract-folded-outsider".into());
    for id in [&thread, &filler, &heir, &boss, &outsider] {
        add(
            &writes,
            NewEntity::new(id.clone(), id.slug(), "contract-fixture"),
        )
        .await;
    }
    for below in [&filler, &heir] {
        capture(
            &writes,
            state(NewFact {
                fields: [(
                    jojobot_domain::memory::REPORTS_TO.to_string(),
                    boss.to_string(),
                )]
                .into_iter()
                .collect(),
                ..NewFact::about(below.clone(), "reports up", date(2026, 10, 1))
            }),
        )
        .await;
    }
    let room = capture(
        &writes,
        NewFact::about(thread.clone(), "the thread's room", date(2026, 10, 2)),
    )
    .await;
    capture(
        &writes,
        NewFact {
            written_by_bot: Some(filler.clone()),
            session: Some("no-such-run".to_string()),
            ..NewFact::about(thread.clone(), "a record filed", date(2026, 10, 3))
        },
    )
    .await;
    writes
        .merge(&filler, &heir, None, date(2026, 10, 4), &boss, None)
        .await
        .expect("the bots fold into one");

    let capacity = |value: &str| {
        state_patch(FactPatch {
            fields: [(RECORD_CAPACITY.to_string(), value.to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        })
    };
    let refused = writes
        .update_fact(&room.address(), capacity("5"), &outsider)
        .await
        .expect_err("an outsider does not set the capacity of a thread a bot filled");
    assert!(
        matches!(refused, MemoryError::KeyNotYours { ref key, .. } if key == RECORD_CAPACITY),
        "{refused:?}"
    );
    writes
        .update_fact(&room.address(), capacity("5"), &boss)
        .await
        .expect("the manager of the survivor sets the capacity")
        .written()
        .expect("nothing blocks it");
}

/// **A record that sets a bot request's key makes its filer a writer of the
/// thread**, on the real store: the writes it reads to tell a ceiling's setting
/// from a fill leave the request keys out.
#[tokio::test]
async fn a_record_setting_a_request_key_makes_its_filer_a_writer_in_the_real_store() {
    let pool = shared_database("request_key_filler")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    use jojobot_domain::memory::MemoryError;
    use jojobot_domain::memory::capacity::RECORD_CAPACITY;
    let writes = jojobot_domain::log::claims::Writes::over_log(
        memory.writer().family_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial());
    async fn add(
        store: &jojobot_domain::log::claims::Writes,
        new: NewEntity,
    ) -> jojobot_domain::memory::Entity {
        let id = new.id.clone();
        let first = store
            .add_entity(new.clone())
            .await
            .expect("add_entity should succeed");
        let written = match first {
            jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } if candidates
                .iter()
                .all(|m| m.reason == jojobot_domain::memory::guard::MatchReason::SharedWord) =>
            {
                store
                    .add_entity(NewEntity {
                        override_token: Some(jojobot_domain::memory::guard::override_token(
                            &attempted,
                            &candidates,
                        )),
                        override_reason: Some("a fixture of the same family".into()),
                        ..new
                    })
                    .await
                    .expect("add_entity should succeed")
                    .written()
            }
            other => other.written(),
        };
        written.unwrap_or_else(|| panic!("the guard must not block {id}"))
    }

    fn state(mut fact: NewFact) -> NewFact {
        fact.sets = fact.fields.keys().cloned().collect();
        fact
    }
    async fn capture(
        writes: &jojobot_domain::log::claims::Writes,
        fact: NewFact,
    ) -> jojobot_domain::memory::Fact {
        writes
            .capture(fact)
            .await
            .expect("capture should succeed")
            .written()
            .expect("the guard must not block the fixture")
    }
    fn state_patch(mut patch: FactPatch) -> FactPatch {
        patch.sets = patch.fields.keys().cloned().collect();
        patch
    }

    let [filler, boss, outsider] = [
        "bot:contract-stocker",
        "bot:contract-overseer",
        "bot:contract-visitor",
    ]
    .map(|handle| EntityId(handle.into()));
    for id in [&filler, &boss, &outsider] {
        add(
            &writes,
            NewEntity::new(id.clone(), id.slug(), "contract-fixture"),
        )
        .await;
    }
    capture(
        &writes,
        state(NewFact {
            fields: [(
                jojobot_domain::memory::REPORTS_TO.to_string(),
                boss.to_string(),
            )]
            .into_iter()
            .collect(),
            ..NewFact::about(filler.clone(), "reports up", date(2026, 10, 1))
        }),
    )
    .await;
    // One thread for each key, no two sharing a word: a near name is refused at
    // creation, and these are three cases of one shape.
    for (key, thread) in [
        ("desired", "thread:contract-lathe-shelf"),
        ("observed_state", "thread:contract-quarry-ledger"),
        ("generation", "thread:contract-harbor-dock"),
    ] {
        let thread = EntityId(thread.into());
        add(
            &writes,
            NewEntity::new(thread.clone(), thread.slug(), "contract-fixture"),
        )
        .await;
        let room = capture(
            &writes,
            NewFact::about(thread.clone(), "the thread's room", date(2026, 10, 2)),
        )
        .await;
        capture(
            &writes,
            state(NewFact {
                fields: [(key.to_string(), "1".to_string())].into_iter().collect(),
                written_by_bot: Some(filler.clone()),
                session: Some("no-such-run".to_string()),
                ..NewFact::about(thread.clone(), "a record filed", date(2026, 10, 3))
            }),
        )
        .await;

        let capacity = |value: &str| {
            state_patch(FactPatch {
                fields: [(RECORD_CAPACITY.to_string(), value.to_string())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            })
        };
        let refused = writes
            .update_fact(&room.address(), capacity("5"), &outsider)
            .await
            .expect_err("an outsider does not set the capacity of a thread a bot filled");
        assert!(
            matches!(refused, MemoryError::KeyNotYours { key: ref held, .. } if held == RECORD_CAPACITY),
            "{key}: {refused:?}"
        );
        writes
            .update_fact(&room.address(), capacity("5"), &boss)
            .await
            .unwrap_or_else(|e| panic!("{key}: the manager of the filler sets the capacity: {e:?}"))
            .written()
            .expect("nothing blocks it");
    }
}
