use super::*;
use crate::harness::*;
use crate::memory::recall::FollowArgs;
use crate::memory::testing::*;
use crate::session::testing::journal_entry;
use jojobot_domain::memory::types::{Field, ValueType};

/// 🚨 **A rewrite says what it did NOT destroy**, because a caller that
/// does not know keeps its hands off.
///
/// The line said the words a rewrite replaced were "not kept", and while
/// that was true a session met a conflicting claim, would not overwrite it
/// on a guess, and wrote nothing at all. A claim's writes are kept now and
/// a caller can read them back — and a surface that does not say so leaves
/// the caution in place with nothing behind it.
///
/// The needle is the ARGUMENT that reads them, not a sentence: a phrase
/// breaks when the wording improves and proves nothing.
#[tokio::test]
async fn a_rewrite_says_the_words_it_replaced_are_still_readable() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "works at the old place")).await;

    let edited = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("works at the new place".into()),
                ..update_args("person:alpha#f1")
            }))
            .await
            .expect("update ok"),
    );
    let said = edited["postcondition"]
        .as_str()
        .expect("an edit answers with a postcondition");
    assert!(
        said.contains("history_record"),
        "the receipt does not say how to read what the claim used to say: {said}"
    );
    assert!(
        said.contains("person:alpha#f1"),
        "…and it names the record to ask for: {said}"
    );
    assert!(
        !said.contains("not kept"),
        "the receipt still says the old words are gone, and they are not: {said}"
    );
}

/// **A session that wrote a claim keeps its provenance when it rewrites the
/// words without sending one; another session must restate an observation's, and
/// an edit that leaves the words alone keeps it.** New words say how they are
/// known, unless the session that already stood behind the claim is the one
/// rewriting, or the claim is an inference, which stays one.
#[tokio::test]
async fn another_session_rewriting_the_words_must_restate_provenance() {
    let jojobot = handler();
    capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("observation".into()),
            fields: Some(
                [("read_from".to_string(), "the kiln log".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("alpha", "works at the old place")
        },
    )
    .await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("inference".into()),
            ..capture_args("alpha", "lives near the old place")
        },
    )
    .await;
    let other = as_bot(&jojobot, "gamma");
    let by_other = |edit: UpdateFactArgs| {
        let jojobot = &jojobot;
        let sid = other.clone();
        async move {
            json_of(
                &jojobot
                    .update_fact(Parameters(UpdateFactArgs {
                        sid: Some(sid),
                        ..edit
                    }))
                    .await
                    .expect("a refusal is an answer"),
            )
        }
    };

    let refused = by_other(UpdateFactArgs {
        content: Some("works at the new place".into()),
        ..update_args("person:alpha#f1")
    })
    .await;
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");
    assert!(
        refused["how_to_proceed"]
            .as_str()
            .expect("a way forward")
            .contains("provenance"),
        "the refusal names provenance: {refused}"
    );

    // A details-only edit by the same other session says nothing new about the
    // words, so it lands and the claim keeps its provenance.
    let kept = by_other(UpdateFactArgs {
        details: Some("a note about the old place".into()),
        ..update_args("person:alpha#f1")
    })
    .await;
    assert_ne!(kept["status"], "blocked", "{kept}");
    let claim = recalled_claim(&jojobot).await;
    assert_eq!(claim["provenance"], "observation", "{claim}");
    assert_eq!(claim["content"], "works at the old place", "{claim}");

    // The writer's own session rewrites the words without sending provenance and
    // keeps it.
    let own = update_ok(
        &jojobot,
        UpdateFactArgs {
            content: Some("works at the new place".into()),
            ..update_args("person:alpha#f1")
        },
    )
    .await;
    assert_eq!(own["provenance"], "observation", "{own}");
    assert_eq!(own["content_head"], "works at the new place", "{own}");

    // **An inference is not asked**: another session rewrites it and it stays one.
    let guess = by_other(UpdateFactArgs {
        content: Some("lives near the new place".into()),
        ..update_args("person:alpha#f2")
    })
    .await;
    assert_ne!(guess["status"], "blocked", "{guess}");
    assert_eq!(guess["provenance"], "inference", "{guess}");
}

/// 🚨 **Negating a claim about something that already happened names the
/// other path, at the moment somebody is reading a receipt.**
///
/// A run told that somebody was never at an event rewrote the claim in
/// place, twice, in two paid runs — the shape rule 58 taught before it
/// was killed. **The past does not change**, so a claim about a past
/// event turning into its own negation is the one shape where the edit
/// is usually the wrong verb: archive, with retract or an ordinary edit
/// setting the status, is what either reason for it calls for now.
///
/// ⛔️ **It is a line, never a gate.** A word search for a negation can be
/// wrong in either direction, so refusing on it would be worse than the
/// defect it catches.
///
/// ⚠️ **The paired negative is what keeps the line worth reading**: an
/// ordinary rewrite, and a negation of a claim that is not about a past
/// event, both come back without it. A receipt that always says it is a
/// receipt nobody reads.
#[tokio::test]
async fn negating_a_past_event_names_retraction_and_nothing_else_does() {
    let jojobot = handler();
    ensure(&jojobot, "event:leaving-party").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            recorded_at: Some("2026-03-01".into()),
            shape: Some("attendance".into()),
            object: Some("event:leaving-party".into()),
            ..capture_args("alpha", "was at the leaving party")
        },
    )
    .await;
    // An ordinary claim on the same thing, about no event at all.
    capture_ok(
        &jojobot,
        CaptureArgs {
            recorded_at: Some("2026-03-01".into()),
            ..capture_args("alpha", "closes the shop at six")
        },
    )
    .await;

    let said = async |address: &str, content: &str| {
        json_of(
            &jojobot
                .update_fact(Parameters(UpdateFactArgs {
                    provenance: Some("inference".to_string()),
                    content: Some(content.into()),
                    ..update_args(address)
                }))
                .await
                .expect("update ok"),
        )["postcondition"]
            .as_str()
            .expect("an edit answers with a postcondition")
            .to_string()
    };

    let negated = said("person:alpha#f1", "was NOT at the leaving party").await;
    assert!(
        negated.contains("retract"),
        "a claim about a past event was negated and the other path went unnamed: {negated}"
    );

    // ⚠️ **The negative, on the same store.** A claim about no event,
    // negated: the world changed, which is what a rewrite is for.
    let ordinary = said("person:alpha#f2", "does NOT close the shop at six").await;
    assert!(
        !ordinary.contains("retract"),
        "every negation names retraction, so the line says nothing: {ordinary}"
    );

    // A contraction says no exactly as the word does, and a caller writes
    // one as readily. **On a claim of its own**, because f1 already says
    // NOT: negating what is already negative adds nothing.
    capture_ok(
        &jojobot,
        CaptureArgs {
            recorded_at: Some("2026-03-01".into()),
            shape: Some("attendance".into()),
            object: Some("event:leaving-party".into()),
            ..capture_args("alpha", "stayed to the end of the leaving party")
        },
    )
    .await;
    let shortened = said("person:alpha#f3", "wasn't there at the end").await;
    assert!(
        shortened.contains("retract"),
        "a contraction negates and went unnoticed: {shortened}"
    );

    // …and an ordinary rewrite of the event claim, which is not a negation.
    let reworded = said("person:alpha#f1", "was at the leaving party, briefly").await;
    assert!(
        !reworded.contains("retract"),
        "a rewrite that negates nothing named retraction: {reworded}"
    );
}

/// **An edit says what it replaced and what it left alone.**
///
/// This is the verb that makes `capture`'s line worth believing. `capture`
/// appends and `update_fact` rewrites in place, so a postcondition that
/// read *nothing was changed* on both would be a false promise on one of
/// them — and a false promise in the one place a caller has been taught to
/// trust is worse than no line at all.
///
/// **Three shapes in one case, because the line is computed from the
/// patch**: a rewrite names the record it replaced and counts what it left
/// alone; a clear names the keys it took off; a rewrite that clears nothing
/// names none. A constant cannot produce all three.
#[tokio::test]
async fn an_update_says_what_it_replaced_and_what_it_left_alone() {
    let jojobot = handler();
    let first = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("mood".to_string(), "delighted".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("person:alpha", "said the kiln was lit")
        },
    )
    .await;
    capture_ok(
        &jojobot,
        capture_args("person:alpha", "said the flue was the problem"),
    )
    .await;
    let address = address_of(&first);

    let rewritten = update_ok(
        &jojobot,
        UpdateFactArgs {
            provenance: Some("inference".to_string()),
            content: Some("said the kiln was NOT lit — confirmed".into()),
            ..update_args(&address)
        },
    )
    .await;
    let replaced = postcondition_line(&rewritten);
    assert!(
        replaced.contains(&address),
        "the line has to name the record this call rewrote: {rewritten}",
    );
    assert!(
        replaced.contains('1'),
        "…and how much on this thing it left alone: {rewritten}",
    );
    assert!(
        !replaced.contains("mood"),
        "this call took no key off, so the line names none: {rewritten}",
    );

    let cleared = update_ok(
        &jojobot,
        UpdateFactArgs {
            clear_fields: Some(vec!["mood".into()]),
            ..update_args(&address)
        },
    )
    .await;
    assert!(
        postcondition_line(&cleared).contains("mood"),
        "this call DID remove something, and a line that cannot say so is the false promise \
             the computed line exists to avoid: {cleared}",
    );
}

/// **A key cleared and set again in one call is replaced, not withdrawn.** The
/// claim ends up carrying the new value, so the receipt does not say the claim no
/// longer carries the key. Control: the same clear alone does say it.
#[tokio::test]
async fn a_key_cleared_and_set_again_in_one_call_is_not_reported_as_taken_off() {
    let jojobot = handler();
    let first = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("mood".to_string(), "delighted".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("person:alpha", "said the kiln was lit")
        },
    )
    .await;
    let address = address_of(&first);

    let replaced = update_ok(
        &jojobot,
        UpdateFactArgs {
            clear_fields: Some(vec!["mood".into()]),
            sets: Some(
                [("mood".to_string(), "furious".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..update_args(&address)
        },
    )
    .await;
    let line = postcondition_line(&replaced);
    assert!(
        !line.contains("no longer carries") && !line.contains("withdrawn"),
        "the claim carries the new value, so no key was taken off it: {replaced}",
    );

    let cleared = update_ok(
        &jojobot,
        UpdateFactArgs {
            clear_fields: Some(vec!["mood".into()]),
            ..update_args(&address)
        },
    )
    .await;
    assert!(
        postcondition_line(&cleared).contains("no longer carries"),
        "a clear alone still says what it took off: {cleared}",
    );
}

/// The postcondition line of a receipt, which every write carries.
fn postcondition_line(body: &serde_json::Value) -> String {
    body["postcondition"]
        .as_str()
        .unwrap_or_else(|| panic!("a write states what now stands: {body}"))
        .to_string()
}

/// 🚨 **An edit made against a revision the claim has moved past is
/// refused, says so with `retry`, names the revision now current and the read
/// that shows what changed — and writes nothing.**
///
/// Revision is the count `recall` serves as `revision_count`, so the numbers
/// in the refusal are the numbers a caller read. **Both halves in one case**:
/// the edit against the current revision lands, the one against the revision
/// it has passed does not, and the claim holds the first.
#[tokio::test]
async fn an_edit_against_a_stale_revision_is_refused_with_retry_and_the_current_revision() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "works at the old place")).await;

    let landed = update_ok(
        &jojobot,
        UpdateFactArgs {
            provenance: Some("inference".into()),
            content: Some("works at the second place".into()),
            expected_revision: Some(1),
            ..update_args("person:alpha#f1")
        },
    )
    .await;
    assert_eq!(
        landed["content_head"], "works at the second place",
        "{landed}"
    );

    let refused = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".into()),
                content: Some("works at the third place".into()),
                expected_revision: Some(1),
                ..update_args("person:alpha#f1")
            }))
            .await
            .expect("a stale edit is an answer, not an error"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");
    assert_eq!(refused["fix_by"], "retry", "{refused}");
    let way = refused["how_to_proceed"].as_str().expect("a way forward");
    assert!(
        way.contains("expected_revision: 2"),
        "the refusal does not name the revision now current: {way}"
    );
    assert!(
        way.contains("history_record"),
        "the refusal does not name the read that shows what changed: {way}"
    );

    let current = update_ok(
        &jojobot,
        UpdateFactArgs {
            provenance: Some("inference".into()),
            content: Some("works at the third place".into()),
            expected_revision: Some(2),
            ..update_args("person:alpha#f1")
        },
    )
    .await;
    assert_eq!(
        current["content_head"], "works at the third place",
        "{current}"
    );
}

/// **The revision on its own is not a change**, so naming it does not turn an
/// empty edit into a write. Without this a caller could append a write to a
/// claim's history by sending only the number it read.
#[tokio::test]
async fn an_expected_revision_alone_still_names_no_change() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "works at the old place")).await;
    let refused = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                expected_revision: Some(1),
                ..update_args("person:alpha#f1")
            }))
            .await
            .expect("an answer"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert!(
        refused["how_to_proceed"]
            .as_str()
            .is_some_and(|way| way.contains("keep")),
        "the refusal for an empty edit names keep: {refused}"
    );
}

/// A claim for the find/replace cases: the content is one line, the details are
/// three paragraphs, so a rewrite of the text around a match shows.
const PARAGRAPHS: &str = "first paragraph\n\nsecond paragraph has a typo in it\n\nthird paragraph";

async fn claim_with_details(jojobot: &Jojobot) {
    capture_ok(
        jojobot,
        CaptureArgs {
            details: Some(PARAGRAPHS.into()),
            provenance: Some("inference".into()),
            ..capture_args("alpha", "a line with a typo")
        },
    )
    .await;
}

/// The claim `person:alpha#f1` as `recall` serves it.
async fn recalled_claim(jojobot: &Jojobot) -> serde_json::Value {
    // The details are what these cases compare, so the read asks for them.
    let mut args = recall_args("person:alpha");
    args.details = Some(true);
    let body = json_of(&jojobot.recall(Parameters(args)).await.expect("recall ok"));
    body["objects"][0]["facts"][0].clone()
}

fn find_args(field: &str, find: &str, replace: &str) -> UpdateFactArgs {
    UpdateFactArgs {
        provenance: Some("inference".into()),
        find: Some(find.into()),
        replace: Some(replace.into()),
        field: Some(field.into()),
        ..update_args("person:alpha#f1")
    }
}

/// 🚨 **A unique find in the details lands, and every other byte of the
/// details is unchanged.** The whole text is asserted. The content is not
/// touched either.
#[tokio::test]
async fn a_unique_find_in_the_details_changes_that_span_and_nothing_else() {
    let jojobot = handler_with_mentions();
    claim_with_details(&jojobot).await;

    update_ok(&jojobot, find_args("details", "a typo", "a fix")).await;

    let claim = recalled_claim(&jojobot).await;
    assert_eq!(
        claim["details"], "first paragraph\n\nsecond paragraph has a fix in it\n\nthird paragraph",
        "{claim}"
    );
    assert_eq!(claim["content"], "a line with a typo", "{claim}");
}

/// **The same edit on the content**, where the details hold the same words and
/// are left alone.
#[tokio::test]
async fn a_unique_find_in_the_content_leaves_the_details_alone() {
    let jojobot = handler_with_mentions();
    claim_with_details(&jojobot).await;

    update_ok(&jojobot, find_args("content", "a typo", "a fix")).await;

    let claim = recalled_claim(&jojobot).await;
    assert_eq!(claim["content"], "a line with a fix", "{claim}");
    assert_eq!(claim["details"], PARAGRAPHS, "{claim}");
}

