use super::super::super::tests::{
    apply, archived, body, claim, created, day, declare_shipped_kinds, object, replay, write,
};
use super::super::super::{ClaimEvent, KindId, State};
use super::{RenameRequest, prepare_rename};
use crate::memory::types::DeclaredType;
use crate::memory::{EntityId, MemoryError, marked_stored_handle};

fn mailbox(owner: &str) -> crate::mailbox::Mailbox {
    let owner = id(owner);
    crate::mailbox::Mailbox {
        name: crate::mailbox::MailboxName::named_for(&owner),
        owner,
        counts: Default::default(),
        quarantined: Vec::new(),
    }
}

fn heavy_boot() -> super::super::BootFloor {
    super::super::BootFloor {
        after: crate::text::BOOT_ANSWER.budget + 1,
        before: 1,
        parts: vec![("rules".into(), crate::text::BOOT_ANSWER.budget + 1)],
        stamp_margin: 0,
    }
}

fn refused_with_boot(state: &State, request: &RenameRequest) -> MemoryError {
    let events = match prepare_rename(state, &state.declared_types(), request) {
        Ok(events) => events,
        Err(error) => return error,
    };
    let floor = heavy_boot();
    let to = request.to.clone();
    let measure = move |_: crate::log::projection::FamilyView<'_>, bot: &EntityId| {
        Some(super::super::BootSize {
            total: if bot == &to {
                floor.after
            } else {
                floor.before
            },
            parts: floor.parts.clone(),
        })
    };
    let at = jiff::Timestamp::UNIX_EPOCH;
    let image = crate::log::projection::State {
        claims: state.clone(),
        ..Default::default()
    };
    let events: Vec<_> = events
        .into_iter()
        .map(|event| crate::log::claims::import::live(event, at, None))
        .collect();
    super::super::refuses_boot(
        image.family_view(crate::log::Position(0)),
        &events,
        at,
        &measure,
    )
    .expect("the rename is refused")
}

#[test]
fn role_ownership_precedes_the_destination_voucher_refusal() {
    let mut state = world();
    for event in thing("k-beta", "bot:beta", "Beta") {
        apply(&mut state, &event);
    }
    for event in thing("k-alpha", "bot:alpha", "Alpha") {
        apply(&mut state, &event);
    }
    let mut role = body("role", "Alpha");
    role.parent = Some(object("k-alpha"));
    apply(
        &mut state,
        &ClaimEvent::ObjectCreated {
            object: object("k-role"),
            body: role,
        },
    );
    apply(
        &mut state,
        &ClaimEvent::AddressBound {
            object: object("k-role"),
            address: "role:alpha".into(),
        },
    );
    let mut request = rename("role:alpha", "voucher:beta");
    request.inputs.caller = Some(id("bot:beta"));
    assert_eq!(
        refused(&state, &request),
        MemoryError::HandleDeclined {
            role: id("role:alpha"),
            act: "rename or retype it".to_string(),
            allowed: vec![id("bot:alpha")],
        }
    );
    request.inputs.caller = Some(id("bot:alpha"));
    assert_eq!(
        refused(&state, &request),
        MemoryError::VoucherIssued {
            subject: "voucher:beta".into()
        }
    );
    apply(
        &mut state,
        &created("r-manager", claim("f1", "k-alpha", "reports to beta", 1)),
    );
    for (ordinal, manager) in [
        (1, "k-beta".to_string()),
        (2, marked_stored_handle("k-beta")),
    ] {
        apply(
            &mut state,
            &write(
                "r-manager",
                "k-alpha",
                crate::memory::REPORTS_TO,
                ordinal,
                &manager,
            ),
        );
        request.inputs.caller = Some(id("bot:beta"));
        assert_eq!(
            refused(&state, &request),
            MemoryError::VoucherIssued {
                subject: "voucher:beta".into()
            }
        );
    }
}

