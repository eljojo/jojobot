use super::super::tests::{archived, body, claim, created, moment, object, record, stamped, under};
use super::super::{ClaimBody, ClaimEvent, MovedRecord, ObjectBody, State};
use crate::actor::Actor;
use crate::log::Event;
use crate::memory::{EntityId, FactAddress, FactId, FactStatus, Provenance};

pub(super) fn version_snapshot(
    kind: &str,
    name: &str,
    parent: Option<&str>,
    merged_into: Option<&str>,
) -> crate::memory::EntitySnapshot {
    crate::memory::EntitySnapshot {
        kind: kind.into(),
        name: name.into(),
        source: "fixture".into(),
        crm: None,
        parent: parent.map(|id| EntityId(id.into())),
        boot: "on-demand".into(),
        archived_reason: None,
        archived_at: None,
        merged_into: merged_into.map(|id| EntityId(id.into())),
        aliases: Vec::new(),
        prose: String::new(),
    }
}

/// A later claim must not remove the folded object's merge version from the six own-row writes.
/// Sabotage: omit the folded object's merge version.
#[tokio::test]
async fn a_live_merge_keeps_six_literal_versions_after_a_later_claim() {
    use crate::memory::{EntityPatch, NewEntity, NewFact};
    let (writes, reads, _) = crate::memory::testing::state_log::state_log();
    for (id, name) in [
        ("bot:beta", "Beta"),
        ("person:homer", "Homer"),
        ("person:bart", "Bart"),
    ] {
        writes
            .add_entity(NewEntity::new(EntityId(id.into()), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    writes
        .add_entity(NewEntity {
            parent: Some(EntityId("person:bart".into())),
            ..NewEntity::new(EntityId("work:gamma".into()), "Gamma", "fixture")
        })
        .await
        .unwrap()
        .written()
        .unwrap();
    for (id, name) in [
        ("person:homer", "Homer alpha"),
        ("person:bart", "Bart epsilon"),
        ("person:homer", "Homer zeta"),
    ] {
        writes
            .update_entity(
                &EntityId(id.into()),
                EntityPatch {
                    name: Some(name.into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let homer = EntityId("person:homer".into());
    let bart = EntityId("person:bart".into());
    writes
        .capture(NewFact::about(
            bart.clone(),
            "before the merge",
            jiff::civil::date(2026, 4, 1),
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    let merged = writes
        .merge(
            &bart,
            &homer,
            Some("filed twice"),
            jiff::civil::date(2026, 4, 2),
            &EntityId("bot:beta".into()),
            Some("merge-witness"),
        )
        .await
        .unwrap();
    let merge_stamp = merged
        .record
        .inserted_at
        .expect("the merge account is stamped");
    writes
        .capture(NewFact::about(
            homer.clone(),
            "after the merge",
            jiff::civil::date(2026, 4, 3),
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    let versions = reads.entity_history(&homer).await.unwrap();
    let actual: Vec<_> = versions
        .iter()
        .map(|version| {
            (
                version.ordinal,
                version.thing.as_str(),
                version.session.as_deref(),
                version.snapshot.clone().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        actual,
        vec![
            (
                1,
                "person:homer",
                None,
                version_snapshot("person", "Homer", None, None)
            ),
            (
                2,
                "person:bart",
                None,
                version_snapshot("person", "Bart", None, None)
            ),
            (
                3,
                "person:homer",
                None,
                version_snapshot("person", "Homer alpha", None, None)
            ),
            (
                4,
                "person:bart",
                None,
                version_snapshot("person", "Bart epsilon", None, None)
            ),
            (
                5,
                "person:homer",
                None,
                version_snapshot("person", "Homer zeta", None, None)
            ),
            (
                6,
                "person:bart",
                Some("merge-witness"),
                version_snapshot("person", "Bart epsilon", None, Some("person:homer"))
            ),
        ]
    );
    assert_eq!(versions[5].written_at, Some(merge_stamp));
}

/// **A fold of a fold is in both histories.** The survivor holds every version of
/// the things folded into it at any depth, in the order written. A child of the
/// first thing folded gains a version at each fold that serves it under a new
/// parent. A thing nothing was folded into holds only its own.
/// Sabotage: version only the children filed directly under the folded thing.
#[tokio::test]
async fn a_second_fold_versions_the_child_the_first_one_moved() {
    use crate::memory::{EntityPatch, EntityVersion, NewEntity};
    let (writes, reads, _) = crate::memory::testing::state_log::state_log();
    let id = |handle: &str| EntityId(handle.into());
    for (handle, name, parent, session) in [
        ("bot:beta", "Beta", None, "run-bot"),
        ("person:homer", "Homer", None, "run-keep"),
        ("person:bart", "Bart", None, "run-dup"),
        ("person:lisa", "Lisa", None, "run-old"),
        ("work:gamma", "Gamma", Some("person:lisa"), "run-child"),
        ("work:delta", "Delta", None, "run-lone"),
    ] {
        writes
            .add_entity(NewEntity {
                parent: parent.map(id),
                session: Some(session.into()),
                ..NewEntity::new(id(handle), name, "fixture")
            })
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    writes
        .update_entity(
            &id("person:bart"),
            EntityPatch {
                name: Some("Bart epsilon".into()),
                session: Some("run-rename".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    for (folded, into, session) in [
        ("person:lisa", "person:bart", "run-first-fold"),
        ("person:bart", "person:homer", "run-second-fold"),
    ] {
        writes
            .merge(
                &id(folded),
                &id(into),
                Some("filed twice"),
                jiff::civil::date(2026, 4, 2),
                &id("bot:beta"),
                Some(session),
            )
            .await
            .unwrap();
    }
    let rows = |versions: &[EntityVersion]| -> Vec<(usize, String, String, Option<String>)> {
        versions
            .iter()
            .map(|v| {
                (
                    v.ordinal,
                    v.thing.to_string(),
                    v.session.clone().unwrap_or_default(),
                    v.snapshot
                        .as_ref()
                        .and_then(|s| s.parent.as_ref())
                        .map(ToString::to_string),
                )
            })
            .collect()
    };
    let row = |ordinal: usize, thing: &str, session: &str, parent: Option<&str>| {
        (
            ordinal,
            thing.to_string(),
            session.to_string(),
            parent.map(ToString::to_string),
        )
    };

    let survivor = reads.entity_history(&id("person:homer")).await.unwrap();
    assert_eq!(
        rows(&survivor),
        vec![
            row(1, "person:homer", "run-keep", None),
            row(2, "person:bart", "run-dup", None),
            row(3, "person:lisa", "run-old", None),
            row(4, "person:bart", "run-rename", None),
            row(5, "person:lisa", "run-first-fold", None),
            row(6, "person:bart", "run-second-fold", None),
        ]
    );
    let child = reads.entity_history(&id("work:gamma")).await.unwrap();
    assert_eq!(
        rows(&child),
        vec![
            row(1, "work:gamma", "run-child", Some("person:lisa")),
            row(2, "work:gamma", "run-first-fold", Some("person:bart")),
            row(3, "work:gamma", "run-second-fold", Some("person:homer")),
        ]
    );
    let lone = reads.entity_history(&id("work:delta")).await.unwrap();
    assert_eq!(rows(&lone), vec![row(1, "work:delta", "run-lone", None)]);
}

fn things() -> Vec<ClaimEvent> {
    ["work:alpha", "work:beta"]
        .into_iter()
        .flat_map(|name| {
            [
                ClaimEvent::ObjectCreated {
                    object: object(name),
                    body: ObjectBody {
                        ..body("work", name)
                    },
                },
                ClaimEvent::AddressBound {
                    object: object(name),
                    address: name.to_string(),
                },
            ]
        })
        .collect()
}

fn revised(id: &str, content: &str, provenance: Provenance) -> ClaimEvent {
    ClaimEvent::RecordRevised {
        record: record(id),
        claim: ClaimBody {
            provenance,
            ..claim("f1", "work:alpha", content, 3)
        },
    }
}

/// **A claim keeps every write of it, oldest first**, each with the claim as
/// that write left it and what the envelope says of the write: the actor, the
/// run, and the moment, which an imported write takes from its source.
#[test]
fn a_claim_keeps_every_write_of_it_oldest_first() {
    let mut state = State::default();
    for event in things() {
        state.apply(&stamped(None, None, event));
    }
    state.apply(&Event {
        written_at: Some(moment("2026-04-01T00:00:00Z")),
        imported_source_time: Some(moment("2026-02-01T00:00:00Z")),
        ..under(
            Some(Actor::Operator),
            Some("run-a"),
            created("r1", claim("f1", "work:alpha", "first", 3)),
        )
    });
    state.apply(&stamped(
        Some(moment("2026-04-02T00:00:00Z")),
        Some(moment("2026-03-01T00:00:00Z")),
        revised("r1", "second", Provenance::Observation),
    ));
    state.apply(&stamped(
        Some(moment("2026-04-03T00:00:00Z")),
        None,
        archived("r1", "f1", "work:alpha"),
    ));
    let current = &state.record(&record("r1")).unwrap().claim;
    let chain = state.claim_history(&record("r1"));
    assert_eq!(
        chain
            .iter()
            .map(|w| w.body(current).content.as_str())
            .collect::<Vec<_>>(),
        vec!["first", "second", "taken back"]
    );
    assert_eq!(chain[0].actor, Some(Actor::Operator));
    assert_eq!(chain[0].run.as_ref().map(|r| r.0.as_str()), Some("run-a"));
    assert_eq!(
        chain[0].written_at,
        Some(moment("2026-02-01T00:00:00Z")),
        "the first write keeps the moment of its source too"
    );
    assert_eq!(chain[1].body(current).provenance, Provenance::Observation);
    assert_eq!(
        chain[1].written_at,
        Some(moment("2026-03-01T00:00:00Z")),
        "an imported write keeps the moment of its source"
    );
    assert_eq!(chain[2].body(current).status, FactStatus::Archived);
    assert_eq!(chain[2].written_at, Some(moment("2026-04-03T00:00:00Z")));
    assert_eq!(
        state.record(&record("r1")).map(|r| &r.claim),
        Some(chain[2].body(current)),
        "the last write is the claim now"
    );
}

/// **A claim the State does not hold has no writes.**
#[test]
fn a_claim_the_state_does_not_hold_has_no_writes() {
    let state = State::default();
    assert!(state.claim_history(&record("missing")).is_empty());
}

/// **The histories of a thing are the chains of the claims homed on it**, and
/// no other thing's; a merge moves a claim's chain with the claim.
#[test]
fn the_histories_of_a_thing_are_those_of_the_claims_homed_on_it() {
    let mut state = State::default();
    let events = [
        things(),
        vec![
            created("r1", claim("f1", "work:alpha", "a", 3)),
            revised("r1", "a2", Provenance::Testimony),
            created("r2", claim("f1", "work:beta", "b", 3)),
        ],
    ]
    .concat();
    for event in events {
        state.apply(&stamped(None, None, event));
    }
    let ids = |state: &State, name: &str| {
        state
            .claim_histories(&object(name))
            .into_iter()
            .map(|(id, chain)| (id.0.clone(), chain.len()))
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&state, "work:alpha"), vec![("r1".to_string(), 2)]);
    assert_eq!(ids(&state, "work:beta"), vec![("r2".to_string(), 1)]);
    state.apply(&stamped(
        None,
        None,
        ClaimEvent::ObjectsMerged {
            folded: object("work:beta"),
            survivor: object("work:alpha"),
            records: vec![MovedRecord {
                record: record("r2"),
                label: "f2".to_string(),
            }],
            writes: Vec::new(),
        },
    ));
    assert_eq!(
        ids(&state, "work:alpha"),
        vec![("r1".to_string(), 2), ("r2".to_string(), 1)]
    );
    assert_eq!(
        ids(&state, "work:beta"),
        ids(&state, "work:alpha"),
        "the folded thing answers as its survivor"
    );
}

/// **A served write names the session and the bot the envelope names.** The bot
/// is the handle it answers to now, the session is the run, and a write whose
/// envelope names neither serves neither.
#[test]
fn a_served_write_names_the_session_and_the_bot_of_its_envelope() {
    let mut state = State::default();
    for event in things() {
        state.apply(&stamped(None, None, event));
    }
    state.apply(&under(
        Some(Actor::Bot(EntityId("work:beta".into()))),
        Some("run-a"),
        created("r1", claim("f1", "work:alpha", "first", 3)),
    ));
    state.apply(&stamped(
        None,
        None,
        revised("r1", "second", Provenance::Observation),
    ));
    let parts = state.claim_chains_of(&object("work:alpha"));
    let writes = &parts[&FactId("f1".into())];
    assert_eq!(
        writes
            .iter()
            .map(|write| (
                write.session.as_deref(),
                write.bot.as_ref().map(|b| b.0.as_str())
            ))
            .collect::<Vec<_>>(),
        [(Some("run-a"), Some("work:beta")), (None, None)]
    );
}

/// **A claim keeps the lineage and the mark the import kept, when the claim they
/// name is not in the State.** The import carries a pointer at a record nothing
/// holds as the record id it was filed under. The current claim and its history
/// serve it at the home and the local id that id names; a source the State holds
/// is still served at the handle and the label it wears now.
#[test]
fn a_claim_serves_the_lineage_and_mark_of_a_record_the_state_does_not_hold() {
    let mut state = State::default();
    for event in things() {
        state.apply(&stamped(None, None, event));
    }
    state.apply(&stamped(
        None,
        None,
        created("zz/f7", claim("f1", "work:beta", "the source", 1)),
    ));
    state.apply(&stamped(
        None,
        None,
        created(
            "work:alpha/f2",
            ClaimBody {
                derived_from: Some(record("view:loops/f1")),
                stands_for: vec![record("zz/f7"), record("person:moe/f9")],
                ..claim("f2", "work:alpha", "follows from nothing held", 2)
            },
        ),
    ));
    let missing = FactAddress::new(EntityId("view:loops".into()), FactId("f1".into()));
    let held = FactAddress::new(EntityId("work:beta".into()), FactId("f1".into()));
    let gone = FactAddress::new(EntityId("person:moe".into()), FactId("f9".into()));

    let fact = state.fact(&record("work:alpha/f2")).unwrap();
    assert_eq!(fact.derived_from, Some(missing.clone()), "the lineage");
    assert_eq!(
        fact.stands_for,
        [held.clone(), gone.clone()],
        "the mark: a held source at its handle, a missing one as filed"
    );

    let parts = state.claim_chains_of(&object("work:alpha"));
    let write = parts[&FactId("f2".into())].last().unwrap();
    assert_eq!(
        write.derived_from,
        Some(missing),
        "the lineage in the history"
    );
    assert_eq!(
        write.stands_for.as_deref(),
        Some([held, gone].as_slice()),
        "the mark in the history"
    );
}

/// **A missing record is served under the handle its home wears now.** The import
/// filed a lineage at `k9/f3`, and nothing holds that record; the object `k9` is
/// held and has been renamed since. The store maps a stored home through the
/// current handle, so the State serves the lineage under `work:gamma` and not
/// under the id it was filed with.
///
/// **A missing record of a supplied home is served under the home's handle.** A
/// supplied record's object id carries a `/` (`supplied/<handle>`), so the record
/// id of a claim filed on it carries two. The last one splits the local id off, and
/// the home that is left is the object the State holds, served at its handle.
#[test]
fn a_missing_record_is_served_under_its_homes_handle() {
    let mut actual = Vec::new();
    let mut expected = Vec::new();
    for (home, handle, former) in [
        ("k9", "work:gamma", Some("work:epsilon")),
        ("supplied/work:delta", "work:delta", None),
    ] {
        let mut state = State::default();
        for event in things() {
            state.apply(&stamped(None, None, event));
        }
        state.apply(&stamped(
            None,
            None,
            ClaimEvent::ObjectCreated {
                object: object(home),
                body: body("work", handle),
            },
        ));
        if let Some(former) = former {
            for event in [
                ClaimEvent::AddressBound {
                    object: object(home),
                    address: former.to_string(),
                },
                ClaimEvent::AddressRetired {
                    object: object(home),
                    address: former.to_string(),
                    day: jiff::civil::date(2026, 4, 1),
                },
            ] {
                state.apply(&stamped(None, None, event));
            }
        }
        state.apply(&stamped(
            None,
            None,
            ClaimEvent::AddressBound {
                object: object(home),
                address: handle.to_string(),
            },
        ));
        state.apply(&stamped(
            None,
            None,
            created(
                "work:alpha/f2",
                ClaimBody {
                    derived_from: Some(record(&format!("{home}/f3"))),
                    ..claim("f2", "work:alpha", "follows from a record nothing holds", 2)
                },
            ),
        ));
        let served = FactAddress::new(EntityId(handle.into()), FactId("f3".into()));
        let fact = state.fact(&record("work:alpha/f2")).unwrap();
        let parts = state.claim_chains_of(&object("work:alpha"));
        let write = parts[&FactId("f2".into())].last().unwrap();
        actual.push((fact.derived_from, write.derived_from.clone()));
        expected.push((Some(served.clone()), Some(served)));
    }
    assert_eq!(
        actual, expected,
        "the current fact and the history for each home"
    );
}

/// **A field written by a bot that was merged away is served under the handle
/// of the bot that took it in**, as `ClaimWrite.bot` is: the writer follows the
/// survivor, never the handle the folded bot wore. A second bot nobody merged is
/// the control, served under its own handle.
#[test]
fn a_field_written_by_a_merged_bot_names_the_survivor() {
    let mut state = State::default();
    let mut events = things();
    for name in ["bot:sigma", "bot:theta", "bot:gamma"] {
        events.push(ClaimEvent::ObjectCreated {
            object: object(name),
            body: body("bot", name),
        });
        events.push(ClaimEvent::AddressBound {
            object: object(name),
            address: name.to_string(),
        });
    }
    for event in events {
        state.apply(&stamped(None, None, event));
    }
    for (record, label, bot, ordinal) in
        [("r1", "f1", "bot:sigma", 1), ("r2", "f2", "bot:gamma", 2)]
    {
        state.apply(&under(
            Some(Actor::Bot(EntityId(bot.into()))),
            None,
            created(record, claim(label, "work:alpha", "set", 3)),
        ));
        state.apply(&under(
            Some(Actor::Bot(EntityId(bot.into()))),
            None,
            super::super::tests::write(record, "work:alpha", "stage", ordinal, bot),
        ));
    }
    state.apply(&stamped(
        None,
        None,
        ClaimEvent::ObjectsMerged {
            folded: object("bot:sigma"),
            survivor: object("bot:theta"),
            records: Vec::new(),
            writes: Vec::new(),
        },
    ));
    let trails = state.key_trails(&object("work:alpha"));
    let writers: Vec<Option<String>> = trails.history["stage"]
        .iter()
        .map(|write| {
            write
                .writer
                .as_ref()
                .and_then(Actor::bot)
                .map(|b| b.0.clone())
        })
        .collect();
    assert_eq!(
        writers,
        [Some("bot:theta".to_string()), Some("bot:gamma".to_string())]
    );
    let served: Vec<String> = state.claim_chains_of(&object("work:alpha"))[&FactId("f1".into())]
        .iter()
        .filter_map(|write| write.bot.as_ref().map(|b| b.0.clone()))
        .collect();
    assert_eq!(
        served,
        ["bot:theta"],
        "ClaimWrite.bot follows the survivor too"
    );
}

/// **A claim derived from a claim a merge relabelled is served at the new label**,
/// in its history, as the store serves it: the address a read gives follows the
/// merge's relabel, never the label the claim was last written under. A stand-in
/// carried by `stands_for` follows too.
#[test]
fn a_lineage_follows_the_label_a_merge_gave_the_claim() {
    let mut state = State::default();
    for event in things() {
        state.apply(&stamped(None, None, event));
    }
    state.apply(&stamped(
        None,
        None,
        created("work:beta/f1", claim("f1", "work:beta", "the source", 3)),
    ));
    state.apply(&stamped(
        None,
        None,
        created(
            "work:alpha/f1",
            ClaimBody {
                derived_from: Some(record("work:beta/f1")),
                stands_for: vec![record("work:beta/f1")],
                ..claim("f1", "work:alpha", "worked out from the source", 4)
            },
        ),
    ));
    state.apply(&stamped(
        None,
        None,
        ClaimEvent::ObjectsMerged {
            folded: object("work:beta"),
            survivor: object("work:alpha"),
            records: vec![MovedRecord {
                record: record("work:beta/f1"),
                label: "f2".into(),
            }],
            writes: Vec::new(),
        },
    ));
    let moved = FactAddress::new(EntityId("work:alpha".into()), FactId("f2".into()));
    let parts = state.claim_chains_of(&object("work:alpha"));
    let write = &parts[&FactId("f1".into())][0];
    assert_eq!(write.derived_from, Some(moved.clone()), "the history");
    assert_eq!(write.stands_for, Some(vec![moved]), "the stand-in");
}

/// A merge appends a version only for the children it moves. The survivor's
/// existing children keep their histories unchanged.
#[test]
fn a_merge_versions_only_the_children_it_moves() {
    let mut state = State::default();
    let child = |name: &str, parent: &str| {
        [
            ClaimEvent::ObjectCreated {
                object: object(name),
                body: ObjectBody {
                    parent: Some(object(parent)),
                    ..body("work", name)
                },
            },
            ClaimEvent::AddressBound {
                object: object(name),
                address: name.to_string(),
            },
        ]
    };
    let mut events = things();
    events.extend(child("work:delta", "work:beta"));
    events.extend(child("work:epsilon", "work:alpha"));
    events.push(ClaimEvent::ObjectsMerged {
        folded: object("work:beta"),
        survivor: object("work:alpha"),
        records: Vec::new(),
        writes: Vec::new(),
    });
    for event in events {
        state.apply(&stamped(Some(moment("2026-04-02T00:00:00Z")), None, event));
    }
    assert_eq!(
        state.entity_versions_of(&object("work:delta")).len(),
        2,
        "the moved child"
    );
    assert_eq!(
        state.entity_versions_of(&object("work:epsilon")).len(),
        1,
        "a child of the survivor"
    );
}

fn merge_version_events() -> Vec<Event<ClaimEvent>> {
    let first = moment("2026-04-01T00:00:00Z");
    let mut events: Vec<_> = things()
        .into_iter()
        .map(|event| stamped(Some(first), None, event))
        .collect();
    events.extend([
        stamped(
            Some(first),
            None,
            ClaimEvent::ObjectCreated {
                object: object("work:gamma"),
                body: ObjectBody {
                    parent: Some(object("work:beta")),
                    ..body("work", "Gamma")
                },
            },
        ),
        stamped(
            Some(first),
            None,
            ClaimEvent::AddressBound {
                object: object("work:gamma"),
                address: "work:gamma".into(),
            },
        ),
        Event {
            written_at: Some(moment("2026-04-02T00:00:00Z")),
            ..under(
                Some(Actor::Operator),
                Some("merge-run"),
                ClaimEvent::ObjectsMerged {
                    folded: object("work:beta"),
                    survivor: object("work:alpha"),
                    records: Vec::new(),
                    writes: Vec::new(),
                },
            )
        },
    ]);
    events
}

/// The merge's own envelope supplies the folded object's version.
#[test]
fn merge_versions_keep_the_folded_object_and_the_merge_envelope() {
    let events = merge_version_events();
    let mut state = State::default();
    for event in &events {
        state.apply(event);
    }
    assert_eq!(state, State::replay(&events));
    let versions = state.entity_versions_of(&object("work:alpha"));
    assert_eq!(versions.len(), 3, "{versions:?}");
    let last = versions.last().unwrap();
    assert_eq!(last.thing, EntityId("work:beta".into()));
    assert_eq!(last.written_at, Some(moment("2026-04-02T00:00:00Z")));
    assert_eq!(last.session.as_deref(), Some("merge-run"));
    assert_eq!(
        last.snapshot.as_ref().unwrap().merged_into,
        Some(EntityId("work:alpha".into()))
    );
    assert_eq!(
        state
            .entity_versions(&object("work:alpha"))
            .last()
            .unwrap()
            .actor,
        Some(Actor::Operator)
    );
}

/// A moved child keeps a version naming its new parent at the merge's moment.
#[test]
fn merge_versions_keep_each_moved_child_and_its_age() {
    let state = State::replay(&merge_version_events());
    let versions = state.entity_versions_of(&object("work:gamma"));
    assert_eq!(versions.len(), 2, "{versions:?}");
    let last = versions.last().unwrap();
    assert_eq!(
        last.snapshot.as_ref().unwrap().parent,
        Some(EntityId("work:alpha".into()))
    );
    assert_eq!(last.written_at, Some(moment("2026-04-02T00:00:00Z")));
    assert_eq!(last.session.as_deref(), Some("merge-run"));
    assert_eq!(
        state.field_ages_of(&object("work:gamma"), &[]).newest,
        last.written_at
    );
}

/// **An imported write with an empty list reads as not kept.** The import wrote
/// the logged lists empty for a write kept before the store recorded them, so
/// the log cannot say it pointed at nothing. A write made after the import, and
/// an imported write that holds a list, read as kept.
#[test]
fn an_imported_write_with_an_empty_list_reads_as_not_kept() {
    use crate::log::Position;
    use crate::log::claims::import::import_completed;

    let mut state = State::default();
    for event in things() {
        state.apply(&stamped(None, None, event));
    }
    let imported_bare = claim("f1", "work:alpha", "imported bare", 1);
    let imported_held = ClaimBody {
        refs: vec![object("work:beta")],
        stands_for: vec![record("work:beta/f1")],
        ..claim("f2", "work:alpha", "imported held", 1)
    };
    let imported_sources = claim("f3", "work:beta", "the source", 1);
    state.apply_at(
        &stamped(None, None, created("work:alpha/f1", imported_bare)),
        Position(10),
    );
    state.apply_at(
        &stamped(None, None, created("work:alpha/f2", imported_held)),
        Position(11),
    );
    state.apply_at(
        &stamped(None, None, created("work:beta/f1", imported_sources)),
        Position(12),
    );
    state.apply_at(&import_completed(3), Position(13));
    state.apply_at(
        &stamped(
            None,
            None,
            created("work:alpha/f4", claim("f4", "work:alpha", "native", 2)),
        ),
        Position(14),
    );

    let chains = state.claim_chains_of(&object("work:alpha"));
    let only = |label: &str| chains[&FactId(label.into())].last().unwrap().clone();

    let bare = only("f1");
    assert_eq!(bare.refs, None, "imported, empty refs");
    assert_eq!(bare.stands_for, None, "imported, empty mark");
    let held = only("f2");
    assert_eq!(
        held.refs,
        Some(vec![EntityId("work:beta".into())]),
        "imported, refs held"
    );
    assert!(
        held.stands_for
            .as_ref()
            .is_some_and(|list| !list.is_empty()),
        "imported, mark held"
    );
    let native = only("f4");
    assert_eq!(native.refs, Some(Vec::new()), "native, empty refs");
    assert_eq!(native.stands_for, Some(Vec::new()), "native, empty mark");
}

#[tokio::test]
async fn newest_claim_wording_is_held_once_and_history_keeps_edits() {
    use crate::memory::{FactPatch, NewEntity, NewFact};
    let (writes, reads, port) = crate::memory::testing::state_log::state_log();
    let subject = EntityId("thing:alpha".into());
    let actor = EntityId("bot:beta".into());
    for (id, name) in [(subject.clone(), "Alpha"), (actor.clone(), "Beta")] {
        writes
            .add_entity(NewEntity::new(id, name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let bytes = || port.0.lock().unwrap().history_payload_bytes();
    let baseline = bytes();
    let fact = writes
        .capture(NewFact::about(
            subject.clone(),
            "first wording",
            jiff::civil::date(2026, 1, 1),
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    writes
        .update_fact(
            &fact.address(),
            FactPatch {
                content: Some("new wording".into()),
                ..Default::default()
            },
            &actor,
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    let history = reads.claim_history(&fact.address()).await.unwrap();
    assert_eq!(
        history
            .iter()
            .map(|w| w.content.as_str())
            .collect::<Vec<_>>(),
        ["first wording", "new wording"]
    );
    assert_eq!(
        reads.claim_histories(&subject).await.unwrap()[&fact.id],
        history
    );
    assert_eq!(
        bytes() - baseline,
        13,
        "only the earlier wording is retained in history"
    );
    let encoded = serde_json::to_vec(&*port.0.lock().unwrap()).unwrap();
    *port.0.lock().unwrap() = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(bytes() - baseline, 13);
    assert_eq!(reads.claim_history(&fact.address()).await.unwrap(), history);
}