/// 🚨 **A find that matches twice is refused naming the count, and the text is
/// unchanged.** Paired with the positive above, so a build that refused every
/// find would not satisfy it. The first match is not taken.
#[tokio::test]
async fn a_find_that_matches_twice_is_refused_with_the_count_and_the_text_stays() {
    let jojobot = handler_with_mentions();
    claim_with_details(&jojobot).await;

    let refused = json_of(
        &jojobot
            .update_fact(Parameters(find_args("details", "paragraph", "part")))
            .await
            .expect("an answer"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["matches"], 3, "{refused}");
    assert_eq!(refused["fix_by"], "change", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");
    assert_eq!(recalled_claim(&jojobot).await["details"], PARAGRAPHS);
}

/// **A find that matches nothing is refused with a count of 0, and the text is
/// unchanged.** The match is exact, so a different case is no match.
#[tokio::test]
async fn a_find_that_matches_nothing_is_refused_with_a_count_of_zero() {
    let jojobot = handler_with_mentions();
    claim_with_details(&jojobot).await;

    let refused = json_of(
        &jojobot
            .update_fact(Parameters(find_args("details", "A TYPO", "a fix")))
            .await
            .expect("an answer"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["matches"], 0, "{refused}");
    assert_eq!(recalled_claim(&jojobot).await["details"], PARAGRAPHS);
}

/// 🚨 **The receipt shows what was lost.** It names the exact words removed and
/// the exact words inserted, the bytes before and after, and where the inserted
/// words are in the new text. **The negative is the whole text**: a receipt that
/// is right about the span while the edit rewrote its surroundings would pass
/// the positive alone.
#[tokio::test]
async fn the_receipt_of_a_find_shows_the_removed_and_inserted_words() {
    let jojobot = handler_with_mentions();
    claim_with_details(&jojobot).await;

    let receipt = update_ok(&jojobot, find_args("details", "a typo", "a fix")).await;

    let edit = &receipt["text_edit"];
    assert_eq!(edit["field"], "details", "{receipt}");
    assert_eq!(edit["removed"], "a typo", "{receipt}");
    assert_eq!(edit["inserted"], "a fix", "{receipt}");
    assert_eq!(edit["bytes_before"], PARAGRAPHS.len(), "{receipt}");
    assert_eq!(edit["bytes_after"], PARAGRAPHS.len() - 1, "{receipt}");
    let start = PARAGRAPHS.find("a typo").expect("the words are there");
    assert_eq!(edit["changed_span"]["start"], start, "{receipt}");
    assert_eq!(
        edit["changed_span"]["end"],
        start + "a fix".len(),
        "{receipt}"
    );
    assert!(
        edit.get("removed_cut").is_none() && edit.get("inserted_cut").is_none(),
        "words within the bound are shown whole and are not marked cut: {receipt}"
    );
    assert_eq!(
        recalled_claim(&jojobot).await["details"],
        "first paragraph\n\nsecond paragraph has a fix in it\n\nthird paragraph"
    );
}

/// **Words over the bound are shown cut, and the receipt says so and says how
/// long they were.** A cut that marked nothing would read as the whole.
#[tokio::test]
async fn removed_words_over_the_bound_are_shown_cut_and_marked() {
    let jojobot = handler_with_mentions();
    let long = "x".repeat(900);
    capture_ok(
        &jojobot,
        CaptureArgs {
            details: Some(format!("keep {long} keep")),
            provenance: Some("inference".into()),
            ..capture_args("alpha", "a line")
        },
    )
    .await;

    let receipt = update_ok(&jojobot, find_args("details", &long, "short")).await;

    let edit = &receipt["text_edit"];
    assert_eq!(edit["removed_cut"], true, "{receipt}");
    assert_eq!(edit["removed_bytes"], 900, "{receipt}");
    let shown = edit["removed"].as_str().expect("the words shown");
    assert!(shown.len() < 900 && long.starts_with(shown), "{receipt}");
    assert_eq!(edit["inserted"], "short", "{receipt}");
    assert_eq!(recalled_claim(&jojobot).await["details"], "keep short keep");
}

/// **A call that does not say what it edits is refused, and nothing is
/// written.** Each of these is one mistake in the three arguments or in how
/// they sit beside a whole replacement of the same text.
#[tokio::test]
async fn a_find_call_that_is_not_whole_is_refused_and_writes_nothing() {
    let jojobot = handler_with_mentions();
    claim_with_details(&jojobot).await;
    // **Each broken call also carries a real change the find does not touch**, so
    // a build that let the call through would write it. Without that, a refusal of
    // "names no change" would stand in for the refusal under test, and a change
    // to the content would be refused by the same-text rule instead.
    let also = |args: UpdateFactArgs| UpdateFactArgs {
        happened_at: Some("2026-01-01".into()),
        ..args
    };
    let broken = [
        (
            "find without field",
            also(UpdateFactArgs {
                field: None,
                ..find_args("details", "a typo", "a fix")
            }),
        ),
        (
            "find without replace",
            also(UpdateFactArgs {
                replace: None,
                ..find_args("details", "a typo", "a fix")
            }),
        ),
        (
            "replace without find",
            also(UpdateFactArgs {
                find: None,
                ..find_args("details", "a typo", "a fix")
            }),
        ),
        ("an empty find", also(find_args("details", "", "a fix"))),
        (
            "a field that is no text",
            also(find_args("fields", "a typo", "a fix")),
        ),
        (
            "a whole replacement of the same text",
            UpdateFactArgs {
                details: Some("something else".into()),
                ..find_args("details", "a typo", "a fix")
            },
        ),
    ];
    for (what, args) in broken {
        let refused = json_of(
            &jojobot
                .update_fact(Parameters(args))
                .await
                .expect("an answer"),
        );
        assert_eq!(refused["status"], "blocked", "{what}: {refused}");
        assert_eq!(refused["fix_by"], "change", "{what}: {refused}");
        assert_eq!(refused["wrote"], false, "{what}: {refused}");
    }
    let untouched = recalled_claim(&jojobot).await;
    assert_eq!(untouched["details"], PARAGRAPHS);
    assert_eq!(untouched["content"], "a line with a typo");
    assert!(
        untouched["happened_at"].is_null(),
        "a refused call wrote its other change: {untouched}"
    );

    // **The other text may be replaced whole in the same call.** Without this the
    // refusal above could be a build that refuses any second argument.
    update_ok(
        &jojobot,
        UpdateFactArgs {
            content: Some("a whole new line".into()),
            ..find_args("details", "a typo", "a fix")
        },
    )
    .await;
    let claim = recalled_claim(&jojobot).await;
    assert_eq!(claim["content"], "a whole new line", "{claim}");
    assert_eq!(
        claim["details"],
        "first paragraph\n\nsecond paragraph has a fix in it\n\nthird paragraph"
    );
}

/// **A find composes with `expected_revision`, and works without it.** A claim
/// written since the revision the caller read is refused with `retry` before the
/// words are looked at, and the revision now current lands.
#[tokio::test]
async fn a_find_composes_with_the_revision_the_caller_read() {
    let jojobot = handler_with_mentions();
    claim_with_details(&jojobot).await;
    // Revision 2: somebody else corrected the content.
    update_ok(
        &jojobot,
        UpdateFactArgs {
            provenance: Some("inference".into()),
            content: Some("a corrected line".into()),
            ..update_args("person:alpha#f1")
        },
    )
    .await;

    let stale = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                expected_revision: Some(1),
                ..find_args("details", "a typo", "a fix")
            }))
            .await
            .expect("an answer"),
    );
    assert_eq!(stale["status"], "blocked", "{stale}");
    assert_eq!(stale["fix_by"], "retry", "{stale}");
    assert_eq!(recalled_claim(&jojobot).await["details"], PARAGRAPHS);

    update_ok(
        &jojobot,
        UpdateFactArgs {
            expected_revision: Some(2),
            ..find_args("details", "a typo", "a fix")
        },
    )
    .await;
    assert_eq!(
        recalled_claim(&jojobot).await["details"],
        "first paragraph\n\nsecond paragraph has a fix in it\n\nthird paragraph"
    );
}

/// 🚨 **A find is applied to the text it read, and the write that carries it is
/// refused when the claim was written in between.** A second session edits the
/// claim right after this call reads it. The find would still match, so only
/// the revision of the read stands between the call and a write over the other
/// session's edit. The call is refused with `retry`, nothing of it is written,
/// and sent again it reads the claim as it is now and lands.
#[tokio::test]
async fn a_find_is_refused_when_the_claim_is_written_between_the_read_and_the_write() {
    let memory = Arc::new(InMemoryMemory::booted());
    let jojobot = handler_over_mentions(memory.clone());
    claim_with_details(&jojobot).await;
    let racing = Jojobot::new(
        Arc::new(jojobot_domain::memory::mention::Mentioning::new(Arc::new(
            MovesAfterTheRead::new(memory),
        ))),
        Arc::new(SpySearch::default()),
        Arc::new(jojobot_domain::mailbox::testing::InMemoryMailboxes::knowing_any_owner()),
        Arc::new(jojobot_domain::session::testing::InMemorySessions::new()),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    );

    let refused = json_of(
        &racing
            .update_fact(Parameters(find_args("details", "a typo", "a fix")))
            .await
            .expect("an answer"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["fix_by"], "retry", "{refused}");
    // **The caller sent no revision, so the refusal does not talk about one.**
    // It says the text changed while the edit was being applied, names the
    // revision the claim is at now, and names the read.
    let way = refused["how_to_proceed"].as_str().expect("a way forward");
    assert!(!way.contains("made against"), "{way}");
    assert!(!way.contains("expected_revision"), "{way}");
    assert!(way.contains("revision 2"), "{way}");
    assert!(way.contains("history_record"), "{way}");
    let claim = recalled_claim(&jojobot).await;
    assert_eq!(
        claim["details"], PARAGRAPHS,
        "the refused edit wrote nothing"
    );
    assert_eq!(
        claim["content"], "moved on while the text was read",
        "{claim}"
    );

    update_ok(&racing, find_args("details", "a typo", "a fix")).await;
    assert_eq!(
        recalled_claim(&jojobot).await["details"],
        "first paragraph\n\nsecond paragraph has a fix in it\n\nthird paragraph"
    );
}

/// **The pair of the case above: a caller that DID send a revision keeps the
/// wording that talks about it.** The claim is written right after the call
/// reads it, and the revision the caller named is the one it is refused on.
#[tokio::test]
async fn a_find_that_named_a_revision_is_refused_in_the_words_about_that_revision() {
    let memory = Arc::new(InMemoryMemory::booted());
    let jojobot = handler_over_mentions(memory.clone());
    claim_with_details(&jojobot).await;
    let racing = Jojobot::new(
        Arc::new(jojobot_domain::memory::mention::Mentioning::new(Arc::new(
            MovesAfterTheRead::new(memory),
        ))),
        Arc::new(SpySearch::default()),
        Arc::new(jojobot_domain::mailbox::testing::InMemoryMailboxes::knowing_any_owner()),
        Arc::new(jojobot_domain::session::testing::InMemorySessions::new()),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    );

    let refused = json_of(
        &racing
            .update_fact(Parameters(UpdateFactArgs {
                expected_revision: Some(1),
                ..find_args("details", "a typo", "a fix")
            }))
            .await
            .expect("an answer"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["fix_by"], "retry", "{refused}");
    let way = refused["how_to_proceed"].as_str().expect("a way forward");
    assert!(way.contains("made against revision 1"), "{way}");
    assert!(way.contains("expected_revision: 2"), "{way}");
    assert_eq!(recalled_claim(&jojobot).await["details"], PARAGRAPHS);
}

/// 🚨 **A key sent as an own field and then named in `sets` MOVES in one call.**
///
/// Paid runs left a key under `fields` that the thing needed, and the only way
/// out was a clear and a second write. Now `update_fact` with `sets` naming a key
/// the claim holds as its own moves it, nothing is refused, the thing holds the
/// key from that write, and the receipt says it moved.
///
/// **Both halves**: before the move the thing does not hold the key (so a build
/// that never kept it off would pass the second half alone), and after it the
/// claim reads the key under `sets` and no longer under `fields`.
#[tokio::test]
async fn an_own_key_named_in_sets_moves_to_the_thing_in_one_call() {
    let jojobot = handler();
    capture_ok(
        &jojobot,
        CaptureArgs {
            fields: Some(
                [("mood".to_string(), "delighted".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("person:alpha", "the kiln was lit")
        },
    )
    .await;
    let recalled = |jojobot: &Jojobot| {
        let jojobot = jojobot.clone();
        async move {
            json_of(
                &jojobot
                    .recall(Parameters(recall_args("person:alpha")))
                    .await
                    .expect("recall ok"),
            )
        }
    };
    let before = recalled(&jojobot).await;
    assert!(
        before["objects"][0]["fields"]["mood"].is_null(),
        "before the move the thing does not hold it: {before}"
    );
    assert_eq!(
        before["objects"][0]["facts"][0]["fields"]["mood"], "delighted",
        "{before}"
    );

    let moved = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [("mood".to_string(), "delighted".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args("person:alpha#f1")
            }))
            .await
            .expect("an answer"),
    );
    assert_ne!(
        moved["status"], "blocked",
        "the move is not refused: {moved}"
    );
    assert_eq!(
        moved["moved_to_sets"],
        serde_json::json!(["mood"]),
        "{moved}"
    );
    assert!(
        moved.get("a_key_stayed_off_the_thing").is_none(),
        "nothing stayed off the thing on this write: {moved}"
    );

    let after = recalled(&jojobot).await;
    assert_eq!(
        after["objects"][0]["fields"]["mood"], "delighted",
        "after the move the thing holds it: {after}"
    );
    assert_eq!(
        after["objects"][0]["facts"][0]["sets"]["mood"], "delighted",
        "{after}"
    );
    assert!(
        after["objects"][0]["facts"][0]["fields"]["mood"].is_null(),
        "and the claim no longer carries it as an own field: {after}"
    );

    // **A key that was never an own field does not report a move**, so the
    // receipt's list is the keys that moved and not the keys that were sent.
    let plain = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [("weather".to_string(), "clear".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args("person:alpha#f1")
            }))
            .await
            .expect("an answer"),
    );
    assert!(plain.get("moved_to_sets").is_none(), "{plain}");
    // **The negative is read beside the positive it depends on**: the write landed,
    // and the thing holds the setting it set. A refused call also reports no move,
    // so the absence above says nothing until this is true.
    assert_ne!(plain["status"], "blocked", "the write landed: {plain}");
    let settled = recalled(&jojobot).await;
    assert_eq!(
        settled["objects"][0]["fields"]["weather"], "clear",
        "the thing holds the new setting: {settled}"
    );
    assert_eq!(
        settled["objects"][0]["fields"]["mood"], "delighted",
        "and the one that moved before: {settled}"
    );
}

/// Update through the handler, expecting the guard to wave it through.
async fn update_ok(jojobot: &Jojobot, args: UpdateFactArgs) -> serde_json::Value {
    let body = json_of(
        &jojobot
            .update_fact(Parameters(args))
            .await
            .expect("update_fact ok"),
    );
    assert_ne!(body["status"], "blocked", "the guard blocked: {body}");
    body
}

/// **The clause about what was left alone reads as English, and vanishes
/// when there is nothing to leave alone.**
///
/// A real model read *"The 0 other records on thing:floor-pump are as they
/// were"* off this line in a paid run — a reassurance about an empty set,
/// on the one call in that year where the agent overwrote an account it
/// should have kept. **Three edges, because the count decides both the
/// noun and the verb**, and a line that announces itself as generated
/// spends the trust it was added to build.
#[tokio::test]
async fn what_an_edit_left_alone_reads_as_english_at_every_count() {
    let jojobot = handler();
    let only = capture_ok(
        &jojobot,
        capture_args("person:alpha", "said the kiln was lit"),
    )
    .await;

    // Nothing else stands on the thing, so the clause is not there at all.
    let alone = update_ok(
        &jojobot,
        UpdateFactArgs {
            provenance: Some("inference".to_string()),
            content: Some("said the kiln was NOT lit".into()),
            ..update_args(&address_of(&only))
        },
    )
    .await;
    let line = postcondition_line(&alone);
    assert!(
        !line.contains(" 0 "),
        "a reassurance about an empty set: {line}",
    );

    capture_ok(
        &jojobot,
        capture_args("person:alpha", "and the flue was blocked"),
    )
    .await;
    let one = postcondition_line(
        &update_ok(
            &jojobot,
            UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("the kiln was cold all week".into()),
                ..update_args(&address_of(&only))
            },
        )
        .await,
    );
    assert!(
        one.contains("1 other record is") || one.contains("1 other record on person:alpha is"),
        "singular noun with a plural verb: {one}",
    );

    capture_ok(&jojobot, capture_args("person:alpha", "and the door stuck")).await;
    let two = postcondition_line(
        &update_ok(
            &jojobot,
            UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("the kiln is lit again".into()),
                ..update_args(&address_of(&only))
            },
        )
        .await,
    );
    assert!(
        two.contains("2 other records") && two.contains("are as they were"),
        "…and the plural still has to be plural: {two}",
    );
}

/// **A field is set and cleared in place, and a plain recall shows it.**
///
/// Edit-in-place is the surface the model puts in front of an agent: it
/// edits and it sees the record change. This is that surface reaching the
/// one part of a record it could not reach — a record's fields could only
/// be written by the call that created it, so a key that turned out wrong
/// meant a second record beside the first.
///
/// **Set and clear are separate arguments** rather than one bag where an
/// empty value means "remove". An empty value is a value somebody wrote,
/// and the two moves must not be spelled the same.
/// **A clear that would drop the thing below a type it answers is blocked,
/// and the same clear on a thing that answers nothing goes through.**
///
/// Strict is a floor: what a type asks for has to survive. The pairing is
/// the point — a build that refused both would pass the first half and
/// make a half-described thing unrepairable, which is the failure the rule
/// is shaped to avoid.
#[tokio::test]
async fn a_clear_that_would_break_a_fit_is_blocked_and_says_what_it_would_cost() {
    let jojobot = handler();
    writing_as(&jojobot);
    // **A KIND, not a declared type.** What a write may take off a thing is
    // its own kind's question; a declared type is the vocabulary a caller
    // asks with and gates nothing.
    jojobot
        .memory
        .declare_kind(
            "thing",
            jojobot_domain::memory::types::Origin::Shipped,
            vec![
                Field::required("cost", ValueType::Number),
                Field::required("done_on", ValueType::Date),
            ],
        )
        .await
        .expect("a kind may name the keys its things keep");
    // A shipped kind rather than a new one: declaring a new kind fills the
    // set this process parses against, and every case beside this one that
    // stands a store up empties it again.

    let whole = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [
                    ("cost".to_string(), "40".to_string()),
                    ("done_on".to_string(), "2026-04-18".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            ..capture_args("thing:gravel-bike", "the annual service")
        },
    )
    .await;
    let refused = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                clear_fields: Some(vec!["cost".into()]),
                ..update_args(&address_of(&whole))
            }))
            .await
            .expect("a refusal is an answer, not a protocol failure"),
    );
    let advice = refused["how_to_proceed"]
        .as_str()
        .unwrap_or_else(|| panic!("a refusal carries its way forward: {refused}"));
    assert!(
        advice.contains("thing") && advice.contains("cost"),
        "the refusal names the kind and the key it would cost: {advice}"
    );
    assert_eq!(refused["wrote"], false, "{refused}");

    // The same clear, on a thing that answers no type: served. Nothing
    // here is protecting anything, and a record nobody can repair is worse
    // than a record with a key missing.
    let loose = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("cost".to_string(), "40".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("thing:road-bike", "somebody wrote down a price")
        },
    )
    .await;
    let edited = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                clear_fields: Some(vec!["cost".into()]),
                ..update_args(&address_of(&loose))
            }))
            .await
            .expect("update ok"),
    );
    assert_ne!(
        edited["status"], "blocked",
        "a thing that fits nothing has nothing to protect: {edited}"
    );
    assert_eq!(
        edited["fields_count"], 0,
        "…so the key comes off, and the count is what says so: {edited}"
    );
}

