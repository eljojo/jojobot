use super::tests::{at, began, hash, issue, keep, ready, started};
use super::*;
use crate::log::ObjectId;
use crate::log::{RunId, SessionCardId};
use crate::session::{EntryId, NewEntry, RetiredBy, SessionError, SessionState};

#[test]
fn sessions_family_a_new_run_closes_the_old_window_permanently() {
    let (mut state, mut events) = began();
    let run = RunId("abc123".into());
    let plan = prepare_close(&state, &run, SessionState::Wrapped, None, at(1)).unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_wrap_window(&state, &run, Window::Offered(hash('a')), at(2)).unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_wrap_window(&state, &run, Window::Open(hash('a')), at(3)).unwrap();
    keep(&mut state, &mut events, plan);
    let mut next = started();
    next.run = RunId("abc124".into());
    next.card = SessionCardId("beta".into());
    next.started_at = at(4);
    let plan = prepare_start(&state, next).unwrap();
    assert_eq!(plan.events.len(), 2);
    keep(&mut state, &mut events, plan);
    assert_eq!(session(&state, &run).unwrap().window, Window::Closed);
    assert!(prepare_focus(&state, &run, "closed", at(5)).is_err());
    assert!(prepare_wrap_window(&state, &run, Window::Offered(hash('b')), at(5)).is_err());
}

#[test]
fn sessions_family_sequential_wraps_close_each_window_only_once() {
    let (mut state, mut events) = ready();
    let cards = [
        "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta",
    ];
    let mut runs = Vec::new();
    for (index, card) in cards.iter().enumerate() {
        let mut next = started();
        let run = RunId(format!("abc{index:03}"));
        next.run = run.clone();
        next.card = SessionCardId((*card).into());
        next.started_at = at(index as i64 * 4);
        let plan = prepare_start(&state, next).unwrap();
        keep(&mut state, &mut events, plan);
        let plan = prepare_close(
            &state,
            &run,
            SessionState::Wrapped,
            None,
            at(index as i64 * 4 + 1),
        )
        .unwrap();
        keep(&mut state, &mut events, plan);
        let plan = prepare_wrap_window(
            &state,
            &run,
            Window::Offered(hash('a')),
            at(index as i64 * 4 + 2),
        )
        .unwrap();
        keep(&mut state, &mut events, plan);
        if index % 2 == 1 {
            let plan = prepare_wrap_window(
                &state,
                &run,
                Window::Open(hash('a')),
                at(index as i64 * 4 + 3),
            )
            .unwrap();
            keep(&mut state, &mut events, plan);
        }
        runs.push(run);
    }
    let closures: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::SessionChanged {
                run,
                change: Change::WrapWindow(Window::Closed),
                ..
            } => Some(run),
            _ => None,
        })
        .collect();
    assert_eq!(
        closures.len(),
        cards.len() - 1,
        "each successor closes only its predecessor's window"
    );
    for (index, run) in runs.iter().enumerate() {
        let closed = index + 1 < cards.len();
        assert_eq!(
            closures.iter().filter(|held| **held == run).count(),
            usize::from(closed)
        );
        assert_eq!(
            session_history(&state, run).unwrap().len(),
            3 + index % 2 + usize::from(closed)
        );
        if closed {
            assert_eq!(session(&state, run).unwrap().window, Window::Closed);
        }
    }
}

#[test]
fn sessions_family_a_successor_refuses_the_first_late_wrap_offer() {
    let (mut state, mut events) = began();
    let run = RunId("abc123".into());
    let plan = prepare_close(&state, &run, SessionState::Wrapped, None, at(1)).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(session(&state, &run).unwrap().window, Window::Closed);
    let mut next = started();
    next.run = RunId("abc124".into());
    next.card = SessionCardId("beta".into());
    next.started_at = at(2);
    let plan = prepare_start(&state, next).unwrap();
    keep(&mut state, &mut events, plan);
    assert!(
        prepare_wrap_window(&state, &run, Window::Offered(hash('a')), at(3)).is_err(),
        "a successor must permanently close even a window never offered"
    );
    assert!(prepare_focus(&state, &run, "closed", at(4)).is_err());
}

