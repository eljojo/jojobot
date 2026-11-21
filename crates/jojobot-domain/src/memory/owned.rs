//! **What the binary supplies, and what it owns** (rule 234).
//!
//! A capability ships data by DECLARING it here — a value and where it goes —
//! and by doing nothing else. No table, no column, no verb, no change to how
//! that capability reads or writes. **A feature must not know that shipped data
//! exists**, so nothing above the layer that answers reads has a word for it.
//!
//! # The software's half is not stored
//!
//! A [`Provision`] lives in the build. A read resolves it into the answer and a
//! write is kept from storing it back, and the store holds only what the
//! operator wrote.
//!
//! **That is what makes upgrading free and reclaiming unnecessary.** A later
//! build improves the value and every instance reads the new one; a build that
//! stops supplying one stops supplying it, and the operator's half was never
//! touched. Nothing marks it, because nothing of it is there to mark.
//!
//! # …except where the store has to enforce it
//!
//! **A kind is the exception, and the reason is enforcement rather than
//! storage.** The store refuses a write that would drop a thing below its
//! kind's required keys, and it decides that by reading the declarations it
//! holds. A kind whose keys lived only in the binary is a floor the store
//! cannot stand on.
//!
//! So a kind is **materialized**: written into the store, marked with an
//! [`Origin`] of [`Shipped`](Origin::Shipped), and **reconciled rather than
//! upserted** — what the store holds as the software's and this build no longer
//! ships is taken back by [`reclaimed`]. **The mark is read, never listed**
//! (rule 106): nothing here holds the names of the rows to protect.
//!
//! # Reclaiming is not a delete verb
//!
//! Rule 60 says the served surface has no delete. This is not that rule's
//! subject: reclaiming happens at startup, no caller can reach it, and what it
//! removes is a row the software wrote about itself. Nothing the operator said
//! is reachable from here — [`reclaimed`] never names a row a caller owns, and
//! the store refuses to remove one even when handed its name.

use super::types::Origin;
use std::collections::BTreeMap;

use super::{Entity, EntityId, MemoryError};

