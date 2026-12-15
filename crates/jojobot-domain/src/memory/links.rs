//! **What a record's fields point at.** The one definition of which handles a
//! field value names, which of them the store draws a link row for, how a link is
//! repointed when a thing is merged, and the order of the holders in a list of who
//! points at a name. A reader that holds records by what they name, a store that
//! draws rows and the fold that patches its lists all ask here.

use super::*;

pub mod at_write;
pub use at_write::{
    field_link_targets, fields_name_target, forward_field_value, handles_in_value,
    marked_stored_handle, names_in_fields, referenced_by, repoint_field_value, stored_handle_id,
};
#[cfg(test)]
mod claim_order_tests;
#[cfg(test)]
mod link_rule_tests;

/// Resolve only marked items from the value owner's stored fields. A grouped
/// reader can decline an unplaced id and leave that document to the full read.
pub fn marked_field_links(
    stored: &BTreeMap<String, String>,
    mut handle: impl FnMut(&str) -> Option<EntityId>,
) -> Option<BTreeMap<String, Vec<EntityId>>> {
    let mut links = BTreeMap::new();
    for (key, value) in stored {
        if reserved_key(key) {
            continue;
        }
        let mut named = Vec::new();
        for item in value.split(',') {
            if let Some(id) = stored_handle_id(item) {
                let target = handle(id)?;
                if !named.contains(&target) {
                    named.push(target);
                }
            }
        }
        if !named.is_empty() {
            links.insert(key.clone(), named);
        }
    }
    Some(links)
}

fn bare_reference_name(key: &str, item: &str, points_at: Option<&types::Kinds>) -> MemoryError {
    let kind = points_at.map_or("kind", |kinds| kinds.first_token());
    MemoryError::InvalidFact(format!(
        "'{key}' holds a reference, but '{item}' is a bare name. \
         Write the full handle '{kind}:{item}'."
    ))
}

/// A lone name under a reference key must be the badge of an existing thing.
/// Its alphabet alone does not make it a link.
pub fn lone_reference_names<'a>(
    fields: &'a BTreeMap<String, String>,
    declared: &[types::DeclaredType],
) -> Vec<(&'a str, MemoryError)> {
    fields
        .iter()
        .filter_map(|(key, value)| {
            let item = value.trim();
            if !slug_shaped(item) {
                return None;
            }
            let field = declared
                .iter()
                .filter_map(|d| d.field(key))
                .find(|f| f.holds == types::ValueType::Reference)?;
            Some((
                item,
                bare_reference_name(key, item, field.points_at.as_ref()),
            ))
        })
        .collect()
}

/// **Every reference-typed key on a fields map, with the items its value
/// holds, kept apart by key** — what [`referenced_by`] flattens for the
/// existence check, an adapter needs back in shape to resolve each item and
/// put the key back together.
///
/// Same key-matching as [`referenced_by`]: a key any declaration calls a
/// reference counts. **Unlike `referenced_by`, an item is kept whichever
/// shape it holds** — never filtered to what looks like a well-formed
/// handle. A caller lowering a value writes handles and a caller composing
/// one reads permanent ids, and neither shape passes a filter built for the
/// other: an id has no `kind:` prefix to find, and filtering it out would
/// silently compose an empty value rather than the id an adapter's own
/// resolver already knows what to do with. Malformed input is exactly what
/// that resolver's own fallback — leave it as written — exists to answer.
pub fn reference_field_values(
    fields: &BTreeMap<String, String>,
    declared: &[types::DeclaredType],
) -> Vec<(String, Vec<String>)> {
    fields
        .iter()
        .filter_map(|(key, value)| {
            let field = declared
                .iter()
                .filter_map(|d| d.field(key))
                .find(|f| f.holds == types::ValueType::Reference)?;
            let items: Vec<String> = field
                .items(value)
                .into_iter()
                .map(|item| item.trim().to_string())
                .collect();
            Some((key.clone(), items))
        })
        .collect()
}

/// **The order of the holders in a list of who points at a name, stated once.**
/// Holders come in ascending order of the key their records are filed under as
/// they are served: a thing folded into another is served as the survivor, so its
/// records stand at the survivor's key. Within a holder the records keep the order
/// the holder serves them in. Every store answers `referring_to` in this order and
/// the fold patches its lists by it, so an answer from memory and one after a
/// restart read the same.
pub fn referring_holder_order(a: &str, b: &str) -> std::cmp::Ordering {
    a.cmp(b)
}

/// **The order a thing's claims are listed in, stated once.** By the number in
/// each claim's label, so `f2` comes before `f10`; a label with no number follows
/// by its text. A claim a merge moved sits among the survivor's own by the label
/// the merge gave it, and not by when it was made.
pub fn claims_in_label_order(facts: &mut [super::Fact]) {
    facts.sort_by(|a, b| claim_label_order(a.id.as_str(), b.id.as_str()));
}

/// The order of two claim labels: by number, then by text.
pub fn claim_label_order(a: &str, b: &str) -> std::cmp::Ordering {
    // One leading `f` is part of a label's form; `ff3` holds no number.
    let number =
        |label: &str| super::numbered::whole_number(label.strip_prefix('f').unwrap_or(label));
    (number(a).is_none(), number(a), a).cmp(&(number(b).is_none(), number(b), b))
}

/// The names in a record's stored field-link metadata.
#[cfg(any(test, feature = "testing"))]
pub fn names_in_fact(fact: &Fact) -> Vec<String> {
    fact.field_links
        .values()
        .flatten()
        .map(|id| id.to_string())
        .collect()
}
