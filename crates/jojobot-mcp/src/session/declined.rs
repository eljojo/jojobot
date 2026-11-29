//! **The session context's refusals.**
//!
//! Its half of "a miss is an answer, not a failure": an id that names nothing,
//! a session that is closed, and an amend with nothing to amend all come back
//! in the guards' one shape.

use super::*;

mod codes;
pub(crate) use codes::{SESSION_REFUSAL_CODES, session_refusal_code};

/// An amend on a session that has not begun. Refused rather than turned into a
/// first entry.
// TEMPORARY(9.3.6) `q-936-answer-path` off the composer, amend_journal.
pub(crate) fn session_nothing_to_amend() -> CallToolResult {
    // True of both ways to get here: a bot with no session at all has
    // nothing written yet; a bot whose last session was wrapped or swept
    // has a record that is closed and no longer amendable. Never say "not
    // even written to disk" — that sends a caller looking for entries
    // that are sitting right there, closed.
    let how_to_proceed: WayForward =
        "Nothing was written. There is no OPEN session to amend: either this \
                           identity has not written anything yet — a session's record begins on \
                           its first beat — or its last session is closed, and closed is \
                           terminal both ways except through the wrap_code its wrap handed \
                           back. Use journal to begin the next one; its first \
                           entry is what brings the record into being. To read a closed \
                           session's chronology, booting as this identity through start_here \
                           reports its state."
            .into();
    let mut body = serde_json::json!({
        "status": "blocked", "refusal_code": "SessionNothingToAmend",
        "wrote": false,
    });
    how_to_proceed.write_into(&mut body);
    CallToolResult::success(vec![ContentBlock::text(body.to_string())])
}

/// The session context's half of "a miss is an answer, not a failure": an id
/// that names nothing, a session that is closed, and an amend with nothing to
/// amend all come back in the guards' one shape.
///
/// **`sid` is the caller's own handle** — the only public name they hold
/// (rule 205) — and it is what a `Closed` refusal names, never the store's
/// internal session id carried on the error. That internal id is not
/// something the caller ever sent or received as an address, so naming it
/// would leave a caller unable to tell that the run a status check just
/// called `wrapped` is the same one this refusal is about.
// TEMPORARY(9.3.6) `q-936-answer-path` off the composer, journal/amend_journal/wrap_session/recall.
pub(crate) fn session_declined(e: SessionError, sid: &str) -> Result<CallToolResult, McpError> {
    let code = session_refusal_code(&e);
    let word = session_fix_by(&e);
    // **A closed run's refusal is marked**, so `finish` lists what is in flight
    // beside it: the key still opens its run, and the run's bot is known.
    let closed = match &e {
        SessionError::Closed { state, .. } => Some(state.as_token()),
        _ => None,
    };
    session_declined_arms(e, sid)
        .map(|answered| {
            let answered = stamp(answered, word, code);
            match closed {
                Some(state) => crate::orientation::in_flight::mark_ended_key(answered, state),
                None => answered,
            }
        })
        .map_err(|error| crate::answer::stamp_error_code(error, word, code))
}

/// **The word every session refusal wears, in one exhaustive match.** No
/// wildcard arm: a kind added to [`SessionError`] without a word does not
/// compile.
pub(crate) fn session_fix_by(e: &SessionError) -> Option<FixBy> {
    match e {
        SessionError::InvalidId { .. }
        | SessionError::InvalidEntry { .. }
        | SessionError::UnknownSession { .. }
        | SessionError::Closed { .. }
        | SessionError::NotWrapped { .. }
        | SessionError::NoEntries { .. }
        | SessionError::NotABeat { .. }
        // A store that answered and refused: a constraint the caller's input
        // broke, which sending the same call again meets again. Not an outage.
        | SessionError::Refused(_) => Some(FixBy::Change),
        SessionError::KindsNeverLoaded => Some(FixBy::Person),
        // **Stored data that does not read** is damage the same call meets again,
        // so it is a person's, whichever field holds it.
        SessionError::Unreadable { .. } => Some(FixBy::Person),
        SessionError::Conflict => Some(FixBy::Retry),
        SessionError::Store(_) => Some(FixBy::Retry),
        SessionError::Indeterminate => None,
    }
}

/// **The refusal for a read of ANOTHER run than the caller's own**: a history or a
/// chronology the caller asked for by the run's address. `sid` names the caller,
/// and a refusal about stored damage must direct the repair at the run that is
/// damaged, so an unreadable record is answered for `target`; every other kind
/// is the caller's own refusal.
// TEMPORARY(9.3.6) `q-936-answer-path` off the composer, recall.
pub(crate) fn session_declined_for(
    e: SessionError,
    target: &jojobot_domain::session::SessionId,
    sid: &str,
) -> Result<CallToolResult, McpError> {
    match e {
        SessionError::Unreadable { what } => {
            Ok(crate::session::window::run_unreadable(target, &what))
        }
        other => session_declined(other, sid),
    }
}