#[tokio::test]
async fn update_fact_sets_and_clears_a_field() {
    let jojobot = handler();
    let captured = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [
                    ("cost".to_string(), "40".to_string()),
                    ("done_on".to_string(), "2026-04-18".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            ..capture_args("alpha", "the annual service")
        },
    )
    .await;
    let address = address_of(&captured);

    let set = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [("cost".to_string(), "45".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    // **The receipt counts the keys rather than reading them back.** Two
    // is the answer to both halves at once: the key named was rewritten
    // rather than added, and the key the patch did not name is still
    // there. What each one HOLDS is read below, off the record.
    assert_eq!(set["sets_count"], 2, "{set}");
    assert_eq!(set["fields_count"], 0, "{set}");

    let cleared = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                clear_fields: Some(vec!["done_on".into()]),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert_eq!(
        cleared["sets_count"], 1,
        "the key named is gone and the other is not: {cleared}"
    );

    // …and both moves are on the record a later read takes, which is what
    // makes editing in place true rather than an answer's shape.
    let recalled = json_of(
        &jojobot
            .recall(Parameters(recall_args("person:alpha")))
            .await
            .expect("recall ok"),
    );
    assert_eq!(
        recalled["objects"][0]["facts"][0]["sets"],
        serde_json::json!({"cost": "45"}),
        "{recalled}"
    );
}

/// **The same mechanism, through a patch instead of a fresh capture.**
///
/// An edit is a write like any other, and the due moment it can move
/// does not care whether the write that moved it was a capture or a
/// patch — the case `capture.rs`'s own version of this proves for a
/// fresh record, this one proves for an existing one edited in place.
///
/// **The record starts as a plain testimony claim with no schedule on
/// it at all**, so the provenance this test reads is genuinely this
/// patch's own doing — not, as an earlier draft of this case got wrong,
/// a record that was already forced to inference the moment it was
/// captured with a complete schedule on it.
#[tokio::test]
async fn an_edit_that_moves_the_cadence_keeps_the_due_moment_current() {
    let jojobot = handler();
    ensure(&jojobot, "thing:kettle").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..add_args("rhythm", "descale", "descale")
        }))
        .await
        .expect("add ok");
    let captured = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            ..capture_args("rhythm:descale", "we should descale this regularly")
        },
    )
    .await;
    let address = address_of(&captured);

    // The patch ADDS the whole schedule at once, onto the SAME record —
    // this is the patch's own provenance forcing, not inherited.
    let opened = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [
                        ("cadence_days".to_string(), "7".to_string()),
                        ("advances_from".to_string(), "check_in_date".to_string()),
                        ("counts_from".to_string(), "2026-08-01".to_string()),
                    ]
                    .into_iter()
                    .collect(),
                ),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert_eq!(
        opened["provenance"], "inference",
        "the patch that completes the schedule computes a due moment, and overrides the \
             provenance this call named none of: {opened}",
    );

    // Now the case that matters: ONE input changes, on a second patch.
    let edited = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [("cadence_days".to_string(), "14".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert_eq!(
        edited["provenance"], "inference",
        "a moved due moment overrides the caller's own provenance on a patch too, though \
             this call named none of its own: {edited}",
    );

    let read = json_of(
        &jojobot
            .recall(Parameters(recall_args("rhythm:descale")))
            .await
            .expect("recall ok"),
    );
    assert_eq!(
        read["objects"][0]["fields"]["due_on"], "2026-08-15",
        "the cadence moved through a patch, not a fresh capture, and the stored due moment \
             moved with it: {read}",
    );
}

#[tokio::test]
async fn clearing_a_due_source_removes_its_stored_day_through_both_routes() {
    for route in ["clear_fields", "blank sets"] {
        let jojobot = handler();
        let captured = capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some([("decide_by".into(), "2026-09-01".into())].into()),
                ..capture_args("thing:kettle", "a decision has a day")
            },
        )
        .await;
        assert_eq!(
            fields_of(&jojobot, "thing:kettle").await["due_on"],
            "2026-09-01"
        );
        if route == "clear_fields" {
            update_ok(
                &jojobot,
                UpdateFactArgs {
                    clear_fields: Some(vec!["decide_by".into()]),
                    ..update_args(&address_of(&captured))
                },
            )
            .await;
        } else {
            capture_ok(
                &jojobot,
                CaptureArgs {
                    sets: Some([("decide_by".into(), String::new())].into()),
                    ..capture_args("thing:kettle", "the decision has no day")
                },
            )
            .await;
        }
        let held = fields_of(&jojobot, "thing:kettle").await;
        assert!(held.get("decide_by").is_none(), "{route}: {held}");
        assert!(held.get("due_on").is_none(), "{route}: {held}");
        let overdue = json_of(
            &jojobot
                .recall(Parameters(RecallArgs {
                    overdue: Some(super::recall::OverdueArgs {
                        as_of: Some("2026-12-31".into()),
                    }),
                    ..recall_args("thing:kettle")
                }))
                .await
                .expect("the due view reads"),
        );
        assert!(
            overdue["objects"].as_array().unwrap().is_empty(),
            "{route}: {overdue}"
        );
    }
}

/// **The mover could only ever say "here is a new date" — this proves
/// the other half, that it can also say "remove it".**
///
/// **Paired with the case above**: that one proves a changed cadence
/// still MOVES the due moment; this one proves a cleared one REMOVES
/// it — a build that only ever clears the value on every write would
/// pass this case and fail that one, and a build that only ever moves
/// it forward would pass that one and fail this.
///
/// The clear names `counts_from`, which flips the rhythm's answer from
/// `Due::On` to `Due::NotYetOpened` — the half-opened shape, not an
/// absent schedule — so the stale date left over from before the clear
/// is exactly the value nothing but this mechanism would ever remove.
#[tokio::test]
async fn clearing_a_schedule_key_removes_the_stale_due_moment() {
    let jojobot = handler();
    ensure(&jojobot, "thing:kettle").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..add_args("rhythm", "descale", "descale")
        }))
        .await
        .expect("add ok");
    let captured = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            ..capture_args("rhythm:descale", "we should descale this regularly")
        },
    )
    .await;
    let address = address_of(&captured);

    update_ok(
        &jojobot,
        UpdateFactArgs {
            sets: Some(
                [
                    ("cadence_days".to_string(), "7".to_string()),
                    ("advances_from".to_string(), "check_in_date".to_string()),
                    ("counts_from".to_string(), "2026-08-01".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            ..update_args(&address)
        },
    )
    .await;
    let opened = json_of(
        &jojobot
            .recall(Parameters(recall_args("rhythm:descale")))
            .await
            .expect("recall ok"),
    );
    assert_eq!(
        opened["objects"][0]["fields"]["due_on"], "2026-08-08",
        "the schedule this case clears has to actually be stored first: {opened}",
    );

    update_ok(
        &jojobot,
        UpdateFactArgs {
            clear_fields: Some(vec!["counts_from".into()]),
            ..update_args(&address)
        },
    )
    .await;
    let read = json_of(
        &jojobot
            .recall(Parameters(recall_args("rhythm:descale")))
            .await
            .expect("recall ok"),
    );
    assert!(
        read["objects"][0]["fields"].get("due_on").is_none(),
        "counts_from is gone, so the schedule reads NotYetOpened now — the due moment from \
             before the clear is stale and must not survive the write: {read}",
    );

    // Paired with the field-level check: the real attention read agrees
    // too, not only the stored key.
    let overdue = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                overdue: Some(super::recall::OverdueArgs {
                    as_of: Some("2026-12-31".into()),
                }),
                ..recall_args("rhythm:descale")
            }))
            .await
            .expect("recall ok"),
    );
    assert!(
        overdue["objects"]
            .as_array()
            .expect("objects is an array")
            .is_empty(),
        "a rhythm with no schedule is never owed, whatever a stale field used to say: \
             {overdue}",
    );
}

/// **Clearing `cadence_days` alone is refused, and clearing it with
/// `advances_from` leaves `counts_from` behind, which reads overdue rather
/// than never-due.** The postcondition names that key, and clearing it
/// too, as the receipt says to, actually reaches never-due — proven here
/// rather than asserted.
#[tokio::test]
async fn a_schedule_cleared_in_part_names_what_is_left_and_the_act_that_finishes_it() {
    let jojobot = handler();
    ensure(&jojobot, "thing:kettle").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..add_args("rhythm", "descale", "descale")
        }))
        .await
        .expect("add ok");
    let captured = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            ..capture_args("rhythm:descale", "we should descale this regularly")
        },
    )
    .await;
    let address = address_of(&captured);

    update_ok(
        &jojobot,
        UpdateFactArgs {
            sets: Some(
                [
                    ("cadence_days".to_string(), "7".to_string()),
                    ("advances_from".to_string(), "check_in_date".to_string()),
                    ("counts_from".to_string(), "2026-08-01".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            ..update_args(&address)
        },
    )
    .await;

    // **One trigger key cleared alone is refused**: it would leave the other
    // key holding half a schedule. Both together are a legal write, and it
    // leaves `counts_from` behind.
    let refused = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                clear_fields: Some(vec!["cadence_days".into()]),
                ..update_args(&address)
            }))
            .await
            .expect("a refusal is an answer"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");
    let half_cleared = update_ok(
        &jojobot,
        UpdateFactArgs {
            clear_fields: Some(vec!["cadence_days".into(), "advances_from".into()]),
            ..update_args(&address)
        },
    )
    .await;
    let said = postcondition_line(&half_cleared);
    assert!(
        said.contains("counts_from") && !said.contains("advances_from, counts_from"),
        "the postcondition must name the schedule key this write left behind: {said}",
    );

    // The rhythm now reads overdue with the fields it still holds,
    // exactly as a half-built schedule always has — not the quiet shape
    // the caller likely meant to reach.
    let after_half_clear = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                overdue: Some(super::recall::OverdueArgs {
                    as_of: Some("2026-08-02".into()),
                }),
                ..recall_args("rhythm:descale")
            }))
            .await
            .expect("recall ok"),
    );
    assert!(
        !after_half_clear["objects"]
            .as_array()
            .expect("objects is an array")
            .is_empty(),
        "half a schedule reads overdue rather than quiet: {after_half_clear}",
    );

    // The finishing act the postcondition points at: clear what is left.
    update_ok(
        &jojobot,
        UpdateFactArgs {
            clear_fields: Some(vec!["counts_from".into()]),
            ..update_args(&address)
        },
    )
    .await;
    let finished = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                overdue: Some(super::recall::OverdueArgs {
                    as_of: Some("2026-08-02".into()),
                }),
                ..recall_args("rhythm:descale")
            }))
            .await
            .expect("recall ok"),
    );
    assert!(
        finished["objects"]
            .as_array()
            .expect("objects is an array")
            .is_empty(),
        "clearing the keys the postcondition named actually reaches never-due: {finished}",
    );
}

/// **`counts_from` is not a trigger key.** Clearing it alone reaches
/// `Due::NotYetOpened` — the correct, quiet shape a declared,
/// not-yet-opened loop takes — and the postcondition must stay silent
/// about it, exactly as [`clearing_a_schedule_key_removes_the_stale_due_moment`]
/// already proves the due moment itself is removed rather than left
/// stale.
#[tokio::test]
async fn clearing_counts_from_alone_gets_no_half_cleared_advisory() {
    let jojobot = handler();
    ensure(&jojobot, "thing:kettle").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..add_args("rhythm", "descale", "descale")
        }))
        .await
        .expect("add ok");
    let captured = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            ..capture_args("rhythm:descale", "we should descale this regularly")
        },
    )
    .await;
    let address = address_of(&captured);

    update_ok(
        &jojobot,
        UpdateFactArgs {
            sets: Some(
                [
                    ("cadence_days".to_string(), "7".to_string()),
                    ("advances_from".to_string(), "check_in_date".to_string()),
                    ("counts_from".to_string(), "2026-08-01".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            ..update_args(&address)
        },
    )
    .await;

    let cleared = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                clear_fields: Some(vec!["counts_from".into()]),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    let said = postcondition_line(&cleared);
    assert!(
        !said.contains("cadence_days") && !said.contains("advances_from"),
        "counts_from alone reaches the correct quiet NotYetOpened shape, so the \
             half-cleared advisory must not fire: {said}",
    );
}

/// A copied retraction marker is dropped here too. The words still change,
/// while the record gains none of an engine account's authority.
#[tokio::test]
async fn update_fact_drops_the_copied_reserved_key() {
    let jojobot = handler();
    let captured = capture_ok(&jojobot, capture_args("alpha", "a claim")).await;

    let edited = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                content: Some("a claim, clarified".into()),
                sets: Some(
                    [("retracts".to_string(), "person:alpha#f1".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args(&address_of(&captured))
            }))
            .await
            .expect("a caller mistake is an answer, not a protocol failure"),
    );
    assert_ne!(edited["status"], "blocked", "{edited}");
    assert_eq!(
        edited["dropped_keys"],
        serde_json::json!(["retracts"]),
        "{edited}"
    );
}

/// 🚨 **`clear_edge` takes the edge off, and an edit that never mentions
/// edges leaves it alone** — through the surface a caller holds.
///
/// **The second half is the load-bearing one.** A build where every rewrite
/// silently dropped the edge would pass the first and be a worse defect
/// than the one this fixes: correcting a typo would cost the link and
/// nobody would be told.
///
/// The rest of the patch still lands, so an empty edge is the argument
/// doing its work rather than the whole edit failing quietly.
#[tokio::test]
async fn clear_edge_takes_the_edge_off_and_a_silent_edit_does_not() {
    let jojobot = handler();
    ensure(&jojobot, "event:krusty-fest").await;
    let drawn = |said: &str| CaptureArgs {
        shape: Some("attendance".into()),
        object: Some("event:krusty-fest".into()),
        ..capture_args("person:alpha", said)
    };

    let kept = capture_ok(&jojobot, drawn("was at the krusty fest")).await;
    let reworded = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("was at the krusty fest, both nights".into()),
                ..update_args(&address_of(&kept))
            }))
            .await
            .expect("update ok"),
    );
    assert_eq!(
        reworded["edge"]["object"], "event:krusty-fest",
        "an edit that never mentioned edges took one off: {reworded}",
    );

    let wrong = capture_ok(&jojobot, drawn("was at the krusty fest")).await;
    let corrected = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("was never at the krusty fest".into()),
                clear_edge: Some(true),
                ..update_args(&address_of(&wrong))
            }))
            .await
            .expect("update ok"),
    );
    assert!(
        corrected["edge"].is_null(),
        "the edge is still on a claim that now denies it: {corrected}",
    );
    assert_eq!(
        corrected["status"], "active",
        "taking the edge off is not a retraction: {corrected}",
    );
    assert_eq!(
        corrected["content_bytes"].as_u64(),
        Some("was never at the krusty fest".len() as u64),
        "the rewrite itself did not land: {corrected}",
    );
}

/// `update_fact` attaches an edge to a fact that didn't have one.
#[tokio::test]
async fn update_fact_attaches_an_edge() {
    let jojobot = handler();
    let captured = capture_ok(&jojobot, capture_args("alpha", "was at the festival")).await;
    assert!(captured["edge"].is_null());
    ensure(&jojobot, "event:krusty-fest").await;

    let updated = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                shape: Some("attendance".into()),
                object: Some("event:krusty-fest".into()),
                ..update_args(&address_of(&captured))
            }))
            .await
            .expect("update ok"),
    );
    assert_eq!(updated["edge"]["type"], "attendance");
    assert_eq!(updated["edge"]["object"], "event:krusty-fest");
}

/// 🚨 **A correction can carry the day it was made, and omitting it leaves
/// the record's day untouched.**
///
/// `update_fact` had no way to say when a rewrite happened, so a claim
/// captured under one day and corrected under a later one kept the
/// original day forever — the one thing a later reader most wants about a
/// correction had no argument to carry it. `retract` already took a date
/// for exactly this reason; this is the same argument on the verb the
/// caller is actually sent to for the common case of correcting a claim
/// about what is true now.
///
/// **Both halves.** A day given is the day carried, and no day given
/// leaves the day the claim already held — without the second, a build
/// that always overwrote the day with today (or dropped the argument on
/// the floor) would satisfy the first alone.
#[tokio::test]
async fn a_correction_carries_the_day_it_is_given_and_leaves_it_otherwise() {
    let jojobot = handler();
    let captured = capture_ok(
        &jojobot,
        CaptureArgs {
            recorded_at: Some("2026-06-01".into()),
            ..capture_args("alpha", "the club meets on Tuesdays")
        },
    )
    .await;
    let address = address_of(&captured);
    assert_eq!(captured["recorded_at"], "2026-06-01");

    let redated = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("the club meets on Wednesdays".into()),
                recorded_at: Some("2026-08-15".into()),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert_eq!(
        redated["recorded_at"], "2026-08-15",
        "a correction given a day must carry that day rather than the day of the claim it \
             replaces: {redated}"
    );

    let untouched = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("the club meets on Thursdays".into()),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert_eq!(
        untouched["recorded_at"], "2026-08-15",
        "an edit naming no day must leave the record's existing day alone: {untouched}"
    );
}

/// **The receipt says when an explicit `recorded_at` differs from the
/// run's own stated day, and stays silent on every other shape** —
/// mirrors `capture`'s own case, on the edit verb.
#[tokio::test]
async fn the_update_receipt_names_a_recorded_at_that_differs_from_the_runs_day() {
    let jojobot = handler();
    make_bot(&jojobot, "otto").await;

    let booted = json_of(
        &jojobot
            .start_here(Parameters(OrientArgs {
                agent: None,
                request_id: None,
                compacted: None,
                claim: None,
                bot: Some("otto".into()),
                today: Some("2026-03-15".into()),
                resume: Some("new".into()),
                brief: Some(true),
                timezone: None,
                skill: None,
                section: None,
                sid: None,
                ask_for_code: None,
                challenge: None,
                code: None,
                offer_code: None,
            }))
            .await
            .expect("the boot call is ok"),
    );
    let acting = sid_of(&booted).expect("a handle");

    let captured = capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(acting.clone()),
            ..capture_args("alpha", "the club meets on Tuesdays")
        },
    )
    .await;
    let address = address_of(&captured);

    // A different day: the sentence names both.
    let differing = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("the club meets on Wednesdays".into()),
                recorded_at: Some("2026-03-01".into()),
                sid: Some(acting.clone()),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    let note = differing["recorded_at_note"]
        .as_str()
        .unwrap_or_else(|| panic!("a sentence naming both days: {differing}"));
    assert!(
        note.contains("2026-03-01") && note.contains("2026-03-15"),
        "{note}"
    );

    // The same day as the run: silent.
    let same = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("the club meets on Thursdays".into()),
                recorded_at: Some("2026-03-15".into()),
                sid: Some(acting.clone()),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert!(same["recorded_at_note"].is_null(), "{same}");

    // No explicit day at all: silent.
    let omitted = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("the club meets on Fridays".into()),
                sid: Some(acting.clone()),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert!(omitted["recorded_at_note"].is_null(), "{omitted}");

    // A run with no stated day — `update_args`'s own default sid, bound
    // to no day by `writing_as` — is silent even naming a day that would
    // otherwise disagree.
    let no_stated_day = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("the club meets on Saturdays".into()),
                recorded_at: Some("2026-01-01".into()),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert!(
        no_stated_day["recorded_at_note"].is_null(),
        "{no_stated_day}"
    );
}

