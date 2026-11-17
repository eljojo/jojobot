//! The guard order of the entity writes, pinned at their decider: one row for
//! each refusal, and a request with two faults is told the first.

use jiff::Timestamp;

use super::super::tests::{apply, body, claim, created, object, replay, write};
use super::super::{ClaimEvent, ObjectBody, State};
use super::{
    ArchiveRequest, EntityRefusal, ProseRequest, entity_named, prepare_archive, prepare_restore,
    prepare_set_prose, prepare_update_entity,
};
use crate::memory::numbered::NUMBERS_BY;
use crate::memory::{Archived, MemoryError};

fn at() -> Timestamp {
    "2026-03-09T12:00:00Z".parse().expect("a moment")
}

fn thing(id: &str, handle: &str) -> Vec<ClaimEvent> {
    vec![
        ClaimEvent::ObjectCreated {
            object: object(id),
            body: body("person", "Marge"),
        },
        ClaimEvent::AddressBound {
            object: object(id),
            address: handle.to_string(),
        },
    ]
}

/// `person:marge` (archived or not), `person:lisa` folded into `person:homer`,
/// a build-supplied `view:loops`, and `person:bart`, who once wore `person:milhouse`.
fn world() -> State {
    crate::memory::kinds::load_shipped();
    let mut state = replay(
        &[
            thing("k-marge", "person:marge"),
            thing("k-lisa", "person:lisa"),
            thing("k-homer", "person:homer"),
            thing("supplied/view:loops", "view:loops"),
            thing("k-bart", "person:milhouse"),
        ]
        .concat(),
    );
    for event in [
        ClaimEvent::ObjectsMerged {
            folded: object("k-lisa"),
            survivor: object("k-homer"),
            records: Vec::new(),
            writes: Vec::new(),
        },
        ClaimEvent::AddressRetired {
            object: object("k-bart"),
            address: "person:milhouse".into(),
            day: jiff::civil::date(2026, 3, 1),
        },
        ClaimEvent::AddressBound {
            object: object("k-bart"),
            address: "person:bart".into(),
        },
    ] {
        apply(&mut state, &event);
    }
    state
}

fn archive(handle: &str, reason: &str) -> ArchiveRequest {
    ArchiveRequest {
        handle: handle.into(),
        reason: reason.into(),
    }
}

fn archived_world() -> State {
    let mut state = world();
    let events = prepare_archive(&state, &archive("person:marge", "  moved away  "), at())
        .expect("an archive is admitted");
    for event in &events {
        apply(&mut state, event);
    }
    state
}

/// The refusal of each guard, in the order the rule keeps; the second column of
/// a row with two faults proves the first is the one told.
#[test]
fn an_archive_is_refused_by_the_first_guard_it_meets() {
    let state = world();
    let invalid =
        |refusal: Result<_, EntityRefusal>| matches!(refusal, Err(EntityRefusal::Invalid(_)));
    // 1. The spelling is judged before the reason and before any lookup.
    assert!(invalid(prepare_archive(
        &state,
        &archive("session:alpha", ""),
        at()
    )));
    // A spelling that names no kind this process knows is left to the lookup.
    assert!(matches!(
        prepare_archive(&state, &archive("not a handle", "why"), at()),
        Err(EntityRefusal::Unknown(..))
    ));
    // 1. The reason is judged before the thing is looked up.
    assert!(invalid(prepare_archive(
        &state,
        &archive("person:maggie", ""),
        at()
    )));
    assert!(invalid(prepare_archive(
        &state,
        &archive("person:marge", "two\nlines"),
        at()
    )));
    // 2. A record the build supplies has no row, before it is asked to be unarchived.
    assert_eq!(
        prepare_archive(&state, &archive("view:loops", "why"), at()),
        Err(EntityRefusal::Supplied("view:loops".into()))
    );
    // 2. A name nothing holds.
    assert!(matches!(
        prepare_archive(&state, &archive("person:maggie", "why"), at()),
        Err(EntityRefusal::Unknown(name, _)) if name == "person:maggie"
    ));
    // 2. A thing folded into another names where it went.
    assert_eq!(
        prepare_archive(&state, &archive("person:lisa", "why"), at()),
        Err(EntityRefusal::AlreadyMerged {
            attempted: "person:lisa".into(),
            into: "person:homer".into(),
        })
    );
    // 3. A second archive is refused, and keeps the first reason.
    let again = prepare_archive(&archived_world(), &archive("person:marge", "why"), at());
    assert_eq!(
        again,
        Err(EntityRefusal::AlreadyArchived("person:marge".into()))
    );
}

