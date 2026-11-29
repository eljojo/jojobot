//! **A `must` is a norm, and no norm is a dead end** (rule 472).
//!
//! A type's `must` turns away a claim whose fields do not meet it. The refusal
//! names the way through: the same call carrying the token the refusal minted
//! and a written reason lands the claim. **The token answers for the rule of
//! the type whose refusal minted it**, and a claim that fails two rules is
//! refused for them one at a time: the refusal that follows the first lifting
//! carries the second rule's token, and that token lifts the first rule too. The token is minted and checked the
//! way the other refusals' tokens are (`guard::override_token`), and the
//! reason is kept on the claim under [`MUST_OVERRIDDEN`] so a reader of the
//! claim, and the review of the thing it landed on, can see why.
//!
//! The rule itself is judged by the store (see `memory::must`). This module
//! only checks what a caller sent and asks the store again with the written
//! reason, so a call that carries no override is one store call as before.

use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::memory::{
    EntityId, Fact, FactAddress, FactPatch, Guarded, MemoryError, NewFact, must,
};
use rmcp::ErrorData as McpError;
use rmcp::model::CallToolResult;

use super::declined::{TokenSlot, blocked_body, memory_declined};

/// **The label a landed override leaves on its claim**: the type whose rule was
/// lifted and the reason, in words.
pub(crate) const MUST_OVERRIDDEN: &str = "must_overridden";

/// **What lifts this refusal**, when the call sent a token and a reason that
/// counts, and the token answers for a rule a type declares: the override the
/// store judges, and the label the claim keeps. The token is matched against the
/// types here only to name the type; **the store matches it again against the
/// rules the claim fails**, so a token for a rule the claim meets lifts nothing.
async fn lifting(
    reads: &Reads,
    token: Option<&str>,
    reason: Option<&str>,
    refused: &MemoryError,
) -> Option<(must::Override, String)> {
    if let MemoryError::UnmetNeeds { subject, needs } = refused {
        let reason = jojobot_domain::memory::guard::kept_override_reason(token, reason)?;
        let token = token?;
        return (jojobot_domain::memory::done_gate::unmet_needs_token(subject, needs) == token)
            .then(|| {
                (
                    must::Override {
                        token: token.to_string(),
                        reason: reason.to_string(),
                    },
                    format!("needs: {reason}"),
                )
            });
    }
    let MemoryError::BreaksMust { subject, .. } = refused else {
        return None;
    };
    let reason = jojobot_domain::memory::guard::kept_override_reason(token, reason)?;
    let token = token?;
    let declared = reads.declared_types().await.ok()?;
    let name = declared.iter().find_map(|declaration| {
        let rule = declaration.must.as_deref()?;
        (must::override_token(subject, &declaration.name, rule) == token)
            .then(|| declaration.name.clone())
    })?;
    Some((
        must::Override {
            token: token.to_string(),
            reason: reason.to_string(),
        },
        format!("{name}: {reason}"),
    ))
}

/// **`capture`, asking again with the token and the written reason when the first
/// answer is a `must` refusal the call's token answers for.**
pub(crate) async fn capture_lifting(
    writes: &Writes,
    reads: &Reads,
    new: NewFact,
    token: Option<&str>,
    reason: Option<&str>,
) -> Result<Guarded<Fact>, MemoryError> {
    capture_deciding(reads, new, token, reason, |fact| writes.capture(fact)).await
}

/// Check the same override without committing the candidate claim.
pub(crate) async fn check_capture_lifting(
    writes: &Writes,
    reads: &Reads,
    new: NewFact,
    token: Option<&str>,
    reason: Option<&str>,
) -> Result<Guarded<()>, MemoryError> {
    capture_deciding(reads, new, token, reason, |fact| writes.check_capture(fact)).await
}

async fn capture_deciding<T, F, Fut>(
    reads: &Reads,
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
    let Some((insisting, label)) = lifting(reads, token, reason, refused).await else {
        return first;
    };
    let mut again = new;
    again.must_override = Some(insisting);
    again.fields.insert(MUST_OVERRIDDEN.to_string(), label);
    decide(again).await
}