#[test]
fn operator_identity_precedes_mailbox_privacy() {
    let mut state = world();
    for event in thing("k-instance", crate::memory::INSTANCE_RECORD, "Instance") {
        apply(&mut state, &event);
    }
    apply(
        &mut state,
        &created("r-instance", claim("f1", "k-instance", "operator", 1)),
    );
    apply(
        &mut state,
        &write(
            "r-instance",
            "k-instance",
            crate::memory::OPERATOR,
            1,
            &marked_stored_handle("k-homer"),
        ),
    );
    let mut request = rename("person:homer", "bot:alpha");
    request.inputs.mailboxes = Some(Ok(vec![mailbox("person:homer")]));
    assert_eq!(
        refused(&state, &request),
        MemoryError::RenameWouldUnseatTheOperator {
            from: id("person:homer"),
            to: id("bot:alpha"),
        }
    );
}

#[test]
fn mailbox_privacy_precedes_collision() {
    let mut state = world();
    for event in thing("k-alpha", "bot:alpha", "Alpha") {
        apply(&mut state, &event);
    }
    let mut request = rename("person:homer", "bot:alpha");
    request.inputs.mailboxes = Some(Ok(vec![mailbox("person:homer"), mailbox("bot:alpha")]));
    assert_eq!(
        refused(&state, &request),
        MemoryError::MailboxRenameWouldChangeWhoMayRead {
            from: id("person:homer"),
            to: id("bot:alpha"),
        }
    );
}

#[test]
fn mailbox_collision_precedes_boot_size() {
    let mut state = world();
    for event in thing("k-beta", "bot:beta", "Beta") {
        apply(&mut state, &event);
    }
    for event in thing("k-alpha", "bot:alpha", "Alpha") {
        apply(&mut state, &event);
    }
    let mut request = rename("bot:alpha", "bot:beta");
    request.inputs.mailboxes = Some(Ok(vec![mailbox("bot:alpha"), mailbox("bot:beta")]));
    assert_eq!(
        refused_with_boot(&state, &request),
        MemoryError::MailboxRenameWouldCollide {
            from: id("bot:alpha"),
            to: id("bot:beta"),
            name: "beta".into(),
            owner: id("bot:beta"),
        }
    );
}

#[test]
fn mailbox_read_failure_precedes_boot_size() {
    let mut state = world();
    for event in thing("k-alpha", "bot:alpha", "Alpha") {
        apply(&mut state, &event);
    }
    let error = crate::mailbox::MailboxError::Store("offline".into());
    let mut request = rename("bot:alpha", "bot:beta");
    request.inputs.mailboxes = Some(Err(error.clone()));
    assert_eq!(
        refused_with_boot(&state, &request),
        MemoryError::MailboxRead(Box::new(error))
    );
    assert!(state.resolve("bot:alpha").is_some());
    assert!(state.resolve("bot:beta").is_none());
}

#[test]
fn growing_the_boot_past_its_ceiling_is_refused_before_any_write() {
    let mut state = world();
    for event in thing("k-alpha", "bot:alpha", "Alpha") {
        apply(&mut state, &event);
    }
    let request = rename("bot:alpha", "bot:beta");
    assert!(
        matches!(refused_with_boot(&state, &request), MemoryError::BootTooHeavy { subject, .. } if subject == "bot:beta")
    );
    assert!(state.resolve("bot:alpha").is_some());
    assert!(state.resolve("bot:beta").is_none());
}

fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

/// A thing filed under a permanent key, answering to `handle`.
fn thing(key: &str, handle: &str, name: &str) -> Vec<ClaimEvent> {
    let kind = handle.split_once(':').map_or("thing", |(kind, _)| kind);
    let mut held = body(kind, name);
    held.metadata.insert("badge".into(), key.into());
    vec![
        ClaimEvent::ObjectCreated {
            object: object(key),
            body: held,
        },
        ClaimEvent::AddressBound {
            object: object(key),
            address: handle.to_string(),
        },
    ]
}

