use super::{EntityId, Fact, FactPatch, FactStatus, MemoryError};

/// Archiving withdraws every key the record carries, even when the patch names none.
pub(crate) fn refuses_patch(
    subject: &EntityId,
    patch: &FactPatch,
    carried: Option<&Fact>,
) -> Option<MemoryError> {
    let archived = carried.filter(|_| patch.status == Some(FactStatus::Archived));
    let withdrawn = archived.into_iter().flat_map(|fact| fact.fields.keys());
    let keys = patch.fields.keys().chain(&patch.clear_fields);
    crate::voucher::refuses_engine_only_write(subject)
        .or_else(|| super::refuses_role_fields(subject, keys.chain(withdrawn)))
}
