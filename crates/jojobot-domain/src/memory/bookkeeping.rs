use super::{EntityId, Fact, FactPatch, FactStatus, MemoryError};

pub(crate) fn refuses_capture<'a>(
    subject: &EntityId,
    keys: impl IntoIterator<Item = &'a String>,
) -> Option<MemoryError> {
    crate::voucher::refuses_engine_only_write(subject)
        .or_else(|| super::refuses_role_fields(subject, keys))
}

/// Archiving withdraws every key the record carries, even when the patch names none.
pub(crate) fn refuses_patch(
    subject: &EntityId,
    patch: &FactPatch,
    carried: Option<&Fact>,
) -> Option<MemoryError> {
    refuses_capture(
        subject,
        patch.fields.keys().chain(&patch.clear_fields).chain(
            carried
                .into_iter()
                .flat_map(|fact| fact.fields.keys())
                .filter(|_| patch.status == Some(FactStatus::Archived)),
        ),
    )
}