/// **A refutation is a content edit, and `negated` is refused by name.** The
/// rewritten row stays `active` and keeps its address — the negative truth is
/// the current truth, so it has to be what a plain read returns. Asking for
/// the retired status is a client error that says what to do instead, rather
/// than an alias that would file the correction where nobody looks.
#[tokio::test]
async fn a_refutation_is_a_content_edit_and_negated_is_refused() {
    let jojobot = handler();
    let captured = capture_ok(
        &jojobot,
        capture_args("alpha", "a close contact of the user"),
    )
    .await;

    let err = jojobot
        .update_fact(Parameters(UpdateFactArgs {
            status: Some("negated".into()),
            ..update_args(&address_of(&captured))
        }))
        .await
        .expect_err("the retired status must be refused, not aliased");
    assert_eq!(err.code, ErrorCode::INVALID_PARAMS);
    assert!(
        err.message.contains("rewrite"),
        "the error must say what to do instead: {}",
        err.message
    );
    assert!(
        err.message.contains("retract"),
        "a past-event negation is retract's case, and the refusal that hands out the \
             rewrite instruction to every caller never carves that out: {}",
        err.message
    );

    let updated = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("NOT a close contact — do not re-infer".into()),
                ..update_args(&address_of(&captured))
            }))
            .await
            .expect("the refutation is an ordinary edit"),
    );
    assert_eq!(
        updated["status"], "active",
        "the negative truth is the truth"
    );
    assert_eq!(
        updated["content_elided"], true,
        "the refutation is not read back to whoever just wrote it: {updated}"
    );
    assert_eq!(
        updated["address"], "person:alpha#f1",
        "the row keeps its address"
    );
    // **The edit is proven where it landed, and the receipt cannot prove
    // it.** The answer says the write happened; only a read says what the
    // record now holds — and a case named for a content edit that asserts
    // nothing about the content passes on a build where the edit is
    // dropped.
    let read = json_of(
        &jojobot
            .recall(Parameters(recall_args("person:alpha")))
            .await
            .expect("recall ok"),
    );
    assert_eq!(
        read["objects"][0]["facts"][0]["content"], "NOT a close contact — do not re-infer",
        "the refutation is what the record says now: {read}"
    );
}

/// 🚨 **`archived` covers a claim that was merely edited, not only one
/// taken back — so a walk's `retracted` marker now fires on both, and its
/// wording has to stop claiming to know which.** When a replacement is
/// reachable through `derived_from`, the note has to say so rather than
/// telling a reader there is nothing to act on.
#[tokio::test]
async fn a_walks_retracted_note_names_the_path_to_a_replacement_when_one_exists() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    ensure(&jojobot, "event:birthday-party").await;
    ensure(&jojobot, "person:beta").await;
    let original = capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(sid.clone()),
            shape: Some("attendance".into()),
            object: Some("event:birthday-party".into()),
            ..capture_args("person:beta", "was at the party")
        },
    )
    .await;
    let address = address_of(&original);
    update_ok(
        &jojobot,
        UpdateFactArgs {
            status: Some("archived".into()),
            ..update_args(&address)
        },
    )
    .await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(sid.clone()),
            derived_from: Some(address.clone()),
            ..capture_args("person:beta", "actually only stopped by for cake")
        },
    )
    .await;

    let walked = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                follow: Some(FollowArgs {
                    shape: Some("attendance".into()),
                    relation: None,
                    direction: Some("in".into()),
                    depth: None,
                    keeping: None,
                    fits_type: None,
                }),
                sid: Some(sid.clone()),
                ..recall_args("event:birthday-party")
            }))
            .await
            .expect("a walk from the party"),
    );
    let note = walked["objects"][0]["connected"]
            .as_array()
            .unwrap_or_else(|| panic!("the walk reached its guest: {walked}"))
            .iter()
            .find(|o| o["id"] == "person:beta")
            .unwrap_or_else(|| panic!("person:beta was not reached at all: {walked}"))["via"]
            ["retracted"]
            .as_str()
            .unwrap_or_else(|| panic!("the edited claim's link carries no note at all: {walked}"))
            .to_string();
    assert!(
        note.contains("derived_from"),
        "a replacement is reachable through derived_from and the note gives no path to it: \
             {note}"
    );
}

/// Promotion to testimony needs the explicit confirmation flag.
#[tokio::test]
async fn promoting_to_testimony_requires_the_confirmation_flag() {
    let jojobot = handler();
    let captured = capture_ok(&jojobot, capture_args("alpha", "prefers mornings")).await;
    let promote = |confirmed: Option<bool>| UpdateFactArgs {
        provenance: Some("testimony".into()),
        confirmed_by_user: confirmed,
        ..update_args(&address_of(&captured))
    };

    // Refused as a blocked ANSWER: the call is well formed and jojobot is
    // declining to bless a claim the operator has not blessed, which is a
    // next move rather than a failure (rule 68).
    let refused = blocked(
        &jojobot
            .update_fact(Parameters(promote(None)))
            .await
            .expect("an unconfirmed promotion is an answer, not a protocol failure"),
    );
    assert_eq!(refused["wrote"], false, "{refused}");
    let advice = refused["how_to_proceed"].as_str().expect("advice");
    assert!(
        advice.contains("confirmed_by_user"),
        "the way forward names the flag the operator's word unlocks: {advice}"
    );

    let ok = json_of(
        &jojobot
            .update_fact(Parameters(promote(Some(true))))
            .await
            .expect("a confirmed promotion is allowed"),
    );
    assert_eq!(ok["provenance"], "testimony");
}

/// **The confirmation gate is on PROMOTION, not on assertion**, and this
/// is the scope the surface has to state.
///
/// `check_standing` fires on one move only: an existing OPEN claim being
/// made SETTLED. A fresh capture may declare `settled` on an inference and
/// is accepted — standing is declared on honour exactly as provenance is,
/// and the gate is on promotion rather than on assertion, by design.
///
/// Both halves in one read. The refusal alone reads as "settling is
/// guarded" and the acceptance alone reads as a hole in the gate; it is
/// the pair that says where the line actually is, and a reader of the
/// surface who has only one of them believes the wrong thing.
#[tokio::test]
async fn the_confirmation_gate_is_on_promotion_and_not_on_assertion() {
    let jojobot = handler();

    // Asserted, and ungated: nobody is asked to confirm this.
    let asserted = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("inference".into()),
            standing: Some("settled".into()),
            ..capture_args("alpha", "shuts early on sundays")
        },
    )
    .await;
    assert_eq!(asserted["provenance"], "inference", "{asserted}");
    assert_eq!(
        asserted["standing"], "settled",
        "a capture declares its standing on honour: {asserted}"
    );

    // Promoted, and gated: the operator hedged this one, so only the
    // operator withdraws the hedge.
    let hedged = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            standing: Some("open".into()),
            ..capture_args("alpha", "thinks the ferry moved")
        },
    )
    .await;
    let refused = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                standing: Some("settled".into()),
                ..update_args(&address_of(&hedged))
            }))
            .await
            .expect("an unreceipted settling is an answer, not a protocol failure"),
    );
    assert_eq!(refused["wrote"], false, "{refused}");
    assert_eq!(refused["fix_by"], "change", "{refused}");
    let advice = refused["how_to_proceed"].as_str().expect("advice");
    assert!(
        advice.contains("receipt"),
        "the way forward names the argument that settles it: {advice}"
    );

    // And the flag that unlocks a promotion to testimony is not a receipt.
    let flagged = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                standing: Some("settled".into()),
                confirmed_by_user: Some(true),
                ..update_args(&address_of(&hedged))
            }))
            .await
            .expect("a flag without a receipt is an answer, not a protocol failure"),
    );
    assert_eq!(flagged["wrote"], false, "{flagged}");

    // The same promotion with its receipt lands, and reads back with it.
    let settled = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                standing: Some("settled".into()),
                receipt: Some(crate::memory::receipt::ReceiptArg {
                    check: None,
                    confirmed: Some(crate::memory::receipt::ConfirmedArg {
                        on: "2026-03-14".into(),
                        at: "message m4k9xz".into(),
                    }),
                }),
                ..update_args(&address_of(&hedged))
            }))
            .await
            .expect("a settling with its receipt is allowed"),
    );
    assert_eq!(settled["standing"], "settled", "{settled}");
    let read = json_of(
        &jojobot
            .recall(Parameters(recall_args("alpha")))
            .await
            .expect("recall ok"),
    );
    let claim = read["objects"][0]["facts"]
        .as_array()
        .expect("facts")
        .iter()
        .find(|f| f["address"] == address_of(&hedged))
        .unwrap_or_else(|| panic!("the settled claim reads back: {read}"));
    assert_eq!(
        claim["receipt"],
        serde_json::json!({"confirmed": {"on": "2026-03-14", "at": "message m4k9xz"}}),
        "{claim}"
    );
    assert_eq!(claim["provenance"], "testimony", "{claim}");
}

/// **A malformed address and a missed one are different answers**, and
/// never a new fact. Malformed is the caller writing something that is not
/// an address at all — a protocol error. Missed is a well-formed address
/// naming nothing, which is the same "you named what does not exist" every
/// gate answers, so it wears the blocked shape and carries the addresses
/// that do exist.
#[tokio::test]
async fn a_malformed_address_errors_and_a_missed_one_is_blocked() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "the only fact here")).await;

    let err = jojobot
        .update_fact(Parameters(UpdateFactArgs {
            provenance: Some("inference".to_string()),
            content: Some("nope".into()),
            ..update_args("not-an-address")
        }))
        .await
        .expect_err("a string that is no address is a malformed call");
    assert_eq!(err.code, ErrorCode::INVALID_PARAMS);

    let missed = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("nope".into()),
                ..update_args("person:alpha#f99")
            }))
            .await
            .expect("an address that names nothing is an answer, not a protocol failure"),
    );
    assert_eq!(missed["attempted"], "person:alpha#f99");
    let advice = missed["how_to_proceed"].as_str().expect("advice");
    assert!(
        advice.contains("person:alpha#f1"),
        "the addresses that DO exist are what makes this repairable: {advice}"
    );
    let body = json_of(
        &jojobot
            .recall(Parameters(recall_args("alpha")))
            .await
            .expect("recall ok"),
    );
    assert_eq!(
        body["objects"][0]["facts"].as_array().unwrap().len(),
        1,
        "nothing was created"
    );
}

/// An unknown status token is a client error, not a silently-active fact.
#[tokio::test]
async fn an_unknown_status_is_a_client_error() {
    let jojobot = handler();
    let captured = capture_ok(&jojobot, capture_args("alpha", "a claim")).await;
    let err = jojobot
        .update_fact(Parameters(UpdateFactArgs {
            status: Some("retired".into()),
            ..update_args(&address_of(&captured))
        }))
        .await
        .expect_err("must reject an unknown status");
    assert_eq!(err.code, ErrorCode::INVALID_PARAMS);
}

/// 🚨 **The made-on field's served description must not carry the
/// happened-on field's definition.** `recorded_at` answers when a claim
/// was said, decided or worked out; `happened_at` answers when the thing
/// it describes occurred. "True of [a day]" is this codebase's own
/// phrase for the second question — a description of `recorded_at` that
/// uses it is printing the wrong field's definition on this field's
/// name.
///
/// Checked on both surfaces a caller can read it from: the argument's own
/// schema description and the tool-level prose.
#[test]
fn the_recorded_at_argument_does_not_carry_happened_ats_definition() {
    let tools = Jojobot::tool_router().list_all();
    let update_fact = tools
        .iter()
        .find(|t| t.name.as_ref() == "update_fact")
        .expect("update_fact is a tool");
    let schema = serde_json::to_value(&update_fact.input_schema).expect("the schema serializes");
    let recorded_at = schema["properties"]["recorded_at"]["description"]
        .as_str()
        .expect("recorded_at carries its own description")
        .to_lowercase();
    assert!(
        !recorded_at.contains("true of"),
        "the made-on field's schema description carries the happened-on field's definition: \
             {recorded_at}"
    );
    let tool_description = update_fact.description.as_deref().unwrap_or_default();
    assert!(
        !tool_description.to_lowercase().contains("true of"),
        "the tool-level description carries the happened-on field's definition on the \
             wrong field: {tool_description}"
    );
}

/// **A session whose whole claim-writing life is edits still learns the
/// subject/purpose convention.** `capture` taught it; `update_fact` did
/// not, so a session that only ever edits — the one write path that
/// actually takes `fields`/`clear_fields` and can write those keys —
/// never met it.
#[tokio::test]
async fn a_session_that_only_ever_edits_is_taught_the_subject_convention() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "plays go")).await;

    make_bot(&jojobot, "gamma").await;
    let sid = booted(&jojobot, "gamma").await;

    let edited = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("plays go and chess".into()),
                sid: Some(sid),
                ..update_args("person:alpha#f1")
            }))
            .await
            .expect("update ok"),
    );
    assert!(
        edited["teaching"]
            .as_array()
            .expect("a list")
            .contains(&serde_json::json!(CLAIM_SUBJECT_TEACHING)),
        "a session that only edits never learns the subject/purpose convention: {edited}"
    );
}

/// 🚨 **A mark set through `update_fact` reads back through `recall`, and
/// an ordinary field wearing the same name does not become one.**
///
/// Paired in the same case, per the dispatch: without the second half, a
/// build where any key named `stands_for` counted as the mark would pass
/// the first half alone.
#[tokio::test]
async fn a_mark_set_through_update_fact_reads_back_and_an_ordinary_field_is_not_it() {
    let jojobot = handler();
    let first = capture_ok(&jojobot, capture_args("alpha", "said the kiln was lit")).await;
    let second = capture_ok(&jojobot, capture_args("alpha", "and the flue was blocked")).await;
    let synthesis = capture_ok(
        &jojobot,
        capture_args("alpha", "the kiln trouble is resolved now"),
    )
    .await;
    let first_address = address_of(&first);
    let second_address = address_of(&second);
    let synthesis_address = address_of(&synthesis);

    let written = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                stands_for: Some(vec![first_address.clone(), second_address.clone()]),
                ..update_args(&synthesis_address)
            }))
            .await
            .expect("update ok"),
    );
    assert_eq!(
        written["stands_for"],
        serde_json::json!([first_address, second_address]),
        "the receipt does not show the mark it was just given: {written}"
    );

    let recalled = json_of(
        &jojobot
            .recall(Parameters(recall_args("person:alpha")))
            .await
            .expect("recall ok"),
    );
    let facts = recalled["objects"][0]["facts"].as_array().expect("facts");
    let synthesis_read = facts
        .iter()
        .find(|f| f["address"] == synthesis_address)
        .expect("the synthesis record is still there");
    assert_eq!(
        synthesis_read["stands_for"],
        serde_json::json!([first_address, second_address]),
        "a plain recall does not show the mark that was set: {synthesis_read}"
    );

    // An ordinary field of the same name, on a record that never got the
    // mark: it stays a field, and the dedicated line stays empty.
    let plain = capture_ok(&jojobot, capture_args("alpha", "an unrelated claim")).await;
    let plain_address = address_of(&plain);
    let with_field = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [("stands_for".to_string(), "not a mark".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args(&plain_address)
            }))
            .await
            .expect("update ok"),
    );
    assert!(
        with_field.get("stands_for").is_none(),
        "an ordinary field named stands_for was read as the mark: {with_field}"
    );
}

/// **A mark must name claims that exist**, exactly as `derived_from` does
/// — refused with the addresses that do exist, never a new fact.
#[tokio::test]
async fn a_stands_for_must_name_claims_that_exist() {
    let jojobot = handler();
    let source = capture_ok(&jojobot, capture_args("alpha", "said the ferry moved")).await;
    let source_address = address_of(&source);
    let synthesis = capture_ok(&jojobot, capture_args("alpha", "so the crossing is longer")).await;

    let refused = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                stands_for: Some(vec!["person:alpha#f99".into()]),
                ..update_args(&address_of(&synthesis))
            }))
            .await
            .expect("a miss is an answer, not a protocol failure"),
    );
    assert_eq!(refused["wrote"], false, "{refused}");
    assert!(
        refused["how_to_proceed"]
            .as_str()
            .is_some_and(|advice| advice.contains(&source_address)),
        "the addresses that DO exist are what makes it repairable: {refused}"
    );
}

/// ⭐ **An empty set is refused rather than stored** — a mark with no
/// sources would read back as an ordinary record, indistinguishable from
/// one that never got a mark at all.
#[tokio::test]
async fn stands_for_refuses_an_empty_set() {
    let jojobot = handler();
    let synthesis = capture_ok(&jojobot, capture_args("alpha", "a record on its own")).await;

    let refused = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                stands_for: Some(vec![]),
                ..update_args(&address_of(&synthesis))
            }))
            .await
            .expect("an empty set is an answer, not a protocol failure"),
    );
    assert_eq!(refused["wrote"], false, "{refused}");
}

/// A mark naming its own record's address is refused.
#[tokio::test]
async fn stands_for_refuses_its_own_address() {
    let jojobot = handler();
    let synthesis = capture_ok(&jojobot, capture_args("alpha", "a record on its own")).await;
    let address = address_of(&synthesis);

    let refused = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                stands_for: Some(vec![address.clone()]),
                ..update_args(&address)
            }))
            .await
            .expect("self-reference is an answer, not a protocol failure"),
    );
    assert_eq!(refused["wrote"], false, "{refused}");
}

/// `clear_stands_for` takes the mark off, and the sources it named stay
/// exactly as they were — active, and readable on their own address.
#[tokio::test]
async fn clear_stands_for_takes_the_mark_off_and_leaves_the_sources_alone() {
    let jojobot = handler();
    let source = capture_ok(&jojobot, capture_args("alpha", "said the kiln was lit")).await;
    let source_address = address_of(&source);
    let synthesis = capture_ok(&jojobot, capture_args("alpha", "resolved now")).await;
    let synthesis_address = address_of(&synthesis);

    update_ok(
        &jojobot,
        UpdateFactArgs {
            stands_for: Some(vec![source_address.clone()]),
            ..update_args(&synthesis_address)
        },
    )
    .await;

    let cleared = update_ok(
        &jojobot,
        UpdateFactArgs {
            clear_stands_for: Some(true),
            ..update_args(&synthesis_address)
        },
    )
    .await;
    assert!(
        cleared.get("stands_for").is_none(),
        "the mark is still there after clear_stands_for: {cleared}"
    );

    let recalled = json_of(
        &jojobot
            .recall(Parameters(recall_args("person:alpha")))
            .await
            .expect("recall ok"),
    );
    let source_read = recalled["objects"][0]["facts"]
        .as_array()
        .expect("facts")
        .iter()
        .find(|f| f["address"] == source_address)
        .expect("the source record is still there");
    assert_eq!(
        source_read["status"], "active",
        "the source is untouched by the mark being cleared: {source_read}"
    );
}

