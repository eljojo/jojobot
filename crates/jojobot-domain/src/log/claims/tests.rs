use crate::testing::*;
use std::collections::BTreeSet;

use super::*;

/// The envelope the helpers wrap an event in: the operator, no run.
pub(super) fn envelope(payload: ClaimEvent) -> Event<ClaimEvent> {
    under(Some(Actor::Operator), None, payload)
}

pub(super) fn under(
    actor: Option<Actor>,
    run: Option<&str>,
    payload: ClaimEvent,
) -> Event<ClaimEvent> {
    Event {
        event_kind: "claim".into(),
        meaning_version: 1,
        actor,
        run: run.map(|run| RunId(run.into())),
        session_card: None,
        request: None,
        occurred_at: None,
        written_at: None,
        imported_source_time: None,
        payload,
    }
}

pub(crate) fn apply(state: &mut State, event: &ClaimEvent) {
    state.apply(&envelope(event.clone()));
}

/// **The shipped kinds, declared in a State a case built by hand**, as the boot's
/// reconcile declares them in a real one: a handle is judged against the kinds the
/// State holds, and a hand-built State holds none until this is applied.
pub(super) fn declare_shipped_kinds(state: &mut State) {
    for event in super::import::reconcile_kinds(state, &crate::memory::kinds::SHIPPED, &[]) {
        state.apply(&event);
    }
}

/// An empty State that already declares the shipped kinds.
pub(super) fn shipped_state() -> State {
    let mut state = State::default();
    declare_shipped_kinds(&mut state);
    state
}

pub(super) fn replay<'a>(events: impl IntoIterator<Item = &'a ClaimEvent>) -> State {
    let mut state = State::default();
    for event in events {
        apply(&mut state, event);
    }
    state
}

/// **A thing a case puts in a State**: the handle it wears, the handles it wore, the
/// thing it stands under and the keys it holds.
#[derive(Default)]
pub(crate) struct Thing<'a> {
    pub handle: &'a str,
    pub wore: &'a [&'a str],
    pub under: Option<&'a str>,
    pub sets: &'a [(&'a str, &'a str)],
}

