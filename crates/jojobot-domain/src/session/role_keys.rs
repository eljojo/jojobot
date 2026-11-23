//! **The previous shape of a role's lease, and the role object's first write.**
//!
//! Before a role was its own object, the holder and the claim moment lived on
//! the bot as `role/<role>/holder` and `role/<role>/claimed_at`. Nothing reads
//! those keys as a lease: the role object answers for every lease. This is the
//! only module that names the old keys.

use crate::log::claims::Writes;
use crate::memory::{EntityId, Guarded, MemoryError, NewEntity, guard};

/// **The field key a bot once held a role's claimant under**, on the bot
/// entity's own fields. Only the old shape names it.
pub fn role_holder_key(role: &str) -> String {
    format!("role/{role}/holder")
}

/// **The field key a bot once held a role's last claim moment under**,
/// alongside [`role_holder_key`].
pub fn role_claimed_at_key(role: &str) -> String {
    format!("role/{role}/claimed_at")
}

/// **What the claim record of a role says about itself**, so a role claimed
/// before it was an object has somewhere to move to, and so the record the move
/// leaves empty can be told from a record somebody wrote.
pub fn role_claim_content(role: &str) -> String {
    format!("claimed the {role} role")
}

/// **Make the role object, as a child of the bot, the first time it is
/// written.** The creation is jojobot's own, so a near miss against another
/// seat, such as `dev` beside `dev2`, is not a question for a caller: the token
/// the guard minted for it is the answer.
pub async fn ensure_role_object(
    writes: &Writes,
    bot: &EntityId,
    object: &EntityId,
    role: &str,
) -> Result<(), MemoryError> {
    let new = NewEntity {
        parent: Some(bot.clone()),
        ..NewEntity::new(object.clone(), role, "jojobot")
    };
    match writes.add_entity(new.clone()).await? {
        Guarded::Written(_) => Ok(()),
        Guarded::Blocked {
            attempted,
            candidates,
        } => {
            let token = guard::override_token(&attempted, &candidates);
            match writes
                .add_entity(NewEntity {
                    override_token: Some(token),
                    // A resemblance of the name alone takes a reason (rule 498):
                    // a role is named for what it does, never for a bot.
                    override_reason: Some("a role object is named for the work it holds".into()),
                    ..new
                })
                .await?
            {
                Guarded::Written(_) => Ok(()),
                Guarded::Blocked { .. } => Err(MemoryError::InvalidFact(format!(
                    "the role object {object} could not be made"
                ))),
            }
        }
    }
}
