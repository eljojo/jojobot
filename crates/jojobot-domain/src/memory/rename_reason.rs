//! **A rename past a resemblance and the claim that keeps its reason are one act.**
//! The caller sends a token and a reason; when the reason counts, the claim that keeps
//! it on the renamed thing is made here, from plain data, so the wording and the rule
//! that the reason is added beside the ones the thing already holds live where the
//! guard does, and the store only has to write it in the same transaction as the rename.

use jiff::civil::Date;

use super::guard::{TOLD_APART_BY, add_told_apart_by};
use super::{EntityId, NewFact, capacity};

/// **The claim that keeps the reason a rename was let through.** `id` and `name` are
/// the renamed thing as it stands after the rename; `held` is the reason it already
/// holds under [`TOLD_APART_BY`], if any. The new reason is added beside the held ones
/// and never written over them, and a record of an act jojobot did takes no slot, so a
/// thread that holds its number is renamed and the reason is kept.
pub fn claim(
    id: &EntityId,
    name: &str,
    held: Option<&str>,
    reason: &str,
    day: Date,
    session: Option<&str>,
) -> NewFact {
    let mut claim = NewFact::about(id.clone(), name.to_string(), day);
    claim.session = session.map(str::to_string);
    claim.sets.insert(TOLD_APART_BY.to_string());
    claim
        .fields
        .insert(capacity::ENGINE_RECORD.to_string(), "rename".to_string());
    claim
        .fields
        .insert(TOLD_APART_BY.to_string(), add_told_apart_by(held, reason));
    claim
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handle() -> EntityId {
        EntityId("place:moes-tavern".into())
    }

    #[test]
    fn the_claim_keeps_the_reason_on_the_renamed_thing_as_an_engine_record() {
        let claim = claim(
            &handle(),
            "The back room",
            None,
            "the back room became its own premises",
            jiff::civil::date(2026, 3, 9),
            Some("run-a"),
        );
        assert_eq!(claim.subject, handle());
        assert_eq!(claim.content, "The back room");
        assert_eq!(claim.session.as_deref(), Some("run-a"));
        assert!(claim.sets.contains(TOLD_APART_BY));
        assert_eq!(
            claim.fields.get(TOLD_APART_BY).map(String::as_str),
            Some("the back room became its own premises")
        );
        assert_eq!(
            claim
                .fields
                .get(capacity::ENGINE_RECORD)
                .map(String::as_str),
            Some("rename")
        );
    }

    /// **A reason is added beside the ones held and never written over them**, and
    /// one the thing already holds is not added twice.
    #[test]
    fn a_reason_is_added_beside_the_held_ones_and_never_twice() {
        let day = jiff::civil::date(2026, 3, 9);
        let beside = claim(
            &handle(),
            "Moes",
            Some("the first one"),
            "the second one",
            day,
            None,
        );
        let held = beside.fields.get(TOLD_APART_BY).expect("the key is set");
        assert!(
            held.contains("the first one") && held.contains("the second one"),
            "{held}"
        );
        let again = claim(&handle(), "Moes", Some(held), "the second one", day, None);
        assert_eq!(again.fields.get(TOLD_APART_BY), Some(held));
    }
}