fn world() -> State {
    let mut state = replay(
        &[
            thing("k-homer", "person:homer", "Homer"),
            thing("k-lisa", "person:lisa", "Lisa"),
        ]
        .concat(),
    );
    declare_shipped_kinds(&mut state);
    state
}

fn rename(from: &str, to: &str) -> RenameRequest {
    RenameRequest {
        inputs: super::RenameInputs::default(),
        from: id(from),
        to: id(to),
        parent: None,
        day: day(9),
        token: None,
        reason: None,
    }
}

/// `person:homer` bound to the app `alpha`.
fn bound_world() -> State {
    let mut state = world();
    let mut held = body("person", "Homer");
    held.metadata.insert("badge".into(), "k-homer".into());
    held.bound_to = Some(crate::app::AppId::parse("alpha").expect("a valid app name"));
    apply(
        &mut state,
        &ClaimEvent::ObjectRevised {
            object: object("k-homer"),
            body: held,
        },
    );
    state
}

/// **A bound object is not retyped out of its kind**, and is renamed within it as
/// any other is. **Paired**: the same retype of an object bound to nobody lands.
#[test]
fn a_bound_object_is_renamed_within_its_kind_and_never_out_of_it() {
    let retype = rename("person:homer", "bot:homer");
    assert!(
        prepare_rename(&world(), &[], &retype).is_ok(),
        "the retype of an object bound to nobody lands"
    );
    let bound = bound_world();
    assert!(
        matches!(
            refused(&bound, &retype),
            MemoryError::InvalidEntity(ref words) if words.contains("alpha")
        ),
        "{:?}",
        refused(&bound, &retype)
    );
    assert!(
        prepare_rename(&bound, &[], &rename("person:homer", "person:marge")).is_ok(),
        "a rename within the kind lands"
    );
}