#[test]
fn a_restore_is_refused_by_the_first_guard_it_meets() {
    let state = world();
    assert!(matches!(
        prepare_restore(&state, "session:alpha"),
        Err(EntityRefusal::Invalid(MemoryError::InvalidSubject(_)))
    ));
    assert_eq!(
        prepare_restore(&state, "view:loops"),
        Err(EntityRefusal::Supplied("view:loops".into()))
    );
    assert!(matches!(
        prepare_restore(&state, "person:maggie"),
        Err(EntityRefusal::Unknown(name, _)) if name == "person:maggie"
    ));
    assert!(matches!(
        prepare_restore(&state, "person:lisa"),
        Err(EntityRefusal::AlreadyMerged { into, .. }) if into == "person:homer"
    ));
    assert_eq!(
        prepare_restore(&state, "person:marge"),
        Err(EntityRefusal::NotArchived("person:marge".into()))
    );
}

/// An archive writes the object with the reason, trimmed, and the moment, and
/// changes nothing else of it; a restore writes it back and hands back what it
/// cleared.
#[test]
fn an_archive_and_a_restore_rewrite_only_the_archive_of_the_object() {
    let before = world();
    let events = prepare_archive(&before, &archive("person:marge", "  moved away  "), at())
        .expect("an archive is admitted");
    let [ClaimEvent::ObjectRevised { object: key, body }] = events.as_slice() else {
        panic!("an archive is one revision of the object: {events:?}");
    };
    assert_eq!(key, &object("k-marge"));
    assert!(body.archived);
    assert_eq!(body.metadata["archived_reason"], "moved away");
    assert_eq!(body.metadata["archived_at"], at().to_string());
    let unarchived = super::super::tests::body("person", "Marge");
    assert_eq!(
        (
            &body.kind,
            &body.name,
            &body.source,
            &body.parent,
            &body.aliases,
            &body.boot
        ),
        (
            &unarchived.kind,
            &unarchived.name,
            &unarchived.source,
            &unarchived.parent,
            &unarchived.aliases,
            &unarchived.boot
        )
    );

    let (restored, cleared) =
        prepare_restore(&archived_world(), "person:marge").expect("a restore is admitted");
    assert_eq!(
        cleared,
        Archived {
            reason: "moved away".into(),
            at: at()
        }
    );
    let [ClaimEvent::ObjectRevised { body, .. }] = restored.as_slice() else {
        panic!("a restore is one revision of the object: {restored:?}");
    };
    assert_eq!(body, &unarchived);
}

/// A handle a thing no longer wears names nothing to these writes, and a number
/// a member holds names the member.
#[test]
fn a_former_handle_is_refused_and_a_held_number_names_its_member() {
    assert!(matches!(
        prepare_archive(&world(), &archive("person:milhouse", "why"), at()),
        Err(EntityRefusal::Unknown(name, _)) if name == "person:milhouse"
    ));

    let mut numbered = world();
    let held = |record_id: &str, subject: &str, key: &str, value: &str| {
        [
            created(record_id, claim(&format!("f{record_id}"), subject, "c", 1)),
            write(record_id, subject, key, 1, value),
        ]
    };
    let seat = [
        ClaimEvent::ObjectCreated {
            object: object("k-seat"),
            body: ObjectBody {
                parent: Some(object("k-marge")),
                ..body("thing", "Seat")
            },
        },
        ClaimEvent::AddressBound {
            object: object("k-seat"),
            address: "thing:alpha".into(),
        },
    ];
    let events: Vec<ClaimEvent> = seat
        .into_iter()
        .chain(held("c1", "k-marge", NUMBERS_BY, "num"))
        .chain(held("n1", "k-seat", "num", "7"))
        .collect();
    for event in &events {
        apply(&mut numbered, event);
    }
    let by_number = prepare_archive(&numbered, &archive("person:marge/7", "why"), at())
        .expect("a number a member holds names the member");
    assert!(matches!(
        by_number.as_slice(),
        [ClaimEvent::ObjectRevised { object: key, .. }] if key == &object("k-seat")
    ));
    assert!(matches!(
        prepare_archive(&numbered, &archive("person:marge/8", "why"), at()),
        Err(EntityRefusal::Unknown(name, _)) if name == "person:marge/8"
    ));
}

fn prose(handle: &str, words: &str) -> ProseRequest {
    ProseRequest {
        handle: handle.into(),
        prose: words.into(),
    }
}

