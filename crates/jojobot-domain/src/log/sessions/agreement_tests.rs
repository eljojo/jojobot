use super::tests::{at, began, hash, issue, keep, ready, started};
use super::*;
use crate::log::ObjectId;
use crate::log::RunId;

#[test]
fn sessions_family_counts_refuse_overflow_without_changing_state() {
    let (mut state, mut events) = began();
    let run = RunId("abc123".into());
    let day = jiff::civil::date(2026, 9, 1);
    let plan = prepare_served(&state, &run, day, u64::MAX).unwrap();
    keep(&mut state, &mut events, plan);
    assert!(prepare_served(&state, &run, day, 1).is_err());
    let plan = prepare_reset_served(&state, &run, &[], at(1)).unwrap();
    keep(&mut state, &mut events, plan);
    let before = state.clone();
    assert!(prepare_served(&state, &run, day, 1).is_err());
    assert!(prepare_reset_served(&state, &run, &[(day, 1)], at(2)).is_err());
    assert_eq!(state, before);
    // Counts on a later day remain representable after the earlier total was reset.
    let next = jiff::civil::date(2026, 9, 2);
    let plan = prepare_served(&state, &run, next, 1).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(session(&state, &run).unwrap().served_chars, 1);
    let key = UsageKey {
        bot: Some(ObjectId("alpha".into())),
        run: Some(run.clone()),
        day,
        verb: "recall".into(),
        outcome: "landed".into(),
        fix_by: None,
        code: None,
    };
    let plan = prepare_usage(&state, key.clone(), u64::MAX).unwrap();
    keep(&mut state, &mut events, plan);
    assert!(prepare_usage(&state, key.clone(), 1).is_err());
    let mut another_day = key.clone();
    another_day.day = next;
    assert!(
        prepare_usage(&state, another_day, 1).is_err(),
        "the run aggregate must fit too"
    );
    let mut another_run = key;
    another_run.run = None;
    assert!(
        prepare_usage(&state, another_run, 1).is_err(),
        "the bot/day aggregate must fit too"
    );
}

#[test]
fn sessions_family_counts_agree_across_days_runs_and_pending_reset() {
    let (mut state, mut events) = began();
    let run = RunId("abc123".into());
    let day = jiff::civil::date(2026, 9, 1);
    let plan = prepare_served(&state, &run, day, 3).unwrap();
    keep(&mut state, &mut events, plan);
    assert!(
        prepare_served(&state, &run, day, 0)
            .unwrap()
            .events
            .is_empty()
    );
    assert!(prepare_served(&state, &RunId("abc124".into()), day, 1).is_err());
    let plan = prepare_reset_served(
        &state,
        &run,
        &[(day, 4), (jiff::civil::date(2026, 9, 2), 5)],
        at(2),
    )
    .unwrap();
    assert_eq!(plan.answer, 12);
    keep(&mut state, &mut events, plan);
    assert_eq!(session(&state, &run).unwrap().served_chars, 0);
    assert_eq!(served_days(&state).iter().map(|d| d.chars).sum::<u64>(), 12);
    let summaries = summaries_of(&state, &ObjectId("alpha".into())).unwrap();
    assert_eq!(
        (summaries[0].compactions, summaries[0].served_set_back),
        (1, 12)
    );
    let key = UsageKey {
        bot: Some(ObjectId("alpha".into())),
        run: Some(run.clone()),
        day,
        verb: "recall".into(),
        outcome: "landed".into(),
        fix_by: None,
        code: None,
    };
    let plan = prepare_usage(&state, key.clone(), 3).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(call_counts(&state).unwrap()[0].count, 3);
    assert_eq!(run_calls(&state, &run).unwrap()[0].count, 3);
    assert!(
        prepare_usage(&state, key.clone(), 0)
            .unwrap()
            .events
            .is_empty()
    );
    let mut wrong = key.clone();
    wrong.bot = Some(ObjectId("beta".into()));
    assert!(prepare_usage(&state, wrong, 1).is_err());
    let mut invalid = key.clone();
    invalid.fix_by = Some("change".into());
    assert!(prepare_usage(&state, invalid, 1).is_err());
    let plan = prepare_usage(&state, key, 2).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(call_counts(&state).unwrap()[0].count, 5);
    assert_eq!(run_calls(&state, &run).unwrap()[0].count, 5);
}

#[test]
fn sessions_family_import_activation_baseline_and_unknown_old_values_are_kept() {
    let mut state = State::default();
    let run = RunId("abc123".into());
    state
        .apply(&SessionEvent::SessionStarted(started()))
        .unwrap();
    assert!(prepare_import_complete(&state).is_err());
    state
        .apply(&SessionEvent::SessionKeyIssued {
            run: run.clone(),
            bot: ObjectId("alpha".into()),
            verifier: hash('a'),
            minted_at: at(0),
        })
        .unwrap();
    let baseline = prepare_baseline_import(&state, &run, 17).unwrap();
    for e in baseline.events {
        state.apply(&e).unwrap();
    }
    assert!(prepare_baseline_import(&state, &run, 17).is_err());
    // These are the three nullable cells added to session_write by migration 0084.
    let observation = Unreadable {
        run: run.clone(),
        ordinal: 7,
        at: None,
        why: "pre-0084 write has no values".into(),
        raw: ["changed", "value", "written_at"]
            .into_iter()
            .map(|column| RawCell {
                column: column.into(),
                value: None,
            })
            .collect(),
    };
    state
        .apply(&SessionEvent::UnreadableSessionImported(
            observation.clone(),
        ))
        .unwrap();
    let decision = prepare_import_complete(&state).unwrap();
    state.apply(&decision.events[0]).unwrap();
    assert!(prepare_import_complete(&state).is_err());
    assert!(prepare_baseline_import(&state, &run, 18).is_err());
    assert_eq!(session(&state, &run).unwrap().served_chars, 17);
    assert!(served_days(&state).is_empty(), "a baseline invents no day");
    assert_eq!(unreadable_observations(&state), [observation]);
    let unknown = session_history(&state, &run)
        .unwrap()
        .into_iter()
        .find(|h| h.ordinal == 7)
        .unwrap();
    assert!(unknown.changed.is_none() && unknown.value.is_none() && unknown.written_at.is_none());
}