/// 🚨 **Discoverability: the verb's own description names the
/// argument.** A capability whose only path is that somebody read the
/// diff has no path.
#[test]
fn stands_for_is_named_on_the_verbs_own_description() {
    let tools = Jojobot::tool_router().list_all();
    let update_fact = tools
        .iter()
        .find(|t| t.name.as_ref() == "update_fact")
        .expect("update_fact is a tool");
    let tool_description = update_fact.description.as_deref().unwrap_or_default();
    assert!(
        tool_description.contains("stands_for"),
        "the tool-level description does not name the argument: {tool_description}"
    );
    let schema = serde_json::to_value(&update_fact.input_schema).expect("the schema serializes");
    assert!(
        schema["properties"]["stands_for"]["description"]
            .as_str()
            .is_some_and(|d| !d.is_empty()),
        "stands_for carries no schema description of its own: {schema}"
    );
}

/// 🚨 **Discoverability: the verb's own description names `keep`.** A
/// capability whose only path is that somebody read the diff has no
/// path — and this is the one capability this verb has that exists
/// specifically to replace an undiscoverable accident.
#[test]
fn keep_is_named_on_the_verbs_own_description() {
    let tools = Jojobot::tool_router().list_all();
    let update_fact = tools
        .iter()
        .find(|t| t.name.as_ref() == "update_fact")
        .expect("update_fact is a tool");
    let tool_description = update_fact.description.as_deref().unwrap_or_default();
    assert!(
        tool_description.contains("keep"),
        "the tool-level description does not name the argument: {tool_description}"
    );
    let schema = serde_json::to_value(&update_fact.input_schema).expect("the schema serializes");
    assert!(
        schema["properties"]["keep"]["description"]
            .as_str()
            .is_some_and(|d| !d.is_empty()),
        "keep carries no schema description of its own: {schema}"
    );
}

/// **The write says it landed, never that it failed, when only the fold
/// behind it could not confirm it** (rule 130) — `update_fact`'s own
/// catch of `MemoryError::FoldBehind`, the same shape `capture`'s own
/// case proves.
#[tokio::test]
async fn an_update_whose_fold_could_not_refresh_answers_landed_not_failed() {
    let jojobot = Jojobot::new(
        Arc::new(FoldBehindMemory(Arc::new(InMemoryMemory::booted()))),
        Arc::new(SpySearch::default()),
        Arc::new(jojobot_domain::mailbox::testing::InMemoryMailboxes::knowing_any_owner()),
        Arc::new(jojobot_domain::session::testing::InMemorySessions::new()),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    );
    capture_ok(
        &jojobot,
        capture_args("person:alpha", "works at the old place"),
    )
    .await;

    let edited = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("works at the new place".into()),
                ..update_args("person:alpha#f1")
            }))
            .await
            .expect("update ok"),
    );
    assert_eq!(edited["fold"]["behind"], "stale", "{edited}");
    // **The positive half.** The edited record still comes back, exactly
    // as an ordinary update does.
    assert_eq!(edited["content_head"], "works at the new place", "{edited}");
    // **What it changed could not be read**, said as such and not as `nothing`.
    assert_eq!(edited["changed"], "not_read", "{edited}");
}

/// 🚨 **A record can carry a caller-chosen mark, riding the fields bag it
/// already has** — rule 149: a per-claim marker with no column of its own
/// goes in the hatch. No new column, no new type: `capture` sets it like
/// any other field, and `update_fact` changes it like any other field.
/// Paired against the positive on purpose: a record that always read
/// back marked would pass the negative half alone.
///
/// **Nothing reads this key yet.** It rides the existing, generic fields
/// mechanism unchanged; this proves the round-trip a future cap will
/// need, and nothing more — no filtering, no ranking, no boot change.
#[tokio::test]
async fn a_record_can_be_marked_and_the_mark_can_be_changed() {
    let jojobot = handler();
    ensure(&jojobot, "person:alpha").await;

    // A write's own receipt elides fields (never echoing what the caller
    // just sent), so every check here reads the mark back through
    // `recall` — the same door a later reader uses.
    let marked = capture_ok(
        &jojobot,
        CaptureArgs {
            fields: Some(
                [("starred".to_string(), "true".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("person:alpha", "carries the mark from the start")
        },
    )
    .await;
    let address = address_of(&marked);

    capture_ok(
        &jojobot,
        capture_args("person:alpha", "an ordinary claim with no mark"),
    )
    .await;

    // **Everything the record carries, whichever bag holds it**: this case is
    // about the mark surviving a round trip, not about which bag it sits in.
    let recall_fields = |recalled: &serde_json::Value, addr: &str| -> serde_json::Value {
        let fact = recalled["objects"][0]["facts"]
            .as_array()
            .expect("facts")
            .iter()
            .find(|f| f["address"] == addr)
            .unwrap_or_else(|| panic!("{addr} is there: {recalled}"));
        let mut carried = fact["fields"].as_object().cloned().unwrap_or_default();
        carried.extend(fact["sets"].as_object().cloned().unwrap_or_default());
        serde_json::Value::Object(carried)
    };

    let recalled = json_of(
        &jojobot
            .recall(Parameters(recall_args("person:alpha")))
            .await
            .expect("recall ok"),
    );
    assert_eq!(
        recall_fields(&recalled, &address)["starred"],
        "true",
        "{recalled}"
    );
    let unmarked_facts = recalled["objects"][0]["facts"].as_array().expect("facts");
    let unmarked = unmarked_facts
        .iter()
        .find(|f| f["content"] == "an ordinary claim with no mark")
        .expect("the unmarked record is there");
    assert!(
        unmarked["fields"].get("starred").is_none(),
        "a record nobody marked reads back marked: {unmarked}"
    );

    // The verb that corrects one changes it, like any other field.
    update_ok(
        &jojobot,
        UpdateFactArgs {
            fields: Some(
                [("starred".to_string(), "false".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..update_args(&address)
        },
    )
    .await;
    let recalled_again = json_of(
        &jojobot
            .recall(Parameters(recall_args("person:alpha")))
            .await
            .expect("recall ok"),
    );
    assert_eq!(
        recall_fields(&recalled_again, &address)["starred"],
        "false",
        "{recalled_again}"
    );
}

/// 🚨 **A patch that names nothing is refused, not silently honoured.**
///
/// Before this, an entirely empty call still reached the store and
/// appended a write to the claim's own history — a real, permanent
/// re-assertion nothing on the receipt named as one, discoverable only
/// by trying it and noticing the moment moved. Naming nothing is now
/// refused, and the refusal names the real act.
#[tokio::test]
async fn a_patch_naming_nothing_is_refused_and_names_keep() {
    let jojobot = handler();
    ensure(&jojobot, "person:alpha").await;
    let captured = capture_ok(&jojobot, capture_args("person:alpha", "the kiln is lit")).await;
    let address = address_of(&captured);

    let refused = blocked(
        &jojobot
            .update_fact(Parameters(update_args(&address)))
            .await
            .expect("update_fact answers rather than failing the protocol"),
    )
    .to_string();
    assert!(
        refused.contains("keep"),
        "a patch naming nothing must name the real act in its refusal: {refused}"
    );
}

/// 🚨 **`keep` bumps the moment and changes nothing — proven on the
/// claim's own write history, not merely on its receipt.** This is the
/// designed act the refusal above points a caller toward.
#[tokio::test]
async fn keep_bumps_the_moment_and_changes_nothing() {
    let jojobot = handler();
    ensure(&jojobot, "person:alpha").await;
    let captured = capture_ok(&jojobot, capture_args("person:alpha", "the kiln is lit")).await;
    let address = address_of(&captured);

    let kept = update_ok(
        &jojobot,
        UpdateFactArgs {
            keep: Some(true),
            ..update_args(&address)
        },
    )
    .await;
    assert!(
        postcondition_line(&kept)
            .to_lowercase()
            .contains("unchanged"),
        "a keep's own receipt must say it changed nothing on purpose, distinctly from the \
             ordinary edit line's own ambient use of the word \"kept\": {kept}"
    );

    let history = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                history_record: Some(address.clone()),
                ..recall_args("person:alpha")
            }))
            .await
            .expect("recall ok"),
    );
    let record = &history["objects"][0]["record_history"];
    assert_eq!(record["count"], 2, "the capture plus one keep: {record}");
    let writes = record["writes"].as_array().expect("writes");
    assert_eq!(
        writes[0]["content"], writes[1]["content"],
        "a keep must change no content: {record}"
    );
    assert_ne!(
        writes[0]["written_at"], writes[1]["written_at"],
        "a keep must still move the moment, or it kept nothing: {record}"
    );
}

/// 🚨 **`keep` combined with an actual change is refused — there is no
/// partial keep.**
#[tokio::test]
async fn keep_combined_with_a_change_is_refused() {
    let jojobot = handler();
    ensure(&jojobot, "person:alpha").await;
    let captured = capture_ok(&jojobot, capture_args("person:alpha", "the kiln is lit")).await;
    let address = address_of(&captured);

    let refused = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                keep: Some(true),
                content: Some("the kiln is out".into()),
                provenance: Some("inference".into()),
                ..update_args(&address)
            }))
            .await
            .expect("update_fact answers rather than failing the protocol"),
    )
    .to_string();
    assert!(
        refused.contains("naming a change is not a keep"),
        "a keep combined with a change must be refused for THAT reason specifically — not \
             merely refused, and not the reason an empty patch with no keep is refused, which \
             also happens to mention the word \"keep\": {refused}"
    );
}

/// **The thing a ceiling binds cannot write that ceiling — through a
/// patch, exactly as through a fresh capture.** A patch is a write like
/// any other, and this one can reach the same key: bot:otto (this
/// harness's default caller) editing its own fact cannot add
/// `thought_capacity` to it.
#[tokio::test]
async fn a_bot_cannot_raise_its_own_thought_capacity_by_patch() {
    let jojobot = handler();
    ensure(&jojobot, "bot:otto").await;
    let captured = capture_ok(&jojobot, capture_args("bot:otto", "a claim about myself")).await;
    let address = address_of(&captured);

    let refused = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [(
                        jojobot_domain::memory::THOUGHT_CAPACITY.to_string(),
                        "5".to_string(),
                    )]
                    .into_iter()
                    .collect(),
                ),
                ..update_args(&address)
            }))
            .await
            .expect("a refusal is an answer, not a failure"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");

    let after = fields_of(&jojobot, "bot:otto").await;
    assert!(
        after
            .get(jojobot_domain::memory::THOUGHT_CAPACITY)
            .is_none(),
        "the refused patch must not be readable back: {after}"
    );
}

/// **The positive half.** A different identity patching the same key
/// onto the same kind of subject lands.
#[tokio::test]
async fn a_different_bot_can_raise_this_bots_thought_capacity_by_patch() {
    let jojobot = handler();
    let captured = capture_ok(
        &jojobot,
        capture_args("bot:milhouse", "a claim about milhouse"),
    )
    .await;
    let address = address_of(&captured);

    let edited = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [(
                        jojobot_domain::memory::THOUGHT_CAPACITY.to_string(),
                        "5".to_string(),
                    )]
                    .into_iter()
                    .collect(),
                ),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert_ne!(edited["status"], "blocked", "{edited}");

    let after = fields_of(&jojobot, "bot:milhouse").await;
    assert_eq!(
        after[jojobot_domain::memory::THOUGHT_CAPACITY],
        "5",
        "a different identity's patch must land: {after}"
    );
}

/// **The three side doors `update_fact` would otherwise leave open on a
/// role's own two fields**: setting the holder directly, clearing the
/// claim moment, and archiving the record that carries them — none of
/// this verb's business, because the claim and renewal paths never reach
/// it. Paired with the claim path itself: a renewal through the boot
/// door still moves the claim after all three refusals, so the guard is
/// proven to stop only the ordinary surface.
#[tokio::test]
async fn update_fact_refuses_to_set_clear_or_archive_a_roles_own_fields() {
    let memory = std::sync::Arc::new(jojobot_domain::memory::testing::InMemoryMemory::booted());
    let jojobot = handler_over(memory.clone());
    make_bot(&jojobot, "gamma").await;
    let booted = json_of(
        &jojobot
            .start_here(Parameters(OrientArgs {
                agent: None,
                request_id: None,
                compacted: None,
                claim: Some("dev-dispatch".into()),
                timezone: None,
                bot: Some("gamma".into()),
                brief: None,
                skill: None,
                section: None,
                resume: None,
                sid: None,
                today: None,
                ask_for_code: None,
                challenge: None,
                code: None,
                offer_code: None,
            }))
            .await
            .expect("start_here ok"),
    );
    let sid = sid_of(&booted).expect("a handle");
    assert_eq!(booted["session"]["claim"]["status"], "taken", "{booted}");

    let claim_address = jojobot
        .reads
        .recall(&EntityId("role:dev-dispatch".into()))
        .await
        .expect("recall ok")
        .into_iter()
        .find(|fact| fact.fields.contains_key("holder"))
        .expect("the claim left a fact carrying its own fields")
        .address()
        .to_string();

    let set = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [("holder".to_string(), "epsilon".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args(&claim_address)
            }))
            .await
            .expect("a refusal is an answer, not a protocol failure"),
    );
    assert_eq!(set["wrote"], false, "{set}");

    let cleared = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                clear_fields: Some(vec!["claimed_at".into()]),
                ..update_args(&claim_address)
            }))
            .await
            .expect("a refusal is an answer, not a protocol failure"),
    );
    assert_eq!(cleared["wrote"], false, "{cleared}");

    let archived = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                status: Some("archived".into()),
                ..update_args(&claim_address)
            }))
            .await
            .expect("a refusal is an answer, not a protocol failure"),
    );
    assert_eq!(archived["wrote"], false, "{archived}");

    let after = jojobot
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .await
        .expect("fields ok");
    assert_eq!(
        after.get("holder"),
        Some(&run_name(&jojobot, &sid)),
        "the claim's own holder must survive all three refused attempts: {after:?}"
    );

    // The claim path itself, untouched: a renewal through the boot door
    // still moves the claim moment after every side door was refused.
    crate::session::testing::age_role_lease(&memory, "dev-dispatch", 10);
    let claimed_at_before = jojobot
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .await
        .expect("fields ok")
        .get("claimed_at")
        .cloned()
        .expect("the aged moment is there");
    journal_entry(
        &jojobot,
        &sid,
        "kept working after the side doors were tried",
    )
    .await;
    let renewed = jojobot
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .await
        .expect("fields ok");
    assert_ne!(
        renewed.get("claimed_at"),
        Some(&claimed_at_before),
        "the claim path must still renew once the side doors are closed: {renewed:?}"
    );
}

