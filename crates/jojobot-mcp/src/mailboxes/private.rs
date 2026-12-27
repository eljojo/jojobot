//! **A person's mail is read by no bot.** It is left by a bot and read by the person alone, on
//! their own page, so each verb that could hand its text to a bot asks here first.

use super::*;

/// **The refusal for a message in a person's box.** It names the message the
/// caller gave and nothing about it: not the box, not the sender, not the
/// subject, not whether it exists as mail.
pub(crate) fn private_box(id: &MessageId) -> Answer {
    let how_to_proceed: WayForward = format!(
        "Nothing was delivered and nothing moved. Message '{id}' is not one any bot reads. \
         Mail written to a person is read by that person alone, on a surface that is not this \
         one, and no verb here opens it, in any state. To reach that person, post_message to \
         their handle."
    )
    .into();

    crate::answer::refuse(
        "PrivateBox",
        how_to_proceed,
        Some(serde_json::json!(id.as_str())),
        serde_json::json!({}),
    )
}