#[test]
fn sessions_family_start_guards_identity_focus_and_import() {
    let empty = State::default();
    assert!(prepare_start(&empty, started()).is_err());
    assert!(prepare_issue_key(&empty, issue("abc123", "alpha", 'a')).is_err());
    let (state, _) = ready();
    for focus in [
        "".into(),
        "two\nlines".into(),
        "`quoted`".into(),
        "a".repeat(201),
    ] {
        let mut new = started();
        new.focus = focus;
        assert!(matches!(
            prepare_start(&state, new),
            Err(SessionError::InvalidEntry(_))
        ));
    }
    let mut new = started();
    new.run = RunId("alpha".into());
    assert!(prepare_start(&state, new).is_err());
    let mut new = started();
    new.card = SessionCardId("bad/card".into());
    assert!(prepare_start(&state, new).is_err());
    let (mut state, mut events) = began();
    assert!(prepare_start(&state, started()).unwrap().events.is_empty());
    let mut reused = started();
    reused.run = RunId("abc124".into());
    assert!(prepare_start(&state, reused).is_err());
    let mut rebound = started();
    rebound.bot = ObjectId("beta".into());
    assert!(prepare_start(&state, rebound).is_err());
    let plan = prepare_close(
        &state,
        &RunId("abc123".into()),
        SessionState::Wrapped,
        None,
        at(1),
    )
    .unwrap();
    keep(&mut state, &mut events, plan);
    assert!(prepare_start(&state, started()).is_err());
}

#[test]
fn sessions_family_keys_bind_one_bot_and_one_verifier() {
    let (carded, _) = began();
    assert!(
        prepare_issue_key(&carded, issue("abc123", "beta", 'a')).is_err(),
        "a card already binds the run even before its key is issued"
    );
    let (mut state, mut events) = ready();
    let a = issue("abc123", "alpha", 'a');
    let plan = prepare_issue_key(&state, a.clone()).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(
        resolve_verifier(&state, &hash('a'), at(1)),
        Some(&RunId("abc123".into()))
    );
    let note = minted_without_a_card(&state, at(1));
    assert_eq!(note.len(), 1);
    assert_eq!(note[0].zone.as_deref(), Some("UTC"));
    assert_eq!(note[0].day, Some(jiff::civil::date(2026, 9, 1)));
    assert!(prepare_issue_key(&state, a).unwrap().events.is_empty());
    assert!(prepare_issue_key(&state, issue("abc124", "alpha", 'a')).is_err());
    assert!(prepare_issue_key(&state, issue("abc123", "beta", 'b')).is_err());
    assert!(prepare_issue_key(&state, issue("abc123", "alpha", 'b')).is_err());
    let mut wrong = started();
    wrong.bot = ObjectId("beta".into());
    assert!(prepare_start(&state, wrong).is_err());
    let plan = prepare_start(&state, started()).unwrap();
    keep(&mut state, &mut events, plan);
    let run = RunId("abc123".into());
    assert!(prepare_retire_key(&state, &run, &hash('c'), RetiredBy::Resumed, at(2), None).is_err());
    assert!(
        prepare_retire_key(
            &state,
            &run,
            &hash('a'),
            RetiredBy::Resumed,
            at(2),
            Some(hash('a'))
        )
        .is_err()
    );
    let plan = prepare_retire_key(
        &state,
        &run,
        &hash('a'),
        RetiredBy::Resumed,
        at(2),
        Some(hash('b')),
    )
    .unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(resolve_verifier(&state, &hash('a'), at(3)), None);
    assert_eq!(resolve_verifier(&state, &hash('b'), at(3)), Some(&run));
    let view = session(&state, &run).unwrap();
    assert_eq!(view.key_trail.retired.unwrap().by, RetiredBy::Resumed);
    assert_eq!(view.key_trail.taken_at, Some(at(2)));
    assert!(
        session_history(&state, &run)
            .unwrap()
            .iter()
            .filter(|h| h.changed == Some(crate::session::history::ChangeKind::Key))
            .all(|h| h.value.is_none())
    );
}

