//! **Finishing a thing while a need is unmet is a norm, and no norm is a dead end**
//! (rules 472 and 769).
//!
//! The refusal names the way through: the same call carrying the token the refusal
//! minted and a written reason lands the claim. The token answers for the thing and
//! the needs as they stand ([`jojobot_domain::memory::done_gate::unmet_needs_token`]),
//! and the reason is kept on the claim under [`NEEDS_OVERRIDDEN`] so a reader of the
//! claim can see why.
//!
//! The refusal itself is the store's. This module only checks what a caller sent and
//! asks the store again with the written reason, so a call that carries no override
//! is one store call as before.

use crate::Answer;
use jojobot_domain::memory::done_gate::{Override, unmet_needs_token};
use jojobot_domain::memory::{EntityId, MemoryError};
use rmcp::ErrorData as McpError;

use super::declined::{TokenSlot, blocked_body, memory_declined};

/// **The label a landed override leaves on its claim**: what was lifted and the
/// reason, in words. The spelling is stored on claims already written.
pub(crate) const NEEDS_OVERRIDDEN: &str = "must_overridden";

/// **What lifts this refusal**, when the call sent a token and a reason that counts,
/// and the token answers for the unmet needs the store refused: the override the
/// store judges, and the label the claim keeps. The store matches the token again,
/// so a token for other needs lifts nothing.
pub(super) fn lifting(
    token: Option<&str>,
    reason: Option<&str>,
    refused: &MemoryError,
) -> Option<(Override, String)> {
    let MemoryError::UnmetNeeds { subject, needs } = refused else {
        return None;
    };
    let reason = jojobot_domain::memory::guard::kept_override_reason(token, reason)?;
    let token = token?;
    (unmet_needs_token(subject, needs) == token).then(|| {
        (
            Override {
                token: token.to_string(),
                reason: reason.to_string(),
            },
            format!("needs: {reason}"),
        )
    })
}

/// **The answer to a refused write**: an unmet-needs refusal names the way through
/// (the token and the reason it takes); any other refusal is answered as it always
/// was. Only a verb that can build a [`TokenSlot`] reaches this, so no verb promises
/// an override it does not take.
pub(crate) fn declined_or_lifted(
    verb: &'static str,
    refused: MemoryError,
    slot: &TokenSlot,
) -> Result<Answer, McpError> {
    let MemoryError::UnmetNeeds {
        ref subject,
        ref needs,
    } = refused
    else {
        return memory_declined(verb, refused);
    };
    let token = unmet_needs_token(subject, needs);
    let how_to = if slot.reason_owed() {
        format!(
            "Nothing was written. The override_token was not enough: finishing this takes a \
             reason. Re-call {verb} with override_token: \"{token}\" and override_reason: \
             \"<why it is done with these needs open>\"."
        )
    } else {
        format!(
            "Nothing was written: {refused}. To finish it anyway, re-call {verb} with \
             override_token: \"{token}\" and override_reason: \"<why it is done with these \
             needs open>\"; the claim then keeps the reason under `{NEEDS_OVERRIDDEN}`. That \
             token belongs to THIS thing and THESE needs: it lifts no other refusal."
        )
    };
    Ok(blocked_body(
        super::declined::memory_refusal_code(&refused),
        &EntityId(String::new()),
        &[],
        how_to,
    ))
}

#[cfg(test)]
mod tests {
    /// **The label is stored on claims already written**, so its spelling is pinned
    /// here by the literal: a rename of the constant would orphan them.
    #[test]
    fn the_label_a_landed_override_leaves_keeps_its_stored_spelling() {
        assert_eq!(super::NEEDS_OVERRIDDEN, "must_overridden");
    }
}