/// **A State that holds these things**, for a case outside the log that resolves a
/// name. A thing is listed after the one it stands under.
pub(crate) fn state_of(things: &[Thing<'_>]) -> State {
    let mut state = shipped_state();
    for thing in things {
        let id = thing.handle;
        let kind = id.split(':').next().unwrap_or_default();
        let made = ClaimEvent::ObjectCreated {
            object: object(id),
            body: ObjectBody {
                parent: thing.under.map(object),
                ..body(kind, id)
            },
        };
        let mut events = vec![made];
        for address in thing.wore {
            events.push(ClaimEvent::AddressBound {
                object: object(id),
                address: address.to_string(),
            });
            events.push(ClaimEvent::AddressRetired {
                object: object(id),
                address: address.to_string(),
                day: day(1),
            });
        }
        events.push(ClaimEvent::AddressBound {
            object: object(id),
            address: id.to_string(),
        });
        let claimed = format!("{id}#f1");
        events.push(created(&claimed, claim("f1", id, "what it holds", 1)));
        for (ordinal, (k, value)) in (1..).zip(thing.sets) {
            events.push(write(&claimed, id, k, ordinal, value));
        }
        for event in &events {
            apply(&mut state, event);
        }
    }
    state
}

/// **A State that holds what these documents say**, for a case that writes its things as
/// documents. A key of a claim is on the thing when the document says the thing holds it. The keys
/// a thing holds and no claim shows are on one claim more.
pub(crate) fn state_from(
    scanned: &[crate::memory::search::DocScan],
    declared: &[DeclaredType],
) -> State {
    let mut state = shipped_state();
    for declaration in declared {
        let (kind, declaration) = (object(&declaration.name), declaration.clone());
        apply(&mut state, &ClaimEvent::TypeDeclared { kind, declaration });
    }
    let mut writes = 0;
    let mut wrote = |id: &str,
                     on: &str,
                     k: &str,
                     value: &str,
                     named: Option<&Vec<crate::memory::EntityId>>,
                     sets| {
        writes += 1;
        ClaimEvent::FieldWritten {
            record: record(id),
            subject: object(on),
            key: key(k),
            ordinal: writes,
            class: if sets {
                WriteClass::Sets
            } else {
                WriteClass::Stays
            },
            write: FieldValue::Set(value.to_string()),
            targets: named
                .into_iter()
                .flatten()
                .map(|target| object(target.as_str()))
                .collect(),
        }
    };
    let entities = || {
        scanned
            .iter()
            .filter_map(|doc| Some((doc, doc.entity.as_ref()?)))
    };
    for (doc, entity) in entities() {
        let id = entity.id.as_str();
        let mut held = ObjectBody {
            parent: entity.parent.as_ref().map(|parent| object(parent.as_str())),
            aliases: entity.aliases.clone(),
            archived: entity.archived.is_some(),
            ..body(entity.kind.as_token(), &entity.name)
        };
        held.metadata.insert("prose".into(), doc.prose.clone());
        apply(
            &mut state,
            &ClaimEvent::ObjectCreated {
                object: object(id),
                body: held,
            },
        );
        apply(
            &mut state,
            &ClaimEvent::AddressBound {
                object: object(id),
                address: id.into(),
            },
        );
    }
    for (doc, entity) in entities() {
        let mut shown = std::collections::BTreeSet::new();
        for fact in &doc.facts {
            let (home, id) = (fact.home.as_str(), format!("{}/{}", fact.home, fact.id));
            let mut said = claim(fact.id.as_str(), home, &fact.content, 1);
            said.details = fact.details.clone();
            (said.provenance, said.standing, said.status) =
                (fact.provenance, fact.standing, fact.status);
            (said.recorded_at, said.inserted_at) = (fact.recorded_at, fact.inserted_at);
            said.attributes = fact.attributes.clone();
            said.refs = fact
                .refs
                .iter()
                .map(|named| object(named.as_str()))
                .collect();
            said.edge = fact.edge.as_ref().map(|edge| {
                (
                    edge.shape.as_token().to_string(),
                    object(edge.object.as_str()),
                )
            });
            apply(&mut state, &created(&id, said));
            for (k, value) in &fact.fields {
                let on_thing = home == entity.id.as_str() && doc.fields.get(k) == Some(value);
                shown.extend(on_thing.then(|| k.clone()));
                let named = fact.field_links.get(k);
                apply(&mut state, &wrote(&id, home, k, value, named, on_thing));
            }
        }
        let unshown: Vec<_> = doc
            .fields
            .iter()
            .filter(|(k, _)| !shown.contains(*k))
            .collect();
        let (home, id) = (entity.id.as_str(), format!("{}/unshown", entity.id));
        if !unshown.is_empty() {
            apply(
                &mut state,
                &created(&id, claim("unshown", home, "what no claim shows", 1)),
            );
        }
        for (k, value) in unshown {
            apply(
                &mut state,
                &wrote(&id, home, k, value, doc.field_links.get(k), true),
            );
        }
    }
    state
}

pub(super) fn object(name: &str) -> ObjectId {
    ObjectId(name.to_string())
}

pub(super) fn record(name: &str) -> RecordId {
    RecordId(name.to_string())
}

pub(super) fn key(name: &str) -> KeyId {
    KeyId(name.to_string())
}

pub(super) fn day(d: i8) -> Date {
    jiff::civil::date(2026, 4, d)
}

pub(super) fn body(kind: &str, name: &str) -> ObjectBody {
    ObjectBody {
        kind: KindId(kind.to_string()),
        parent: None,
        name: name.to_string(),
        source: "user-named".to_string(),
        aliases: Vec::new(),
        boot: None,
        metadata: BTreeMap::new(),
        archived: false,
        bound_to: None,
    }
}

pub(super) fn claim(label: &str, home: &str, content: &str, on: i8) -> ClaimBody {
    build_claim_body(label, object(home), content, day(on))
        .with_provenance(Provenance::Testimony)
        .with_standing(Standing::Settled)
}

pub(super) fn created(id: &str, body: ClaimBody) -> ClaimEvent {
    ClaimEvent::RecordCreated {
        record: record(id),
        claim: body,
    }
}

pub(super) fn archived(id: &str, label: &str, home: &str) -> ClaimEvent {
    ClaimEvent::RecordRevised {
        record: record(id),
        claim: claim(label, home, "taken back", 2).with_status(FactStatus::Archived),
    }
}

pub(super) fn write(id: &str, subject: &str, k: &str, ordinal: u64, value: &str) -> ClaimEvent {
    ClaimEvent::FieldWritten {
        record: record(id),
        subject: object(subject),
        key: key(k),
        ordinal,
        class: WriteClass::Sets,
        write: FieldValue::Set(value.to_string()),
        targets: Vec::new(),
    }
}

pub(super) fn clear(id: &str, subject: &str, k: &str, ordinal: u64) -> ClaimEvent {
    ClaimEvent::FieldWritten {
        record: record(id),
        subject: object(subject),
        key: key(k),
        ordinal,
        class: WriteClass::Sets,
        write: FieldValue::Clear,
        targets: Vec::new(),
    }
}

fn held(state: &State, subject: &str) -> BTreeMap<String, String> {
    state.fields(&object(subject), &[])
}

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// **The proof table**: each event kind, applied to a state, and the one thing
/// it must change.
#[test]
fn each_kind_changes_what_it_says() {
    let mut state = State::default();
    apply(
        &mut state,
        &ClaimEvent::ObjectCreated {
            object: object("alpha"),
            body: body("thing", "Alpha"),
        },
    );
    assert_eq!(state.object(&object("alpha")).unwrap().name, "Alpha");

    apply(
        &mut state,
        &ClaimEvent::ObjectRevised {
            object: object("alpha"),
            body: ObjectBody {
                archived: true,
                ..body("thing", "Alpha")
            },
        },
    );
    assert!(state.object(&object("alpha")).unwrap().archived);

    apply(
        &mut state,
        &ClaimEvent::AddressBound {
            object: object("alpha"),
            address: "thing:alpha".into(),
        },
    );
    assert_eq!(state.resolve("thing:alpha"), Some(&object("alpha")));
    apply(
        &mut state,
        &ClaimEvent::AddressRetired {
            object: object("alpha"),
            address: "thing:alpha".into(),
            day: day(3),
        },
    );
    assert_eq!(state.resolve("thing:alpha"), None);

    apply(&mut state, &created("r1", claim("f1", "alpha", "first", 1)));
    assert_eq!(state.record(&record("r1")).unwrap().claim.label, "f1");
    apply(
        &mut state,
        &ClaimEvent::RecordRevised {
            record: record("r1"),
            claim: claim("f1", "alpha", "second wording", 1),
        },
    );
    let held_record = state.record(&record("r1")).unwrap();
    assert_eq!(held_record.claim.content, "second wording");
    assert_eq!(held_record.revisions, 1);

    apply(&mut state, &write("r1", "alpha", "laps", 1, "3"));
    assert_eq!(held(&state, "alpha"), map(&[("laps", "3")]));
}

/// **A retired spelling of another object is not retired by a stale event.**
#[test]
fn retiring_a_spelling_the_object_does_not_hold_changes_nothing() {
    let mut state = State::default();
    apply(
        &mut state,
        &ClaimEvent::AddressBound {
            object: object("beta"),
            address: "thing:delta".into(),
        },
    );
    apply(
        &mut state,
        &ClaimEvent::AddressRetired {
            object: object("alpha"),
            address: "thing:delta".into(),
            day: day(3),
        },
    );
    assert_eq!(state.resolve("thing:delta"), Some(&object("beta")));
}

/// **A revision never replaces the first writer.**
#[test]
fn a_revision_keeps_the_first_writer() {
    let events = [
        created("r1", claim("f1", "alpha", "first", 1)),
        ClaimEvent::RecordRevised {
            record: record("r1"),
            claim: claim("f1", "alpha", "edited", 1),
        },
    ];
    let state = replay(&events);
    assert_eq!(
        state.record(&record("r1")).unwrap().first_writer,
        Some(Actor::Operator)
    );
}

/// **The newest write of a key wins, however late its event arrived**: the order
/// is the stream ordinal and never the position in the log.
#[test]
fn the_ordinal_decides_not_the_arrival() {
    let events = [
        created("r1", claim("f1", "alpha", "old", 1)),
        created("r2", claim("f2", "alpha", "new", 2)),
        write("r2", "alpha", "mood", 2, "calm"),
        write("r1", "alpha", "mood", 1, "tense"),
    ];
    assert_eq!(held(&replay(&events), "alpha"), map(&[("mood", "calm")]));
}

/// **A clear is a write, and an older record does not put the key back.**
#[test]
fn a_clear_is_not_undone_by_an_older_record() {
    let events = [
        created("r1", claim("f1", "alpha", "old", 1)),
        created("r2", claim("f2", "alpha", "new", 2)),
        write("r1", "alpha", "mood", 1, "tense"),
        write("r2", "alpha", "mood", 2, "calm"),
        clear("r2", "alpha", "mood", 3),
    ];
    assert_eq!(held(&replay(&events), "alpha"), map(&[]));
}

/// **A taken-back record's writes are passed over**: the newest write that still
/// counts wins.
#[test]
fn a_taken_back_record_stops_counting() {
    let events = [
        created("r1", claim("f1", "alpha", "old", 1)),
        created("r2", claim("f2", "alpha", "new", 2)),
        write("r1", "alpha", "mood", 1, "tense"),
        write("r2", "alpha", "mood", 2, "calm"),
        archived("r2", "f2", "alpha"),
    ];
    assert_eq!(held(&replay(&events), "alpha"), map(&[("mood", "tense")]));
}

/// **A key that stays on its record never reaches the thing.**
#[test]
fn a_write_that_stays_does_not_reach() {
    let events = [
        created("r1", claim("f1", "alpha", "x", 1)),
        ClaimEvent::FieldWritten {
            record: record("r1"),
            subject: object("alpha"),
            key: key("chain_wear"),
            ordinal: 1,
            class: WriteClass::Stays,
            write: FieldValue::Set("9".into()),
            targets: Vec::new(),
        },
    ];
    assert_eq!(held(&replay(&events), "alpha"), map(&[]));
}

/// **A summing key totals the writes of active records**, through the shared
/// fold, and a revision that retires one changes the total.
#[test]
fn a_counter_sums_active_writes_and_follows_a_status_change() {
    let declared = [DeclaredType::new(
        "running",
        vec![memory::types::Field::summing("laps")],
    )];
    let mut events = vec![
        created("r1", claim("f1", "alpha", "a", 1)),
        created("r2", claim("f2", "alpha", "b", 2)),
        write("r1", "alpha", "laps", 1, "2"),
        write("r2", "alpha", "laps", 2, "5"),
    ];
    let state = replay(&events);
    assert_eq!(
        state.fields(&object("alpha"), &declared),
        map(&[("laps", "7")])
    );
    events.push(archived("r2", "f2", "alpha"));
    let state = replay(&events);
    assert_eq!(
        state.fields(&object("alpha"), &declared),
        map(&[("laps", "2")])
    );
}

/// **A merge moves claims, writes and spellings to the survivor**, keeps the
/// decided interleave, and an old spelling resolves to the survivor.
#[test]
fn a_merge_moves_everything_and_keeps_the_decided_interleave() {
    let events = [
        created("r1", claim("f1", "alpha", "alpha says", 1)),
        created("r2", claim("f1", "beta", "beta says", 2)),
        created("r3", claim("f2", "alpha", "alpha again", 3)),
        write("r1", "alpha", "mood", 1, "tense"),
        write("r3", "alpha", "mood", 3, "steady"),
        write("r2", "beta", "mood", 5, "calm"),
        ClaimEvent::AddressBound {
            object: object("beta"),
            address: "thing:beta".into(),
        },
        ClaimEvent::ObjectsMerged {
            folded: object("beta"),
            survivor: object("alpha"),
            records: vec![MovedRecord {
                record: record("r2"),
                label: "f2".into(),
            }],
            writes: vec![MovedWrite {
                record: record("r2"),
                key: key("mood"),
                from_ordinal: 5,
                ordinal: 2,
            }],
        },
    ];
    let state = replay(&events);
    assert_eq!(state.resolve("thing:beta"), Some(&object("alpha")));
    assert_eq!(state.record(&record("r2")).unwrap().claim.label, "f2");
    assert_eq!(state.active_records(&object("beta")).len(), 3);
    // The moved write sits between the survivor's two, so the later one holds.
    assert_eq!(held(&state, "alpha"), map(&[("mood", "steady")]));
    assert_eq!(held(&state, "beta"), map(&[("mood", "steady")]));
}

/// **A merge renumbers the survivor's own writes of a key when the interleave
/// puts a folded write among them**: the store numbers a key's writes from one
/// without a gap, so a folded write placed before the survivor's newest takes
/// that place, and the newest moves on.
#[test]
fn a_merge_renumbers_the_survivors_writes_it_places_a_folded_write_before() {
    let events = [
        created("r1", claim("f1", "alpha", "alpha says", 1)),
        created("r2", claim("f1", "beta", "beta says", 2)),
        created("r3", claim("f2", "alpha", "alpha again", 3)),
        write("r1", "alpha", "mood", 1, "tense"),
        write("r3", "alpha", "mood", 2, "steady"),
        write("r2", "beta", "mood", 1, "calm"),
        ClaimEvent::ObjectsMerged {
            folded: object("beta"),
            survivor: object("alpha"),
            records: vec![MovedRecord {
                record: record("r2"),
                label: "f3".into(),
            }],
            writes: vec![
                MovedWrite {
                    record: record("r2"),
                    key: key("mood"),
                    from_ordinal: 1,
                    ordinal: 2,
                },
                MovedWrite {
                    record: record("r3"),
                    key: key("mood"),
                    from_ordinal: 2,
                    ordinal: 3,
                },
            ],
        },
    ];
    let state = replay(&events);
    assert_eq!(held(&state, "alpha"), map(&[("mood", "steady")]));
}

/// **The count taken by walking the whole State**: the oracle the kept count
/// is held to after every event in the tests, and nothing else's.
fn payload_by_walk(state: &State) -> Payload {
    let mut payload = Payload::default();
    let size = |text: &str| text.len() as u64;
    // Every object the State serves, whatever its status: an archived or folded
    // one is still held with the text it had.
    for body in state.objects.values() {
        payload.records += 1;
        payload.bytes += size(&body.name) + size(&body.source);
        payload.bytes += body.aliases.iter().map(|alias| size(alias)).sum::<u64>();
        payload.bytes += body.boot.as_deref().map_or(0, size);
        payload.bytes += body
            .metadata
            .iter()
            .map(|(key, value)| size(key) + size(value))
            .sum::<u64>();
    }
    // Every claim at any status, with the wording it has now.
    for held in state.records.values() {
        payload.records += 1;
        payload.bytes += size(&held.claim.content) + held.claim.details.as_deref().map_or(0, size);
    }
    // The current write of each key by each claim: a later write of the same
    // claim replaces an earlier one, which is history.
    for ((_, key), writes) in &state.streams {
        let mut seen = BTreeSet::new();
        for write in writes.iter().rev() {
            if !seen.insert(&write.record) {
                continue;
            }
            if let FieldValue::Set(value) = &write.write {
                payload.bytes += size(&key.0) + size(value);
            }
        }
    }
    payload
}

fn apply_checking_payload(state: &mut State, events: &[ClaimEvent]) {
    for (at, event) in events.iter().enumerate() {
        apply(state, event);
        assert_eq!(
            state.payload(),
            payload_by_walk(state),
            "after event {at}: {event:?}"
        );
    }
}

/// **One claim that wrote a key under both merged things serves its newest write by
/// the same order everywhere**: the claim ordinal. The folded thing's write
/// takes the place before the survivor's newest, so the stream joins with that
/// write last in position and first in ordinal; the claim's own fields and the
/// thing's fold both name the survivor's, which has the higher ordinal.
#[test]
fn one_claim_that_wrote_a_key_under_both_merged_things_serves_the_higher_ordinal() {
    let events = [
        ClaimEvent::AddressBound {
            object: object("alpha"),
            address: "thing:alpha".into(),
        },
        created("r1", claim("f1", "alpha", "alpha says", 1)),
        created("r9", claim("f2", "alpha", "alpha again", 2)),
        write("r9", "alpha", "mood", 1, "steady"),
        write("r1", "alpha", "mood", 2, "tense"),
        write("r1", "beta", "mood", 1, "calm"),
        ClaimEvent::ObjectsMerged {
            folded: object("beta"),
            survivor: object("alpha"),
            records: Vec::new(),
            writes: vec![
                MovedWrite {
                    record: record("r1"),
                    key: key("mood"),
                    from_ordinal: 1,
                    ordinal: 1,
                },
                MovedWrite {
                    record: record("r9"),
                    key: key("mood"),
                    from_ordinal: 1,
                    ordinal: 2,
                },
                MovedWrite {
                    record: record("r1"),
                    key: key("mood"),
                    from_ordinal: 2,
                    ordinal: 3,
                },
            ],
        },
    ];
    // The kept payload counts the newest write of the claim, and the two values differ
    // in length: a count taken before the sort would be off by a byte.
    let mut state = State::default();
    apply_checking_payload(&mut state, &events);
    let fact = state.fact(&record("r1")).expect("the claim is served");
    assert_eq!(
        fact.fields.get("mood").map(String::as_str),
        Some("tense"),
        "the claim's own fields name its write of the higher ordinal"
    );
    assert_eq!(held(&state, "alpha"), map(&[("mood", "tense")]));
}

/// **The pair a claim was created under finds that claim after a merge moved it**,
/// and the survivor's own claim under the label the moved one is now served by is
/// found by its own pair. The expected records are the ones the events name, not
/// ones read back from the State.
#[test]
fn a_merge_moves_the_label_a_claim_is_served_by_and_not_the_pair_it_was_created_under() {
    let events = vec![
        created("r1", claim("f1", "alpha", "the survivor's own", 1)),
        created("r2", claim("f1", "beta", "the folded thing's", 2)),
        ClaimEvent::ObjectsMerged {
            folded: object("beta"),
            survivor: object("alpha"),
            records: vec![MovedRecord {
                record: record("r2"),
                label: "f2".into(),
            }],
            writes: Vec::new(),
        },
    ];
    let state = replay(&events);
    // Served: the moved claim now wears f2 on the survivor.
    assert_eq!(state.record(&record("r2")).unwrap().claim.label, "f2");
    // Created under: each pair finds the claim made under it.
    assert_eq!(
        state.record_at_origin(&object("alpha"), "f1"),
        Some(record("r1"))
    );
    assert_eq!(
        state.record_at_origin(&object("beta"), "f1"),
        Some(record("r2"))
    );
    // No claim was ever created under the label the merge handed out.
    assert_eq!(state.record_at_origin(&object("alpha"), "f2"), None);
}

/// **A state knows the log it was built from holds a completed import** from the
/// `ImportCompleted` event alone, so one that starts from a snapshot covering the
/// import knows it without the batch.
#[test]
fn a_state_holds_that_the_import_completed_from_its_event() {
    let completed = ClaimEvent::ImportCompleted { events: 0 };
    assert!(replay([&completed]).import_completed());
    let mut applied = replay(&[created("r1", claim("f1", "alpha", "a", 1))]);
    assert!(!applied.import_completed());
    apply(&mut applied, &completed);
    assert!(applied.import_completed());
}

/// **A merge that would close a loop of redirects changes nothing**: a self-merge
/// and a merge of an object into one that already folded into it both leave
/// every read answering, and the first merge still stands.
#[test]
fn a_merge_that_would_loop_the_redirects_is_ignored() {
    let merged = |folded: &str, survivor: &str| ClaimEvent::ObjectsMerged {
        folded: object(folded),
        survivor: object(survivor),
        records: Vec::new(),
        writes: Vec::new(),
    };
    let events = vec![
        created("r1", claim("f1", "alpha", "alpha says", 1)),
        created("r2", claim("f1", "beta", "beta says", 2)),
        merged("alpha", "alpha"),
        merged("beta", "alpha"),
        merged("alpha", "beta"),
    ];
    // A loop makes `survivor` spin forever, so the read runs on its own thread.
    let (sent, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let state = replay(&events);
        let _ = sent.send((
            state.survivor(&object("alpha")).clone(),
            state.survivor(&object("beta")).clone(),
        ));
    });
    let (alpha, beta) = answer
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("a read of the claims state returns");
    assert_eq!((alpha, beta), (object("alpha"), object("alpha")));
}