#[test]
fn sessions_family_journal_preserves_order_and_revises_only_the_right_entry() {
    let (mut state, mut events) = began();
    let run = RunId("abc123".into());
    assert!(matches!(
        prepare_amend_last(&state, &run, "corrected", at(1)),
        Err(SessionError::NoEntries { .. })
    ));
    assert!(
        prepare_append(
            &state,
            &run,
            EntryId("alpha".into()),
            NewEntry::manual(" \r\n ", at(1), None)
        )
        .is_err()
    );
    let plan = prepare_append(
        &state,
        &run,
        EntryId("alpha".into()),
        NewEntry::manual(
            " first\r\nline ",
            at(3),
            Some(jiff::civil::date(2026, 9, 1)),
        ),
    )
    .unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_append(
        &state,
        &run,
        EntryId("beta".into()),
        NewEntry::beat("read", "one read", at(2), None),
    )
    .unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_append(
        &state,
        &run,
        EntryId("gamma".into()),
        NewEntry::beat("read", "two reads", at(4), None),
    )
    .unwrap();
    assert_eq!(plan.answer, EntryId("beta".into()));
    keep(&mut state, &mut events, plan);
    let plan = prepare_amend_last(&state, &run, " corrected ", at(5)).unwrap();
    assert_eq!(plan.answer, EntryId("alpha".into()));
    keep(&mut state, &mut events, plan);
    assert!(matches!(
        prepare_amend_beat(&state, &run, &EntryId("alpha".into()), "wrong", at(6)),
        Err(SessionError::NotABeat { .. })
    ));
    assert!(prepare_amend_beat(&state, &run, &EntryId("delta".into()), "missing", at(6)).is_err());
    assert!(
        prepare_append(
            &state,
            &run,
            EntryId("alpha".into()),
            NewEntry::manual("duplicate", at(7), None)
        )
        .is_err()
    );
    let view = session(&state, &run).unwrap();
    assert_eq!(
        view.entries
            .iter()
            .map(|e| e.id.0.as_str())
            .collect::<Vec<_>>(),
        ["alpha", "beta"]
    );
    assert_eq!(view.entries[0].text, "corrected");
    assert_eq!(view.entries[1].at, at(2));
    assert_eq!(view.entries[1].touched, Some(at(4)));
    let words = journal_history(&state, &run, &EntryId("alpha".into())).unwrap();
    assert_eq!(
        words
            .iter()
            .map(|w| (w.revision, w.text.as_str()))
            .collect::<Vec<_>>(),
        [(1, "first\nline"), (2, "corrected")]
    );
    assert_eq!(
        journal_history(&state, &run, &EntryId("beta".into()))
            .unwrap()
            .len(),
        2
    );
    let (auto_only, _) = {
        let (mut s, mut e) = began();
        let p = prepare_append(
            &s,
            &run,
            EntryId("alpha".into()),
            NewEntry::beat("read", "one read", at(1), None),
        )
        .unwrap();
        keep(&mut s, &mut e, p);
        (s, e)
    };
    assert!(matches!(
        prepare_amend_last(&auto_only, &run, "wrong", at(8)),
        Err(SessionError::NoEntries { .. })
    ));
}

/// **An entry's newest wording is held once, by the entry.** The wordings keep only
/// the earlier texts, so a journal does not carry each entry's newest text twice.
#[test]
fn sessions_family_holds_an_entrys_newest_wording_once() {
    let (mut state, mut events) = began();
    let run = RunId("abc123".into());
    let alpha = EntryId("alpha".into());
    let plan = prepare_append(
        &state,
        &run,
        alpha.clone(),
        NewEntry::manual("first", at(1), None),
    )
    .unwrap();
    keep(&mut state, &mut events, plan);
    let texts = |state: &State| -> Vec<Option<String>> {
        state.runs[&run].wordings[&alpha]
            .iter()
            .map(|w| w.text.clone())
            .collect()
    };
    assert_eq!(texts(&state), [None]);
    let plan = prepare_amend_last(&state, &run, "second", at(2)).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(texts(&state), [Some("first".to_string()), None]);
    assert_eq!(state.runs[&run].entries[0].text, "second");
}

#[test]
fn sessions_family_closed_runs_keep_the_lifecycle_asymmetry() {
    let (mut state, mut events) = began();
    let run = RunId("abc123".into());
    assert!(prepare_focus(&state, &run, "two\nlines", at(1)).is_err());
    assert!(prepare_focus(&state, &RunId("abc124".into()), "working", at(1)).is_err());
    assert!(prepare_focus(&state, &RunId("bad/run".into()), "working", at(1)).is_err());
    assert!(matches!(
        prepare_wrap_window(&state, &run, Window::Offered(hash('a')), at(1)),
        Err(SessionError::NotWrapped { .. })
    ));
    assert!(prepare_close(&state, &run, SessionState::Active, None, at(1)).is_err());
    let plan = prepare_close_displaced(&state, &run, RunId("abc124".into()), at(2)).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(
        session(&state, &run)
            .unwrap()
            .key_trail
            .displaced_by
            .unwrap()
            .0,
        "abc124"
    );
    assert!(prepare_focus(&state, &run, "working", at(3)).is_err());
    assert!(prepare_timezone(&state, &run, Some("UTC"), at(3)).is_err());
    assert!(prepare_stated_day(&state, &run, None, at(3)).is_err());
    assert!(prepare_agent(&state, &run, "alpha", at(3)).is_err());
    assert!(
        prepare_append(
            &state,
            &run,
            EntryId("alpha".into()),
            NewEntry::manual("closed", at(3), None)
        )
        .is_err()
    );
    assert!(prepare_amend_last(&state, &run, "closed", at(3)).is_err());
    let plan = prepare_charter_told(&state, &run, at(3)).unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_served(&state, &run, jiff::civil::date(2026, 9, 2), 4).unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_reopen(&state, &run, None, at(4)).unwrap();
    keep(&mut state, &mut events, plan);
    assert!(
        prepare_reopen(&state, &run, None, at(5))
            .unwrap()
            .events
            .is_empty()
    );
    let plan = prepare_close(&state, &run, SessionState::Wrapped, None, at(6)).unwrap();
    keep(&mut state, &mut events, plan);
    assert!(prepare_reopen(&state, &run, None, at(7)).is_err());
    assert!(prepare_close(&state, &run, SessionState::Abandoned, None, at(7)).is_err());
}