/// **Which owned rows this build no longer ships**, out of what the store
/// holds.
///
/// The general half of the mechanism, and it is general because it knows
/// nothing about what the rows are: a registry hands over what it holds with
/// each row's origin, and the set of names this build ships. What comes back
/// is the names to reclaim.
///
/// **A caller's row is never in the answer**, whatever this build ships. That
/// is the composition property: the owned half and the operator's own half sit
/// in one table, and reconciling one leaves the other exactly as it was.
///
/// **A row this build ships is never in the answer either**, so a set that
/// grew is written by the declarations and a set that shrank is closed by
/// this.
pub fn reclaimed<'a, H, S>(held: H, ships: S) -> Vec<String>
where
    H: IntoIterator<Item = (&'a str, Origin)>,
    S: IntoIterator<Item = &'a str>,
{
    let ships: Vec<&str> = ships.into_iter().collect();
    held.into_iter()
        .filter(|(_, origin)| *origin == Origin::Shipped)
        .map(|(name, _)| name)
        .filter(|name| !ships.contains(name))
        .map(str::to_string)
        .collect()
}

/// **What a provision puts into the store's answers.**
///
/// Two shapes, and the difference is whether the store holds a row at all. A
/// capability names one; nothing here branches on which capability it is (rule
/// 106).
#[derive(Debug, Clone)]
pub enum Supplies {
    /// **Text at the human half of a row the store already holds.** Resolved
    /// on top of what the operator wrote, which narrows it.
    Prose(String),
    /// **A whole record the store holds nothing of** — the row itself and the
    /// keys it carries.
    ///
    /// It is how the software ships a THING rather than a paragraph. The
    /// record answers every read a stored one answers, so the code that uses
    /// it cannot tell which half supplied it — which is the whole point, and
    /// what keeps a capability from forking over where its data came from.
    ///
    /// **The entity is boxed**: a supplied record is the rare variant and a
    /// paragraph is the common one, so carrying the whole record inline would
    /// make every provision the size of the largest.
    Record {
        entity: Box<Entity>,
        fields: BTreeMap<String, String>,
        /// **The handle the record was first supplied under**, when a later build
        /// renamed it. The record's identity in the log derives from it, so a
        /// rename keeps the identity. `None` means the record's own handle.
        first_handle: Option<String>,
    },
    /// **A default for one key on a row the store already holds.** Sits
    /// under what the operator wrote, exactly as [`Prose`](Self::Prose)
    /// does — the operator's own write of the same key replaces it, never
    /// beside it.
    ///
    /// This is the shape [`Record`](Self::Record) cannot be: that one is for
    /// an address the store holds nothing of, and a key on a row that
    /// already exists is not that. Shipping a default for a kind whose
    /// address is always a real stored row — an identity, among others —
    /// needs this rather than a whole record at its address: a stored row at
    /// a supplied handle wins every read, so the record would never answer.
    Field { key: String, value: String },
}

/// **A value this build supplies at an address in the store.**
///
/// The whole of what a capability declares in order to ship data. No table, no
/// column, no verb: a value, and where it goes.
///
/// **It is not stored.** The build carries it and a read resolves it in, which
/// is why nothing marks it and nothing reconciles it — a build that stops
/// supplying one stops supplying it, and what the operator wrote was never
/// touched.
#[derive(Debug, Clone)]
pub struct Provision {
    /// The address it answers at.
    pub(crate) at: EntityId,
    /// What it puts there.
    pub(crate) supplies: Supplies,
}

impl Provision {
    /// The prose this build ships for an entity the store already holds.
    pub fn prose(at: EntityId, value: impl Into<String>) -> Self {
        Provision {
            at,
            supplies: Supplies::Prose(value.into()),
        }
    }

    /// **A whole record this build ships**, addressed by its own handle.
    pub fn record(entity: Entity, fields: BTreeMap<String, String>) -> Self {
        Provision {
            at: entity.id.clone(),
            supplies: Supplies::Record {
                entity: Box::new(entity),
                fields,
                first_handle: None,
            },
        }
    }

    /// **Say which handle this record was first supplied under**, for a record a
    /// later build renamed. The log keeps one identity for it: the old address is
    /// retired and the new one bound. A record never renamed names nothing here.
    pub fn first_supplied_as(mut self, handle: impl Into<String>) -> Self {
        if let Supplies::Record { first_handle, .. } = &mut self.supplies {
            *first_handle = Some(handle.into());
        }
        self
    }

    /// **A default for one key on an entity the store already holds a row
    /// for.** The operator's own write of the same key replaces it.
    pub fn field(at: EntityId, key: impl Into<String>, value: impl Into<String>) -> Self {
        Provision {
            at,
            supplies: Supplies::Field {
                key: key.into(),
                value: value.into(),
            },
        }
    }
}

/// **What this build supplies, and the two questions asked of it.**
///
/// Held by the layer that answers reads, handed in from the build. An empty set
/// is the ordinary case for every row in the store.
#[derive(Debug, Clone, Default)]
pub struct Provisions(Vec<Provision>);

impl Provisions {
    pub fn new(provisions: Vec<Provision>) -> Self {
        Provisions(provisions)
    }

    /// The prose the build supplies for this entity, if any.
    pub fn prose_for(&self, entity: &EntityId) -> Option<&str> {
        self.0.iter().find_map(|p| match &p.supplies {
            Supplies::Prose(value) if &p.at == entity => Some(value.trim()),
            _ => None,
        })
    }

    /// **Every whole record this build supplies, with the handle it was first
    /// supplied under**: its own handle unless a later build renamed it.
    pub fn records_with_first_handles(&self) -> impl Iterator<Item = (&Entity, &str)> {
        self.0.iter().filter_map(|p| match &p.supplies {
            Supplies::Record {
                entity,
                first_handle,
                ..
            } => Some((
                entity.as_ref(),
                first_handle.as_deref().unwrap_or(entity.id.as_str()),
            )),
            Supplies::Prose(_) | Supplies::Field { .. } => None,
        })
    }

    /// **A first handle two records share**, if any: two records cannot hold one
    /// identity.
    pub fn duplicate_first_handle(&self) -> Option<String> {
        let mut seen = std::collections::BTreeSet::new();
        self.records_with_first_handles()
            .map(|(_, first)| first.to_string())
            .find(|first| !seen.insert(first.clone()))
    }

    /// Every whole record this build supplies.
    pub fn records(&self) -> impl Iterator<Item = (&Entity, &BTreeMap<String, String>)> {
        self.0.iter().filter_map(|p| match &p.supplies {
            Supplies::Record { entity, fields, .. } => Some((entity.as_ref(), fields)),
            Supplies::Prose(_) | Supplies::Field { .. } => None,
        })
    }

    /// **The field defaults this build supplies for one entity** — a row the
    /// store already holds, never a whole record: see
    /// [`Supplies::Field`]. Empty for an entity nothing supplies a default
    /// for, which is the ordinary case.
    pub fn fields_for(&self, entity: &EntityId) -> BTreeMap<String, String> {
        self.0
            .iter()
            .filter(|p| &p.at == entity)
            .filter_map(|p| match &p.supplies {
                Supplies::Field { key, value } => Some((key.clone(), value.clone())),
                Supplies::Prose(_) | Supplies::Record { .. } => None,
            })
            .collect()
    }

    /// **Every address this build supplies at**, whatever it puts there.
    ///
    /// The question a check about the SHAPE of a provision asks: a record and
    /// a paragraph are supplied differently and are addressed the same way, so
    /// a reader asking where the build writes must not have to know which of
    /// the two it met.
    pub fn addresses(&self) -> impl Iterator<Item = &EntityId> {
        self.0.iter().map(|p| &p.at)
    }

    /// The record the build supplies under this handle, if any.
    pub fn record_for(&self, entity: &EntityId) -> Option<(&Entity, &BTreeMap<String, String>)> {
        self.records().find(|(held, _)| &held.id == entity)
    }

    /// Take on what another capability supplies.
    pub fn extend(&mut self, more: Vec<Provision>) {
        self.0.extend(more);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

// ── the operator's name and aliases, laid over a record the build supplies ─────

/// **The key that holds the operator's name for a record the build supplies.**
/// Reserved: a record the build supplies has no row to carry a name, so the
/// operator's name is a key on its handle (rule 508).
pub const OVERLAY_NAME: &str = "overlay_name";

/// **The key that holds the operator's aliases for such a record**, one per line.
/// An alias holds no comma and no line break (see `validate_aliases`), so a line
/// is never split, and the value is never a comma list that a read would take
/// for a list of links.
pub const OVERLAY_ALIASES: &str = "overlay_aliases";

/// Whether a key is one the overlay reserves.
pub fn is_overlay_key(key: &str) -> bool {
    key == OVERLAY_NAME || key == OVERLAY_ALIASES
}

/// **The fields a write stores to set the overlay.** `None` leaves a key alone;
/// `Some(&[])` stores an empty alias list, which clears the operator's aliases.
pub fn overlay_fields(name: Option<&str>, aliases: Option<&[String]>) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    if let Some(name) = name {
        fields.insert(OVERLAY_NAME.to_string(), name.to_string());
    }
    if let Some(aliases) = aliases {
        fields.insert(OVERLAY_ALIASES.to_string(), aliases.join("\n"));
    }
    fields
}

/// **The refusal of an overlay key sent as an ordinary field.** The keys are
/// written by the edit that sets a name or aliases, which screens them; a capture
/// that set them would skip the screen.
pub fn refuse_overlay_keys<'a>(
    keys: impl IntoIterator<Item = &'a String>,
) -> Result<(), MemoryError> {
    match keys.into_iter().find(|key| is_overlay_key(key)) {
        Some(key) => Err(MemoryError::InvalidFact(format!(
            "'{key}' is a key jojobot keeps a supplied record's name and aliases under, and a \
             write cannot set it: edit the name or the aliases with update_entity, which \
             screens them like any other name"
        ))),
        None => Ok(()),
    }
}

/// **The same refusal for an edit of a claim**: a key it sets and a key it clears
/// alike, because clearing the overlay's key restores the shipped name without the
/// screen an edit of the name faces.
pub fn refuse_overlay_keys_in_patch(patch: &crate::memory::FactPatch) -> Result<(), MemoryError> {
    refuse_overlay_keys(patch.fields.keys().chain(&patch.clear_fields))
}

/// **A bag of fields without the overlay's keys.** The overlay is shown through
/// the record's name and aliases, never as a field a reader could mistake for
/// the operator's own data.
pub fn without_overlay(mut fields: BTreeMap<String, String>) -> BTreeMap<String, String> {
    fields.retain(|key, _| !is_overlay_key(key));
    fields
}

/// **The one place the operator's name and aliases are laid over a record the
/// build supplies** (rule 498). The name the operator set replaces the build's;
/// the operator's aliases join the build's, in the build's order and without
/// repeating one. Source, crm and everything else stay the build's. A key no
/// reader can use (a blank name or no alias on any line) leaves the record as
/// the build ships it.
pub fn overlaid(shipped: &Entity, fields: &BTreeMap<String, String>) -> Entity {
    let mut composed = shipped.clone();
    if let Some(name) = fields
        .get(OVERLAY_NAME)
        .map(|n| n.trim())
        .filter(|n| !n.is_empty())
    {
        composed.name = name.to_string();
    }
    if let Some(own) = fields.get(OVERLAY_ALIASES) {
        for alias in own.lines().map(str::trim).filter(|a| !a.is_empty()) {
            if !composed.aliases.iter().any(|held| held == alias) {
                composed.aliases.push(alias.to_string());
            }
        }
    }
    composed
}

/// **The stored rows that sit at a handle the build supplies as a whole
/// record.** A boot names each one and serves on: the stored row answers
/// there, as it does in every read, and what the build ships stays under the
/// keys the row holds. An upgrade never stops the server over one (rule 508).
///
/// **Read against the BARE store**, before it is wrapped in `Provisioned`: a
/// store already carrying the decorator would resolve the handle to the
/// supplied record and report nothing.
pub async fn stored_rows_under_supplied_handles<M: super::Memory + ?Sized>(
    store: &M,
    provisions: &Provisions,
) -> Result<Vec<EntityId>, MemoryError> {
    let held = store.list_entities(None).await?;
    Ok(provisions
        .records()
        .map(|(entity, _)| &entity.id)
        .filter(|id| held.iter().any(|row| &row.id == *id))
        .cloned()
        .collect())
}

/// **What the build supplies, then what the operator wrote.**
///
/// The build's half comes first because the second narrows the first: a reader
/// meeting the exception before the rule has to hold it in the air until the
/// rule arrives.
///
/// The divider is text rather than nothing, because two blocks of prose with a
/// blank line between them do not tell a reader which of the two a new build
/// could change under them.
pub fn extended(shipped: &str, own: &str) -> String {
    let own = own.trim();
    if own.is_empty() {
        return shipped.trim().to_string();
    }
    format!("{}\n\n---\n\n{}\n\n{own}", shipped.trim(), THE_LAYER_BELOW)
}

/// **What the second half is**, said in the answer rather than left to be
/// inferred.
const THE_LAYER_BELOW: &str = "**Above is what this build ships, and it moves when the software \
     does. Below is what this instance has written for itself: it narrows what \
     is above and never repeals it.**";

/// **May this text be stored at an address the build supplies?**
///
/// **The read-modify-write trap, closed underneath.** A caller reads a resolved
/// value, adds a line and sends the whole thing back. Storing it would write
/// the build's own words into the instance's half, where they stop moving when
/// the software does — a shipped default turned into a frozen customisation by
/// a caller doing the most ordinary thing there is.
///
/// **Refused, never trimmed** (rule 68). Cutting the text down to the half we
/// wanted would store something the caller did not write, and they would never
/// learn which half was kept. The caller does not know this mechanism exists,
/// so the refusal has to be actionable by somebody who has never heard of it:
/// it says the text repeats what the software already says, and to send only
/// what is being added.
pub fn guard_extension(shipped: &str, incoming: &str) -> Result<(), MemoryError> {
    if carries(incoming, shipped) {
        return Err(MemoryError::RepeatsShipped);
    }
    Ok(())
}

/// **Does this text carry that one**, whitespace aside.
///
/// Compared on the non-empty lines rather than byte for byte: a caller that
/// reflowed what it read, or re-indented it, has still sent the same words
/// back, and a byte comparison would wave that through.
fn carries(text: &str, shipped: &str) -> bool {
    let lines = |s: &str| -> Vec<String> {
        s.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()
    };
    let needle = lines(shipped);
    if needle.is_empty() {
        return false;
    }
    let hay = lines(text);
    hay.windows(needle.len().max(1))
        .any(|window| window == needle.as_slice())
        || needle.iter().all(|line| hay.contains(line))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::EntityKind;

    /// **The three answers a reconcile has to keep apart**, in one call: a row
    /// that left the build's set goes, a row still in it stays, and a row the
    /// caller wrote stays whatever the build ships.
    ///
    /// All three, because each covers how the others pass on a build that is
    /// wrong. Only the first would pass on a build that reclaims everything;
    /// only the second and third on a build that reclaims nothing.
    #[test]
    fn an_owned_row_that_left_the_set_is_reclaimed_and_no_other_row_is() {
        let held = vec![
            ("person", Origin::Shipped),
            ("zeta", Origin::Shipped),
            ("eta", Origin::Declared),
        ];
        assert_eq!(
            reclaimed(held, ["person"]),
            vec!["zeta".to_string()],
            "the row that left the build's set, and only it",
        );
    }

    /// **A caller's row is never reclaimed, even under a name the build once
    /// shipped.** The origin decides, and nothing else does: a caller who
    /// declares under a retired shipped name owns what they declared.
    #[test]
    fn a_callers_row_survives_a_name_the_build_dropped() {
        assert!(
            reclaimed(vec![("zeta", Origin::Declared)], ["person"]).is_empty(),
            "the column says whose the row is, and this one is not the build's",
        );
    }

    /// A record the build supplies, as the overlay composes over it.
    fn shipped_view() -> Entity {
        Entity {
            folded_names: Vec::new(),
            id: EntityId("view:colleagues".into()),
            kind: EntityKind::VIEW,
            name: "Colleagues".into(),
            aliases: vec!["Crew".into()],
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        }
    }

    fn held(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// **The operator's name replaces the shipped one, their aliases join the
    /// build's, and nothing else of the record moves.** Source and crm stay the
    /// build's. Paired with the record read before any overlay is written, which
    /// is the shipped record exactly.
    #[test]
    fn the_overlay_names_the_operators_name_and_adds_their_aliases_to_the_builds() {
        let shipped = shipped_view();
        assert_eq!(
            overlaid(&shipped, &BTreeMap::new()),
            shipped,
            "no overlay keys: the record is the build's"
        );
        let fields = overlay_fields(Some("Team"), Some(&["Squad".to_string()]));
        let composed = overlaid(&shipped, &fields);
        assert_eq!(composed.name, "Team");
        assert_eq!(
            composed.aliases,
            vec!["Crew".to_string(), "Squad".to_string()]
        );
        assert_eq!(composed.source, shipped.source);
        assert_eq!(composed.id, shipped.id);
    }

    /// **A name alone leaves the aliases alone, aliases alone leave the name, and
    /// an empty alias set clears only the operator's.** The build's alias stays.
    #[test]
    fn the_overlay_moves_the_name_and_the_aliases_apart() {
        let shipped = shipped_view();
        let named = overlaid(&shipped, &overlay_fields(Some("Team"), None));
        assert_eq!((named.name.as_str(), named.aliases.len()), ("Team", 1));
        let aliased = overlaid(
            &shipped,
            &overlay_fields(None, Some(&["Squad".to_string()])),
        );
        assert_eq!(aliased.name, "Colleagues");
        assert_eq!(
            aliased.aliases,
            vec!["Crew".to_string(), "Squad".to_string()]
        );
        let cleared = overlaid(&shipped, &overlay_fields(None, Some(&[])));
        assert_eq!(cleared.aliases, vec!["Crew".to_string()]);
    }

    /// **An alias the build already ships is not listed twice.**
    #[test]
    fn an_alias_the_build_ships_is_not_repeated_by_the_overlay() {
        let shipped = shipped_view();
        let fields = overlay_fields(None, Some(&["Crew".to_string(), "Squad".to_string()]));
        assert_eq!(
            overlaid(&shipped, &fields).aliases,
            vec!["Crew".to_string(), "Squad".to_string()]
        );
    }

    /// **An overlay no reader can use composes to nothing.** A blank name or blank
    /// alias lines leave the build's record, so a damaged key never blanks a
    /// shipped name.
    #[test]
    fn an_overlay_that_cannot_be_read_leaves_the_shipped_record() {
        let shipped = shipped_view();
        let damaged = held(&[(OVERLAY_NAME, "   "), (OVERLAY_ALIASES, " \n\n ")]);
        assert_eq!(overlaid(&shipped, &damaged), shipped);
    }

    /// **The reserved keys are exactly these two, and a read hides them.** The
    /// spelling is stored with every write that sets an overlay and nothing
    /// outside this process declares it, so this is the one place it is pinned.
    #[test]
    fn the_reserved_keys_are_spelled_as_stored_and_hidden_from_the_fields() {
        assert_eq!(OVERLAY_NAME, "overlay_name");
        assert_eq!(OVERLAY_ALIASES, "overlay_aliases");
        let all = held(&[
            ("overlay_name", "Team"),
            ("overlay_aliases", "Squad"),
            ("rank", "3"),
        ]);
        assert_eq!(without_overlay(all), held(&[("rank", "3")]));
        assert!(is_overlay_key("overlay_name") && !is_overlay_key("rank"));
    }

    /// **A build that ships nothing reclaims every owned row and no other.**
    /// The edge the loop would get wrong by treating an empty set as "keep
    /// everything".
    #[test]
    fn a_build_that_ships_nothing_reclaims_only_what_it_owns() {
        let held = vec![("zeta", Origin::Shipped), ("eta", Origin::Declared)];
        assert_eq!(reclaimed(held, []), vec!["zeta".to_string()]);
    }
}
