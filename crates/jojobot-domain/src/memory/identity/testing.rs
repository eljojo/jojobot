//! What only the cases call.

use super::*;

/// **Resolve a handle that may be stale.** A direct match wins; failing that,
/// the handle's own rename history is checked, and the entity now wearing
/// that badge is returned. `None` means nothing — not now, not ever —
/// answered to this handle, which is what tells a genuinely unknown handle
/// apart from one that moved.
pub fn resolve_handle<'a>(
    id: &EntityId,
    known: &'a [Entity],
    former: &[FormerHandle],
) -> Option<&'a Entity> {
    numbered::testing::resolve_through(id, known, former)
}