#[test]
fn sessions_family_wrap_windows_expire_and_never_revive_a_run() {
    let (mut state, mut events) = began();
    let run = RunId("abc123".into());
    let plan = prepare_agent(&state, &run, "alpha", at(1)).unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_append(
        &state,
        &run,
        EntryId("alpha".into()),
        NewEntry::manual("closing story", at(5), None).closing(Some("unfinished".into())),
    )
    .unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_close(&state, &run, SessionState::Wrapped, None, at(5)).unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_wrap_window(&state, &run, Window::Offered(hash('a')), at(6)).unwrap();
    keep(&mut state, &mut events, plan);
    assert!(prepare_focus(&state, &run, "closed", at(7)).is_err());
    assert!(prepare_wrap_window(&state, &run, Window::Open(hash('b')), at(7)).is_err());
    let plan = prepare_wrap_window(&state, &run, Window::Open(hash('a')), at(7)).unwrap();
    keep(&mut state, &mut events, plan);
    assert!(prepare_reopen(&state, &run, None, at(8)).is_err());
    assert!(prepare_close_displaced(&state, &run, RunId("abc124".into()), at(8)).is_err());
    assert!(prepare_close(&state, &run, SessionState::Abandoned, None, at(8)).is_err());
    assert!(prepare_focus(&state, &run, "too late", at(7205)).is_err());
    assert!(prepare_wrap_window(&state, &run, Window::Open(hash('a')), at(7205)).is_err());
    let plan = prepare_focus(&state, &run, "corrected", at(8)).unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_close(&state, &run, SessionState::Wrapped, None, at(9)).unwrap();
    keep(&mut state, &mut events, plan);
    assert!(prepare_wrap_window(&state, &run, Window::Offered(hash('b')), at(10)).is_err());
    assert_eq!(session(&state, &run).unwrap().state, SessionState::Wrapped);
    assert_eq!(
        session(&state, &run).unwrap().closing_entry().unwrap().text,
        "closing story"
    );
    let mut next = started();
    next.run = RunId("abc124".into());
    next.card = SessionCardId("beta".into());
    next.started_at = at(11);
    let plan = prepare_start(&state, next).unwrap();
    keep(&mut state, &mut events, plan);
    assert!(prepare_agent(&state, &RunId("abc124".into()), "alpha", at(12)).is_err());
    assert_eq!(
        wrapped_by_agent(&state, "alpha").unwrap().unwrap().id.0,
        "alpha"
    );
}

#[test]
fn sessions_family_agent_reassignment_keeps_only_the_current_host_live() {
    let (mut state, mut events) = began();
    let run = RunId("abc123".into());
    for (agent, time) in [("alpha", 1), ("beta", 2)] {
        let plan = prepare_agent(&state, &run, agent, at(time)).unwrap();
        keep(&mut state, &mut events, plan);
    }
    assert!(live_by_agent(&state, "alpha", at(3)).unwrap().is_none());
    assert_eq!(
        live_by_agent(&state, "beta", at(3)).unwrap().unwrap().run,
        run
    );
    let plan = prepare_close(&state, &run, SessionState::Wrapped, None, at(3)).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(wrapped_by_agent(&state, "alpha").unwrap().unwrap().run, run);
    assert_eq!(wrapped_by_agent(&state, "beta").unwrap().unwrap().run, run);
}

