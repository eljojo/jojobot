//! What each command decides: the guards in the order they are told, the events a
//! success makes, and that applying them gives the State a replay gives.

use super::tests::{box_id, created, post, state_after};
use super::*;
use crate::mailbox::guard::{self, MatchReason};
use crate::mailbox::{Guarded, Mailbox, MailboxError, MailboxName, OwnerLookup};
use crate::memory::EntityId;

fn owner(name: &str) -> EntityId {
    EntityId(format!("bot:{name}"))
}

fn name(text: &str) -> MailboxName {
    MailboxName(text.to_string())
}

/// **Applying what a command made gives the State a replay of the same events gives.**
fn agrees<T>(prefix: &[MailEvent], prepared: &Prepared<T>) {
    let mut incremental = state_after(prefix);
    for event in &prepared.events {
        incremental.apply(event).expect("a prepared event applies");
    }
    let mut every = prefix.to_vec();
    every.extend(prepared.events.iter().cloned());
    assert_eq!(state_after(&every), incremental);
}

fn create(
    state: &State,
    text: &str,
    token: Option<&str>,
) -> Result<Prepared<Guarded<Mailbox>>, MailboxError> {
    create_for(state, text, text, token)
}

/// A box named `text` for the owner `owned_by`.
fn create_for(
    state: &State,
    text: &str,
    owned_by: &str,
    token: Option<&str>,
) -> Result<Prepared<Guarded<Mailbox>>, MailboxError> {
    crate::memory::kinds::load_shipped();
    prepare_create(
        state,
        &name(text),
        &owner(owned_by),
        &OwnerLookup::Known,
        token,
        box_id(text),
    )
}

#[test]
fn a_box_is_opened_for_an_owner_that_resolves_with_one_event() {
    let state = state_after(&[]);
    let prepared = create(&state, "alpha", None).expect("a valid name");
    assert_eq!(
        prepared.events,
        [MailEvent::MailboxCreated {
            box_id: box_id("alpha"),
            name: name("alpha"),
            owner: owner("alpha"),
        }]
    );
    let Guarded::Written(view) = &prepared.answer else {
        panic!("a box is written: {:?}", prepared.answer);
    };
    assert_eq!((view.name.as_str(), view.counts.new), ("alpha", 0));
    agrees(&[], &prepared);
}

#[test]
fn a_name_is_judged_before_the_owner_and_the_owner_before_the_boxes_that_exist() {
    crate::memory::kinds::load_shipped();
    let state = state_after(&[created("alpha")]);
    // 1. The name is not well formed, whatever else is wrong.
    assert!(matches!(
        prepare_create(
            &state,
            &name("Not A Name"),
            &owner("zeta"),
            &OwnerLookup::Unknown(Vec::new()),
            None,
            box_id("x"),
        ),
        Err(MailboxError::InvalidName(_))
    ));
    // 2. An owner that names nothing comes back with its candidates and nothing is
    //    written, even though the name also collides with a box that exists.
    let prepared = prepare_create(
        &state,
        &name("alpha"),
        &owner("alpha"),
        &OwnerLookup::Unknown(Vec::new()),
        None,
        box_id("x"),
    )
    .expect("a refusal is an answer");
    assert!(prepared.events.is_empty());
    assert!(matches!(
        prepared.answer,
        Guarded::UnknownOwner { ref attempted, .. } if attempted == &owner("alpha")
    ));
    // 3. The name collides with a box that exists.
    let prepared = create(&state, "alpha", None).expect("a refusal is an answer");
    assert!(prepared.events.is_empty());
    assert!(matches!(prepared.answer, Guarded::Blocked { .. }));
}

#[test]
fn a_near_name_is_blocked_with_its_candidates_and_its_own_token_lifts_it_but_an_exact_name_never() {
    let state = state_after(&[created("alpha")]);
    // A box not named for its owner's handle faces the near-name screen.
    let near = create_for(&state, "alphb", "gamma", None).expect("a refusal is an answer");
    assert!(near.events.is_empty());
    let Guarded::Blocked {
        attempted,
        candidates,
    } = near.answer
    else {
        panic!("a near name is blocked");
    };
    assert_eq!(attempted, name("alphb"));
    assert_eq!(candidates[0].name, name("alpha"));
    assert_ne!(candidates[0].reason, MatchReason::Exact);
    let token = guard::override_token(&attempted, &candidates);
    let lifted = create_for(&state, "alphb", "gamma", Some(&token)).expect("the token lifts it");
    assert_eq!(lifted.events.len(), 1);
    agrees(&[created("alpha")], &lifted);
    // The exact name is the box that exists: no token lifts it.
    let exact = create(&state, "alpha", Some(&token)).expect("a refusal is an answer");
    assert!(exact.events.is_empty());
    assert!(matches!(exact.answer, Guarded::Blocked { .. }));
}

#[test]
fn a_box_named_for_its_owners_handle_is_not_judged_a_near_miss_of_another() {
    // The handle went through the entity screen in the same act, so the box's name is
    // the owner's slug and a near name of another box does not block it.
    let state = state_after(&[created("worker-1")]);
    let prepared = create(&state, "worker-2", None).expect("a valid name");
    assert_eq!(prepared.events.len(), 1);
    assert!(matches!(prepared.answer, Guarded::Written(_)));
}

#[test]
fn a_repoint_moves_the_box_and_leaves_its_messages_and_reads_back_the_new_name() {
    let prefix = [created("alpha"), post("m1", "alpha", 10)];
    let state = state_after(&prefix);
    let prepared = prepare_repoint(&state, &owner("alpha"), &owner("gamma")).expect("a repoint");
    assert_eq!(
        prepared.events,
        [MailEvent::MailboxRepointed {
            box_id: box_id("alpha"),
            from_owner: owner("alpha"),
            to_owner: owner("gamma"),
            name_after: name("gamma"),
        }]
    );
    let view = prepared.answer.as_ref().expect("the box reads back");
    assert_eq!(
        (view.name.as_str(), view.owner.as_str()),
        ("gamma", "bot:gamma")
    );
    assert_eq!(view.counts.new, 1, "the message stays in the box");
    agrees(&prefix, &prepared);
}

#[test]
fn a_repoint_of_an_owner_with_no_box_changes_nothing_and_the_refusals_name_the_cause() {
    let state = state_after(&[created("alpha"), created("beta")]);
    let none = prepare_repoint(&state, &owner("zeta"), &owner("gamma")).expect("no box");
    assert!(none.events.is_empty() && none.answer.is_none());
    // A different owner already wears the name the move would take.
    assert!(matches!(
        prepare_repoint(&state, &owner("alpha"), &owner("beta")),
        Err(MailboxError::NameTaken { .. })
    ));
    // An owner holding two boxes is refused, not guessed at.
    let two = state_after(&[
        created("alpha"),
        MailEvent::MailboxCreated {
            box_id: box_id("alpha-two"),
            name: name("alpha-two"),
            owner: owner("alpha"),
        },
    ]);
    assert!(matches!(
        prepare_repoint(&two, &owner("alpha"), &owner("gamma")),
        Err(MailboxError::OwnerHasMultipleBoxes { .. })
    ));
}
