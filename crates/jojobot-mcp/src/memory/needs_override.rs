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
use jojobot_domain::log::claims::{Companions, WithCompanions, Writes};
use jojobot_domain::memory::done_gate::{Override, unmet_needs_token};
use jojobot_domain::memory::{
    EntityId, Fact, FactAddress, FactPatch, Guarded, MemoryError, NewFact,
};
use rmcp::ErrorData as McpError;

use super::declined::{TokenSlot, blocked_body, memory_declined};

/// **The label a landed override leaves on its claim**: what was lifted and the
/// reason, in words. The spelling is stored on claims already written.
pub(crate) const NEEDS_OVERRIDDEN: &str = "must_overridden";

/// **What lifts this refusal**, when the call sent a token and a reason that counts,
/// and the token answers for the unmet needs the store refused: the override the
/// store judges, and the label the claim keeps. The store matches the token again,
/// so a token for other needs lifts nothing.
fn lifting(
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

/// **`capture` with its companions, asking again with the token and the written
/// reason** when the first answer is an unmet-needs refusal the call's token answers
/// for. The companions commit in the claim's append.
pub(crate) async fn capture_with_companions_lifting(
    writes: &Writes,
    new: NewFact,
    companions: Companions,
    token: Option<&str>,
    reason: Option<&str>,
) -> Result<Guarded<WithCompanions<Fact>>, MemoryError> {
    capture_deciding(new, token, reason, |fact| {
        writes.capture_with_companions(fact, companions.clone())
    })
    .await
}

/// Check the same override without committing the candidate claim.
pub(crate) async fn check_capture_lifting(
    writes: &Writes,
    new: NewFact,
    token: Option<&str>,
    reason: Option<&str>,
) -> Result<Guarded<()>, MemoryError> {
    capture_deciding(new, token, reason, |fact| writes.check_capture(fact)).await
}

async fn capture_deciding<T, F, Fut>(
    new: NewFact,
    token: Option<&str>,
    reason: Option<&str>,
    decide: F,
) -> Result<Guarded<T>, MemoryError>
where
    F: Fn(NewFact) -> Fut,
    Fut: std::future::Future<Output = Result<Guarded<T>, MemoryError>>,
{
    let first = decide(new.clone()).await;
    let Err(refused) = &first else {
        return first;
    };
    let Some((insisting, label)) = lifting(token, reason, refused) else {
        return first;
    };
    let mut again = new;
    again.needs_override = Some(insisting);
    again.fields.insert(NEEDS_OVERRIDDEN.to_string(), label);
    decide(again).await
}

/// **`capture_many`, asking again with the token and the written reason** when the first
/// answer is an unmet-needs refusal the call's token answers for, as [`capture_with_companions_lifting`]
/// does for one claim. The override rides on every entry of the group, and the store
/// matches the token against the refusal each entry earns.
pub(crate) async fn capture_many_lifting(
    writes: &Writes,
    facts: Vec<NewFact>,
    continuation_of: std::collections::BTreeMap<usize, usize>,
    token: Option<&str>,
    reason: Option<&str>,
) -> Result<Guarded<Vec<Fact>>, MemoryError> {
    let first = writes
        .capture_many(facts.clone(), continuation_of.clone())
        .await;
    let Err(refused) = &first else {
        return first;
    };
    let Some((insisting, _)) = lifting(token, reason, refused) else {
        return first;
    };
    let again = facts
        .into_iter()
        .map(|mut fact| {
            fact.needs_override = Some(insisting.clone());
            fact
        })
        .collect();
    writes.capture_many(again, continuation_of).await
}

/// **`update_fact`, asking again with the token and the written reason**, as
/// [`capture_with_companions_lifting`].
pub(crate) async fn update_fact_lifting(
    writes: &Writes,
    address: &FactAddress,
    patch: FactPatch,
    caller: &EntityId,
    companions: Companions,
    token: Option<&str>,
    reason: Option<&str>,
) -> Result<Guarded<WithCompanions<Fact>>, MemoryError> {
    let write = |patch: FactPatch| {
        writes.update_fact_with_companions(address, patch, caller, companions.clone())
    };
    let first = write(patch.clone()).await;
    let Err(refused) = &first else {
        return first;
    };
    let Some((insisting, label)) = lifting(token, reason, refused) else {
        return first;
    };
    let mut again = patch;
    again.needs_override = Some(insisting);
    again.fields.insert(NEEDS_OVERRIDDEN.to_string(), label);
    write(again).await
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