/// **The same refusal `capture` proves, through the other verb that can
/// star a rule (rule 591).** `update_fact` turns an ordinary claim into a rule
/// after the fact; into full seats it is refused with nothing written, naming
/// the seated rules.
#[tokio::test]
async fn an_edit_starring_a_rule_into_full_seats_is_refused_naming_the_seated() {
    let jojobot = handler();
    let bot = "bot:mcp-seats-update";
    ensure(&jojobot, bot).await;

    let mut oldest = String::new();
    for n in 0..jojobot_domain::text::CARRIED_RULES {
        let receipt = capture_ok(
            &jojobot,
            CaptureArgs {
                fields: Some(
                    [("starred".to_string(), "true".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..capture_args(bot, &format!("starred rule {n}"))
            },
        )
        .await;
        if n == 0 {
            oldest = address_of(&receipt);
        }
    }
    let sixth = capture_ok(
        &jojobot,
        capture_args(bot, "an ordinary rule, starred later"),
    )
    .await;
    let sixth_address = address_of(&sixth);

    let starred_later = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                fields: Some(
                    [("starred".to_string(), "true".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args(&sixth_address)
            }))
            .await
            .expect("update_fact answers"),
    );
    assert_eq!(starred_later["status"], "blocked", "{starred_later}");
    assert_eq!(starred_later["wrote"], false, "{starred_later}");
    let seated: Vec<&str> = starred_later["seated"]
        .as_array()
        .unwrap_or_else(|| panic!("the refusal names the seated rules: {starred_later}"))
        .iter()
        .filter_map(|rule| rule["address"].as_str())
        .collect();
    assert!(seated.contains(&oldest.as_str()), "{starred_later}");
    assert!(!seated.contains(&sixth_address.as_str()), "{starred_later}");
}

/// **`update_fact`'s own copy of the field-shadows-argument teaching** —
/// `capture`'s is proven in `teaching.rs`; this is the same mechanism
/// wired through the edit verb, whose own `status` argument makes the
/// PM's own motivating example ("a rule filed with fields:
/// {status: retired}" instead of `update_fact` with `status: archived`)
/// the natural key to prove it with here.
#[tokio::test]
async fn a_field_that_shadows_update_facts_own_argument_is_taught_once() {
    let jojobot = handler();
    let captured = capture_ok(&jojobot, capture_args("alpha", "the club meets Tuesdays")).await;
    let address = address_of(&captured);

    let shadowing = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [("status".to_string(), "retired".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert!(
        shadowing["teaching"]
            .as_array()
            .unwrap_or_else(|| panic!("a teaching list: {shadowing}"))
            .iter()
            .any(|t| t.as_str().is_some_and(
                |t| t.contains("\"status\"") && t.contains("is stored as ordinary data")
            )),
        "a field shadowing update_fact's own status argument is taught: {shadowing}"
    );

    let second = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [("status".to_string(), "retired".to_string())]
                        .into_iter()
                        .collect(),
                ),
                keep: None,
                content: Some("the club meets Wednesdays".into()),
                provenance: Some("inference".to_string()),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert!(
        !second["teaching"]
            .as_array()
            .map(|t| t.iter().any(|t| t.as_str().is_some_and(
                |t| t.contains("\"status\"") && t.contains("is stored as ordinary data")
            )))
            .unwrap_or(false),
        "the same session shadowing the same argument again is not taught again: {second}"
    );
}

/// **`update_fact`'s copy of the declared-key exemption.** An edit that sets
/// a work's `status` column as a field is writing the column the kind
/// declares, so it is never told that `status` is the claim's own argument.
/// Paired with a key the kind does not declare, in the same session, which
/// still fires the one teaching the column did not spend.
#[tokio::test]
async fn an_edit_writing_a_declared_key_is_not_taught_it_shadows_an_argument() {
    let jojobot = handler();
    let captured = capture_ok(&jojobot, capture_args("work:sigma", "the piece is open")).await;
    let address = address_of(&captured);

    let column = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [("status".to_string(), "now".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert!(
        !column["teaching"]
            .as_array()
            .map(|t| t.iter().any(|t| t
                .as_str()
                .is_some_and(|s| s.contains("is stored as ordinary data"))))
            .unwrap_or(false),
        "a work's own status column is not a field shadowing an argument: {column}"
    );

    let shadow = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [("provenance".to_string(), "testimony".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert!(
        shadow["teaching"]
            .as_array()
            .map(|t| t.iter().any(|t| t.as_str().is_some_and(
                |s| s.contains("\"provenance\"") && s.contains("is stored as ordinary data")
            )))
            .unwrap_or(false),
        "a key the kind does not declare still shadows: {shadow}"
    );
}

/// **The same wiring as `capture`'s, for `update_fact`.** `update_fact`
/// carries no entity of its own — only a `FactAddress`, home and local id
/// — so this reaches no extra store read: the written fact's own
/// `subject`, already returned by the write below, is what
/// `echoed_defaults` is asked about. `FactPatch` cannot move a fact to a
/// new subject, so what comes back is the entity these fields were
/// always about.
///
/// Paired exactly as `capture`'s own case is: a field equal to today's
/// default carries one note naming it, and an ordinary field carries
/// none.
#[tokio::test]
async fn an_edited_field_equal_to_todays_default_is_named_in_the_receipt() {
    let subject = EntityId::person("person:milhouse");
    let jojobot = handler_field_provisioned(subject, "one_liner", "The disposable implementer.");
    ensure(&jojobot, "person:milhouse").await;
    let posted = capture_ok(
        &jojobot,
        capture_args("person:milhouse", "milhouse's own record"),
    )
    .await;
    let address = posted["address"]
        .as_str()
        .expect("a capture receipt carries its own address")
        .to_string();

    let echoing = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [(
                        "one_liner".to_string(),
                        "The disposable implementer.".to_string(),
                    )]
                    .into_iter()
                    .collect(),
                ),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    let notes = echoing["echoes_defaults"]
        .as_array()
        .expect("an array of notes");
    assert_eq!(notes.len(), 1, "{echoing}");
    assert!(
        notes[0]
            .as_str()
            .expect("a note string")
            .contains("one_liner"),
        "the note names the echoing key: {echoing}"
    );

    let ordinary = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [("greeting".to_string(), "Hey, it's Milhouse.".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args(&address)
            }))
            .await
            .expect("update ok"),
    );
    assert!(
        ordinary.get("echoes_defaults").is_none(),
        "a field with no shipped default must carry no note: {ordinary}"
    );
}

/// A bot at capacity one, holding one thought and one plain claim that an
/// edit could turn into a second thought. Returns the handler and the plain
/// claim's address.
async fn a_full_room_and_a_claim_that_would_join_it(jojobot: &Jojobot, bot: &str) -> String {
    ensure(jojobot, bot).await;
    ensure(jojobot, "thing:the-couch").await;
    ensure(jojobot, "thing:the-air-filter").await;
    capture_ok(
        jojobot,
        CaptureArgs {
            sets: Some(
                [(
                    jojobot_domain::memory::THOUGHT_CAPACITY.to_string(),
                    "1".to_string(),
                )]
                .into_iter()
                .collect(),
            ),
            ..capture_args(bot, "capacity is one")
        },
    )
    .await;
    capture_ok(
        jojobot,
        CaptureArgs {
            sid: Some(crate::harness::writing_as_bot(jojobot, bot)),
            shape: Some("connection".into()),
            object: Some("thing:the-couch".into()),
            ..capture_args(bot, "the couch needs a leg fixed")
        },
    )
    .await;
    // **Written by the bot itself**: the claim another bot wrote on it would not become
    // a thought of its own by gaining an edge.
    let plain = capture_ok(
        jojobot,
        CaptureArgs {
            sid: Some(crate::harness::writing_as_bot(jojobot, bot)),
            ..capture_args(bot, "the filter is in the hall")
        },
    )
    .await;
    address_of(&plain)
}

/// 🚨 **A refusal names only moves the refusing verb has** (rule 68). The
/// room-full answer is shared with `capture`, whose arguments include a drop
/// and a borrow; `update_fact` has neither, so advice to re-call it naming
/// either sends an agent in a loop.
///
/// Paired with `capture`'s own refusal at the same state, which must still
/// offer both: without that half this passes on a refusal that stopped
/// naming any way forward.
#[tokio::test]
async fn a_full_room_refusal_names_only_moves_the_refusing_verb_has() {
    let jojobot = handler();
    let bot = "bot:mcp-seats-update";
    let plain = a_full_room_and_a_claim_that_would_join_it(&jojobot, bot).await;

    let refused = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                shape: Some("connection".into()),
                object: Some("thing:the-air-filter".into()),
                ..update_args(&plain)
            }))
            .await
            .expect("a refusal is an answer, not a failure"),
    );
    assert_eq!(refused["wrote"], false, "{refused}");
    let how = refused["how_to_proceed"]
        .as_str()
        .expect("a blocked answer says how to proceed");
    for argument in ["drop", "drop_because", "borrow"] {
        assert!(
            !how.contains(argument),
            "update_fact has no `{argument}` argument, so the refusal must not name it: {how}"
        );
    }
    let update_fact_args =
        serde_json::to_value(schemars::schema_for!(UpdateFactArgs)).expect("the schema serialises");
    assert!(
        update_fact_args["properties"].get("status").is_some(),
        "the way forward below names `status`, so update_fact must have it"
    );
    assert!(
        how.contains("status") && how.contains("archived"),
        "the way forward is archiving a live thought through this verb: {how}"
    );
    assert!(
        how.contains("capture"),
        "the other way forward is making the change through capture, which can archive one \
         as it writes: {how}"
    );

    let capture_refused = blocked(
        &jojobot
            .capture(Parameters(CaptureArgs {
                sid: Some(crate::harness::writing_as_bot(&jojobot, bot)),
                shape: Some("connection".into()),
                object: Some("thing:the-air-filter".into()),
                ..capture_args(bot, "the air filter is due")
            }))
            .await
            .expect("a refusal is an answer, not a failure"),
    );
    let capture_how = capture_refused["how_to_proceed"]
        .as_str()
        .expect("a blocked answer says how to proceed");
    assert!(
        capture_how.contains("drop_because") && capture_how.contains("borrow"),
        "capture has both moves and still offers them: {capture_how}"
    );
}

/// 🚨 **A room an earlier borrow left over its capacity needs more than one
/// archive before an edit can add a thought**, and the refusal says how many.
/// Following it exactly lets the re-call land; one fewer does not. Paired with
/// the room exactly at capacity, where the count is one.
#[tokio::test]
async fn an_over_capacity_refusal_says_how_many_to_archive_and_that_many_is_enough() {
    let jojobot = handler();
    let bot = "bot:mcp-seats-update";
    let plain = a_full_room_and_a_claim_that_would_join_it(&jojobot, bot).await;
    ensure(&jojobot, "thing:the-gutter").await;
    let edit = || UpdateFactArgs {
        shape: Some("connection".into()),
        object: Some("thing:the-gutter".into()),
        ..update_args(&plain)
    };

    // At capacity one with one thought live: one archive is the count.
    let at_capacity = blocked(
        &jojobot
            .update_fact(Parameters(edit()))
            .await
            .expect("a refusal is an answer, not a failure"),
    );
    assert_eq!(at_capacity["archive_needed"], 1, "{at_capacity}");

    // One borrow later the room holds two against a capacity of one.
    capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(crate::harness::writing_as_bot(&jojobot, bot)),
            shape: Some("connection".into()),
            object: Some("thing:the-air-filter".into()),
            borrow: Some(true),
            ..capture_args(bot, "the filter needs changing")
        },
    )
    .await;
    let refused = blocked(
        &jojobot
            .update_fact(Parameters(edit()))
            .await
            .expect("a refusal is an answer, not a failure"),
    );
    assert_eq!(refused["wrote"], false, "{refused}");
    assert_eq!(
        refused["archive_needed"], 2,
        "live 2 over capacity 1: {refused}"
    );
    let how = refused["how_to_proceed"]
        .as_str()
        .expect("a blocked answer says how to proceed");
    // The count a reader meets is the word after "Archive", the same number
    // the structured field carries.
    let said = how
        .split("Archive ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next());
    assert_eq!(
        said,
        Some("2"),
        "the way forward must say how many to archive: {how}"
    );
    for argument in ["drop", "drop_because", "borrow"] {
        assert!(
            !how.contains(argument),
            "update_fact has no `{argument}` argument, so the refusal must not name it: {how}"
        );
    }
    let room: Vec<String> = refused["room"]
        .as_array()
        .expect("the refusal lists the room")
        .iter()
        .map(|thought| {
            thought["address"]
                .as_str()
                .expect("a thought carries its address")
                .to_string()
        })
        .collect();
    assert_eq!(room.len(), 2, "{refused}");

    // One archive is not enough: the room still holds as many as its capacity.
    let archive = |address: &str| UpdateFactArgs {
        status: Some("archived".into()),
        details: Some("no longer earns its slot".into()),
        ..update_args(address)
    };
    let one = json_of(
        &jojobot
            .update_fact(Parameters(archive(&room[0])))
            .await
            .expect("archive ok"),
    );
    assert_ne!(one["status"], "blocked", "{one}");
    let still = blocked(
        &jojobot
            .update_fact(Parameters(edit()))
            .await
            .expect("a refusal is an answer, not a failure"),
    );
    assert_eq!(still["wrote"], false, "one archive was not enough: {still}");
    assert_eq!(still["archive_needed"], 1, "{still}");

    // The rest of what the refusal said, followed exactly, lets it land.
    let two = json_of(
        &jojobot
            .update_fact(Parameters(archive(&room[1])))
            .await
            .expect("archive ok"),
    );
    assert_ne!(two["status"], "blocked", "{two}");
    let landed = json_of(
        &jojobot
            .update_fact(Parameters(edit()))
            .await
            .expect("update_fact ok"),
    );
    assert_ne!(
        landed["status"], "blocked",
        "following the count must let the edit land: {landed}"
    );
}

/// 🚨 **An edit counts the room the way `capture` does, through the served
/// verbs.** The cutoff comes from the bot's own runs, which only the verb can
/// read, so this has to travel `update_fact` rather than the port: a bot that
/// has run `AGES_AFTER_RUNS` times has aged its old thought out of the count,
/// and an edit that makes a second thought lands with nothing dropped.
///
/// Paired with the same edit before any run exists, which is refused.
#[tokio::test]
async fn an_edit_into_a_room_counts_a_thought_that_aged_out_the_way_capture_does() {
    let sessions = Arc::new(jojobot_domain::session::testing::InMemorySessions::new());
    let jojobot = Jojobot::new(
        Arc::new(InMemoryMemory::booted()),
        Arc::new(SpySearch::default()),
        Arc::new(jojobot_domain::mailbox::testing::InMemoryMailboxes::knowing_any_owner()),
        sessions.clone(),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    );
    let bot = "bot:mcp-thought-aging";
    let plain = a_full_room_and_a_claim_that_would_join_it(&jojobot, bot).await;
    let join = || UpdateFactArgs {
        shape: Some("connection".into()),
        object: Some("thing:the-air-filter".into()),
        ..update_args(&plain)
    };

    let refused = blocked(
        &jojobot
            .update_fact(Parameters(join()))
            .await
            .expect("a refusal is an answer, not a failure"),
    );
    assert_eq!(
        refused["aged_out"], 0,
        "before any run exists nothing has aged: {refused}"
    );

    for n in 0..jojobot_domain::memory::AGES_AFTER_RUNS {
        sessions
            .begin(jojobot_domain::session::NewSession {
                bot: EntityId(bot.to_string()),
                sid: jojobot_domain::session::Sid(format!("ar{n:02}")),
                focus: "working".into(),
                started_at: jiff::Timestamp::now(),
                timezone: None,
                started_on: None,
                id: None,
                key_hash: None,
            })
            .await
            .expect("seeding a run");
    }

    let landed = update_ok(&jojobot, join()).await;
    assert_eq!(
        landed["content_head"], "the filter is in the hall",
        "the old thought aged out of a room at capacity one, so the edit lands: {landed}"
    );
}

/// 🚨 **An edit ages a thought on the bot's own setting, as `capture` does.**
/// Two runs are far below the default of twenty, so a build whose edit path
/// ignores the field refuses the edit. Paired with the same edit on a bot
/// that carries no setting and has the same two runs, which is refused.
#[tokio::test]
async fn an_edit_ages_a_thought_on_the_bots_own_ageing_setting() {
    let sessions = Arc::new(jojobot_domain::session::testing::InMemorySessions::new());
    let jojobot = Jojobot::new(
        Arc::new(InMemoryMemory::booted()),
        Arc::new(SpySearch::default()),
        Arc::new(jojobot_domain::mailbox::testing::InMemoryMailboxes::knowing_any_owner()),
        sessions.clone(),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    );
    let set = "bot:mcp-thought-aging";
    let unset = "bot:mcp-seats-update";
    let set_plain = a_full_room_and_a_claim_that_would_join_it(&jojobot, set).await;
    let unset_plain = a_full_room_and_a_claim_that_would_join_it(&jojobot, unset).await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("thought_ages_after_runs".to_string(), "2".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args(set, "ageing is two runs")
        },
    )
    .await;
    for (bot, tag) in [(set, "ar"), (unset, "rr")] {
        for n in 0..2 {
            sessions
                .begin(jojobot_domain::session::NewSession {
                    bot: EntityId(bot.to_string()),
                    sid: jojobot_domain::session::Sid(format!("{tag}{n:02}")),
                    focus: "working".into(),
                    started_at: jiff::Timestamp::now(),
                    timezone: None,
                    started_on: None,
                    id: None,
                    key_hash: None,
                })
                .await
                .expect("seeding a run");
        }
    }
    let join = |address: &str| UpdateFactArgs {
        shape: Some("connection".into()),
        object: Some("thing:the-air-filter".into()),
        ..update_args(address)
    };

    let refused = blocked(
        &jojobot
            .update_fact(Parameters(join(&unset_plain)))
            .await
            .expect("a refusal is an answer, not a failure"),
    );
    assert_eq!(
        refused["aged_out"], 0,
        "two runs age nothing on a bot with no setting: {refused}"
    );

    let landed = update_ok(&jojobot, join(&set_plain)).await;
    assert_eq!(
        landed["content_head"], "the filter is in the hall",
        "two runs age the old thought when the bot's own setting is two: {landed}"
    );
}

/// 🚨 **An edit reads a bot's runs only when it could put a thought into a room.**
/// The cutoff that ageing needs comes from the runs, so an edit that can join no
/// room must not pay for them: a bot with no capacity has no room at all, and a
/// plain claim of a bot that has one stays outside it.
///
/// Paired with an edit that draws a connection edge on the roomy bot's plain
/// claim, which does read them: without that half this passes on a build that
/// never reads the runs.
#[tokio::test]
async fn an_edit_reads_a_bots_runs_only_when_it_could_join_a_room() {
    let counting = Arc::new(crate::session::testing::CountingSessions::new(
        jojobot_domain::session::testing::InMemorySessions::new(),
    ));
    let (jojobot, _memory) =
        crate::session::testing::with_sessions_port_and_memory(counting.clone());
    let bare = "bot:mcp-seats-update";
    ensure(&jojobot, bare).await;
    let rule = address_of(
        &capture_ok(
            &jojobot,
            CaptureArgs {
                sid: Some(crate::harness::writing_as_bot(&jojobot, bare)),
                ..capture_args(bare, "a rule with no room behind it")
            },
        )
        .await,
    );
    let roomy = "bot:mcp-thought-aging";
    let plain = a_full_room_and_a_claim_that_would_join_it(&jojobot, roomy).await;

    let before = counting.reads();
    update_ok(
        &jojobot,
        UpdateFactArgs {
            content: Some("the rule now says something else".into()),
            sid: Some(crate::harness::writing_as_bot(&jojobot, bare)),
            ..update_args(&rule)
        },
    )
    .await;
    assert_eq!(
        counting.reads(),
        before,
        "an edit to a rule of a bot with no capacity read its runs"
    );

    update_ok(
        &jojobot,
        UpdateFactArgs {
            shape: Some("connection".into()),
            object: Some("thing:the-couch".into()),
            sid: Some(crate::harness::writing_as_bot(&jojobot, bare)),
            ..update_args(&rule)
        },
    )
    .await;
    assert_eq!(
        counting.reads(),
        before,
        "an edit that draws a connection on a bot with no capacity read its runs"
    );
    // And with the runs unreadable it still lands: nothing in it asks for them.
    counting.refuse_runs_after(0);
    let landed = update_ok(
        &jojobot,
        UpdateFactArgs {
            content: Some("the rule says it once more".into()),
            sid: Some(crate::harness::writing_as_bot(&jojobot, bare)),
            ..update_args(&rule)
        },
    )
    .await;
    assert_eq!(landed["content_head"], "the rule says it once more");
    counting.refuse_runs_after(usize::MAX);

    update_ok(
        &jojobot,
        UpdateFactArgs {
            content: Some("the filter is in the cupboard".into()),
            sid: Some(crate::harness::writing_as_bot(&jojobot, roomy)),
            ..update_args(&plain)
        },
    )
    .await;
    assert_eq!(
        counting.reads(),
        before,
        "an edit to a plain claim of a bot with a room read its runs"
    );

    blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                shape: Some("connection".into()),
                object: Some("thing:the-air-filter".into()),
                sid: Some(crate::harness::writing_as_bot(&jojobot, roomy)),
                ..update_args(&plain)
            }))
            .await
            .expect("a refusal is an answer, not a failure"),
    );
    assert!(
        counting.reads() > before,
        "an edit that joins a room never read the runs, so it was judged on no cutoff"
    );
}