fn session_declined_arms(e: SessionError, sid: &str) -> Result<CallToolResult, McpError> {
    let blocked = |attempted: &str, how: WayForward| {
        let mut body = serde_json::json!({
            "status": "blocked", "refusal_code": "SessionRefusal",
            "attempted": attempted,
            "wrote": false,
        });
        how.write_into(&mut body);
        Ok(CallToolResult::success(vec![ContentBlock::text(
            body.to_string(),
        )]))
    };
    match e {
        SessionError::UnknownSession { attempted } => blocked(
            &attempted.clone(),
            format!(
                "Nothing was written. jojobot holds no session with the id '{attempted}'. \
                 Ids are minted by jojobot and handed back by start_here when you boot as your \
                 identity — use the sid it gives you rather than composing one."
            )
            .into(),
        ),
        // The two ends part company here, because the way forward does: the
        // message for an abandoned run must never tell its owner their work
        // belongs to a new session — that is advice to fork the very thing
        // they were trying to continue.
        SessionError::Closed {
            state: SessionState::Abandoned,
            displaced_by: Some(by),
            ..
        } => {
            let (by, operator) = match by.as_str().strip_prefix("op:") {
                Some(run) => (run, " at the operator's word"),
                None => (by.as_str(), ""),
            };
            blocked(
                sid,
                format!(
                    "Nothing was written. Session '{sid}' was displaced: run {by} of your bot \
                 claimed a role this run held{operator}, which closed this run. That is not a \
                 failure. \
                 Resuming this run reopens it where it left off and its chronology continues, \
                 but a resume does not bring the role back: it stays with run {by} until \
                 that run releases it or its lease ends. Call start_here with your bot name \
                 and pass resume with this run's name, '{sid}', to take it, or boot a run of \
                 your own."
                )
                .into(),
            )
        }
        SessionError::Closed {
            state: SessionState::Abandoned,
            ..
        } => blocked(
            sid,
            format!(
                "Nothing was written. Session '{sid}' is abandoned — it stopped without \
                 being wrapped up, so it takes no write as it stands. That is not a failure and \
                 not the end of it: resume it. Call start_here with your bot name (with no bot \
                 it lists them), and either take it from the offer or pass resume with its \
                 name, '{sid}' — it reopens where it left off and its chronology continues."
            )
            .into(),
        ),
        SessionError::Closed { state, .. } => blocked(
            sid,
            format!(
                "Nothing was written. Session '{sid}' is {state}: its story has been told. If \
                 you hold the wrap_code its wrap handed back, call start_here with your bot \
                 name and resume set to that code within {} hours of the wrap: the run is then \
                 a normal session, with every write a live run takes, until the {} hours end, \
                 a second wrap or a newer run of your bot. Otherwise there is more to say only \
                 in a new run: call start_here with your bot name and no resume.",
                jojobot_domain::session::WRAP_WINDOW_HOURS,
                jojobot_domain::session::WRAP_WINDOW_HOURS
            )
            .into(),
        ),
        SessionError::NoEntries { attempted } => blocked(
            &attempted.clone(),
            format!(
                "Nothing was written. Session '{attempted}' has no entry of its own yet, so there \
                 is no most-recent one to amend — journal it instead. Only an entry the session \
                 wrote can be amended, never a line jojobot wrote about its calls."
            )
            .into(),
        ),
        SessionError::NotABeat { attempted, session } => blocked(
            &attempted.clone(),
            format!(
                "Nothing was written. Entry '{attempted}' on session '{session}' is one the \
                 session recorded itself, and those are append-only wherever they sit. Only the \
                 session's newest own entry can be amended, through amend_journal."
            )
            .into(),
        ),
        // **A malformed id or entry is a caller mistake, so it is an answer**
        // (rule 68). The validator's own sentence says which fault it is and
        // what the rule is, and it is carried rather than restated: a focus
        // alone has three ways to be refused and the validators gain more, so
        // naming them here would be a catalogue that goes stale (rule 106).
        SessionError::InvalidId(_) | SessionError::InvalidEntry(_) => blocked(
            "",
            format!(
                "Nothing was written: {e}. Nothing about this needs the operator and no session \
                 is missing — the call itself is what jojobot cannot carry out. Send it again \
                 with that fixed."
            )
            .into(),
        ),
        // **A refusal nothing in the call can reach** (rule 68), the same
        // shape `memory_declined` gives `MemoryError::KindsNeverLoaded`: the
        // kind set is loaded at startup and no verb re-reads it, so "send it
        // again" is advice that cannot succeed. This says who repairs it.
        SessionError::KindsNeverLoaded => blocked(
            "",
            format!(
                "Nothing was written: {e}. The call is not what is wrong, and sending it again \
                 will not help: jojobot loaded no kinds when it started, and nothing a caller \
                 does re-reads them. This one needs the operator."
            )
            .into(),
        ),
        // **Damage in a stored run is named and handed to a person**, never
        // answered with a retry. The field is named and the damaged cell is not.
        SessionError::Unreadable { what } => blocked(
            sid,
            WayForward::person(crate::boundary::damaged(
                "write",
                &format!("run {sid}: {what}"),
            )),
        ),
        other => Err(session_error(other)),
    }
}