/// **Links follow the write holding the key**: a cleared key points at nothing,
/// and a merged target answers as its survivor.
#[test]
fn links_follow_the_holding_write() {
    let pointing = ClaimEvent::FieldWritten {
        record: record("r1"),
        subject: object("alpha"),
        key: key("friend"),
        ordinal: 1,
        class: WriteClass::Sets,
        write: FieldValue::Set("thing:beta".into()),
        targets: vec![object("beta")],
    };
    let mut events = vec![created("r1", claim("f1", "alpha", "a", 1)), pointing];
    let state = replay(&events);
    assert_eq!(
        state.links_into(&object("beta")),
        BTreeSet::from([object("alpha")])
    );

    events.push(ClaimEvent::ObjectsMerged {
        folded: object("beta"),
        survivor: object("gamma"),
        records: Vec::new(),
        writes: Vec::new(),
    });
    let state = replay(&events);
    assert_eq!(
        state.links_into(&object("beta")),
        BTreeSet::from([object("alpha")])
    );
    assert_eq!(
        state.links_from(&object("alpha")),
        BTreeSet::from([object("gamma")])
    );

    // The claim that holds the key clears it.
    events.push(clear("r1", "alpha", "friend", 2));
    let state = replay(&events);
    assert!(state.links_into(&object("gamma")).is_empty());
}