/// **A store that cannot be read refuses an archive of a role's own record.**
/// The guard reads the record to see whether it carries a role field, and a
/// read that failed used to read as "carries none". Paired with the healthy
/// store, where archiving an ordinary claim still lands.
#[tokio::test]
async fn update_fact_refuses_to_archive_a_role_record_when_the_store_cannot_be_read() {
    let (healthy, blind) = healthy_and_blind();
    let claim_address = a_claimed_role(&healthy).await;

    let refused = blind
        .update_fact(Parameters(UpdateFactArgs {
            status: Some("archived".into()),
            ..update_args(&claim_address)
        }))
        .await;
    let Err(err) = refused else {
        panic!("an archive went through while the store could not be read");
    };
    assert!(
        err.message.contains("storage"),
        "the refusal must name the storage failure and what to do next: {}",
        err.message
    );
    let after = healthy
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .await
        .expect("fields ok");
    assert!(
        after.contains_key("holder"),
        "the claim's holder left the fold with the store unreadable: {after:?}"
    );

    // The positive half: the same patch on a store that reads, over an
    // ordinary claim, lands.
    let ordinary =
        address_of(&capture_ok(&healthy, capture_args("person:alpha", "ordinary")).await);
    let landed = json_of(
        &healthy
            .update_fact(Parameters(UpdateFactArgs {
                status: Some("archived".into()),
                ..update_args(&ordinary)
            }))
            .await
            .expect("update_fact ok"),
    );
    assert_ne!(landed["status"], "blocked", "{landed}");
}

/// **A read that fails with something other than a store error refuses an
/// archive too**, for the reason `retract`'s own case gives. Paired with the
/// healthy store, where archiving an ordinary claim still lands.
#[tokio::test]
async fn update_fact_refuses_to_archive_a_role_record_when_the_read_fails_for_another_reason() {
    let (healthy, blind) = healthy_and_down(crate::memory::testing::Down::RecallNeverLoaded);
    let claim_address = a_claimed_role(&healthy).await;

    let refused = json_of(
        &blind
            .update_fact(Parameters(UpdateFactArgs {
                status: Some("archived".into()),
                ..update_args(&claim_address)
            }))
            .await
            .expect("a refusal is an answer, not a protocol failure"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");
    let after = healthy
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .await
        .expect("fields ok");
    assert!(
        after.contains_key("holder"),
        "the claim's holder left the fold with the read failing: {after:?}"
    );

    let ordinary =
        address_of(&capture_ok(&healthy, capture_args("person:alpha", "ordinary")).await);
    let landed = json_of(
        &healthy
            .update_fact(Parameters(UpdateFactArgs {
                status: Some("archived".into()),
                ..update_args(&ordinary)
            }))
            .await
            .expect("update_fact ok"),
    );
    assert_ne!(landed["status"], "blocked", "{landed}");
}

/// **A home that does not exist is the one read failure the archive guard
/// passes**, for the reason `retract`'s own case gives.
#[tokio::test]
async fn update_fact_archiving_an_unknown_home_gets_the_unknown_entity_answer() {
    let jojobot = handler();
    let refused = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                status: Some("archived".into()),
                ..update_args("person:contract-ghost#f1")
            }))
            .await
            .expect("a refusal is an answer, not a protocol failure"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["attempted"], "person:contract-ghost", "{refused}");
}

/// **A role's own record cannot be archived through the handle its bot wore
/// before a rename**, for the reason `retract`'s own case gives. Paired with
/// archiving an ordinary claim through the former handle, which lands.
#[tokio::test]
async fn update_fact_refuses_to_archive_a_role_record_addressed_by_a_former_handle() {
    let jojobot = handler();
    let (claim, ordinary) = a_role_and_an_ordinary_claim_under_a_former_handle(&jojobot).await;
    assert!(claim.starts_with("role:dev-dispatch#"), "{claim}");

    let refused = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                status: Some("archived".into()),
                ..update_args(&claim)
            }))
            .await
            .expect("a refusal is an answer, not a protocol failure"),
    );
    assert_eq!(refused["wrote"], false, "{refused}");
    let after = jojobot
        .reads
        .fields(&EntityId("role:dev-desk".into()))
        .await
        .expect("fields ok");
    assert!(
        after.contains_key("holder"),
        "the claim's holder left the fold through a former handle: {after:?}"
    );

    let landed = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                status: Some("archived".into()),
                ..update_args(&ordinary)
            }))
            .await
            .expect("update_fact ok"),
    );
    assert_ne!(landed["status"], "blocked", "{landed}");
}

/// **Archiving a claim resolves the one handle it is about, and never lists
/// every entity to do it.** The role-field guard needs the record's own
/// claims, which one targeted read answers; listing the whole store for that
/// read made every archiving edit cost the size of the store. Paired with the
/// archive landing, so a count of zero cannot be a call that never ran.
#[tokio::test]
async fn archiving_a_claim_does_not_list_every_entity_to_resolve_one_handle() {
    let store = Arc::new(InMemoryMemory::booted());
    let jojobot = handler_over(store.clone());
    for handle in ["person:alpha", "person:beta", "person:delta"] {
        ensure(&jojobot, handle).await;
    }
    let held = capture_ok(&jojobot, capture_args("person:alpha", "was at the party")).await;

    let before = store.listings();
    let landed = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                status: Some("archived".into()),
                details: Some("it did not happen".into()),
                ..update_args(&address_of(&held))
            }))
            .await
            .expect("update_fact ok"),
    );
    assert_ne!(landed["status"], "blocked", "{landed}");
    assert_eq!(landed["status"], "archived", "{landed}");
    assert_eq!(
        store.listings(),
        before,
        "the archiving edit listed every entity in the store"
    );
}

/// **A status write that does not finish a piece of work leaves a stored due
/// moment no key derives.** The date is a leftover of a write the deployed code
/// once allowed, and clearing it on a status move erased it without anybody
/// asking. Finishing the work still clears it. The two writes are made on the
/// same thing in turn, so the first cannot pass by the thing never holding the
/// date.
#[tokio::test]
async fn a_status_write_that_is_not_finishing_leaves_a_leftover_due_moment() {
    let memory = std::sync::Arc::new(InMemoryMemory::booted());
    let jojobot = handler_over(memory.clone());
    ensure(&jojobot, "work:phi").await;
    memory.fields_past_the_guard(&EntityId("work:phi".into()), &[("due_on", "2026-06-01")]);
    // The status is a setting on the thing, written the way a caller writes one.
    let claim = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some(
                [("status".to_string(), "now".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("work:phi", "wire the shed")
        },
    )
    .await;
    let held = claim["address"].as_str().expect("an address").to_string();
    let status = |value: &str| UpdateFactArgs {
        sets: Some(
            [("status".to_string(), value.to_string())]
                .into_iter()
                .collect(),
        ),
        ..update_args(&held)
    };

    update_ok(&jojobot, status("next")).await;
    let after_next = fields_of(&jojobot, "work:phi").await;
    assert_eq!(after_next["status"], "next", "the status write landed");
    assert_eq!(
        after_next["due_on"], "2026-06-01",
        "a status write that finishes nothing left the stored date alone",
    );

    update_ok(&jojobot, status("done")).await;
    let after_done = fields_of(&jojobot, "work:phi").await;
    assert_eq!(after_done["status"], "done");
    assert!(
        after_done.get("due_on").is_none(),
        "finishing the work took the stored date off: {after_done:?}",
    );
}

/// **A clear of the stored due moment reaches the record that carries it.**
/// The moment is written on the claim that carried the key it came from, and a
/// clear is scoped to the record it addresses. A status edit on a SECOND claim
/// of the same piece of work finishes the work, and the clear it sent went to
/// that second claim, which never held the moment: the work read finished and
/// still stored a date. Paired with the edit on the claim that does carry it,
/// which always worked, so the case cannot pass on a store that clears nothing.
#[tokio::test]
async fn finishing_work_through_a_second_claim_takes_the_stored_due_moment_off() {
    let jojobot = handler();
    ensure(&jojobot, "project:atlas").await;
    // `owner` is a reference the shipped work kind declares, so the person it
    // names has to exist.
    ensure(&jojobot, "person:gamma").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("project:atlas".into()),
            ..add_args("work", "phi", "phi")
        }))
        .await
        .expect("add ok");
    let first = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some(
                [
                    ("decide_by".to_string(), "2026-01-01".to_string()),
                    ("status".to_string(), "now".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            ..capture_args("work:phi", "wire the shed")
        },
    )
    .await;
    let second = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some(
                [("owner".to_string(), "person:gamma".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("work:phi", "gamma has the ladder")
        },
    )
    .await;
    assert_ne!(
        address_of(&first),
        address_of(&second),
        "the case needs two claims"
    );
    assert_eq!(
        fields_of(&jojobot, "work:phi").await["due_on"],
        "2026-01-01",
        "the moment this case takes off has to be stored first"
    );

    update_ok(
        &jojobot,
        UpdateFactArgs {
            sets: Some(
                [("status".to_string(), "done".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..update_args(&address_of(&second))
        },
    )
    .await;
    let finished = fields_of(&jojobot, "work:phi").await;
    assert_eq!(finished["status"], "done", "the edit landed: {finished}");
    assert!(
        finished.get("due_on").is_none(),
        "the clear went to a claim that never held the moment: {finished}"
    );
    assert_eq!(
        finished["decide_by"], "2026-01-01",
        "the date stays: it says why the item was due"
    );
}

/// **A stored due moment no carrier key derives can be cleared.** The refusal
/// tells a caller to clear the key the moment came from; a thing holding a
/// `due_on` and no such key has nothing to clear, so refusing the clear would
/// leave the stale value there for good. The clear lands. **Paired with the
/// two refusals that must stay**: writing `due_on` on that same thing, and
/// clearing it on a loop whose moment IS derived.
#[tokio::test]
async fn a_due_moment_no_carrier_derives_can_be_cleared_and_a_derived_one_cannot() {
    let memory = std::sync::Arc::new(InMemoryMemory::booted());
    let jojobot = handler_over(memory.clone());
    ensure(&jojobot, "thing:the-couch").await;
    memory.fields_past_the_guard(
        &EntityId("thing:the-couch".into()),
        &[("due_on", "2026-06-01")],
    );
    let stale = "thing:the-couch#f1".to_string();
    assert_eq!(
        fields_of(&jojobot, "thing:the-couch").await["due_on"],
        "2026-06-01",
        "the stale day this case clears has to be there first",
    );

    let refused_write = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [("due_on".to_string(), "2026-07-01".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args(&stale)
            }))
            .await
            .expect("answers"),
    );
    assert!(
        refused_write.to_string().contains("promised_by"),
        "a write of due_on is refused here too: {refused_write}",
    );

    update_ok(
        &jojobot,
        UpdateFactArgs {
            clear_fields: Some(vec!["due_on".into()]),
            ..update_args(&stale)
        },
    )
    .await;
    assert!(
        fields_of(&jojobot, "thing:the-couch")
            .await
            .get("due_on")
            .is_none(),
        "the clear took the stale day off the thing",
    );

    ensure(&jojobot, "thing:kettle").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..add_args("rhythm", "descale", "descale")
        }))
        .await
        .expect("add ok");
    let captured = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some(
                [
                    ("cadence_days".to_string(), "7".to_string()),
                    ("advances_from".to_string(), "check_in_date".to_string()),
                    ("counts_from".to_string(), "2026-08-01".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            ..capture_args("rhythm:descale", "descale it weekly")
        },
    )
    .await;
    let rhythm = address_of(&captured);
    assert_eq!(
        fields_of(&jojobot, "rhythm:descale").await["due_on"],
        "2026-08-08",
        "the derived day this case tries to clear has to be stored first",
    );
    let refused_clear = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                clear_fields: Some(vec!["due_on".into()]),
                ..update_args(&rhythm)
            }))
            .await
            .expect("answers"),
    );
    assert!(
        refused_clear.to_string().contains("cadence_days"),
        "a clear of a derived due_on is still refused: {refused_clear}",
    );
    assert!(
        !refused_clear.to_string().contains("ended"),
        "a loop is not ended with a promise's key: {refused_clear}",
    );
    assert_eq!(
        fields_of(&jojobot, "rhythm:descale").await["due_on"],
        "2026-08-08",
        "a refused clear moves nothing",
    );
}

/// **A key sent with a space around it is the key the store keeps**, so the due
/// guard and the due watcher read it as that key. The store trims keys on write;
/// a guard that compared the sent spelling let a hand-written `due_on` through
/// and ignored a padded `cadence_days` when it moved the stored day.
#[tokio::test]
async fn a_padded_key_is_judged_as_the_key_the_store_keeps_for_the_due_moment() {
    let memory = std::sync::Arc::new(InMemoryMemory::booted());
    let jojobot = handler_over(memory.clone());
    ensure(&jojobot, "thing:the-couch").await;
    memory.fields_past_the_guard(
        &EntityId("thing:the-couch".into()),
        &[("due_on", "2026-06-01")],
    );
    let stale = "thing:the-couch#f1".to_string();
    let refused_write = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [(" due_on".to_string(), "2026-07-01".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args(&stale)
            }))
            .await
            .expect("answers"),
    );
    assert!(
        refused_write.to_string().contains("promised_by"),
        "a padded write of due_on is refused like the plain one: {refused_write}",
    );
    assert_eq!(
        fields_of(&jojobot, "thing:the-couch").await["due_on"],
        "2026-06-01",
        "a refused write moves nothing",
    );

    ensure(&jojobot, "thing:kettle").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..add_args("rhythm", "descale", "descale")
        }))
        .await
        .expect("add ok");
    let captured = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some(
                [
                    ("cadence_days".to_string(), "7".to_string()),
                    ("advances_from".to_string(), "check_in_date".to_string()),
                    ("counts_from".to_string(), "2026-08-01".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            ..capture_args("rhythm:descale", "descale it weekly")
        },
    )
    .await;
    let rhythm = address_of(&captured);
    let refused_clear = blocked(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                clear_fields: Some(vec![" due_on".into()]),
                ..update_args(&rhythm)
            }))
            .await
            .expect("answers"),
    );
    assert!(
        refused_clear.to_string().contains("cadence_days"),
        "a padded clear of a derived due_on is refused like the plain one: {refused_clear}",
    );

    capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some(
                [(" cadence_days".to_string(), "14".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("rhythm:descale", "let's do it every two weeks instead")
        },
    )
    .await;
    assert_eq!(
        fields_of(&jojobot, "rhythm:descale").await["due_on"],
        "2026-08-15",
        "a padded cadence_days is the cadence the store keeps, so the stored day moves with it",
    );
}

