//! **The mailbox context's refusals.**
//!
//! Five shapes wearing one envelope, because the way out of each differs: a
//! name that resembles a box, an id that names nothing at all, something
//! jojobot cannot read as a message — that one needs a person, not a retry —
//! a message that is somebody else's to take delivery of, and a title the
//! record cannot carry. All are successful results whose body says
//! `status: "blocked"`.

use super::*;
use crate::answer::compose::Answer;

/// **Somebody else's message, addressed by id.**
///
/// Mail above or beside the caller stays unreadable, even in the archive.
/// Posting asks its owner without reading it or taking delivery.
pub(crate) fn not_yours(id: &MessageId, theirs: &EntityId, above: bool) -> Answer {
    let theirs = box_name(theirs);
    let relation = if above {
        "above you on the chart"
    } else {
        "outside your own box and the bots below you on the chart"
    };
    let how_to_proceed: WayForward = format!(
        "Nothing was delivered and nothing moved. Message '{id}' is in '{theirs}', which is \
             {relation}. To reach that box, post_message writes into it \
             without reading it, which is the shape of a request — ask its owner for what you \
             need. Your own mail is read_mailbox, which needs no id and no name."
    )
    .into();

    crate::answer::refuse(
        "NotYours",
        how_to_proceed,
        Some(serde_json::json!(id.as_str())),
        serde_json::json!({
            "mailbox": theirs,
        }),
    )
}

/// The blocked envelope of a mail call, with nothing to suggest.
pub(crate) fn mailbox_blocked_body(
    code: &'static str,
    attempted: &str,
    how_to_proceed: impl Into<WayForward>,
) -> Answer {
    crate::answer::refuse(
        code,
        how_to_proceed,
        Some(serde_json::json!(attempted)),
        serde_json::json!({
            "candidates": [],
        }),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::harness::*;
    use crate::mailboxes::testing::*;
    use serde_json::json;

    /// **A caller mistake never leaves this rail through the error channel**
    /// (rule 68). It comes back as a blocked answer carrying what is wrong and
    /// what to do about it.
    ///
    /// Driven through the verbs a caller actually calls. The mapper answering
    /// correctly proves nothing about whether a verb reaches it: two of these
    /// faults are raised inside the store's own write, and the verb has to
    /// route that error into the declined path for any of this to hold.
    #[tokio::test]
    async fn a_malformed_write_is_an_answer_rather_than_an_error() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        crate::mailboxes::testing::ensure_bot(&jojobot, "epsilon").await;
        let sid = as_bot(&jojobot, "epsilon");

        // A body the record cannot carry — refused inside the domain's write.
        let empty_body = jojobot
            .call(
                "post_message",
                json!({"to": "inbox","sid": sid.clone(),"body": "   "}),
            )
            .await
            .expect("a caller mistake is an answer, not a protocol failure");

        // A name that is no name — refused before the box is even looked for,
        // so it is not the resemblance gate answering.
        let bad_name = jojobot
            .call(
                "post_message",
                json!({"to": "In Box!","sid": sid.clone(),"body": "the shipment landed"}),
            )
            .await
            .expect("a caller mistake is an answer, not a protocol failure");

        // An id that is no id.
        let bad_id = jojobot
            .call(
                "mark_processed",
                json!({"message_id": "not an id!","sid": as_bot(&jojobot, "inbox")}),
            )
            .await
            .expect("a caller mistake is an answer, not a protocol failure");

        // **What each answer must carry is the validator's own sentence**, so
        // the caller learns which fault it is and what the rule is. Read from
        // the validator rather than written out here: pinning the relation
        // leaves the wording free to improve, and it is also what tells these
        // answers apart from the resemblance gate's, which would satisfy a
        // bare `wrote: false` just as well.
        let said = |e: MemoryError| e.to_string();
        for (what, result, expected) in [
            (
                "an empty body",
                &empty_body,
                said(mailbox::validate_body("   ").expect_err("an empty body is refused")),
            ),
            (
                // **The addressee is a bot handle now, so the handle grammar
                // is what refuses it.** A name that is no handle must not read
                // as a colleague nobody has heard of.
                "a malformed addressee",
                &bad_name,
                jojobot_domain::memory::validate_subject_in(
                    &jojobot_domain::memory::kinds::KindSet::shipped(),
                    &EntityId("bot:In Box!".into()),
                )
                .expect_err("a handle with a space and a bang is refused")
                .to_string(),
            ),
            (
                "a malformed message id",
                &bad_id,
                said(
                    mailbox::validate_message_id(&MessageId("not an id!".into()))
                        .expect_err("an id with a space is refused"),
                ),
            ),
        ] {
            let body = blocked(result);
            assert_eq!(body["wrote"], false, "{what} wrote something: {body}");
            let advice = body["how_to_proceed"].as_str().expect("advice");
            assert!(
                advice.contains(&expected),
                "{what} came back without the reason it was refused for.\n  wanted: \
                 {expected}\n  got: {advice}"
            );
        }
    }
}