/// **A late-arriving older write does not become the link**: the ordinal says
/// which write holds the key, not the position in the log.
#[test]
fn the_link_is_the_newest_by_ordinal_however_late_it_arrived() {
    let pointing = |id: &str, ordinal: u64, target: &str| ClaimEvent::FieldWritten {
        record: record(id),
        subject: object("alpha"),
        key: key("friend"),
        ordinal,
        class: WriteClass::Sets,
        write: FieldValue::Set(target.into()),
        targets: vec![object(target)],
    };
    let events = [
        created("r1", claim("f1", "alpha", "old", 1)),
        created("r2", claim("f2", "alpha", "new", 2)),
        pointing("r2", 2, "gamma"),
        pointing("r1", 1, "beta"),
    ];
    let state = replay(&events);
    assert_eq!(
        state.links_from(&object("alpha")),
        BTreeSet::from([object("gamma")])
    );
}

/// **Who wrote an event and in which run come from its envelope.** Two writes of
/// one key under two envelopes give two key writes, each naming its own writer
/// and run, and a revision under a third actor leaves the first writer alone.
#[test]
fn the_envelope_names_the_writer_and_the_run_of_each_write() {
    let first = Actor::System("first".into());
    let second = Actor::System("second".into());
    let third = Actor::System("third".into());
    let mut state = State::default();
    state.apply(&under(
        Some(first.clone()),
        Some("run-1"),
        created("r1", claim("f1", "alpha", "a", 1)),
    ));
    state.apply(&under(
        Some(first.clone()),
        Some("run-1"),
        write("r1", "alpha", "mood", 1, "tense"),
    ));
    state.apply(&under(
        Some(second.clone()),
        Some("run-2"),
        write("r1", "alpha", "mood", 2, "calm"),
    ));
    state.apply(&under(
        Some(third),
        Some("run-3"),
        ClaimEvent::RecordRevised {
            record: record("r1"),
            claim: claim("f1", "alpha", "edited", 1),
        },
    ));
    state.apply(&under(None, None, write("r1", "alpha", "mood", 3, "flat")));

    let mut writes = state.key_writes(&object("alpha"));
    writes.sort_by_key(|write| write.ordinal);
    let seen: Vec<_> = writes
        .iter()
        .map(|write| (write.writer.clone(), write.run.clone()))
        .collect();
    assert_eq!(
        seen,
        [
            (Some(first.clone()), Some("run-1".to_string())),
            (Some(second), Some("run-2".to_string())),
            (None, None),
        ]
    );
    assert_eq!(
        state.record(&record("r1")).unwrap().first_writer,
        Some(first)
    );
}

pub(super) fn moment(text: &str) -> Timestamp {
    text.parse().expect("a timestamp")
}

/// An envelope that names the moment the store took the event in and, for an
/// import, the moment the source row was written.
pub(super) fn stamped(
    written_at: Option<Timestamp>,
    imported_source_time: Option<Timestamp>,
    payload: ClaimEvent,
) -> Event<ClaimEvent> {
    Event {
        written_at,
        imported_source_time,
        ..envelope(payload)
    }
}

