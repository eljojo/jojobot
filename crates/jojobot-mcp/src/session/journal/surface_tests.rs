//! Contracts on the text this verb serves.

use crate::*;

/// **`journal`'s own description says a beat renews a held role claim** —
/// the one capability this verb has beside recording a beat, and the one a
/// caller relying on journalling alone to keep a lease fresh needs to read
/// here rather than infer.
#[test]
fn the_journal_description_states_it_renews_a_held_role_claim() {
    let tools = Jojobot::tool_router().list_all();
    let journal = tools
        .iter()
        .find(|t| t.name.as_ref() == "journal")
        .expect("the surface offers journal");
    let description = journal.description.as_deref().unwrap_or_default();
    assert!(
        description.to_lowercase().contains("renews"),
        "journal's description does not say a beat renews a held role claim: {description}"
    );
}
