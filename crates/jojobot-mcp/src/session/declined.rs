//! **The session context's refusals.**
//!
//! Its half of "a miss is an answer, not a failure": an id that names nothing,
//! a session that is closed, and an amend with nothing to amend all come back
//! in the guards' one shape.

use super::*;

/// An amend on a session that has not begun. Refused rather than turned into a
/// first entry.
pub(crate) fn session_nothing_to_amend() -> Answer {
    // True of both ways to get here: a bot with no session at all has
    // nothing written yet; a bot whose last session was wrapped or abandoned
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

    crate::answer::refuse(
        "SessionNothingToAmend",
        how_to_proceed,
        None,
        serde_json::json!({}),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::harness::*;
    use serde_json::json;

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
                .call("amend_journal", json!({"entry": "a correction","sid": sid}))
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
            .call(
                "journal",
                json!({"entry": "set out to read the box","sid": started.clone()}),
            )
            .await
            .expect("the first beat lands");
        let empty_entry = jojobot
            .call("journal", json!({"entry": "   ","sid": started}))
            .await
            .expect("a caller mistake is an answer, not a protocol failure");

        // Refused while the session is being opened, before any entry exists.
        // A second identity, because a bot with a run in flight is offered it
        // back rather than handed a fresh handle.
        make_bot(&jojobot, "delta").await;
        let fresh = booted(&jojobot, "delta").await;
        let bad_focus = jojobot
            .call("journal", json!({"entry": "set out to read the box","focus": "reading `the box`","sid": fresh}))
            .await
            .expect("a caller mistake is an answer, not a protocol failure");

        let said = |e: MemoryError| e.to_string();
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

    #[test]
    fn a_run_with_nothing_to_amend_is_a_call_to_change() {
        assert_fix_by("nothing to amend", &session_nothing_to_amend(), "change");
    }
}