/// **A key write keeps the moment of its own event, never the claim's.** The
/// claim was inserted at one moment; two writes of one key arrived at two later
/// ones, an imported write carries its source's moment and not the importer's,
/// and a write whose event names no moment has none.
#[test]
fn each_key_write_keeps_the_moment_of_its_own_event() {
    let (t0, t1, t2) = (
        moment("2026-04-01T00:00:00Z"),
        moment("2026-04-02T00:00:00Z"),
        moment("2026-04-03T00:00:00Z"),
    );
    let importer = moment("2026-05-01T00:00:00Z");
    let mut state = State::default();
    let stamped_claim = claim("f1", "alpha", "a", 1).with_inserted_at(Some(t0));
    state.apply(&envelope(created("r1", stamped_claim)));
    for (ordinal, written, source) in [
        (1, Some(t1), None),
        (2, Some(t2), None),
        (3, Some(importer), Some(t1)),
        (4, None, None),
    ] {
        state.apply(&stamped(
            written,
            source,
            write("r1", "alpha", "mood", ordinal, "calm"),
        ));
    }

    let mut writes = state.key_writes(&object("alpha"));
    writes.sort_by_key(|write| write.ordinal);
    let seen: Vec<_> = writes.iter().map(|write| write.written_at).collect();
    assert_eq!(seen, [Some(t1), Some(t2), Some(t1), None]);
}

/// **A claim's own moment follows the same rule as a write's: an imported
/// event's source moment, else the moment the store took the event in, else
/// none.** It holds for the event that creates the claim and for the one that
/// revises it, and the newest of those is the one the claim keeps. Each event
/// below names a source moment and an importer's moment that differ, so a record
/// that took the importer's reads the wrong one; the controls name one moment or
/// none.
#[test]
fn a_claim_keeps_the_source_moment_of_the_event_that_created_or_revised_it() {
    let (t0, t1, t2) = (
        moment("2026-04-01T00:00:00Z"),
        moment("2026-04-02T00:00:00Z"),
        moment("2026-04-03T00:00:00Z"),
    );
    let (importer, later_importer) = (
        moment("2026-05-01T00:00:00Z"),
        moment("2026-05-02T00:00:00Z"),
    );
    let mut state = State::default();
    state.apply(&stamped(
        Some(importer),
        Some(t1),
        created("r1", claim("f1", "alpha", "a", 1)),
    ));
    assert_eq!(
        state.last_touched(&record("r1")),
        Some(t1),
        "created from an import: the source's moment, not the importer's"
    );
    state.apply(&stamped(
        Some(later_importer),
        Some(t2),
        ClaimEvent::RecordRevised {
            record: record("r1"),
            claim: claim("f1", "alpha", "b", 1),
        },
    ));
    assert_eq!(
        state.last_touched(&record("r1")),
        Some(t2),
        "revised from an import: the source's moment, not the importer's"
    );

    state.apply(&stamped(
        Some(t0),
        None,
        created("r2", claim("f2", "alpha", "c", 1)),
    ));
    assert_eq!(
        state.last_touched(&record("r2")),
        Some(t0),
        "no source moment: the moment the store took the event in"
    );
    state.apply(&stamped(
        Some(t2),
        None,
        ClaimEvent::RecordRevised {
            record: record("r2"),
            claim: claim("f2", "alpha", "d", 1),
        },
    ));
    assert_eq!(
        state.last_touched(&record("r2")),
        Some(t2),
        "a revision with no source moment: its own"
    );
    state.apply(&stamped(
        None,
        None,
        created("r3", claim("f3", "alpha", "e", 1)),
    ));
    assert_eq!(
        state.last_touched(&record("r3")),
        None,
        "an event that names no moment leaves the claim without one"
    );
}

fn declaration(name: &str, must: Option<&str>) -> DeclaredType {
    DeclaredType {
        name: name.to_string(),
        fields: Vec::new(),
        origin: memory::types::Origin::Declared,
        must: must.map(str::to_string),
    }
}

/// A declaration that names one key, so the port lists it as a type.
fn keyed(name: &str) -> DeclaredType {
    DeclaredType {
        fields: vec![memory::types::Field::new(
            "rank",
            memory::types::ValueType::Number,
        )],
        ..declaration(name, None)
    }
}

/// Each declaration of a kind is one event; the newest is in force and the
/// earlier ones stay in the history, oldest first.
#[test]
fn a_redeclared_type_keeps_its_history_and_the_newest_is_in_force() {
    let mut state = State::default();
    let kind = object("pet");
    for must in [None, Some("a"), Some("b")] {
        state.apply(&envelope(ClaimEvent::TypeDeclared {
            kind: kind.clone(),
            declaration: declaration("pet", must),
        }));
    }
    assert_eq!(state.declared(&kind).unwrap().must.as_deref(), Some("b"));
    let history: Vec<_> = state
        .declarations_of(&kind)
        .iter()
        .map(|held| held.must.as_deref())
        .collect();
    assert_eq!(history, [None, Some("a"), Some("b")]);
    assert!(state.declared(&object("toy")).is_none());
    let in_force: Vec<_> = state
        .declared_types()
        .iter()
        .map(|held| held.must.clone())
        .collect();
    assert_eq!(
        in_force,
        [Some("b".to_string())],
        "only the newest is served"
    );
    assert!(state.declarations_of(&object("toy")).is_empty());
}