/// **A work item at `done` is not owed, and its date stays on the record.**
/// The same item at `now` is owed. The stored due moment comes off when the
/// item is finished and comes back when it leaves `done`, and the cross-kind
/// owed read, which finds a thing by that stored key, follows. Both the stored
/// key and the read are asked, so neither can pass alone.
#[tokio::test]
async fn a_finished_work_item_is_not_owed_and_comes_back_when_it_is_reopened() {
    let jojobot = handler_indexed();
    ensure(&jojobot, "project:atlas").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("project:atlas".into()),
            ..add_args("work", "phi", "phi")
        }))
        .await
        .expect("add ok");
    let captured = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some(
                [
                    ("decide_by".to_string(), "2026-01-01".to_string()),
                    ("status".to_string(), "now".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            ..capture_args("work:phi", "wire the shed")
        },
    )
    .await;
    let address = address_of(&captured);

    let owed_now = |jojobot: &Jojobot| {
        let jojobot = jojobot.clone();
        async move {
            let read = json_of(
                &jojobot
                    .recall(Parameters(RecallArgs {
                        subject: None,
                        facts: None,
                        fields: Some(vec![super::recall::KeyFilterArgs {
                            key: Some("due_on".into()),
                            value: None,
                            compare: None,
                            scope: None,
                        }]),
                        overdue: Some(super::recall::OverdueArgs {
                            as_of: Some("2026-06-01".into()),
                        }),
                        ..recall_args("work:phi")
                    }))
                    .await
                    .expect("recall ok"),
            );
            read["objects"]
                .as_array()
                .expect("objects is an array")
                .iter()
                .any(|object| object["id"] == "work:phi")
        }
    };
    assert_eq!(
        fields_of(&jojobot, "work:phi").await["due_on"],
        "2026-01-01",
        "the due moment this case takes off has to be stored first",
    );
    assert!(owed_now(&jojobot).await, "at now the item is owed");

    update_ok(
        &jojobot,
        UpdateFactArgs {
            sets: Some(
                [("status".to_string(), "done".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..update_args(&address)
        },
    )
    .await;
    let finished = fields_of(&jojobot, "work:phi").await;
    assert!(finished.get("due_on").is_none(), "{finished}");
    assert_eq!(
        finished["decide_by"], "2026-01-01",
        "the date stays: it says why the item was due",
    );
    assert!(!owed_now(&jojobot).await, "at done the item is not owed");

    update_ok(
        &jojobot,
        UpdateFactArgs {
            sets: Some(
                [("status".to_string(), "now".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..update_args(&address)
        },
    )
    .await;
    assert_eq!(
        fields_of(&jojobot, "work:phi").await["due_on"],
        "2026-01-01",
        "leaving done puts the stored moment back",
    );
    assert!(
        owed_now(&jojobot).await,
        "back at now the item is owed again"
    );

    // **Taking the status off also reopens it**: the cleared side of the same
    // watch, which a write naming a status does not reach.
    update_ok(
        &jojobot,
        UpdateFactArgs {
            sets: Some(
                [("status".to_string(), "done".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..update_args(&address)
        },
    )
    .await;
    assert!(
        fields_of(&jojobot, "work:phi")
            .await
            .get("due_on")
            .is_none(),
        "finished again, so the moment is off again",
    );
    update_ok(
        &jojobot,
        UpdateFactArgs {
            clear_fields: Some(vec!["status".into()]),
            ..update_args(&address)
        },
    )
    .await;
    assert_eq!(
        fields_of(&jojobot, "work:phi").await["due_on"],
        "2026-01-01",
        "a status that is gone no longer finishes the item",
    );
}

/// **A finished item that moved its due day twice loses the stored moment.** Two
/// active records carry `due_on` and only the newest backs the value; the clear
/// goes to that one, whichever order a read lists them in.
#[tokio::test]
async fn a_finished_item_that_moved_its_due_day_loses_the_stored_moment() {
    let jojobot = handler_indexed();
    ensure(&jojobot, "project:atlas").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("project:atlas".into()),
            ..add_args("work", "phi", "phi")
        }))
        .await
        .expect("add ok");
    let mut first = None;
    for (day, content) in [
        ("2026-01-01", "wire the shed"),
        ("2026-02-01", "wire later"),
    ] {
        let captured = capture_ok(
            &jojobot,
            CaptureArgs {
                provenance: Some("testimony".into()),
                sets: Some(
                    [
                        ("decide_by".to_string(), day.to_string()),
                        ("status".to_string(), "now".to_string()),
                    ]
                    .into_iter()
                    .collect(),
                ),
                ..capture_args("work:phi", content)
            },
        )
        .await;
        first.get_or_insert_with(|| address_of(&captured));
    }
    assert_eq!(
        fields_of(&jojobot, "work:phi").await["due_on"],
        "2026-02-01",
        "the newer record backs the moment this case takes off",
    );
    update_ok(
        &jojobot,
        UpdateFactArgs {
            sets: Some(
                [("status".to_string(), "done".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..update_args(&first.expect("a first capture"))
        },
    )
    .await;
    let finished = fields_of(&jojobot, "work:phi").await;
    assert!(finished.get("due_on").is_none(), "{finished}");
}

/// **The owed read leaves out a finished item whatever it stored.** A work item
/// written before the mover knew about `done` can hold a stored due moment at
/// `done`; the read, which finds a thing by that key, must still not return it,
/// and the same item at `now` is returned.
#[tokio::test]
async fn the_owed_read_leaves_out_a_finished_item_that_still_holds_a_stored_moment() {
    let memory = std::sync::Arc::new(InMemoryMemory::booted());
    let jojobot = handler_indexed_over(memory.clone());
    ensure(&jojobot, "project:atlas").await;
    for handle in ["phi", "first-mix"] {
        let added = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    parent: Some("project:atlas".into()),
                    ..add_args("work", handle, handle)
                }))
                .await
                .expect("add ok"),
        );
        assert_ne!(added["status"], "blocked", "{added}");
    }
    for (handle, status) in [("phi", "done"), ("first-mix", "now")] {
        memory.fields_past_the_guard(
            &EntityId(format!("work:{handle}")),
            &[
                ("decide_by", "2026-01-01"),
                ("due_on", "2026-01-01"),
                ("status", status),
            ],
        );
    }
    let read = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                subject: None,
                fields: Some(vec![super::recall::KeyFilterArgs {
                    key: Some("due_on".into()),
                    value: None,
                    compare: None,
                    scope: None,
                }]),
                overdue: Some(super::recall::OverdueArgs {
                    as_of: Some("2026-06-01".into()),
                }),
                ..recall_args("work:phi")
            }))
            .await
            .expect("recall ok"),
    );
    let owed: Vec<&str> = read["objects"]
        .as_array()
        .expect("objects is an array")
        .iter()
        .filter_map(|object| object["id"].as_str())
        .collect();
    assert_eq!(owed, ["work:first-mix"], "{read}");
}

/// **Ending a promise takes its stored due moment off, and reopening puts it
/// back.** `ended` decides whether the day still counts, so a write naming only
/// it moves the due moment like a write to the day itself. The promise keeps its
/// `promised_by` throughout, which is what its kind requires.
#[tokio::test]
async fn ending_a_promise_takes_the_stored_due_moment_off_and_reopening_puts_it_back() {
    let jojobot = handler();
    ensure(&jojobot, "person:ned-flanders").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("person:ned-flanders".into()),
            ..add_args("promise", "return-the-wrench", "return-the-wrench")
        }))
        .await
        .expect("add ok");
    let captured = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some(
                [("promised_by".to_string(), "2026-07-01".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("promise:return-the-wrench", "back by the first")
        },
    )
    .await;
    let address = address_of(&captured);
    assert_eq!(
        fields_of(&jojobot, "promise:return-the-wrench").await["due_on"],
        "2026-07-01",
        "the due moment this case ends has to be stored first",
    );

    update_ok(
        &jojobot,
        UpdateFactArgs {
            sets: Some(
                [("ended".to_string(), "delivered".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..update_args(&address)
        },
    )
    .await;
    let ended = fields_of(&jojobot, "promise:return-the-wrench").await;
    assert!(ended.get("due_on").is_none(), "{ended}");
    assert_eq!(ended["promised_by"], "2026-07-01", "{ended}");

    update_ok(
        &jojobot,
        UpdateFactArgs {
            clear_fields: Some(vec!["ended".into()]),
            ..update_args(&address)
        },
    )
    .await;
    assert_eq!(
        fields_of(&jojobot, "promise:return-the-wrench").await["due_on"],
        "2026-07-01",
        "reopening the promise puts its day back",
    );
}

/// **An edit cannot write or clear the stored due moment either.** It is
/// jojobot's, set from the carrier keys. Sending it in `fields` or naming it in
/// `clear_fields` is refused before anything is written, and the record keeps
/// its day, its due moment and the caller's word. **Paired with the same edit
/// moving the carrier key**, which lands and moves the due moment, so the
/// refusals are about `due_on` and not about editing this record.
#[tokio::test]
async fn an_edit_that_writes_or_clears_the_due_moment_is_refused() {
    let jojobot = handler();
    ensure(&jojobot, "person:ned-flanders").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("person:ned-flanders".into()),
            ..add_args("promise", "return-the-wrench", "return-the-wrench")
        }))
        .await
        .expect("add ok");
    let captured = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some(
                [("promised_by".to_string(), "2026-07-01".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("promise:return-the-wrench", "back by the first")
        },
    )
    .await;
    assert_eq!(captured["provenance"], "testimony", "{captured}");
    let address = address_of(&captured);

    for edit in [
        UpdateFactArgs {
            sets: Some(
                [("due_on".to_string(), "2026-01-16".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..update_args(&address)
        },
        UpdateFactArgs {
            clear_fields: Some(vec!["due_on".into()]),
            ..update_args(&address)
        },
    ] {
        let refused = blocked(
            &jojobot
                .update_fact(Parameters(edit))
                .await
                .expect("answers"),
        );
        let said = refused.to_string();
        for carrier_key in ["runs_out", "decide_by", "promised_by", "cadence_days"] {
            assert!(
                said.contains(carrier_key),
                "the refusal names '{carrier_key}', a key that sets a due day: {said}",
            );
        }
        // **A promise's way out is `ended`.** Clearing its day is refused by
        // the kind's own floor, so the remedy for a promise names the key that
        // works.
        assert!(
            said.contains("ended"),
            "a promise's refusal names the key that ends it: {said}",
        );
        let held = fields_of(&jojobot, "promise:return-the-wrench").await;
        assert_eq!(
            held["due_on"], "2026-07-01",
            "a refused edit moves nothing: {held}"
        );
        assert_eq!(held["promised_by"], "2026-07-01", "{held}");
    }

    let moved = update_ok(
        &jojobot,
        UpdateFactArgs {
            sets: Some(
                [("promised_by".to_string(), "2026-07-09".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..update_args(&address)
        },
    )
    .await;
    assert_eq!(
        moved["provenance"], "testimony",
        "a copied date is still the caller's word on an edit: {moved}",
    );
    assert_eq!(
        fields_of(&jojobot, "promise:return-the-wrench").await["due_on"],
        "2026-07-09",
        "moving the carrier key moves the due moment",
    );
}

/// **The promise that a correction is safe names its exception.** A rewrite
/// destroys nothing, but testimony from an earlier session is not rewritten in
/// place at all: it is archived and replaced. A sentence that said every claim is
/// safe to correct sent a session to rewrite the one kind it is refused for, so
/// the sentence that makes the promise has to name `testimony`. The needle is the
/// provenance token and the sentence is found by the promise it makes.
#[test]
fn the_claim_that_a_correction_is_safe_names_testimony_as_its_exception() {
    let tools = Jojobot::tool_router().list_all();
    let tool = tools
        .iter()
        .find(|tool| tool.name == "update_fact")
        .expect("update_fact is served");
    let description = tool.description.as_deref().unwrap_or_default();
    let at = description
        .find("safe to correct")
        .expect("the description promises a correction is safe");
    let sentence = description[at..].split(". ").next().expect("a sentence");
    assert!(
        sentence.contains("testimony"),
        "the promise does not name the claims it does not hold for: {sentence}"
    );
}

/// **A key an earlier record set comes off the thing when `clear_fields` names it
/// on that record.** The thing holds `waiting_on` from the first write; a later
/// write sets another key and does not carry it. Clearing on the record that
/// carries the key takes it off the thing, the other key stays, and that
/// record's history still reads the value it held.
#[tokio::test]
async fn clear_fields_on_the_carrying_record_takes_a_key_off_the_thing() {
    let jojobot = handler();
    ensure(&jojobot, "project:atlas").await;
    ensure(&jojobot, "bot:gamma").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("project:atlas".into()),
            ..add_args("work", "phi", "phi")
        }))
        .await
        .expect("add ok");
    let carrier = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("waiting_on".to_string(), "bot:gamma".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("work:phi", "blocked on gamma")
        },
    )
    .await;
    let address = address_of(&carrier);
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("status".to_string(), "waiting".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("work:phi", "parked")
        },
    )
    .await;
    let held = fields_of(&jojobot, "work:phi").await;
    assert_eq!(held["waiting_on"], "bot:gamma", "{held}");
    assert_eq!(held["status"], "waiting", "{held}");

    update_ok(
        &jojobot,
        UpdateFactArgs {
            clear_fields: Some(vec!["waiting_on".into()]),
            ..update_args(&address)
        },
    )
    .await;

    let after = fields_of(&jojobot, "work:phi").await;
    assert!(
        after.get("waiting_on").is_none(),
        "the key comes off the thing: {after}"
    );
    assert_eq!(after["status"], "waiting", "the other key stays: {after}");
    let history = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                history: Some("waiting_on".into()),
                ..recall_args("work:phi")
            }))
            .await
            .expect("recall ok"),
    );
    // The value is kept as the badge the handle resolves to, so the history shows
    // that a value was held and then cleared, not the handle's spelling.
    let writes = &history["objects"][0]["history"]["writes"];
    assert!(
        writes[0]["value"]
            .as_str()
            .is_some_and(|held| !held.is_empty()),
        "the key's history keeps the value it held: {history}"
    );
    assert_eq!(writes[1]["cleared"], true, "…and then the clear: {history}");
}

/// **An edit of a claim's words names the claim and the size of the words on
/// each side, never the words**, and a `keep` that changes nothing says so.
#[tokio::test]
async fn an_edit_names_the_words_by_size_and_a_keep_changes_nothing() {
    let jojobot = handler();
    let captured = capture_ok(&jojobot, capture_args("person:bart", "skates")).await;
    let address = captured["address"]
        .as_str()
        .expect("an address")
        .to_string();

    let edited = update_ok(
        &jojobot,
        UpdateFactArgs {
            content: Some("skates to school".into()),
            ..update_args(&address)
        },
    )
    .await;
    let changed = edited["changed"]
        .as_array()
        .unwrap_or_else(|| panic!("a list of changes: {edited}"));
    assert_eq!(changed.len(), 1, "{edited}");
    assert_eq!(changed[0]["on"], address.as_str(), "{edited}");
    assert_eq!(changed[0]["what"], "words", "{edited}");
    assert_eq!(changed[0]["bytes_before"], "skates".len(), "{edited}");
    assert_eq!(
        changed[0]["bytes_after"],
        "skates to school".len(),
        "{edited}"
    );
    assert!(
        changed[0].get("to").is_none(),
        "no words come back: {edited}"
    );

    let kept = update_ok(
        &jojobot,
        UpdateFactArgs {
            keep: Some(true),
            ..update_args(&address)
        },
    )
    .await;
    assert_eq!(kept["changed"], "nothing", "{kept}");
}

/// **A clear says which happened.** Sent to the claim the thing does not hold, it
/// takes the key off that claim only: the thing keeps its value and the receipt
/// names the claim that still holds it. Sent to the claim that backs the key, it
/// takes the key off the thing, and the receipt names no holder.
#[tokio::test]
async fn a_clear_says_whether_it_took_the_key_off_the_thing_or_off_one_claim() {
    let jojobot = handler();
    let older = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("mood".into(), "content".into())].into()),
            ..capture_args("thing:kettle", "felt content")
        },
    )
    .await;
    let newer = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("mood".into(), "queasy".into())].into()),
            ..capture_args("thing:kettle", "felt queasy")
        },
    )
    .await;
    let holder = address_of(&newer);

    let from_older = postcondition_line(
        &update_ok(
            &jojobot,
            UpdateFactArgs {
                clear_fields: Some(vec!["mood".into()]),
                ..update_args(&address_of(&older))
            },
        )
        .await,
    );
    assert_eq!(fields_of(&jojobot, "thing:kettle").await["mood"], "queasy");
    assert!(
        from_older.contains(&holder),
        "the receipt names the claim that still holds the value: {from_older}"
    );

    // **The holder clears first, on a thing whose older claim still carries the
    // key**, so a receipt that fell back to the older claim would name it.
    let first = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("mood".into(), "content".into())].into()),
            ..capture_args("thing:beta", "felt content")
        },
    )
    .await;
    let second = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("mood".into(), "queasy".into())].into()),
            ..capture_args("thing:beta", "felt queasy")
        },
    )
    .await;
    let from_holder = postcondition_line(
        &update_ok(
            &jojobot,
            UpdateFactArgs {
                clear_fields: Some(vec!["mood".into()]),
                ..update_args(&address_of(&second))
            },
        )
        .await,
    );
    assert!(
        fields_of(&jojobot, "thing:beta")
            .await
            .get("mood")
            .is_none(),
        "the holder's clear took the key off the thing, and the older claim's value did not return"
    );
    assert!(
        !from_holder.contains(&address_of(&first)),
        "the receipt names no claim that holds the key: {from_holder}"
    );

    // **A clear of a key the thing already lacks says so**: the older claim still
    // carries the key on its own record, the thing does not hold it, and the
    // call changed nothing on the thing.
    let again = postcondition_line(
        &update_ok(
            &jojobot,
            UpdateFactArgs {
                clear_fields: Some(vec!["mood".into()]),
                ..update_args(&address_of(&first))
            },
        )
        .await,
    );
    assert!(
        fields_of(&jojobot, "thing:beta")
            .await
            .get("mood")
            .is_none(),
        "the thing still lacks the key"
    );
    assert!(
        again.contains("already"),
        "the receipt says the key was already off: {again}"
    );
    assert!(
        !from_holder.contains("already"),
        "a clear that took the key off does not say it was already off: {from_holder}"
    );
}

/// **A failed read of the keys kept off the thing is said on the receipt, never
/// left as a write that moved none** (rule 130). The edit is not held up; the note
/// of which keys moved to the thing's settings is an advisory one. Each read the call
/// makes fails once in turn: where the note is absent, the receipt names it.
#[tokio::test]
async fn a_failed_read_of_the_keys_kept_off_the_thing_is_said_on_the_receipt() {
    let mut said = false;
    for failing in 0..40 {
        let (healthy, blind, _) =
            crate::memory::testing::healthy_and_failing_reads(move |read| read == failing);
        writing_as(&healthy);
        writing_as(&blind);
        ensure(&healthy, "person:alpha").await;
        capture_ok(
            &healthy,
            CaptureArgs {
                fields: Some(
                    [("mood".to_string(), "delighted".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..capture_args("person:alpha", "the kiln was lit")
            },
        )
        .await;
        let Ok(answered) = blind
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(
                    [("mood".to_string(), "delighted".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..update_args("person:alpha#f1")
            }))
            .await
        else {
            continue;
        };
        let body = json_of(&answered);
        if body["status"] == "blocked" {
            continue;
        }
        let left = left_unworked(&body).contains(&"moved_to_sets".to_string());
        assert!(
            body.get("moved_to_sets").is_some() || left,
            "read {failing} failed and the receipt neither names the move nor says it was not read: {body}"
        );
        said |= left;
    }
    assert!(said, "no failed read reached the keys-kept-off read");
}

/// **A failed read of whether a rule was starred is said on the receipt** (rule 130):
/// the teaching for taking a star off a rule is skipped, and the receipt names it.
/// Each read fails once in turn; the unstar is counted for the session or the
/// receipt says the check was not made.
#[tokio::test]
async fn a_failed_read_of_whether_a_rule_was_starred_is_said_on_the_receipt() {
    let mut said = false;
    for failing in 0..40 {
        let (healthy, blind, _) =
            crate::memory::testing::healthy_and_failing_reads(move |read| read == failing);
        make_bot(&healthy, "gamma").await;
        let sid = writing_as_bot(&healthy, "bot:gamma");
        let rule = capture_ok(
            &healthy,
            CaptureArgs {
                fields: Some(
                    [("starred".to_string(), "true".to_string())]
                        .into_iter()
                        .collect(),
                ),
                sid: Some(sid.clone()),
                ..capture_args("bot:gamma", "a starred rule")
            },
        )
        .await;
        let address = rule["address"].as_str().expect("an address").to_string();
        let run = blind
            .caller(Some(&sid))
            .expect("a caller")
            .expect("a session")
            .sid
            .as_str()
            .to_string();
        let Ok(answered) = blind
            .update_fact(Parameters(UpdateFactArgs {
                clear_fields: Some(vec!["starred".to_string()]),
                sid: Some(sid.clone()),
                ..update_args(&address)
            }))
            .await
        else {
            continue;
        };
        let body = json_of(&answered);
        if body["status"] == "blocked" {
            continue;
        }
        let counted = blind.registry.unstarred_by(&run, "bot:gamma") == 1;
        let left = left_unworked(&body).contains(&"star_teaching".to_string());
        assert!(
            counted || left,
            "read {failing} failed and the unstar was neither counted nor said unchecked: {body}"
        );
        said |= left;
    }
    assert!(said, "no failed read reached the was-starred read");
}
