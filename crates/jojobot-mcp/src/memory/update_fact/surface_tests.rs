//! Contracts on the text this verb serves.

use crate::served::corpus::argument_description;
use crate::served::teaches::{Pin, Place, check};
use crate::*;

/// **`confirmed_by_user` says plainly that it is trusted and not checked.** The
/// flag gates two promotions and nothing verifies that the operator said yes, so
/// a caller must not read it as a proof.
#[test]
fn update_facts_confirmed_by_user_says_it_is_trusted_and_not_checked() {
    let described = argument_description("update_fact", "confirmed_by_user");
    assert!(
        described.contains("trusted"),
        "confirmed_by_user does not say it is trusted rather than checked: {described}"
    );
}

const CLAIM_REPLACEMENT: Pin = Pin::new(
    Place::Argument("update_fact", "address"),
    &["`derived_from`", "`fields`"],
    "The addressed-claim guidance names source links and claim labels.",
);

const REMOVE_CLAIM_FIELDS: Pin = Pin::new(
    Place::Argument("update_fact", "clear_fields"),
    &["`clear_fields`"],
    "The field-removal argument names the operation it performs.",
);

/// **`update_fact`'s `clear_fields` says it takes a key off the thing, and how to
/// find the record that carries it.** The route to take a key off a thing exists
/// and a session that wants one has to find it the first time it looks: the
/// record is the one `recall` shows with `backing`, and for a counter key, which
/// `backing` names no record for, one of the records `recall` lists with
/// `history` set to the key.
#[test]
fn the_clear_fields_argument_names_how_to_find_the_record_that_carries_a_key() {
    let described = argument_description("update_fact", "clear_fields");
    for name in [
        "`recall`",
        "`backing`",
        "`history`",
        "`history_most`",
        "`sets`",
    ] {
        assert!(
            described.contains(name),
            "clear_fields does not name {name}: {described}"
        );
    }
}

/// **The recipe for moving a claim to another subject re-sends its settings.** A
/// claim moved by capture-and-archive that re-sent only its `fields` lost every
/// key it had set on the old thing.
#[test]
fn the_recipe_for_moving_a_claim_re_sends_its_sets() {
    let tools = Jojobot::tool_router().list_all();
    let tool = tools
        .iter()
        .find(|t| t.name.as_ref() == "update_fact")
        .expect("the surface offers update_fact");
    let schema = serde_json::to_value(&tool.input_schema).expect("the schema serializes");
    let address = schema["properties"]["address"]["description"]
        .as_str()
        .expect("the address argument is described");
    assert!(address.contains("`sets`"), "{address}");
}

/// **`update_fact`'s own description sends every caller to the same rewrite,
/// even the one case the build warns against at runtime.** A rewrite that
/// turns a past-event claim into its negation is not an ordinary edit — the
/// receipt says so when it happens — but the door that hands out the
/// instruction in the first place never carves that case out.
#[test]
fn the_update_fact_description_carves_out_the_past_event_case() {
    let tools = Jojobot::tool_router().list_all();
    let update_fact = tools
        .iter()
        .find(|t| t.name == "update_fact")
        .expect("update_fact is a tool");
    let description = update_fact.description.as_deref().unwrap_or_default();
    assert!(
        description.contains("capture the replacement"),
        "the way to record that something is not so is archive and capture: {description}"
    );
    assert!(
        description.contains("past EVENT") && description.contains("retract it"),
        "a past-event negation is never this rewrite, and the door that hands the rewrite \
         instruction to every caller never carves that case out: {description}"
    );
}

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(CLAIM_REPLACEMENT), CLAIM_REPLACEMENT),
        (stringify!(REMOVE_CLAIM_FIELDS), REMOVE_CLAIM_FIELDS),
    ]);
}