/// **A person's edit of a beat is never overwritten.** The line a person rewrote still carries
/// its class, and no longer reads back as jojobot's tally, so the next beat of the class opens a
/// fresh line beside it. Paired with a line that still reads back, which the beat amends as it
/// always did.
#[test]
fn sessions_family_a_beat_does_not_amend_a_line_a_person_rewrote() {
    let (mut state, mut events) = began();
    let run = RunId("abc123".into());
    let beat = |entry: &str, text: &str, secs: i64| {
        (
            EntryId(entry.into()),
            NewEntry::beat("capture", text, at(secs), None),
        )
    };
    let (id, new) = beat("alpha", "captured facts about: person:alpha (1)", 1);
    let plan = prepare_append(&state, &run, id, new).unwrap();
    keep(&mut state, &mut events, plan);

    // A line that reads back is amended, as before.
    let (id, new) = beat(
        "beta",
        "captured facts about: person:alpha, person:beta (2)",
        2,
    );
    let plan = prepare_append(&state, &run, id, new).unwrap();
    assert!(matches!(
        plan.events[..],
        [SessionEvent::JournalEntryRevised { .. }]
    ));
    assert_eq!(plan.answer, EntryId("alpha".into()));
    keep(&mut state, &mut events, plan);

    // A person rewrites it: the class stays on the entry, the words no longer read back.
    let plan = prepare_amend_beat(
        &state,
        &run,
        &EntryId("alpha".into()),
        "I checked these myself",
        at(3),
    )
    .unwrap();
    keep(&mut state, &mut events, plan);

    let (id, new) = beat("gamma", "captured facts about: person:gamma (1)", 4);
    let plan = prepare_append(&state, &run, id, new).unwrap();
    assert!(matches!(
        plan.events[..],
        [SessionEvent::JournalEntryWritten { .. }]
    ));
    assert_eq!(plan.answer, EntryId("gamma".into()));
    keep(&mut state, &mut events, plan);
    let texts: Vec<_> = session(&state, &run)
        .unwrap()
        .entries
        .into_iter()
        .map(|e| e.text)
        .collect();
    assert_eq!(
        texts,
        [
            "I checked these myself",
            "captured facts about: person:gamma (1)"
        ]
    );
}

/// **An imported run's counts go on from its total and its days, and no earlier
/// reset is taken off twice.** A replay and a saved image read the same.
#[test]
fn sessions_family_an_imported_total_and_its_days_count_on_through_a_reset() {
    let (first, second) = (jiff::civil::date(2026, 9, 1), jiff::civil::date(2026, 9, 2));
    let SessionEvent::SessionImported(mut image) = super::check_tests::imported("abc123", "alpha")
    else {
        unreachable!()
    };
    image.key = Some(ImportedKey {
        verifier: Some(hash('a')),
        retired: None,
        taken_at: None,
    });
    image.served_total = 7;
    image.served_days = vec![(first, 6)];
    image.history = vec![ImportedHistory {
        ordinal: 1,
        kind: Some("served_reset".into()),
        value: Some("4".into()),
        at: Some(at(1)),
    }];
    let run = RunId("abc123".into());
    let mut state = State::default();
    let mut events = Vec::new();
    let apply = |state: &mut State, events: &mut Vec<SessionEvent>, new: Vec<SessionEvent>| {
        for event in new {
            state.apply(&event).expect("the event applies");
            events.push(event);
        }
    };
    apply(
        &mut state,
        &mut events,
        vec![SessionEvent::SessionImported(image)],
    );
    let complete = prepare_import_complete(&state).unwrap().events;
    apply(&mut state, &mut events, complete);
    let served = prepare_served(&state, &run, first, 3).unwrap().events;
    apply(&mut state, &mut events, served);
    let reset = prepare_reset_served(&state, &run, &[], at(2)).unwrap();
    assert_eq!(reset.answer, 10);
    apply(&mut state, &mut events, reset.events);
    let served = prepare_served(&state, &run, second, 2).unwrap().events;
    apply(&mut state, &mut events, served);

    let days: Vec<_> = served_days(&state)
        .into_iter()
        .map(|held| (held.day, held.chars))
        .collect();
    assert_eq!(days, [(first, 9), (second, 2)]);
    let totals = run_totals(&state).unwrap();
    assert_eq!(totals[0].served_chars, 2);
    let resets: Vec<u64> = totals[0].resets.iter().map(|reset| reset.total).collect();
    assert_eq!(resets, [4, 10]);
    assert_eq!(
        crate::usage::lifetime_served(2, crate::usage::set_back_total(&totals[0].resets)),
        16
    );

    assert_eq!(state, State::replay(events.iter()).unwrap());
    let saved = serde_json::to_vec(&state).unwrap();
    assert_eq!(state, serde_json::from_slice::<State>(&saved).unwrap());
}
