//! **The link decision of rule 646.** Whether a field value links is decided from
//! the value alone, at the write, and stored as the mark on the permanent id; no
//! declaration decides it. The functions one level up (`handles_in_value`,
//! `field_link_targets` and the rest) answer with these.

use super::*;

/// **The handles one field value names**, whatever its key: the value itself
/// when it is, whole, a handle, or each item of a comma-joined list that is a
/// handle (decision log 355, 374, 646). Loose items beside them stay text, and
/// a handle inside a longer string is prose.
///
/// **The write guard asks whether these handles exist.** The write stores the
/// link decision as marked permanent ids. Later readers use the resulting
/// field-link metadata, never this parser on served text: an unmarked handle
/// spelling may be an older decision to leave text unlinked. A type declared
/// afterwards neither makes nor removes a link.
pub fn handles_in_value(kinds: &kinds::KindSet, value: &str) -> Vec<EntityId> {
    let whole = EntityId(value.trim().to_string());
    if validate_subject_in(kinds, &whole).is_ok() {
        return vec![whole];
    }
    value
        .split(',')
        .map(|item| EntityId(item.trim().to_string()))
        .filter(|id| validate_subject_in(kinds, id).is_ok())
        .collect()
}

/// **How a handle in a field value is stored**: the permanent id the thing
/// wears, behind the mark a stored mention wears.
///
/// A value says nothing about what it holds, so a stored id could not be told
/// from a word that happens to spell one. The mark can: no handle starts with
/// it. Every handle a field value names is stored so, under every key; the mark
/// is the whole of the decision that the item is a link.
pub fn marked_stored_handle(id: &str) -> String {
    format!("{}{id}", mention::MARK)
}

/// **The id behind a stored handle**, when the item wears the mark.
pub fn stored_handle_id(item: &str) -> Option<&str> {
    item.trim().strip_prefix(mention::MARK)
}

/// **The things one stored field write points at**, by the permanent id each
/// item that wears the mark is stored as — the rows the link table holds for it.
///
/// The mark was put on at the write and is the only thing read here: no
/// declaration, now or then, decides it. Ordered and deduplicated, so the same
/// write always gives the same rows.
pub fn field_link_targets(value: &str) -> Vec<String> {
    let mut targets: Vec<String> = value
        .split(',')
        .filter_map(stored_handle_id)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect();
    targets.sort();
    targets.dedup();
    targets
}

/// **The value of one stored field write with every link to `from` pointing at
/// `to` instead**, or `None` when the value links to no such thing.
///
/// A fold uses it: a field naming the folded side is a link (rule 374), and it
/// must name the survivor afterwards. An item keeps its own spelling, so loose
/// text beside a link is left as it was written.
/// **A list that already held `to` loses the repointed item**, so it never
/// names the same thing twice; the remaining items keep their order.
pub fn repoint_field_value(value: &str, from: &str, to: &str) -> Option<String> {
    if !field_link_targets(value).iter().any(|id| id == from) {
        return None;
    }
    let repointed: Vec<(Option<String>, String)> = value
        .split(',')
        .map(|item| {
            let item = item.trim().to_string();
            match stored_handle_id(&item) {
                Some(id) if id == from => (Some(to.to_string()), marked_stored_handle(to)),
                Some(id) => (Some(id.to_string()), item),
                None => (None, item),
            }
        })
        .collect();
    // Loose text is never merged with other loose text; only links name a thing.
    let mut seen: Vec<&str> = Vec::new();
    let mut kept: Vec<&str> = Vec::new();
    for (id, item) in &repointed {
        if let Some(id) = id {
            if seen.contains(&id.as_str()) {
                continue;
            }
            seen.push(id);
        }
        kept.push(item);
    }
    Some(kept.join(", "))
}

/// **The value of one stored field write with every link in it served as the
/// thing it became**, or `None` when no link in it names a folded thing.
///
/// Each link is followed to the end of the merges by the one thing walk, so a
/// survivor folded in its turn is followed, and a loop among the merges is the
/// walk's [`claim_walk::MergeLoop`] and not an answer. The value is rewritten by
/// the rule [`repoint_field_value`] gives a merge: an item keeps its own
/// spelling and a list never names the same thing twice. `survivor_of` is asked
/// for the survivor of one thing and answers `None` when nothing folded it.
pub fn forward_field_value<E: From<claim_walk::MergeLoop>>(
    value: &str,
    mut survivor_of: impl FnMut(&EntityId) -> Result<Option<EntityId>, E>,
) -> Result<Option<String>, E> {
    let mut forwarded = value.to_string();
    let mut changed = false;
    for target in field_link_targets(value) {
        let end = claim_walk::follow_thing(EntityId(target.clone()), &mut survivor_of)?;
        if end.as_str() == target {
            continue;
        }
        if let Some(now) = repoint_field_value(&forwarded, &target, end.as_str()) {
            forwarded = now;
            changed = true;
        }
    }
    Ok(changed.then_some(forwarded))
}