#[test]
fn sessions_family_expired_minted_keys_are_filtered_and_dropped_only_in_a_snapshot() {
    let (mut state, mut events) = ready();
    let plan = prepare_issue_key(&state, issue("abc123", "alpha", 'a')).unwrap();
    keep(&mut state, &mut events, plan);
    assert!(resolve_verifier(&state, &hash('a'), at(7 * 24 * 3600)).is_some());
    assert!(resolve_verifier(&state, &hash('a'), at(7 * 24 * 3600 + 1)).is_none());
    assert!(minted_without_a_card(&state, at(7 * 24 * 3600 + 1)).is_empty());
    assert!(
        state.keys.contains_key(&RunId("abc123".into())),
        "reads do not prune"
    );
    let compacted = snapshot(&state, at(7 * 24 * 3600 + 1));
    assert!(compacted.keys.is_empty() && compacted.verifiers.is_empty());
    let plan = prepare_start(&state, started()).unwrap();
    keep(&mut state, &mut events, plan);
    assert!(resolve_verifier(&state, &hash('a'), at(8 * 24 * 3600)).is_some());
}

#[test]
fn sessions_family_interpretation_does_not_reapply_current_write_policy() {
    let (mut state, mut events) = began();
    let run = RunId("abc123".into());
    let plan = prepare_close(
        &state,
        &run,
        crate::session::SessionState::Wrapped,
        None,
        at(1),
    )
    .unwrap();
    keep(&mut state, &mut events, plan);
    assert!(prepare_focus(&state, &run, "historical", at(2)).is_err());
    let historical = SessionEvent::SessionChanged {
        run: run.clone(),
        change: Change::Focus("historical".into()),
        at: at(2),
    };
    state.apply(&historical).unwrap();
    events.push(historical);
    assert_eq!(state, State::replay(&events).unwrap());
    assert_eq!(session(&state, &run).unwrap().focus, "historical");
    let before = state.clone();
    assert!(
        state
            .apply(&SessionEvent::JournalEntryWritten {
                run,
                entry: crate::session::EntryId("alpha".into()),
                ordinal: 2,
                at: at(3),
                on: None,
                text: "wrong ordinal".into(),
                beat: None,
                closing: false,
                closing_focus: None
            })
            .is_err()
    );
    assert_eq!(
        state, before,
        "a structurally invalid event changes nothing"
    );
}

#[test]
fn sessions_family_charter_notices_and_lease_overlay_keep_their_sources() {
    let (mut state, mut events) = ready();
    let bot = ObjectId("alpha".into());
    let plan = prepare_charter_change(&state, bot.clone(), ObjectId("beta".into()), at(1)).unwrap();
    keep(&mut state, &mut events, plan);
    assert!(
        prepare_charter_change(&state, bot.clone(), bot.clone(), at(2))
            .unwrap()
            .events
            .is_empty()
    );
    assert_eq!(
        charter_change(&state, &bot).unwrap().by,
        ObjectId("beta".into())
    );
    let role = ObjectId("gamma".into());
    state.load_lease_overlay([(role.clone(), RunId("abc123".into()), at(0))]);
    assert_eq!(
        state.lease(&role).unwrap().1,
        at(0),
        "loading does not renew a lease"
    );
    state.load_lease_overlay([]);
    assert!(
        state.lease(&role).is_none(),
        "a replacement overlay forgets absent heartbeats"
    );
}

#[test]
fn sessions_family_changes_reserve_imported_unreadable_ordinals() {
    for ordinal in [2, 7] {
        let run = RunId("abc123".into());
        let mut events = vec![
            SessionEvent::SessionKeyIssued {
                run: run.clone(),
                bot: ObjectId("alpha".into()),
                verifier: hash('a'),
                minted_at: at(0),
            },
            SessionEvent::SessionStarted(started()),
            SessionEvent::UnreadableSessionImported(Unreadable {
                run: run.clone(),
                ordinal,
                at: None,
                why: "pre-0084 write has no values".into(),
                raw: ["changed", "value", "written_at"]
                    .into_iter()
                    .map(|column| RawCell {
                        column: column.into(),
                        value: None,
                    })
                    .collect(),
            }),
            SessionEvent::SessionsImportCompleted,
        ];
        let mut state = State::replay(&events).unwrap();
        let plan = prepare_focus(&state, &run, "next", at(1)).unwrap();
        keep(&mut state, &mut events, plan);
        let history = session_history(&state, &run).unwrap();
        assert_eq!(
            history.iter().map(|row| row.ordinal).collect::<Vec<_>>(),
            vec![1, ordinal as usize, ordinal as usize + 1]
        );
        assert_eq!(history.last().unwrap().value.as_deref(), Some("next"));
    }
}