/// **`capture_many`, asking again with the token and the written reason** when the first
/// answer is a `must` refusal the call's token answers for, as [`capture_lifting`] does
/// for one claim: the one place that decides a lift. The override rides on every entry
/// of the group, and the store matches the token against the rules each entry fails, so
/// an entry that meets its rules is lifted of nothing. **Only an entry the override
/// lifted keeps the label**: each is judged with the override attached, by the domain's own
/// judge over its own fields, which is how a store matches the token against the rules
/// that entry fails, and its verdict names what was lifted. A reader of a claim is told of
/// an override only when it lifted something.
pub(crate) async fn capture_many_lifting(
    writes: &Writes,
    reads: &Reads,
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
    let Some((insisting, label)) = lifting(reads, token, reason, refused).await else {
        return first;
    };
    let declared = reads.declared_types().await.unwrap_or_default();
    let again = facts
        .into_iter()
        .map(|mut fact| {
            fact.must_override = Some(insisting.clone());
            if lifted(&declared, &fact, &insisting) {
                fact.fields
                    .insert(MUST_OVERRIDDEN.to_string(), label.clone());
            }
            fact
        })
        .collect();
    writes.capture_many(again, continuation_of).await
}

/// **Whether the override lifted something for a claim**, by the judge the stores use and as
/// they judge a claim being made: on its own fields, with the override it carries. A claim
/// that meets every rule is lifted of nothing, and so is one the token does not answer for.
fn lifted(
    declared: &[jojobot_domain::memory::types::DeclaredType],
    fact: &NewFact,
    insisting: &must::Override,
) -> bool {
    let named: Vec<String> = fact.fields.keys().cloned().collect();
    matches!(
        must::guard_must(
            declared,
            fact.subject.as_str(),
            None,
            &fact.fields,
            &named,
            Some(insisting),
            fact.must_day.unwrap_or(fact.recorded_at),
        ),
        Ok(verdict) if !verdict.overridden.is_empty()
    )
}

/// **`update_fact`, asking again with the token and the written reason**, as
/// [`capture_lifting`].
///
pub(crate) async fn update_fact_lifting(
    writes: &Writes,
    reads: &Reads,
    address: &FactAddress,
    patch: FactPatch,
    caller: &EntityId,
    token: Option<&str>,
    reason: Option<&str>,
) -> Result<Guarded<Fact>, MemoryError> {
    let write = |patch: FactPatch| writes.update_fact(address, patch, caller);
    let first = write(patch.clone()).await;
    let Err(refused) = &first else {
        return first;
    };
    let Some((insisting, label)) = lifting(reads, token, reason, refused).await else {
        return first;
    };
    let mut again = patch;
    again.must_override = Some(insisting);
    again.fields.insert(MUST_OVERRIDDEN.to_string(), label);
    write(again).await
}

/// **The answer to a refused write**: a `must` refusal names the way through
/// (the token and the reason it takes); any other refusal is answered as it
/// always was. Only a verb that can build a [`TokenSlot`] reaches this, so no
/// verb promises an override it does not take.
// TEMPORARY(9.3.6) `q-936-answer-path` off the composer, capture/update_fact.
pub(crate) fn declined_or_lifted(
    verb: &'static str,
    refused: MemoryError,
    slot: &TokenSlot,
) -> Result<CallToolResult, McpError> {
    if let MemoryError::UnmetNeeds {
        ref subject,
        ref needs,
    } = refused
    {
        let token = jojobot_domain::memory::done_gate::unmet_needs_token(subject, needs);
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
                 needs open>\"; the claim then keeps the reason under `{MUST_OVERRIDDEN}`. That \
                 token belongs to THIS thing and THESE needs: it lifts no other refusal."
            )
        };
        return Ok(blocked_body(
            super::declined::memory_refusal_code(&refused),
            &EntityId(String::new()),
            &[],
            how_to,
        ));
    }
    let MemoryError::BreaksMust {
        ref subject,
        ref name,
        ref rule,
        ref missing,
        ref unmet,
        ..
    } = refused
    else {
        return memory_declined(verb, refused);
    };
    let token = must::override_token(subject, name, rule);
    let send = super::declined::must_send(rule, missing, unmet);
    let how_to = if slot.reason_owed() {
        format!(
            "Nothing was written. The override_token was not enough: lifting this takes a \
             reason. Re-call {verb} with override_token: \"{token}\" and override_reason: \
             \"<why this claim should land without it>\"."
        )
    } else {
        format!(
            "Nothing was written: {refused}. The type '{name}' declares this rule for its \
             claims, so sending this call again will not change the answer. Send {verb} again \
             with {send} in `fields` (or in `sets`, to set it on the thing too): the \
             rule `{rule}` reads the claim's own fields, and a blank value does not count. If \
             the claim should land without it, re-call {verb} with override_token: \"{token}\" \
             and override_reason: \"<why>\"; the claim then keeps the reason under \
             `{MUST_OVERRIDDEN}` and the override is written to the server's log. That token \
             belongs to THIS refusal: it lifts this rule and the rules an earlier refusal of \
             this claim named, and no other."
        )
    };
    Ok(blocked_body(
        super::declined::memory_refusal_code(&refused),
        &EntityId(String::new()),
        &[],
        how_to,
    ))
}
