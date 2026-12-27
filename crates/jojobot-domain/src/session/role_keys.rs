//! **The previous shape of a role's lease, and the role object's first write.**
//!
//! Before a role was its own object, the holder and the claim moment lived on
//! the bot as `role/<role>/holder` and `role/<role>/claimed_at`. Nothing reads
//! those keys as a lease: the role object answers for every lease. This is the
//! only module that names the old keys.

/// **What the claim record of a role says about itself**, so a role claimed
/// before it was an object has somewhere to move to, and so the record the move
/// leaves empty can be told from a record somebody wrote.
pub fn role_claim_content(role: &str) -> String {
    format!("claimed the {role} role")
}
