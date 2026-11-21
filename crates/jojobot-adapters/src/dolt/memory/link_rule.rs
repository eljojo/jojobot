//! The link decision of rule 646 in the Dolt store: the write's check of the references and
//! the lowering of the handles it names.

use super::*;

impl DoltMemory {
    pub(super) async fn references_checked(
        &self,
        tx: &mut Transaction<'_, MySql>,
        fields: &std::collections::BTreeMap<String, String>,
    ) -> Result<Vec<EntityId>, MemoryError> {
        let declared = Self::types_in(tx).await?;
        for (name, refusal) in jojobot_domain::memory::lone_reference_names(fields, &declared) {
            if self.resolve_by_badge(tx, name).await?.is_none() {
                return Err(refusal);
            }
        }
        Ok(referenced_by(fields))
    }

    /// **Every handle a field value names, lowered from whatever the caller
    /// wrote to the permanent id the store keeps**, behind the mark that tells a
    /// stored id from a word. The mark is the decision that the item is a link,
    /// taken here once and whatever the key (rule 646). Each item was already
    /// checked to exist by the caller of this function, so `resolve` cannot miss
    /// on one; loose items beside them are kept as written.
    pub(super) async fn lower_marked_fields(
        &self,
        tx: &mut Transaction<'_, MySql>,
        fields: &mut std::collections::BTreeMap<String, String>,
    ) -> Result<(), MemoryError> {
        let declared = Self::types_in(tx).await?;
        let kinds = self.own_kinds_in(tx).await?;
        for (key, value) in fields.clone() {
            // A key a type declares a reference also takes a bare id of an existing
            // thing, as a write has always read it; that is read here, once, and
            // the mark it is given is what stays.
            let reference = declared
                .iter()
                .filter_map(|d| d.field(&key))
                .any(|f| f.holds == jojobot_domain::memory::types::ValueType::Reference);
            if !reference && jojobot_domain::memory::at_write::handles_in_value(&value).is_empty() {
                continue;
            }
            let mut lowered = Vec::new();
            let mut changed = false;
            for item in value.split(',').map(str::trim) {
                let id = EntityId(item.to_string());
                if jojobot_domain::memory::validate_subject_in(&kinds, &id).is_err() {
                    if reference && self.resolve_by_badge(tx, item).await?.is_some() {
                        lowered.push(jojobot_domain::memory::marked_stored_handle(item));
                        changed = true;
                    } else {
                        lowered.push(item.to_string());
                    }
                    continue;
                }
                let stored = self.resolve(tx, &id).await?.map_or(id, |(key, _)| key);
                lowered.push(jojobot_domain::memory::marked_stored_handle(
                    stored.as_str(),
                ));
                changed = true;
            }
            if changed {
                fields.insert(key, lowered.join(", "));
            }
        }
        Ok(())
    }
}