fn refused(state: &State, request: &RenameRequest) -> MemoryError {
    match prepare_rename(state, &[], request) {
        Err(error) => error,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn numbered_source_world(member: &str, name: &str) -> State {
    let mut state = world();
    for event in thing("k-alpha", "bot:alpha", "Alpha")
        .into_iter()
        .chain(thing("k-beta", "bot:beta", "Beta"))
    {
        apply(&mut state, &event);
    }
    for mut event in thing("k-member", member, name) {
        if let ClaimEvent::ObjectCreated { body, .. } = &mut event {
            body.parent = Some(object("k-alpha"));
        }
        apply(&mut state, &event);
    }
    for (record, subject, key, value) in [
        ("r-numbers", "k-alpha", "numbers_by", "number"),
        ("r-number", "k-member", "number", "2"),
    ] {
        apply(
            &mut state,
            &created(record, claim("f1", subject, "number", 1)),
        );
        apply(&mut state, &write(record, subject, key, 1, value));
    }
    state
}

#[test]
fn a_numbered_source_retires_the_current_member_handle_after_the_collection_moves() {
    let mut state = numbered_source_world("person:bart", "Bart");
    for request in [
        rename("person:bart", "person:ralph"),
        rename("bot:alpha", "bot:sigma"),
    ] {
        for event in prepare_rename(&state, &[], &request).unwrap() {
            apply(&mut state, &event);
        }
    }
    assert_eq!(
        state.member_numbered(&id("bot:alpha/2")),
        Some(&object("k-member"))
    );
    let events = prepare_rename(&state, &[], &rename("bot:alpha/2", "person:nelson"))
        .expect("the number still names its member through the collection's former handle");
    assert!(matches!(
        &events[1],
        ClaimEvent::AddressRetired { object: member, address, .. }
            if member == &object("k-member") && address == "person:ralph"
    ));
    for event in events {
        apply(&mut state, &event);
    }
    assert_eq!(state.resolve("person:nelson"), Some(&object("k-member")));
    assert_eq!(
        state.canonical_handle("person:ralph"),
        Some(id("person:nelson"))
    );
    assert!(state.address_object("bot:alpha/2").is_none());
}

#[test]
fn a_numbered_source_faces_its_members_role_ownership_guard() {
    let state = numbered_source_world("role:gamma", "Gamma");
    assert_eq!(
        state.member_numbered(&id("bot:alpha/2")),
        Some(&object("k-member"))
    );
    let mut request = rename("bot:alpha/2", "role:delta");
    request.inputs.caller = Some(id("bot:beta"));
    let expected = MemoryError::HandleDeclined {
        role: id("role:gamma"),
        act: "rename or retype it".to_string(),
        allowed: vec![id("bot:alpha")],
    };
    assert_eq!(request.check_context(&state, &[]), Err(expected.clone()));
    assert_eq!(refused(&state, &request), expected);
}

#[test]
fn a_member_can_move_out_after_its_number_is_taken_back() {
    let mut state = numbered_source_world("person:bart", "Bart");
    apply(&mut state, &archived("r-number", "f1", "k-member"));
    assert!(
        !state
            .fields(&object("k-member"), &[])
            .contains_key("number")
    );
    assert!(state.number_issued(&object("k-alpha"), "number", 2));
    let request = RenameRequest {
        parent: Some(id("person:homer")),
        ..rename("person:bart", "person:bart")
    };
    let events = prepare_rename(&state, &[], &request).expect("only a withdrawn number remains");
    for event in events {
        apply(&mut state, &event);
    }
    assert_eq!(
        state.object(&object("k-member")).unwrap().parent,
        state.resolve("person:homer").cloned()
    );
    assert!(state.number_issued(&object("k-alpha"), "number", 2));
}

#[test]
fn a_numbered_parent_moves_the_thing_under_the_member() {
    let mut state = numbered_source_world("person:bart", "Bart");
    let request = RenameRequest {
        parent: Some(id("bot:alpha/2")),
        ..rename("person:homer", "person:homer")
    };
    assert_eq!(
        state.member_numbered(request.parent.as_ref().unwrap()),
        Some(&object("k-member"))
    );
    let events =
        prepare_rename(&state, &[], &request).expect("the numbered parent admits the move");
    for event in events {
        apply(&mut state, &event);
    }
    assert_eq!(
        state.entity(&id("person:homer")).unwrap().parent,
        Some(id("person:bart"))
    );
}

fn shapes(events: &[ClaimEvent]) -> Vec<&'static str> {
    events
        .iter()
        .map(|event| match event {
            ClaimEvent::ObjectRevised { .. } => "revised",
            ClaimEvent::AddressRetired { .. } => "retired",
            ClaimEvent::AddressBound { .. } => "bound",
            _ => "other",
        })
        .collect()
}

/// **A rename writes three events however many records name the thing**, and a
/// read serves every one of them under the new handle once they apply.
#[test]
fn a_rename_of_a_thing_named_a_thousand_times_writes_three_events() {
    let mut state = world();
    let marked = marked_stored_handle("k-homer");
    for n in 0..1000 {
        let record = format!("r{n}");
        apply(
            &mut state,
            &created(&record, claim(&format!("f{n}"), "k-lisa", "mentions", 1)),
        );
        apply(
            &mut state,
            &write(&record, "k-lisa", &format!("friend{n}"), 1, &marked),
        );
    }
    let admitted = prepare_rename(&state, &[], &rename("person:homer", "person:bart"))
        .expect("a free handle is admitted");
    assert_eq!(shapes(&admitted), ["revised", "retired", "bound"]);
    for event in &admitted {
        apply(&mut state, event);
    }
    let served = state.fields_served(&object("k-lisa"), &[]);
    assert_eq!(served.len(), 1000);
    assert!(served.values().all(|value| value == "person:bart"));
    assert_eq!(
        refused(&state, &rename("person:homer", "person:marge")),
        MemoryError::HandleMoved {
            attempted: "person:homer".into(),
            now: "person:bart".into(),
        },
        "the old spelling still says where the thing went"
    );
}

/// **A retype writes the kind with the handle.**
#[test]
fn a_retype_carries_the_new_kind() {
    let state = world();
    let admitted = prepare_rename(&state, &[], &rename("person:homer", "place:springfield"))
        .expect("a free handle is admitted");
    let ClaimEvent::ObjectRevised { body, .. } = &admitted[0] else {
        panic!("the first event is the row");
    };
    assert_eq!(body.kind, KindId("place".into()));
}

/// **Each refusal the store made, in the order it made them.**
#[test]
fn a_rename_is_refused_for_each_fault_it_meets() {
    let state = world();
    assert!(matches!(
        refused(&state, &rename("person:apu", "person:bart")),
        MemoryError::UnknownEntity { attempted, .. } if attempted == "person:apu"
    ));
    assert_eq!(
        refused(&state, &rename("person:homer", "person:homer")),
        MemoryError::NothingToRename {
            attempted: "person:homer".into()
        }
    );
    // A numbered handle names the member that holds the number, so a thing
    // renamed to one would be found before the member.
    assert!(matches!(
        refused(&state, &rename("person:homer", "person:lisa/2")),
        MemoryError::InvalidEntity(_)
    ));
    assert!(matches!(
        prepare_rename(&state, &[], &rename("person:homer", "person:lisa")),
        Err(MemoryError::Blocked { attempted, .. }) if attempted == id("person:lisa")
    ));
    assert!(matches!(
        prepare_rename(
            &state,
            &[] as &[DeclaredType],
            &RenameRequest {
                parent: Some(id("project:alpha")),
                ..rename("person:homer", "person:bart")
            }
        ),
        Err(MemoryError::Blocked { attempted, .. }) if attempted == id("project:alpha")
    ));
}

/// **A record the build supplies has no row to move**, and the refusal says that
/// rather than a miss.
#[test]
fn a_rename_of_a_supplied_record_is_refused_as_one() {
    let mut state = world();
    for event in thing("supplied/view:loops", "view:loops", "Loops") {
        apply(&mut state, &event);
    }
    assert_eq!(
        refused(&state, &rename("view:loops", "view:beta")),
        MemoryError::SuppliedHandle {
            attempted: "view:loops".into()
        }
    );
}

/// **A same-handle call moves only when the parent differs**, and a parent the
/// thing already has is no move whatever spelling names it.
#[test]
fn a_same_handle_call_is_a_move_only_to_another_parent() {
    let mut state = world();
    let mut child = body("person", "Bart");
    child.metadata.insert("badge".into(), "k-bart".into());
    child.parent = Some(object("k-homer"));
    apply(
        &mut state,
        &ClaimEvent::ObjectCreated {
            object: object("k-bart"),
            body: child,
        },
    );
    apply(
        &mut state,
        &ClaimEvent::AddressBound {
            object: object("k-bart"),
            address: "person:bart".into(),
        },
    );
    let under = |parent: &str| RenameRequest {
        parent: Some(id(parent)),
        ..rename("person:bart", "person:bart")
    };
    assert_eq!(
        refused(&state, &under("person:homer")),
        MemoryError::NothingToRename {
            attempted: "person:bart".into()
        }
    );
    let moved = prepare_rename(&state, &[], &under("person:lisa")).expect("another parent moves");
    assert_eq!(shapes(&moved), ["revised"]);
    // A parent nothing holds is a parent asked for, even on a thing with none.
    assert!(matches!(
        prepare_rename(
            &state,
            &[],
            &RenameRequest {
                parent: Some(id("person:maggie")),
                ..rename("person:homer", "person:homer")
            }
        ),
        Err(MemoryError::Blocked { attempted, .. }) if attempted == id("person:maggie")
    ));
}

/// **A rename onto a name another kind wears needs its token and a reason**, and
/// a move that keeps the handle is not screened for that resemblance.
#[test]
fn a_rename_refused_on_the_name_alone_needs_its_token_and_a_reason() {
    let mut state = world();
    for event in thing("k-spot", "place:leftorium", "Leftorium") {
        apply(&mut state, &event);
    }
    let send = |token: Option<String>, reason: Option<&str>| {
        let mut request = rename("place:leftorium", "document:homer");
        request.token = token;
        request.reason = reason.map(str::to_string);
        prepare_rename(&state, &[], &request)
    };
    let Err(MemoryError::Blocked {
        attempted,
        candidates,
    }) = send(None, None)
    else {
        panic!("the name is another kind's");
    };
    let token = crate::memory::guard::override_token(&attempted, &candidates);
    for (sent, reason) in [
        (Some(token.clone()), None),
        (Some(token.clone()), Some(" ")),
        (None, Some("not that person")),
    ] {
        assert!(
            matches!(send(sent, reason), Err(MemoryError::Blocked { .. })),
            "the reason {reason:?} beside that token does not lift the block"
        );
    }
    send(Some(token), Some("not that person")).expect("both lift it");

    for event in thing("k-twin", "document:homer", "Homer") {
        apply(&mut state, &event);
    }
    let moved = prepare_rename(
        &state,
        &[],
        &RenameRequest {
            parent: Some(id("person:lisa")),
            ..rename("document:homer", "document:homer")
        },
    )
    .expect("a move that keeps the handle is not screened");
    let [ClaimEvent::ObjectRevised { body, .. }] = moved.as_slice() else {
        panic!("a move is one revision: {moved:?}");
    };
    assert_eq!(body.parent, Some(object("k-lisa")));
}

#[test]
fn engine_issued_handles_are_refused_before_entity_lookup_on_both_sides() {
    let state = world();
    for (from, to, subject, voucher) in [
        ("voucher:alpha", "challenge:beta", "voucher:alpha", true),
        ("challenge:alpha", "voucher:beta", "challenge:alpha", false),
        ("person:homer", "voucher:alpha", "voucher:alpha", true),
        ("person:homer", "challenge:alpha", "challenge:alpha", false),
    ] {
        let expected = if voucher {
            MemoryError::VoucherIssued {
                subject: subject.into(),
            }
        } else {
            MemoryError::ChallengeIssued {
                subject: subject.into(),
            }
        };
        assert_eq!(
            refused(&state, &rename(from, to)),
            expected,
            "{from} -> {to}"
        );
    }
}

#[test]
fn a_folded_source_is_refused_and_its_survivor_can_be_renamed() {
    let mut state = world();
    state.apply(&crate::log::claims::emit::merge(
        object("k-lisa"),
        object("k-homer"),
        Vec::new(),
        Vec::new(),
        &Default::default(),
    ));
    let folded = rename("person:lisa", "person:bart");
    assert_eq!(
        refused(&state, &folded),
        MemoryError::AlreadyMerged {
            attempted: "person:lisa".into(),
            into: "person:homer".into(),
        }
    );
    let moved = prepare_rename(&state, &[], &rename("person:homer", "person:bart"))
        .expect("the survivor may be renamed");
    for event in &moved {
        apply(&mut state, event);
    }
    assert_eq!(
        refused(&state, &folded),
        MemoryError::AlreadyMerged {
            attempted: "person:lisa".into(),
            into: "person:bart".into(),
        }
    );
}

/// **A survivor renamed after a fold is not a near miss of its folded side**, and the
/// folded side is no candidate when it nears another thing. The rename lands without
/// an override, and again after the survivor was renamed once; a rename that nears
/// another thing is blocked, naming that thing alone.
#[test]
fn a_survivor_is_renamed_without_an_override_and_never_near_misses_its_folded_side() {
    let mut state = replay(
        &[
            thing(
                "k-first",
                "person:contract-survives-first",
                "Survives First",
            ),
            thing(
                "k-second",
                "person:contract-survives-second",
                "Survives Second",
            ),
            thing(
                "k-other",
                "person:contract-survives-other",
                "Survives Other",
            ),
        ]
        .concat(),
    );
    declare_shipped_kinds(&mut state);
    state.apply(&crate::log::claims::emit::merge(
        object("k-first"),
        object("k-second"),
        Vec::new(),
        Vec::new(),
        &Default::default(),
    ));
    let heir = "person:contract-survives-first-heir";
    let renamed = prepare_rename(
        &state,
        &[],
        &rename("person:contract-survives-second", heir),
    )
    .expect("a survivor's own earlier self is not a near miss");
    for event in &renamed {
        apply(&mut state, event);
    }
    match prepare_rename(
        &state,
        &[],
        &rename(heir, "person:contract-survives-other-later"),
    ) {
        Err(MemoryError::Blocked { candidates, .. }) => {
            assert!(
                candidates
                    .iter()
                    .any(|c| c.handle == id("person:contract-survives-other")),
                "the other thing is the candidate: {candidates:?}"
            );
            assert!(
                candidates
                    .iter()
                    .all(|c| c.handle != id("person:contract-survives-first")),
                "the folded side is no candidate: {candidates:?}"
            );
        }
        other => panic!("a near miss of another thing is blocked: {other:?}"),
    }
    let again = prepare_rename(
        &state,
        &[],
        &rename(heir, "person:contract-survives-ordinal"),
    )
    .expect("the exemption holds for a second rename");
    for event in &again {
        apply(&mut state, event);
    }
    // The forwarding row names the survivor as it is called now, after both renames.
    let forwarded = state
        .listing()
        .into_iter()
        .find(|row| row.id == id("person:contract-survives-first"))
        .and_then(|row| row.merged_into);
    assert_eq!(forwarded, Some(id("person:contract-survives-ordinal")));
}

#[tokio::test]
async fn rename_inputs_cross_an_owned_context_and_end_with_its_scope() {
    let wanted = super::RenameInputs {
        caller: Some(id("bot:alpha")),
        mailboxes: Some(Ok(vec![mailbox("bot:alpha")])),
    };
    let context = wanted
        .clone()
        .within(async { crate::request::context::Context::capture() })
        .await;
    assert_eq!(
        super::RenameInputs::current(),
        super::RenameInputs::default()
    );
    let actual = tokio::spawn(context.run(async { super::RenameInputs::current() }))
        .await
        .unwrap();
    assert_eq!(actual, wanted);
    assert_eq!(
        super::RenameInputs::current(),
        super::RenameInputs::default()
    );
}

/// **A move is held to the numbers the thing carries.** A thing that holds a
/// number the collection holds cannot move in, a member cannot move out and
/// take its number with it, and a thing holding a free number moves in.
#[test]
fn a_move_is_held_to_the_numbers_of_the_collection() {
    let mut state = numbered_source_world("person:bart", "Bart");
    for (record, subject, number) in [("r-homer", "k-homer", "2"), ("r-lisa", "k-lisa", "9")] {
        apply(
            &mut state,
            &created(record, claim("f1", subject, "number", 1)),
        );
        apply(&mut state, &write(record, subject, "number", 1, number));
    }
    let moving = |thing: &str, parent: &str| RenameRequest {
        parent: Some(id(parent)),
        ..rename(thing, thing)
    };
    assert!(
        matches!(
            refused(&state, &moving("person:homer", "bot:alpha")),
            MemoryError::NumberTaken { number: 2, holder, .. } if holder == "person:bart"
        ),
        "a thing holding a number the collection holds cannot move in"
    );
    assert!(
        matches!(
            refused(&state, &moving("person:bart", "person:homer")),
            MemoryError::NumberFreed { number: 2, holder, .. } if holder == "person:bart"
        ),
        "a member cannot take its number out of the collection"
    );
    assert!(
        prepare_rename(&state, &[], &moving("person:lisa", "bot:alpha")).is_ok(),
        "a thing holding a free number moves in"
    );
}