/// **A spelling the object gave up still stands for it**, and answers with the
/// handle it wears now; one that was never worn answers with nothing, and a
/// spelling that is current again wins over the one that gave it up.
#[test]
fn a_former_spelling_stands_for_the_handle_the_thing_wears_now() {
    let mut state = State::default();
    for event in [
        ClaimEvent::ObjectCreated {
            object: object("k1"),
            body: body("thing", "Alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("k1"),
            address: "thing:beta".into(),
        },
        ClaimEvent::AddressRetired {
            object: object("k1"),
            address: "thing:beta".into(),
            day: day(2),
        },
        ClaimEvent::AddressBound {
            object: object("k1"),
            address: "thing:alpha".into(),
        },
    ] {
        apply(&mut state, &event);
    }
    fn handle(state: &State, spelling: &str) -> Option<String> {
        state.canonical_handle(spelling).map(|handle| handle.0)
    }
    assert_eq!(handle(&state, "thing:beta").as_deref(), Some("thing:alpha"));
    assert_eq!(
        handle(&state, "thing:alpha").as_deref(),
        Some("thing:alpha")
    );
    assert_eq!(handle(&state, "thing:gamma"), None);
    apply(
        &mut state,
        &ClaimEvent::ObjectCreated {
            object: object("k2"),
            body: body("thing", "Other"),
        },
    );
    apply(
        &mut state,
        &ClaimEvent::AddressBound {
            object: object("k2"),
            address: "thing:beta".into(),
        },
    );
    assert_eq!(
        handle(&state, "thing:beta").as_deref(),
        Some("thing:beta"),
        "a spelling worn again by another thing is that thing's"
    );
}

/// **The declared types are one shared list**, rebuilt when a declaration lands
/// or is withdrawn and never by a read, so a read of the types copies nothing.
#[test]
fn the_declared_types_are_one_shared_snapshot_rebuilt_by_a_declaration() {
    let mut state = State::default();
    let (pet, toy) = (object("pet"), object("toy"));
    state.apply(&envelope(ClaimEvent::TypeDeclared {
        kind: pet.clone(),
        declaration: keyed("pet"),
    }));
    let first = state.declared_types_shared();
    assert!(
        std::sync::Arc::ptr_eq(&first, &state.declared_types_shared()),
        "a read copies nothing: two reads hold one list"
    );
    assert_eq!(*first, state.declared_types());
    // A write that declares nothing leaves the list as it was.
    apply(
        &mut state,
        &ClaimEvent::ObjectCreated {
            object: object("k1"),
            body: body("pet", "Alpha"),
        },
    );
    assert!(std::sync::Arc::ptr_eq(
        &first,
        &state.declared_types_shared()
    ));
    state.apply(&envelope(ClaimEvent::TypeDeclared {
        kind: toy.clone(),
        declaration: keyed("toy"),
    }));
    let second = state.declared_types_shared();
    assert!(!std::sync::Arc::ptr_eq(&first, &second));
    assert_eq!(second.len(), 2);
    state.apply(&envelope(ClaimEvent::TypeWithdrawn { kind: pet.clone() }));
    assert_eq!(state.declared_types_shared().len(), 1);
}

/// A withdrawn declaration leaves the kind with none, and only that kind; a kind
/// declared again afterwards is held again.
#[test]
fn a_withdrawn_declaration_leaves_the_kind_with_none() {
    let mut state = State::default();
    let (pet, toy) = (object("pet"), object("toy"));
    for kind in [&pet, &toy] {
        state.apply(&envelope(ClaimEvent::TypeDeclared {
            kind: kind.clone(),
            declaration: declaration(&kind.0, None),
        }));
    }
    state.apply(&envelope(ClaimEvent::TypeWithdrawn { kind: pet.clone() }));
    assert!(state.declared(&pet).is_none());
    assert!(state.declarations_of(&pet).is_empty());
    assert!(state.declared(&toy).is_some(), "another kind is untouched");
    state.apply(&envelope(ClaimEvent::TypeDeclared {
        kind: pet.clone(),
        declaration: declaration("pet", Some("again")),
    }));
    assert_eq!(state.declarations_of(&pet).len(), 1);
}

/// **A chain of folds keeps every folded thing's data under the last survivor, in
/// whichever order the marks arrive.** A legacy chain A into B and B into C comes
/// from marks that carry no order, and the import applies them in the order of the
/// entity rows. The control is the chain in time order.
#[test]
fn a_chain_of_folds_reaches_the_last_survivor_in_either_order() {
    let redirected = |folded: &str, survivor: &str| ClaimEvent::ObjectRedirected {
        folded: object(folded),
        survivor: object(survivor),
    };
    let things = ["a", "b", "c"].map(|name| {
        [
            created(
                &format!("r-{name}"),
                claim(&format!("f-{name}"), name, "says", 1),
            ),
            write(&format!("r-{name}"), name, &format!("key-{name}"), 1, name),
        ]
    });
    let all = map(&[("key-a", "a"), ("key-b", "b"), ("key-c", "c")]);
    for (label, order) in [
        ("time order", [redirected("a", "b"), redirected("b", "c")]),
        (
            "reverse order",
            [redirected("b", "c"), redirected("a", "b")],
        ),
    ] {
        let events: Vec<ClaimEvent> = things.iter().flatten().cloned().chain(order).collect();
        let state = replay(&events);
        assert_eq!(
            held(&state, "c"),
            all,
            "{label}: the last survivor holds all three"
        );
    }
}

/// **The State serves each thing the guard and the measure read as an entity**:
/// the handle it answers to, its names, its parent as a handle. A thing folded
/// into another is not served, and its name rides on the survivor.
#[test]
fn the_state_serves_each_thing_as_an_entity() {
    let named = |handle: &str, name: &str, parent: Option<&str>| {
        vec![
            ClaimEvent::ObjectCreated {
                object: object(handle),
                body: ObjectBody {
                    parent: parent.map(object),
                    aliases: vec![format!("{name}-nickname")],
                    ..body("thing", name)
                },
            },
            ClaimEvent::AddressBound {
                object: object(handle),
                address: handle.to_string(),
            },
        ]
    };
    let state = replay(
        &[
            named("thing:alpha", "Alpha", None),
            named("thing:beta", "Beta", Some("thing:alpha")),
            named("thing:gamma", "Gamma", None),
            vec![ClaimEvent::ObjectRedirected {
                folded: object("thing:gamma"),
                survivor: object("thing:alpha"),
            }],
        ]
        .concat(),
    );

    let mut served = state.listing(None);
    served.retain(|row| row.merged_into.is_none());
    let handles: Vec<String> = served.iter().map(|e| e.id.to_string()).collect();
    assert_eq!(handles, ["thing:alpha", "thing:beta"]);
    let alpha = state
        .entity(&memory::EntityId("thing:alpha".into()))
        .unwrap();
    assert_eq!(alpha.name, "Alpha");
    assert_eq!(alpha.aliases, ["Alpha-nickname"]);
    // The survivor answers to the folded thing's name and then its aliases, as every store names them.
    assert_eq!(alpha.folded_names, ["Gamma", "Gamma-nickname"]);
    let beta = state
        .entity(&memory::EntityId("thing:beta".into()))
        .unwrap();
    assert_eq!(beta.parent, Some(memory::EntityId("thing:alpha".into())));
    assert!(
        state
            .entity(&memory::EntityId("thing:gamma".into()))
            .is_none()
    );
}

/// **The payload is everything the State serves now, at any status, and nothing
/// that is history.** An object counts its name, source, aliases, boot text and
/// metadata, archived or folded or not. A claim counts its content, its details and
/// the key and value of its current write of each key, at any status. A claim's
/// earlier wording, and a write of a key that a later write of the same claim
/// replaced, count for nothing.
#[test]
fn the_payload_counts_what_the_state_serves_now_and_no_history() {
    let mut detailed = claim("f2", "alpha", "calm", 2);
    detailed.details = Some("slow".into());
    let events = [
        ClaimEvent::ObjectCreated {
            object: object("alpha"),
            body: body("thing", "Alpha"),
        },
        created("r1", claim("f1", "alpha", "tense", 1)),
        created("r2", detailed),
        created("r3", claim("f3", "alpha", "gone", 3)),
        write("r1", "alpha", "mood", 1, "tense"),
        // The same claim writes the key again: the first write is history.
        write("r1", "alpha", "mood", 2, "wired"),
        write("r3", "alpha", "colour", 3, "red"),
        // r3 then clears the key: its current write holds no value.
        clear("r3", "alpha", "colour", 4),
        // r1 is revised: its first wording is history.
        ClaimEvent::RecordRevised {
            record: record("r1"),
            claim: claim("f1", "alpha", "stressed", 1),
        },
        // r3 is archived with the wording it had.
        ClaimEvent::RecordRevised {
            record: record("r3"),
            claim: claim("f3", "alpha", "gone", 3).with_status(FactStatus::Archived),
        },
    ];
    let payload = replay(&events).payload();
    // alpha: "Alpha" 5 + "user-named" 10. r1: "stressed" 8 + "mood" 4 + "wired" 5.
    // r2: "calm" 4 + "slow" 4. r3, archived: "gone" 4, its cleared key holds nothing.
    assert_eq!(payload.bytes, 15 + 17 + 8 + 4, "{payload:?}");
    assert_eq!(payload.records, 4, "one object and three claims");
}

/// **Archiving changes nothing a reader is served as payload**: the claim and the
/// object stay in the State with the text they had.
#[test]
fn archiving_a_claim_or_an_object_leaves_the_payload_unchanged() {
    let before = [
        ClaimEvent::ObjectCreated {
            object: object("alpha"),
            body: body("thing", "Alpha"),
        },
        created("r1", claim("f1", "alpha", "tense", 1)),
        write("r1", "alpha", "mood", 1, "tense"),
    ];
    let mut state = replay(&before);
    let held = state.payload();
    assert!(held.bytes > 0 && held.records == 2, "{held:?}");
    apply(
        &mut state,
        &ClaimEvent::RecordRevised {
            record: record("r1"),
            claim: claim("f1", "alpha", "tense", 1).with_status(FactStatus::Archived),
        },
    );
    apply(
        &mut state,
        &ClaimEvent::ObjectRevised {
            object: object("alpha"),
            body: ObjectBody {
                archived: true,
                ..body("thing", "Alpha")
            },
        },
    );
    assert_eq!(state.payload(), held);
}

fn removed(id: &str, subject: &str, k: &str, ordinal: u64) -> ClaimEvent {
    ClaimEvent::FieldRemoved {
        record: record(id),
        subject: object(subject),
        key: key(k),
        ordinal,
        class: WriteClass::Sets,
        targets: Vec::new(),
    }
}

/// **The kept payload equals a fresh walk of the State after every event.** The
/// walk is the oracle; the count a reader takes is the one the events kept. Each
/// kind of event that changes what the State serves is in the sequence, in the
/// shapes that move the count both ways: a thing written again over a smaller or a
/// larger body, a claim created again or revised, a key written again by the same
/// claim and by another, cleared and set again, removed, and two things merged with
/// the same key written under both.
#[test]
fn the_kept_payload_equals_a_fresh_walk_after_every_event() {
    let mut wide = body("thing", "Alpha is wide");
    wide.aliases = vec!["al".into(), "alfa".into()];
    wide.boot = Some("boot text".into());
    wide.metadata = map(&[("shelf", "top"), ("size", "m")])
        .into_iter()
        .collect();
    let mut detailed = claim("f1", "alpha", "tense", 1);
    detailed.details = Some("long details".into());
    let events = [
        ClaimEvent::ObjectBaselined {
            object: object("alpha"),
            body: body("thing", "Alpha"),
        },
        // A baseline over a held body replaces it, wider.
        ClaimEvent::ObjectBaselined {
            object: object("alpha"),
            body: wide.clone(),
        },
        ClaimEvent::ObjectCreated {
            object: object("beta"),
            body: body("thing", "Beta"),
        },
        // A body written again, narrower.
        ClaimEvent::ObjectRevised {
            object: object("alpha"),
            body: body("thing", "A"),
        },
        ClaimEvent::ObjectRevised {
            object: object("alpha"),
            body: wide,
        },
        created("r1", claim("f1", "alpha", "tense", 1)),
        // A claim created again under the same record replaces the first.
        created("r1", detailed),
        created("r2", claim("f1", "beta", "calm", 2)),
        created("r3", claim("f2", "alpha", "gone", 3)),
        ClaimEvent::RecordRevised {
            record: record("r1"),
            claim: claim("f1", "alpha", "x", 1),
        },
        // A revision of a record nothing holds changes nothing.
        ClaimEvent::RecordRevised {
            record: record("r9"),
            claim: claim("f9", "alpha", "never held", 1),
        },
        write("r1", "alpha", "mood", 1, "tense"),
        // The same claim writes the key again: the first write is history.
        write("r1", "alpha", "mood", 2, "wired-up"),
        // Another claim writes the same key on the same thing.
        write("r3", "alpha", "mood", 3, "steady"),
        write("r3", "alpha", "colour", 4, "red"),
        clear("r3", "alpha", "colour", 5),
        write("r3", "alpha", "colour", 6, "blue"),
        removed("r3", "alpha", "colour", 7),
        write("r2", "beta", "mood", 8, "calm"),
        write("r2", "beta", "shape", 9, "round"),
        ClaimEvent::AddressBound {
            object: object("beta"),
            address: "thing:beta".into(),
        },
        ClaimEvent::ObjectsMerged {
            folded: object("beta"),
            survivor: object("alpha"),
            records: vec![MovedRecord {
                record: record("r2"),
                label: "f3".into(),
            }],
            writes: vec![MovedWrite {
                record: record("r2"),
                key: key("mood"),
                from_ordinal: 8,
                ordinal: 2,
            }],
        },
        // A write after the merge, by a claim homed on the folded thing.
        write("r2", "alpha", "mood", 9, "calmer"),
        ClaimEvent::ObjectRevised {
            object: object("beta"),
            body: body("thing", "Beta, folded"),
        },
        ClaimEvent::ObjectCreated {
            object: object("gamma"),
            body: body("thing", "Gamma"),
        },
        ClaimEvent::ObjectRedirected {
            folded: object("gamma"),
            survivor: object("alpha"),
        },
        ClaimEvent::AddressRetired {
            object: object("alpha"),
            address: "thing:alpha".into(),
            day: day(4),
        },
    ];
    let mut state = State::default();
    apply_checking_payload(&mut state, &events);
    let held = state.payload();
    assert!(held.bytes > 0 && held.records > 0, "{held:?}");
}

/// **A merge that leaves one claim two writes of a key counts its newest write
/// once**, as the walk of the merged stream does.
#[test]
fn a_merge_that_leaves_one_claim_two_writes_of_a_key_counts_its_newest() {
    let events = [
        created("r1", claim("f1", "alpha", "one", 1)),
        created("r2", claim("f1", "beta", "two", 2)),
        write("r1", "alpha", "mood", 1, "tense"),
        write("r1", "beta", "mood", 1, "a much longer mood than the other"),
        write("r2", "beta", "mood", 2, "calm"),
        ClaimEvent::ObjectsMerged {
            folded: object("beta"),
            survivor: object("alpha"),
            records: Vec::new(),
            writes: Vec::new(),
        },
    ];
    let mut state = State::default();
    apply_checking_payload(&mut state, &events);
}

#[test]
fn the_claims_snapshot_serializes_streams_history_and_indexes() {
    let events = [
        ClaimEvent::ObjectCreated {
            object: object("alpha"),
            body: body("thing", "Alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("alpha"),
            address: "thing:alpha".into(),
        },
        created("beta", claim("f1", "alpha", "first", 1)),
        write("beta", "alpha", "status", 1, "queued"),
        ClaimEvent::RecordRevised {
            record: record("beta"),
            claim: claim("f1", "alpha", "second", 2),
        },
    ];
    let state = replay(&events);
    let value = serde_json::to_value(&state).expect("the populated State serializes as JSON");
    assert_eq!(
        value["records"]["beta"]["history"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        value["streams"][0][0],
        serde_json::json!(["alpha", "status"])
    );
    assert_eq!(value["streams"][0][1][0]["write"]["Set"], "queued");
    assert_eq!(
        value["indexes"]["top_ordinal"][0],
        serde_json::json!([["alpha", "status"], 1])
    );
    assert_eq!(
        value["indexes"]["labels"][0],
        serde_json::json!([["alpha", "f1"], "beta"])
    );
    assert_eq!(value["objects"]["alpha"]["name"], "Alpha");
}

/// **Two merge events for one claim: the newest decides**, in the claims a thing serves as
/// well as in the address a caller is told. A State a person edited by hand holds a later event
/// that moves the claim somewhere else; the rows served follow the later event and not the
/// older one.
#[test]
fn the_claims_served_follow_the_newest_merge_event_for_a_claim() {
    let mut state = shipped_state();
    for (name, handle) in [
        ("first", "person:lisa"),
        ("folded", "person:nelson"),
        ("second", "person:skinner"),
    ] {
        apply(
            &mut state,
            &ClaimEvent::ObjectCreated {
                object: object(name),
                body: body("person", handle),
            },
        );
        apply(
            &mut state,
            &ClaimEvent::AddressBound {
                object: object(name),
                address: handle.to_string(),
            },
        );
    }
    apply(
        &mut state,
        &created("r1", claim("f1", "folded", "owes a dollar", 1)),
    );
    let merged_into = |survivor: &str, label: &str| ClaimEvent::ObjectsMerged {
        folded: object("folded"),
        survivor: object(survivor),
        records: vec![MovedRecord {
            record: record("r1"),
            label: label.to_string(),
        }],
        writes: Vec::new(),
    };
    apply(&mut state, &merged_into("first", "f1"));
    apply(&mut state, &merged_into("second", "f77"));

    let declared = state.declared_types();
    let served = |name: &str| {
        state
            .document_scan(&object(name), &declared)
            .expect("the thing is served")
            .facts
    };
    assert!(
        served("second")
            .iter()
            .any(|fact| fact.id.as_str() == "f77" && fact.content == "owes a dollar"),
        "the rows are served where the newest event puts them"
    );
    assert!(
        served("first")
            .iter()
            .all(|fact| fact.content != "owes a dollar"),
        "and not where the older event put them"
    );
}

/// **A thing reads back the same row through `entity` and through `listing`**, the
/// names of what was folded into it included: a flat fold, a chain of folds, and a
/// folded name the survivor already wears.
#[test]
fn entity_and_listing_serve_one_thing_with_the_same_names() {
    let named = |handle: &str, name: &str, alias: &str| {
        vec![
            ClaimEvent::ObjectCreated {
                object: object(handle),
                body: ObjectBody {
                    aliases: vec![alias.to_string()],
                    ..body("thing", name)
                },
            },
            ClaimEvent::AddressBound {
                object: object(handle),
                address: handle.to_string(),
            },
        ]
    };
    let fold = |folded: &str, survivor: &str| ClaimEvent::ObjectRedirected {
        folded: object(folded),
        survivor: object(survivor),
    };
    let mut state = replay(
        &[
            named("thing:alpha", "Alpha", "Alpha-nickname"),
            named("thing:beta", "Beta", "Beta-nickname"),
            named("thing:gamma", "Gamma", "gamma-nickname"),
            named("thing:delta", "Delta", "ALPHA-NICKNAME"),
            vec![
                fold("thing:gamma", "thing:beta"),
                fold("thing:beta", "thing:alpha"),
                fold("thing:delta", "thing:alpha"),
            ],
        ]
        .concat(),
    );
    declare_shipped_kinds(&mut state);
    State::reset_listings_examined();
    let listed = state.listing(None);
    assert_eq!(State::listings_examined(), 1);
    let alpha = memory::EntityId("thing:alpha".into());
    let from_listing = listed.iter().find(|row| row.id == alpha).unwrap();
    assert_eq!(
        from_listing.folded_names,
        ["Beta", "Beta-nickname", "Delta", "Gamma", "gamma-nickname"],
        "the roster names the whole chain"
    );
    assert_eq!(&state.entity(&alpha).unwrap(), from_listing);
    assert_eq!(State::listings_examined(), 1);
}

/// **A folded object with no handle of its own names nothing on its survivor, on
/// either read, and takes no other folded name with it.** It never wore a handle,
/// so no row is built for it: the names of what else was folded into the
/// survivor are still served, on `entity` and on the listing alike.
#[test]
fn a_folded_object_with_no_handle_is_left_out_of_its_survivors_names_on_both_reads() {
    let mut state = replay(&[
        ClaimEvent::ObjectCreated {
            object: object("thing:alpha"),
            body: body("thing", "Alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("thing:alpha"),
            address: "thing:alpha".to_string(),
        },
        ClaimEvent::ObjectCreated {
            object: object("thing:beta"),
            body: ObjectBody {
                aliases: vec!["Beta-nickname".to_string()],
                ..body("thing", "Beta")
            },
        },
        ClaimEvent::AddressBound {
            object: object("thing:beta"),
            address: "thing:beta".to_string(),
        },
        ClaimEvent::ObjectCreated {
            object: object("thing:gamma"),
            body: ObjectBody {
                aliases: vec!["Gamma-nickname".to_string()],
                ..body("thing", "Gamma")
            },
        },
        ClaimEvent::ObjectRedirected {
            folded: object("thing:beta"),
            survivor: object("thing:alpha"),
        },
        ClaimEvent::ObjectRedirected {
            folded: object("thing:gamma"),
            survivor: object("thing:alpha"),
        },
    ]);
    declare_shipped_kinds(&mut state);
    let alpha = memory::EntityId("thing:alpha".into());
    let listed = state.listing(None);
    let from_listing = listed.iter().find(|row| row.id == alpha).unwrap();
    assert_eq!(from_listing.folded_names, ["Beta", "Beta-nickname"]);
    assert_eq!(
        state.entity(&alpha).unwrap().folded_names,
        from_listing.folded_names
    );
}

/// **An edit answers with the handles of the refs it did not touch**, and so
/// does the read after it. The State keeps a ref as the id of the thing it
/// names, so the answer has to be turned back into handles on the way out.
#[tokio::test]
async fn an_edit_answers_refs_under_the_handles_they_answer_to() {
    use crate::memory::{EntityId, NewEntity, Provenance};

    let (writes, reads, _log) = crate::memory::testing::state_log::state_log();
    let first = EntityId("thing:alpha".into());
    let second = EntityId("thing:beta".into());
    let subject = EntityId("person:ralph".into());
    for (handle, name) in [(&first, "Alpha"), (&second, "Beta"), (&subject, "Ralph")] {
        writes
            .add_entity(NewEntity::new(handle.clone(), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let day = jiff::civil::date(2026, 8, 12);
    let named = vec![first, second];
    let written = writes
        .capture(
            build_new_fact(subject.clone(), "touches two things", day).with_refs(named.clone()),
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(written.refs, named, "the capture's answer: {written:?}");

    let edited = writes
        .update_fact(
            &written.address(),
            build_fact_patch()
                .with_content(Some("touches the same two things".into()))
                .with_provenance(Some(Provenance::Inference)),
            &EntityId("bot:sigma".into()),
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(edited.refs, named, "the edit's answer: {edited:?}");

    let read = reads.recall(&subject).unwrap();
    assert_eq!(read.len(), 1, "{read:?}");
    assert_eq!(read[0].refs, named, "the read after the edit: {read:?}");
}

/// **A claim's optional values are flattened into the record that carries them, so
/// a key of the group named like a key of the record would be written twice.** Each
/// key the group serialises appears exactly once in a stored claim body and in a
/// kept fact.
#[test]
fn no_optional_value_of_a_claim_is_named_like_a_key_of_its_record() {
    let keys: Vec<String> = serde_json::to_value(crate::memory::ClaimAttributes::default())
        .expect("the group serialises")
        .as_object()
        .expect("the group is an object")
        .keys()
        .cloned()
        .collect();
    assert!(!keys.is_empty(), "the group serialised no key");
    let day = jiff::civil::date(2026, 7, 1);
    let body = serde_json::to_string(&build_claim_body(
        "f1",
        ObjectId("k1".into()),
        "likes donuts",
        day,
    ))
    .expect("a claim body serialises");
    let fact = serde_json::to_string(&build_fact(
        crate::memory::FactId("f1".into()),
        crate::memory::EntityId("person:homer".into()),
        "likes donuts",
        day,
    ))
    .expect("a fact serialises");
    for key in &keys {
        let quoted = format!("\"{key}\":");
        assert_eq!(body.matches(&quoted).count(), 1, "{key} in {body}");
        assert_eq!(fact.matches(&quoted).count(), 1, "{key} in {fact}");
    }
}