/// The refusal of each guard of a replacement of prose, in the order the rule
/// keeps: the words before the lookup, then the thing.
#[test]
fn a_replacement_of_prose_is_refused_by_the_first_guard_it_meets() {
    let state = world();
    assert!(matches!(
        prepare_set_prose(&state, &prose("session:alpha", "words")),
        Err(EntityRefusal::Invalid(MemoryError::InvalidSubject(_)))
    ));
    // The words are judged before the thing is looked up.
    assert!(matches!(
        prepare_set_prose(&state, &prose("person:maggie", "   ")),
        Err(EntityRefusal::Invalid(MemoryError::InvalidEntity(_)))
    ));
    assert!(matches!(
        prepare_set_prose(&state, &prose("person:maggie", "words")),
        Err(EntityRefusal::Unknown(name, _)) if name == "person:maggie"
    ));
    // A record the build supplies holds no page, and is a name nothing stored holds.
    assert!(matches!(
        prepare_set_prose(&state, &prose("view:loops", "words")),
        Err(EntityRefusal::Unknown(name, _)) if name == "view:loops"
    ));
    assert!(matches!(
        prepare_set_prose(&state, &prose("person:lisa", "words")),
        Err(EntityRefusal::AlreadyMerged { into, .. }) if into == "person:homer"
    ));
}

/// The page is replaced whole by the text as the store keeps it, which is handed
/// back; nothing else of the object changes, and an archived thing takes one.
#[test]
fn a_replacement_of_prose_rewrites_only_the_page() {
    let (events, stored) = prepare_set_prose(
        &archived_world(),
        &prose("person:marge", "  A page.\r\nTwo.  "),
    )
    .expect("a page is admitted");
    assert_eq!(stored, "A page.\nTwo.");
    let [ClaimEvent::ObjectRevised { object: key, body }] = events.as_slice() else {
        panic!("a page is one revision of the object: {events:?}");
    };
    assert_eq!(key, &object("k-marge"));
    assert_eq!(body.metadata["prose"], stored);
    assert!(body.archived, "the archive stays: {body:?}");
    assert_eq!(body.metadata["archived_reason"], "moved away");
}

fn rename_to(name: &str) -> crate::memory::EntityPatch {
    crate::memory::EntityPatch {
        name: Some(name.into()),
        ..Default::default()
    }
}

/// The refusal of each guard of an edit of labels, in the order the rule keeps:
/// the spelling, the thing (a supplied record is a name nothing stored holds), the
/// write guard, then the patch itself.
#[test]
fn an_edit_of_labels_is_refused_by_the_first_guard_it_meets() {
    let state = world();
    let edit = |handle: &str, patch: &crate::memory::EntityPatch| {
        prepare_update_entity(&state, handle, patch).map(|(events, _)| events)
    };
    assert!(matches!(
        edit("session:alpha", &rename_to("Alpha")),
        Err(EntityRefusal::Invalid(MemoryError::InvalidSubject(_)))
    ));
    assert!(matches!(
        edit("person:maggie", &rename_to("Maggie")),
        Err(EntityRefusal::Unknown(name, _)) if name == "person:maggie"
    ));
    assert!(matches!(
        edit("view:loops", &rename_to("Loops")),
        Err(EntityRefusal::Unknown(name, _)) if name == "view:loops"
    ));
    assert!(matches!(
        edit("person:lisa", &rename_to("Lisa")),
        Err(EntityRefusal::AlreadyMerged { into, .. }) if into == "person:homer"
    ));
    // The write guard is asked before the patch is validated: a label that
    // collides is blocked even though it is also too long to be kept.
    let too_long = "Marge".repeat(100);
    assert!(matches!(
        edit("person:marge", &rename_to(&too_long)),
        Err(EntityRefusal::Invalid(MemoryError::InvalidEntity(_)))
    ));
    assert!(matches!(
        edit(
            "person:marge",
            &crate::memory::EntityPatch {
                crm: Some("a b".into()),
                ..Default::default()
            }
        ),
        Err(EntityRefusal::Invalid(_))
    ));
}

/// An edit rewrites only the labels it names, and hands back the thing as it
/// stands after.
#[test]
fn an_edit_of_labels_rewrites_only_what_it_names() {
    let state = world();
    let patch = crate::memory::EntityPatch {
        name: Some("  Marjorie  ".into()),
        crm: Some("card:1".into()),
        ..Default::default()
    };
    let (events, entity) =
        prepare_update_entity(&state, "person:marge", &patch).expect("the edit is admitted");
    assert_eq!(entity.name, "Marjorie");
    assert_eq!(entity.crm.as_deref(), Some("card:1"));
    let [ClaimEvent::ObjectRevised { object: key, body }] = events.as_slice() else {
        panic!("an edit is one revision of the object: {events:?}");
    };
    assert_eq!(key, &object("k-marge"));
    assert_eq!(body.name, "Marjorie");
    assert_eq!(body.metadata["crm"], "card:1");
    assert_eq!(body.source, "user-named");
    assert!(entity_named(&state, "person:marge").is_ok());
    assert!(matches!(
        entity_named(&state, "person:maggie"),
        Err(EntityRefusal::Unknown(..))
    ));
}