/// Map a [`SessionError`] to an MCP error, splitting client mistakes from
/// server-side failures — the same split the other two contexts make.
// TEMPORARY(9.3.6) `q-936-answer-path` off the composer, session-store call paths.
pub(crate) fn session_error(e: SessionError) -> McpError {
    let code = session_refusal_code(&e);
    let word = session_fix_by(&e);
    crate::answer::stamp_error_code(session_error_arms(e), word, code)
}

fn session_error_arms(e: SessionError) -> McpError {
    match e {
        SessionError::Indeterminate => McpError::internal_error(e.to_string(), None),
        // **Backstops, not the intended answer.** Every one of these is a
        // caller mistake and `session_declined` answers all of them as blocked
        // results with a way forward (rule 68). They are reached only by a verb
        // that surfaces an error without going through that path, and they stay
        // client errors rather than 500s for that case.
        SessionError::InvalidId(_)
        | SessionError::InvalidEntry(_)
        | SessionError::UnknownSession { .. }
        | SessionError::Closed { .. }
        | SessionError::NotWrapped { .. }
        | SessionError::NoEntries { .. }
        | SessionError::NotABeat { .. }
        | SessionError::KindsNeverLoaded => McpError::invalid_params(e.to_string(), None),
        // **The adapter's own account does not cross.** It names pages and
        // tables, which is its business and never a caller's — logged instead,
        // where an operator debugging a real failure wants it. See
        // [`crate::boundary`].
        SessionError::Store(_) => McpError::internal_error(
            crate::boundary::store_failed("this call", &e.to_string()),
            None,
        ),
        SessionError::Unreadable { what } => {
            McpError::internal_error(crate::boundary::damaged("this call", &what), None)
        }
        // **A refusal is not an outage** — see the memory rail's own doc on
        // this shape: the store answered, and the same call meets the same
        // refusal.
        SessionError::Refused(rule) => {
            McpError::internal_error(crate::boundary::refused("this call", &rule), None)
        }
        // **A conflict is not a failure** — see the memory rail's own doc on
        // this shape. It reaches the caller through the same JSON-RPC error
        // shape as `Store` (a payload a client cannot act on is a server
        // fault whatever the underlying cause), but the sentence itself
        // says the opposite of `store_failed`'s: retry, not escalate.
        SessionError::Conflict => McpError::internal_error(
            crate::boundary::conflict("this call", &SessionError::Conflict.to_string()),
            None,
        ),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::harness::*;

    /// **The refusal to amend where nothing is open calls a closed run
    /// terminal, and says in the same sentence that a `wrap_code` is the
    /// exception**, because a wrap hands one back.
    #[tokio::test]
    async fn the_refusal_to_amend_names_the_wrap_code_where_it_calls_closed_terminal() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let sid = booted(&jojobot, "gamma").await;
        let refused = blocked(
            &jojobot
                .amend_journal(Parameters(
                    crate::session::amend_journal::AmendJournalArgs {
                        entry: "a correction".into(),
                        sid,
                    },
                ))
                .await
                .expect("a handle with no card behind it is an answer"),
        );
        let how = refused["how_to_proceed"].as_str().expect("advice");
        let at = how
            .find("terminal both ways")
            .expect("the refusal calls a closed run terminal");
        let sentence = how[at..].split(". ").next().expect("a sentence");
        assert!(
            sentence.contains("wrap_code"),
            "the exception rides in the sentence that states the rule: {sentence}"
        );
    }

    /// **A caller mistake never leaves this rail through the error channel**
    /// (rule 68). It comes back as a blocked answer carrying what is wrong and
    /// what to do about it.
    ///
    /// The two faults reach the surface by different routes, and only one of
    /// them is the fall-through the mapper is blamed for. An empty entry is
    /// refused by the append and handed to the declined path; a focus the
    /// record cannot carry is refused by the call that OPENS the session,
    /// which sends its error straight to the mapper. Driving both through
    /// `journal` is what tells them apart — asking the mapper directly would
    /// pass on a build where neither is wired to anything.
    #[tokio::test]
    async fn a_malformed_beat_is_an_answer_rather_than_an_error() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;

        // Refused by the append, on a session that already exists.
        let started = booted(&jojobot, "gamma").await;
        jojobot
            .journal(Parameters(JournalArgs {
                request_id: None,
                working_on: None,
                entry: "set out to read the box".into(),
                focus: None,
                sid: started.clone(),
            }))
            .await
            .expect("the first beat lands");
        let empty_entry = jojobot
            .journal(Parameters(JournalArgs {
                request_id: None,
                working_on: None,
                entry: "   ".into(),
                focus: None,
                sid: started,
            }))
            .await
            .expect("a caller mistake is an answer, not a protocol failure");

        // Refused while the session is being opened, before any entry exists.
        // A second identity, because a bot with a run in flight is offered it
        // back rather than handed a fresh handle.
        make_bot(&jojobot, "delta").await;
        let fresh = booted(&jojobot, "delta").await;
        let bad_focus = jojobot
            .journal(Parameters(JournalArgs {
                request_id: None,
                working_on: None,
                entry: "set out to read the box".into(),
                focus: Some("reading `the box`".into()),
                sid: fresh,
            }))
            .await
            .expect("a caller mistake is an answer, not a protocol failure");

        let said = |e: SessionError| e.to_string();
        for (what, result, expected) in [
            (
                "an empty entry",
                &empty_entry,
                said(
                    jojobot_domain::session::validate_entry("   ")
                        .expect_err("an empty entry is refused"),
                ),
            ),
            (
                "a focus the record cannot carry",
                &bad_focus,
                said(
                    jojobot_domain::session::validate_focus("reading `the box`")
                        .expect_err("a focus with a backtick is refused"),
                ),
            ),
        ] {
            let body = blocked(result);
            assert_eq!(body["wrote"], false, "{what} wrote something: {body}");
            let advice = body["how_to_proceed"].as_str().expect("advice");
            // The validator's own sentence, read from the validator rather
            // than written out here: it says which fault it is and what the
            // rule is, and pinning the relation leaves the wording free.
            assert!(
                advice.contains(&expected),
                "{what} came back without the reason it was refused for.\n  wanted: \
                 {expected}\n  got: {advice}"
            );
        }
    }

    /// **`session_error` routes `Refused` through `refused`, not `store_failed`**, as
    /// the memory rail does: a refusal and an outage reach the caller as
    /// different answers, and the refusal names the kind of rule.
    #[test]
    fn a_refused_write_is_mapped_through_its_own_sentence_not_the_failure_one() {
        let refused = session_error(SessionError::Refused("a key held twice".into()));
        let outage = session_error(SessionError::Store("the store is gone".into()));
        assert_ne!(
            refused.message, outage.message,
            "a refusal and an outage reached the caller as one answer"
        );
        assert!(
            refused.message.contains("a key held twice"),
            "the caller is told which kind of rule refused it: {}",
            refused.message
        );
    }

    /// **`session_error` routes `Conflict` through `conflict`, not
    /// `store_failed`** — the memory rail's own wiring proof, on this rail.
    /// A caller reading this through the served surface must see retry
    /// advice, never the "tell the operator" line a bare store failure
    /// carries.
    #[test]
    fn a_conflict_is_mapped_through_the_conflict_sentence_not_the_failure_one() {
        let err = session_error(SessionError::Conflict);
        assert!(
            !err.message.contains("tell the operator"),
            "a conflict routed through the failure sentence rather than its own: {}",
            err.message
        );
        assert!(
            err.message.contains("retry") || err.message.contains("retrying"),
            "the caller's next move must be named: {}",
            err.message
        );
    }
    /// One row per refusal kind: its name, an error the domain raises for it, and
    /// the word it wears. `session_fix_by` is an exhaustive match, so a kind
    /// added without a word does not compile.
    pub(crate) fn session_refusal_rows() -> Vec<(&'static str, SessionError, Option<&'static str>)>
    {
        use jojobot_domain::session::SessionState;
        let s = |text: &str| text.to_string();
        vec![
            ("InvalidId", SessionError::InvalidId(s("x")), Some("change")),
            (
                "InvalidEntry",
                SessionError::InvalidEntry(s("empty")),
                Some("change"),
            ),
            (
                "UnknownSession",
                SessionError::UnknownSession {
                    attempted: s("zz99"),
                },
                Some("change"),
            ),
            (
                "Closed (abandoned)",
                SessionError::Closed {
                    attempted: s("zz99"),
                    state: SessionState::Abandoned,
                    displaced_by: None,
                },
                Some("change"),
            ),
            (
                "Closed (displaced)",
                SessionError::Closed {
                    attempted: s("zz99"),
                    state: SessionState::Abandoned,
                    displaced_by: Some(jojobot_domain::session::Sid("yy88".into())),
                },
                Some("change"),
            ),
            (
                "Closed (wrapped)",
                SessionError::Closed {
                    attempted: s("zz99"),
                    state: SessionState::Wrapped,
                    displaced_by: None,
                },
                Some("change"),
            ),
            (
                "NotWrapped",
                SessionError::NotWrapped {
                    attempted: s("zz99"),
                    state: SessionState::Active,
                },
                Some("change"),
            ),
            (
                "NoEntries",
                SessionError::NoEntries {
                    attempted: s("zz99"),
                },
                Some("change"),
            ),
            (
                "NotABeat",
                SessionError::NotABeat {
                    attempted: s("e1"),
                    session: s("zz99"),
                },
                Some("change"),
            ),
            (
                "KindsNeverLoaded",
                SessionError::KindsNeverLoaded,
                Some("person"),
            ),
            ("Conflict", SessionError::Conflict, Some("retry")),
            // **A store that could not be reached is an outage, so the same call
            // may get past it; a store that answered and refused is a constraint
            // the caller's input broke, and the same call meets it again.** The
            // two words are pinned as words, not through the switch.
            (
                "Refused",
                SessionError::Refused(s("a key held twice")),
                Some("change"),
            ),
            (
                "Store",
                SessionError::Store(s("connection refused")),
                Some("retry"),
            ),
            (
                "Unreadable",
                SessionError::Unreadable {
                    what: s("its start time is no time"),
                },
                Some("person"),
            ),
        ]
    }

    /// 🚨 **Every refusal kind the session lane answers wears its word.** One
    /// row per kind, each reddening alone. A session that is closed or missing
    /// is a call that has to change; a kind set nothing re-reads is a person's;
    /// a collision or a storage failure is a retry. Held against the match,
    /// against the blocked answer the lane serves, and against the protocol
    /// error the backstop raises.
    #[test]
    fn every_refusal_kind_in_the_session_lane_wears_its_word() {
        for (label, error, word) in session_refusal_rows() {
            assert_eq!(
                session_fix_by(&error).map(FixBy::as_token),
                word,
                "{label}: the match and the row disagree"
            );
        }
        for (label, error, word) in session_refusal_rows() {
            match session_declined(error, "zz99") {
                Ok(answered) => assert_word(label, &answered, word),
                Err(raised) => assert_error_word(label, &raised, word),
            }
        }
        for (label, error, word) in session_refusal_rows() {
            let raised = session_error(error);
            assert_error_word(label, &raised, word);
        }
        assert_fix_by(
            "session_nothing_to_amend",
            &session_nothing_to_amend(),
            "change",
        );
    }

    /// **A refusal for stored damage met while reading ANOTHER run names that run.**
    /// The caller's own name must not appear: the repair is aimed at the damaged
    /// run, and the healthy run that asked is not to blame. The paired positive is
    /// every other kind, which keeps the caller's name through the same function.
    #[test]
    fn a_damaged_run_read_by_address_is_named_and_the_caller_is_not() {
        let target = jojobot_domain::session::SessionId("tgt7".into());
        let refused = session_declined_for(
            SessionError::Unreadable {
                what: "one of its changes is of a kind this build does not know".into(),
            },
            &target,
            "calr",
        )
        .expect("an answer");
        let body = json_of(&refused);
        let said = body.to_string();
        assert_eq!(body["status"], "blocked", "{said}");
        assert_eq!(body["wrote"], false, "{said}");
        assert_eq!(body["fix_by"], "person", "{said}");
        assert!(
            said.contains("tgt7"),
            "the damaged run is not named: {said}"
        );
        assert!(!said.contains("calr"), "the caller is blamed: {said}");

        let closed = session_declined_for(
            SessionError::Closed {
                attempted: "tgt7".into(),
                state: SessionState::Abandoned,
                displaced_by: None,
            },
            &target,
            "calr",
        )
        .expect("an answer");
        assert!(
            json_of(&closed).to_string().contains("calr"),
            "every other kind keeps the caller's name"
        );
    }
}
