//! What only the cases call.

use super::*;

impl State {
    /// **What a read of the page would serve were `own` the caller's half**, joined
    /// as a read joins it, so a writer can measure what a boot will serve.
    pub fn composed_prose(&self, spelling: &str, own: &str) -> String {
        match self.resolve(spelling) {
            Some(object) if !self.supplied_prose(object).trim().is_empty() => {
                crate::memory::owned::extended(self.supplied_prose(object), own)
            }
            _ => own.trim().to_string(),
        }
    }
}

/// The records, pages and default keys alone, without the kinds and declarations.
pub fn reconcile(state: &State, supplied: &Provisions, day: Date) -> Vec<Event<ClaimEvent>> {
    super::supplied_events(state, supplied, day)
}

/// The kind objects alone, to seed a State that holds exactly the kinds named.
/// `stored` counts only while the State holds no kind object.
pub fn reconcile_kinds(
    state: &State,
    ships: &[&str],
    stored: &[(String, Origin)],
) -> Vec<Event<ClaimEvent>> {
    let mut wanted: BTreeMap<&str, Origin> = ships
        .iter()
        .map(|token| (*token, Origin::Shipped))
        .collect();
    if state.kind_objects().next().is_none() {
        for (token, origin) in stored {
            if *origin == Origin::Declared {
                wanted.entry(token.as_str()).or_insert(Origin::Declared);
            }
        }
    }
    super::kind_events(state, &wanted)
}

/// The declarations alone, without the withdrawals.
pub fn reconcile_shipped_declarations(
    state: &State,
    shipped: &[DeclaredType],
    at: Timestamp,
) -> Vec<Event<ClaimEvent>> {
    let mut events = Vec::new();
    super::declaration_events(state, shipped, at, &mut events);
    events.retain(|event| matches!(event.payload, ClaimEvent::TypeDeclared { .. }));
    events
}

impl Build {
    /// These records with the kinds this build ships and no type.
    pub fn of(supplied: Provisions) -> Self {
        Build {
            supplied,
            declarations: kinds::shipped_declarations(),
        }
    }
}
