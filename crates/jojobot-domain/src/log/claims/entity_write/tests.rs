//! The guard order of the entity writes, pinned at their decider: one row for
//! each refusal, and a request with two faults is told the first.

use crate::testing::*;
use jiff::Timestamp;

use super::super::tests::{
    apply, body, claim, created, declare_shipped_kinds, object, replay, write,
};
use super::super::{ClaimEvent, ObjectBody, State};
use super::{
    ArchiveRequest, ProseRequest, entity_named, prepare_add_entity, prepare_archive,
    prepare_restore, prepare_set_prose, prepare_update_entity,
};
use crate::actor::Actor;
use crate::app::AppId;
use crate::memory::numbered::NUMBERS_BY;
use crate::memory::{Archived, EntityId, MemoryError};

fn at() -> Timestamp {
    "2026-03-09T12:00:00Z".parse().expect("a moment")
}

fn thing(id: &str, handle: &str) -> Vec<ClaimEvent> {
    // The name is the slug, capitalised: every thing wears a name of its own.
    let slug = handle.rsplit(':').next().expect("a slug");
    let name = format!("{}{}", slug[..1].to_uppercase(), &slug[1..]);
    vec![
        ClaimEvent::ObjectCreated {
            object: object(id),
            body: body("person", &name),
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
    declare_shipped_kinds(&mut state);
    state
}

/// The bot every earlier case writes as: no thing there is bound to an app.
fn bot() -> Actor {
    Actor::Bot(EntityId("bot:homer".into()))
}

fn app(name: &str) -> AppId {
    AppId::parse(name).expect("a valid app name")
}

fn archive(handle: &str, reason: &str) -> ArchiveRequest {
    ArchiveRequest {
        handle: handle.into(),
        reason: reason.into(),
        actor: bot(),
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

/// **Each row meets a distinct guard**, and a row with two faults proves the first
/// is the one told: the spelling beats the reason, the reason beats the lookup.
#[test]
fn an_archive_is_refused_by_the_first_guard_it_meets() {
    let state = world();
    let told = |handle: &str, reason: &str| {
        prepare_archive(&state, &archive(handle, reason), at()).map(|events| events.len())
    };
    // 1. The spelling is judged before the reason (both are at fault here).
    assert!(matches!(
        told("session:alpha", ""),
        Err(MemoryError::InvalidSubject(_))
    ));
    // 1. The reason is judged before the thing is looked up (both are at fault here).
    assert!(matches!(
        told("person:maggie", ""),
        Err(MemoryError::InvalidEntity(_))
    ));
    // A spelling that names no kind this process knows is left to the lookup.
    assert!(matches!(
        told("not a handle", "why"),
        Err(MemoryError::UnknownEntity { .. })
    ));
    // 2. A name nothing holds.
    assert!(matches!(
        told("person:maggie", "why"),
        Err(MemoryError::UnknownEntity { attempted: name, nearest: _ }) if name == "person:maggie"
    ));
    // 2. A record the build supplies has no row to archive.
    assert!(told("view:loops", "why").says_no("SuppliedHandle", &["view:loops"]));
    // 2. A thing folded into another names where it went.
    assert!(told("person:lisa", "why").says_no("AlreadyMerged", &["person:lisa", "person:homer"]));
    // 3. A second archive is refused, and keeps the first reason.
    let again = prepare_archive(&archived_world(), &archive("person:marge", "why"), at());
    assert!(again.says_no("AlreadyArchived", &["person:marge"]));
}

#[test]
fn a_restore_is_refused_by_the_first_guard_it_meets() {
    let state = world();
    assert!(matches!(
        prepare_restore(&state, "session:alpha", &bot()),
        Err(MemoryError::InvalidSubject(_))
    ));
    assert!(
        prepare_restore(&state, "view:loops", &bot()).says_no("SuppliedHandle", &["view:loops"])
    );
    assert!(matches!(
        prepare_restore(&state, "person:maggie", &bot()),
        Err(MemoryError::UnknownEntity { attempted: name, nearest: _ }) if name == "person:maggie"
    ));
    assert!(
        prepare_restore(&state, "person:lisa", &bot()).says_no("AlreadyMerged", &["person:homer"])
    );
    assert!(
        prepare_restore(&state, "person:marge", &bot()).says_no("NotArchived", &["person:marge"])
    );
}

/// A restore at a record the build supplies is decided over the State alone: it
/// answers the caller's `SuppliedHandle` error and carries no event to write.
#[test]
fn a_restore_at_a_supplied_handle_is_refused_and_writes_nothing() {
    let refusal = prepare_restore(&world(), "view:loops", &bot())
        .map(|(events, _)| events)
        .expect_err("a supplied record has no row to restore");
    assert!(refusal.says_no("SuppliedHandle", &["view:loops"]));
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
        prepare_restore(&archived_world(), "person:marge", &bot()).expect("a restore is admitted");
    assert_eq!(
        cleared,
        Archived {
            reason: "moved away".into(),
            at: at()
        }
    );
    let [ClaimEvent::ObjectRevised { object: key, body }] = restored.as_slice() else {
        panic!("a restore is one revision of the object: {restored:?}");
    };
    assert_eq!(key, &object("k-marge"));
    assert_eq!(body, &unarchived);
}

/// `world()`, and `person:marge` numbers a member, `thing:alpha`, 7.
fn numbered_world() -> State {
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
    numbered
}

/// A handle a thing no longer wears names nothing to these writes, and a number
/// a member holds names the member.
#[test]
fn a_former_handle_is_refused_and_a_held_number_names_its_member() {
    assert!(matches!(
        prepare_archive(&world(), &archive("person:milhouse", "why"), at()),
        Err(MemoryError::UnknownEntity { attempted: name, nearest: _ }) if name == "person:milhouse"
    ));
    // The control: the handle the same thing wears now is written, so the refusal above is
    // about the spelling and not about the thing.
    let by_current = prepare_archive(&world(), &archive("person:bart", "why"), at())
        .expect("the handle a thing wears now names it");
    assert!(matches!(
        by_current.as_slice(),
        [ClaimEvent::ObjectRevised { object: key, .. }] if key == &object("k-bart")
    ));

    let numbered = numbered_world();
    let by_number = prepare_archive(&numbered, &archive("person:marge/7", "why"), at())
        .expect("a number a member holds names the member");
    assert!(matches!(
        by_number.as_slice(),
        [ClaimEvent::ObjectRevised { object: key, .. }] if key == &object("k-seat")
    ));
    assert!(matches!(
        prepare_archive(&numbered, &archive("person:marge/8", "why"), at()),
        Err(MemoryError::UnknownEntity { attempted: name, nearest: _ }) if name == "person:marge/8"
    ));
}

fn prose(handle: &str, words: &str) -> ProseRequest {
    ProseRequest {
        handle: handle.into(),
        prose: words.into(),
        actor: bot(),
    }
}

/// The refusal of each guard of a replacement of prose, in the order the rule
/// keeps: the words before the lookup, then the thing.
#[test]
fn a_replacement_of_prose_is_refused_by_the_first_guard_it_meets() {
    let state = world();
    assert!(matches!(
        prepare_set_prose(&state, &prose("session:alpha", "words")),
        Err(MemoryError::InvalidSubject(_))
    ));
    // The words are judged before the thing is looked up.
    assert!(matches!(
        prepare_set_prose(&state, &prose("person:maggie", "   ")),
        Err(MemoryError::InvalidEntity(_))
    ));
    assert!(matches!(
        prepare_set_prose(&state, &prose("person:maggie", "words")),
        Err(MemoryError::UnknownEntity { attempted: name, nearest: _ }) if name == "person:maggie"
    ));
    // A record the build supplies holds the operator's page on its supply identity
    // (rule 508), where the build's own page sits above it.
    let (events, _) = prepare_set_prose(&state, &prose("view:loops", "words"))
        .expect("a supplied record takes a page");
    assert!(matches!(
        events.as_slice(),
        [ClaimEvent::ObjectRevised { object, .. }] if object.0 == "supplied/view:loops"
    ));
    assert!(
        prepare_set_prose(&state, &prose("person:lisa", "words"))
            .says_no("AlreadyMerged", &["person:homer"])
    );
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
    build_entity_patch().with_name(Some(name.into()))
}

/// The refusal of each guard of an edit of labels, in the order the rule keeps:
/// the spelling, the thing (a supplied record is a name nothing stored holds), the
/// write guard, then the patch itself.
#[test]
fn an_edit_of_labels_is_refused_by_the_first_guard_it_meets() {
    let state = world();
    let edit = |handle: &str, patch: &crate::memory::EntityPatch| {
        prepare_update_entity(&state, handle, patch, &bot()).map(|(events, _)| events)
    };
    assert!(matches!(
        edit("session:alpha", &rename_to("Alpha")),
        Err(MemoryError::InvalidSubject(_))
    ));
    assert!(matches!(
        edit("person:maggie", &rename_to("Maggie")),
        Err(MemoryError::UnknownEntity { attempted: name, nearest: _ }) if name == "person:maggie"
    ));
    assert!(matches!(
        edit("view:loops", &rename_to("Loops")),
        Err(MemoryError::UnknownEntity { attempted: name, nearest: _ }) if name == "view:loops"
    ));
    assert!(edit("person:lisa", &rename_to("Lisa")).says_no("AlreadyMerged", &["person:homer"]));
    // The write guard is asked before the patch is validated: a name that collides
    // with another thing's is blocked even though the same patch carries a crm
    // that is no reference.
    let colliding_and_malformed = build_entity_patch()
        .with_name(Some("Homer".into()))
        .with_crm(Some("a b".into()));
    assert!(matches!(
        edit("person:marge", &colliding_and_malformed),
        Err(MemoryError::Blocked { attempted, .. }) if attempted.as_str() == "person:marge"
    ));
    // A label that collides with nothing and is too long is the patch's fault.
    assert!(matches!(
        edit("person:marge", &rename_to(&"Q".repeat(201))),
        Err(MemoryError::InvalidEntity(_))
    ));
}

/// An edit rewrites only the labels it names, and hands back the thing as it
/// stands after.
#[test]
fn an_edit_of_labels_rewrites_only_what_it_names() {
    let state = world();
    let patch = build_entity_patch()
        .with_name(Some("  Marjorie  ".into()))
        .with_crm(Some("card:1".into()));
    let (events, entity) = prepare_update_entity(&state, "person:marge", &patch, &bot())
        .expect("the edit is admitted");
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
        Err(MemoryError::UnknownEntity { .. })
    ));
}

/// **A miss on a number a collection numbers offers the numbers it holds**, as the
/// State's own miss does, and not the near names of the listing.
#[test]
fn a_miss_on_a_held_number_offers_the_numbers_the_collection_holds() {
    let numbered = numbered_world();
    let Err(MemoryError::UnknownEntity {
        attempted: asked,
        nearest: offered,
    }) = prepare_archive(&numbered, &archive("person:marge/8", "why"), at())
    else {
        panic!("a number nobody holds is a miss");
    };
    assert_eq!(asked, "person:marge/8");
    assert!(
        offered
            .iter()
            .any(|near| near.handle.as_str() == "person:marge/7"),
        "the number the collection holds is offered: {offered:?}"
    );
}

fn new_entity(handle: &str, name: &str) -> crate::memory::NewEntity {
    crate::memory::NewEntity::new(crate::memory::EntityId(handle.into()), name, "a test")
}

/// **Each row of a creation meets a distinct guard**, in the order the rule keeps:
/// the new thing's own fields, the write guard over its labels, then its parent.
#[test]
fn a_creation_is_refused_by_the_first_guard_it_meets() {
    let state = world();
    let key = object("k-new");
    let told = |new: &crate::memory::NewEntity| {
        prepare_add_entity(&state, new, &key).map(|(events, _)| events.len())
    };
    // 1. The fields are judged before the labels are screened: the name is empty
    // and also collides with nothing, and a rhythm names no parent.
    assert!(matches!(
        told(&new_entity("person:nelson", "")),
        Err(MemoryError::InvalidEntity(_))
    ));
    assert!(matches!(
        told(&new_entity("rhythm:beta", "Chores")),
        Err(MemoryError::InvalidEntity(_))
    ));
    // 1. A handle no verb may write.
    assert!(matches!(
        told(&new_entity("session:alpha", "Alpha")),
        Err(MemoryError::InvalidSubject(_))
    ));
    // 2. An exact handle is a block that nothing lifts, even with a parent that
    // does not exist (the labels are screened before the parent is asked).
    let mut taken = new_entity("person:marge", "Margie");
    taken.parent = Some(crate::memory::EntityId("person:maggie".into()));
    assert!(matches!(
        told(&taken),
        Err(MemoryError::Blocked { attempted, .. }) if attempted.as_str() == "person:marge"
    ));
    // 2. A name another thing wears is a block naming it.
    assert!(matches!(
        told(&new_entity("person:nelson", "Homer")),
        Err(MemoryError::Blocked { attempted, .. }) if attempted.as_str() == "person:nelson"
    ));
    // 3. A parent nothing holds is a block naming the parent.
    let mut orphan = new_entity("person:nelson", "Nelson");
    orphan.parent = Some(crate::memory::EntityId("person:maggie".into()));
    assert!(matches!(
        told(&orphan),
        Err(MemoryError::Blocked { attempted, .. }) if attempted.as_str() == "person:maggie"
    ));
}

/// A creation writes the object and binds the handle, files it under the parent's
/// identity, and hands back the thing as it stands.
#[test]
fn a_creation_writes_the_object_and_binds_its_handle() {
    let state = world();
    let mut new = new_entity("person:nelson", "  Nelson  ");
    new.parent = Some(crate::memory::EntityId("person:marge".into()));
    new.crm = Some(" card:3 ".into());
    let (events, entity) =
        prepare_add_entity(&state, &new, &object("k-new")).expect("the creation is admitted");
    assert_eq!(entity.name, "Nelson");
    assert_eq!(entity.badge.as_deref(), Some("k-new"));
    assert_eq!(
        entity.parent.as_ref().map(|p| p.as_str()),
        Some("person:marge")
    );
    let [
        ClaimEvent::ObjectCreated { object: key, body },
        ClaimEvent::AddressBound {
            object: bound,
            address,
        },
    ] = events.as_slice()
    else {
        panic!("a creation is the object and its handle: {events:?}");
    };
    assert_eq!((key, bound), (&object("k-new"), &object("k-new")));
    assert_eq!(address, "person:nelson");
    assert_eq!(body.parent, Some(object("k-marge")));
    assert_eq!(body.metadata["badge"], "k-new");
    assert_eq!(body.metadata["crm"], "card:3");
    assert!(!body.archived);
}

/// The token a block would hand back.
fn token_of(refusal: MemoryError) -> String {
    let MemoryError::Blocked {
        attempted,
        candidates,
    } = refusal
    else {
        panic!("a block: {refusal:?}");
    };
    crate::memory::guard::override_token(&attempted, &candidates)
}

/// **A refusal on the name alone is lifted by its token with a reason, and by
/// neither alone**, on a creation and on a relabel. A blank reason is none.
#[test]
fn a_name_alone_block_needs_its_token_and_a_reason_at_both_writes() {
    let mut state = world();
    for event in [
        ClaimEvent::ObjectCreated {
            object: object("k-spot"),
            body: body("place", "Leftorium"),
        },
        ClaimEvent::AddressBound {
            object: object("k-spot"),
            address: "place:leftorium".into(),
        },
    ] {
        apply(&mut state, &event);
    }
    let create = |token: Option<String>, reason: Option<&str>| {
        let mut new = new_entity("document:homer", "Homer");
        new.override_token = token;
        new.override_reason = reason.map(str::to_string);
        prepare_add_entity(&state, &new, &object("k-new")).map(|(events, _)| events.len())
    };
    let relabel = |token: Option<String>, reason: Option<&str>| {
        let patch = rename_to("Homer")
            .with_override_token(token)
            .with_override_reason(reason.map(str::to_string));
        prepare_update_entity(&state, "place:leftorium", &patch, &bot())
            .map(|(events, _)| events.len())
    };
    type Write<'a> = &'a dyn Fn(Option<String>, Option<&str>) -> Result<usize, MemoryError>;
    for write in [&create as Write, &relabel as Write] {
        let token = token_of(write(None, None).expect_err("the name is another kind's"));
        for (sent, reason) in [
            (Some(token.clone()), None),
            (Some(token.clone()), Some("")),
            (Some(token.clone()), Some("  ")),
            (None, Some("not that person")),
        ] {
            assert!(
                matches!(write(sent, reason), Err(MemoryError::Blocked { .. })),
                "the reason {reason:?} beside that token does not lift the block"
            );
        }
        write(Some(token), Some("not that person")).expect("both lift it");
    }
}

/// **A colliding name or alias is lifted by its own token** and by no other.
#[test]
fn a_colliding_label_is_lifted_by_its_own_token_alone() {
    let state = world();
    let name = rename_to("Homer");
    let alias = build_entity_patch().with_aliases(Some(vec!["Homer".into()]));
    for patch in [name, alias] {
        let edit = |token: Option<String>| {
            let patch = patch.clone().with_override_token(token);
            prepare_update_entity(&state, "person:marge", &patch, &bot()).map(|(_, entity)| entity)
        };
        let token = token_of(edit(None).expect_err("Homer is worn"));
        assert!(matches!(
            edit(Some("0000000000000000".into())),
            Err(MemoryError::Blocked { .. })
        ));
        let entity = edit(Some(token)).expect("its own token lifts it");
        assert!(entity.name == "Homer" || entity.aliases == ["Homer"]);
        assert_eq!(entity.id.as_str(), "person:marge");
    }
}

/// A patch of the source alone applies it and keeps the name, and a miss on a
/// near handle names the thing it nearly is.
#[test]
fn a_source_patch_keeps_the_name_and_a_near_miss_is_named() {
    let state = world();
    let patch = build_entity_patch().with_source(Some("crm-card".into()));
    let (_, entity) = prepare_update_entity(&state, "person:marge", &patch, &bot())
        .expect("a source edit is admitted");
    assert_eq!(
        (entity.source.as_str(), entity.name.as_str()),
        ("crm-card", "Marge")
    );
    let Err(MemoryError::UnknownEntity {
        attempted: _,
        nearest,
    }) = prepare_update_entity(&state, "bot:marge", &patch, &bot())
    else {
        panic!("an unknown handle is a miss");
    };
    assert!(
        nearest
            .iter()
            .any(|near| near.handle.as_str() == "person:marge"),
        "{nearest:?}"
    );
}

/// **A creation under a parent that is no handle is refused as a bad subject,
/// and nothing may be its own parent.** The self-parent block is not lifted by
/// its own token.
#[test]
fn a_creation_is_refused_for_a_parent_that_is_no_handle_or_is_itself() {
    let state = world();
    let create = |parent: &str, token: Option<String>| {
        let mut new = new_entity("person:nelson", "Nelson");
        new.parent = Some(EntityId(parent.into()));
        new.override_token = token;
        prepare_add_entity(&state, &new, &object("k-new")).map(|(events, _)| events.len())
    };
    for parent in ["Some Project", "person:", "notakind:atlas", "person:Alpha"] {
        assert!(
            matches!(create(parent, None), Err(MemoryError::InvalidSubject(_))),
            "{parent}"
        );
    }
    let refused = create("person:nelson", None).expect_err("its own parent");
    assert!(
        matches!(
            &refused,
            MemoryError::Blocked { candidates, .. }
                if candidates
                    .iter()
                    .any(|c| c.reason == crate::memory::guard::MatchReason::SelfParent)
        ),
        "{refused:?}"
    );
    assert!(matches!(
        create("person:nelson", Some(token_of(refused))),
        Err(MemoryError::Blocked { .. })
    ));
}

/// **An edit of labels and a new page both keep the thing under its parent**,
/// and the newest page replaces the one before it whole.
#[test]
fn a_rewrite_of_a_child_keeps_its_parent_and_a_new_page_replaces_the_old() {
    let mut state = numbered_world();
    let (edited, _) = prepare_update_entity(&state, "thing:alpha", &rename_to("Stool"), &bot())
        .expect("an uncontested rename is admitted");
    let [ClaimEvent::ObjectRevised { body, .. }] = edited.as_slice() else {
        panic!("an edit is one revision: {edited:?}");
    };
    assert_eq!(body.parent, Some(object("k-marge")));
    for event in &edited {
        apply(&mut state, event);
    }
    for words in ["The first page, with a ledger.", "The second page."] {
        let (events, stored) =
            prepare_set_prose(&state, &prose("thing:alpha", words)).expect("a page is admitted");
        let [ClaimEvent::ObjectRevised { body, .. }] = events.as_slice() else {
            panic!("a page is one revision: {events:?}");
        };
        assert_eq!(body.parent, Some(object("k-marge")));
        assert_eq!(body.metadata["prose"], words);
        assert_eq!(stored, words);
        for event in &events {
            apply(&mut state, event);
        }
    }
}

/// **A page that carries the facts header as a line of its own is refused**, and
/// a sentence that only mentions facts is prose.
#[test]
fn a_page_with_the_facts_header_is_refused_and_a_mention_of_facts_is_not() {
    let state = world();
    let header = crate::memory::FACTS_HEADER;
    for forged in [
        format!("a charter\n\n{header}\n\n| id | subject |"),
        header.to_string(),
        format!("   {header}   "),
    ] {
        assert!(
            matches!(
                prepare_set_prose(&state, &prose("person:marge", &forged)),
                Err(MemoryError::InvalidEntity(_))
            ),
            "{forged:?}"
        );
    }
    let mentioning = "the facts table is at the bottom of this page";
    let (_, stored) =
        prepare_set_prose(&state, &prose("person:marge", mentioning)).expect("a mention is prose");
    assert_eq!(stored, mentioning);
}

/// `person:marge` bound to the app `alpha`, archived or not.
fn bound_world(archived: bool) -> State {
    let mut state = world();
    let mut held = body("person", "Marge");
    held.bound_to = Some(app("alpha"));
    held.archived = archived;
    apply(
        &mut state,
        &ClaimEvent::ObjectRevised {
            object: object("k-marge"),
            body: held,
        },
    );
    state
}

fn owned_by_alpha() -> MemoryError {
    super::app_owned(&EntityId("person:marge".into()), &app("alpha"))
}

/// **A bound object is written by its app alone, on every path that changes the
/// object**: a bot and another app are refused, the app is admitted, and what the
/// app writes keeps the binding. **Paired** with the same writes on an object bound
/// to nobody, which every earlier case runs.
#[test]
fn a_bound_object_is_archived_restored_edited_and_paged_by_its_app_alone() {
    let others = [bot(), Actor::App(app("beta"))];
    let alpha = Actor::App(app("alpha"));
    let bound = bound_world(false);
    let archived = bound_world(true);
    let patch = build_entity_patch().with_name(Some("Marjorie".into()));
    for other in &others {
        let request = ArchiveRequest {
            actor: other.clone(),
            ..archive("person:marge", "moved away")
        };
        assert_eq!(
            prepare_archive(&bound, &request, at()),
            Err(owned_by_alpha()),
            "archive by {other:?}"
        );
        assert_eq!(
            prepare_restore(&archived, "person:marge", other).map(|(events, _)| events),
            Err(owned_by_alpha()),
            "restore by {other:?}"
        );
        assert_eq!(
            prepare_set_prose(
                &bound,
                &ProseRequest {
                    actor: other.clone(),
                    ..prose("person:marge", "a page")
                }
            )
            .map(|(events, _)| events),
            Err(owned_by_alpha()),
            "prose by {other:?}"
        );
        assert_eq!(
            prepare_update_entity(&bound, "person:marge", &patch, other).map(|(events, _)| events),
            Err(owned_by_alpha()),
            "edit by {other:?}"
        );
    }
    let bound_after = |events: &[ClaimEvent]| {
        matches!(
            events,
            [ClaimEvent::ObjectRevised { object: key, body }]
                if key == &object("k-marge") && body.bound_to == Some(app("alpha"))
        )
    };
    let archived_events = prepare_archive(
        &bound,
        &ArchiveRequest {
            actor: alpha.clone(),
            ..archive("person:marge", "moved away")
        },
        at(),
    )
    .expect("the app archives its own object");
    assert!(bound_after(&archived_events), "{archived_events:?}");
    let (restored, _) = prepare_restore(&archived, "person:marge", &alpha)
        .expect("the app restores its own object");
    assert!(bound_after(&restored), "{restored:?}");
    let (paged, _) = prepare_set_prose(
        &bound,
        &ProseRequest {
            actor: alpha.clone(),
            ..prose("person:marge", "a page")
        },
    )
    .expect("the app writes the page of its own object");
    assert!(bound_after(&paged), "{paged:?}");
    let (edited, _) = prepare_update_entity(&bound, "person:marge", &patch, &alpha)
        .expect("the app edits its own object");
    assert!(bound_after(&edited), "{edited:?}");
}

/// **The ownership row sits before the state the write needs**: a bot told to
/// restore a bound object that is not archived is told whose it is, not that
/// there is nothing to restore.
#[test]
fn a_bound_object_tells_whose_it_is_before_what_state_it_is_in() {
    assert_eq!(
        prepare_restore(&bound_world(false), "person:marge", &bot()).map(|(events, _)| events),
        Err(owned_by_alpha())
    );
    // The control: the same object, asked by the app that owns it, is refused for its state,
    // so the state refusal exists to be sat behind the ownership one.
    assert!(
        prepare_restore(
            &bound_world(false),
            "person:marge",
            &Actor::App(app("alpha"))
        )
        .map(|(events, _)| events)
        .says_no("NotArchived", &["person:marge"])
    );
}

/// **A bot that comes back is not weighed.** A start is weighed when a write makes it bigger, and a
/// restore puts back what was there, however heavy the start is by now. A new name is weighed.
#[test]
fn a_restore_is_never_refused_for_the_weight_of_a_start() {
    use crate::log::projection::{FamilyView, State as Projection};
    let mut state = world();
    let marge = object("k-bot");
    let made = [
        ClaimEvent::ObjectCreated {
            object: marge.clone(),
            body: body("bot", "Marge"),
        },
        ClaimEvent::AddressBound {
            object: marge.clone(),
            address: "bot:marge".into(),
        },
    ];
    made.iter().for_each(|event| apply(&mut state, event));
    // A bot may put itself away and bring itself back; homer is not above it on the chart.
    let itself = Actor::Bot(EntityId("bot:marge".into()));
    let request = ArchiveRequest {
        actor: itself.clone(),
        ..archive("bot:marge", "she rests")
    };
    let away = prepare_archive(&state, &request, at());
    let away = away.expect("an archive is admitted");
    away.iter().for_each(|event| apply(&mut state, event));

    let (back, _) = prepare_restore(&state, "bot:marge", &itself).expect("a restore is admitted");
    let image = Projection {
        claims: state.clone(),
        ..Default::default()
    };
    let weighed = |events: &[ClaimEvent]| {
        let live = |event: &ClaimEvent| super::super::import::live(event.clone(), at(), None);
        let events: Vec<_> = events.iter().map(live).collect();
        let (marge, before) = (marge.clone(), state.clone());
        let heavier = move |view: FamilyView<'_>, _: &EntityId| {
            let grown = view.claims.object(&marge)? != before.object(&marge)?;
            Some(super::super::BootSize {
                total: crate::text::BOOT_ANSWER.budget + usize::from(grown),
                parts: Vec::new(),
            })
        };
        let view = image.family_view(crate::log::Position(0));
        super::super::refuses_boot(view, &events, at(), &heavier)
    };
    assert!(weighed(&back).is_none());
    let renamed: Vec<_> = (back.into_iter())
        .map(|event| match event {
            ClaimEvent::ObjectRevised { object, mut body } => {
                body.name = "Marjorie".into();
                ClaimEvent::ObjectRevised { object, body }
            }
            other => other,
        })
        .collect();
    let refused = weighed(&renamed).expect("a longer name is weighed");
    assert!(refused.says_no("BootTooHeavy", &["bot:marge"]), "{refused}");
}
