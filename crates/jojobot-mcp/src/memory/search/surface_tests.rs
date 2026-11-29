//! Contracts on the text this verb serves.

use crate::served::corpus::assert_description_names;
use crate::served::teaches::{Pin, Place, check};
use crate::*;

/// **`search`'s `clock` argument names the fallback its own answer reports.**
/// A caller choosing between `recorded_on` and `happened_at` needs to know
/// up front that a claim missing the one it asked for still ranks — by the
/// other — rather than discovering `rank_fallbacks` in the answer with
/// nothing in the argument's own text pointing at what it counts.
#[test]
fn the_search_clock_argument_names_the_ranking_fallback() {
    let tools = Jojobot::tool_router().list_all();
    let search = tools
        .iter()
        .find(|t| t.name.as_ref() == "search")
        .expect("the surface offers search");
    let schema = serde_json::to_value(&search.input_schema).expect("the schema serializes");
    let described = schema["properties"]["clock"]["description"]
        .as_str()
        .expect("the clock argument carries its own description");
    assert!(
        described.contains("rank_fallbacks"),
        "the clock argument does not name the field its own fallback is counted in: {described}"
    );
}

/// **`search`'s description says how many of a query's words must match.** It
/// said all of them, against the note every answer carries: words are matched by
/// stem and a query needs at least half of its terms, rounded up. The description
/// names the rule the answer applies.
#[test]
fn the_search_description_says_how_many_of_the_terms_match_by_stem() {
    assert_description_names("search", &["at least half", "stem"]);
    let tools = Jojobot::tool_router().list_all();
    let search = tools
        .iter()
        .find(|t| t.name.as_ref() == "search")
        .expect("the surface offers search");
    let description = search.description.as_deref().unwrap_or_default();
    assert!(
        !description.contains("ALL words must match"),
        "search's description still says all words must match: {description}"
    );
    let schema = serde_json::to_string(&search.input_schema).expect("the schema serializes");
    assert!(
        !schema.contains("All words must match"),
        "search's query argument still says all words must match"
    );
}

const SEARCH_CLOCK: Pin = Pin::new(
    Place::Argument("search", "clock"),
    &["`clock`", "recorded_on", "happened_at"],
    "Search distinguishes the day a claim was recorded from the day it describes.",
);

const EMPTY_TYPE_KEYS: Pin = Pin::new(
    Place::Argument("search", "answers_type"),
    &["type_keys", "teaching"],
    "An empty type search still teaches the keys it searched.",
);

const SEARCH_CONTINUATION: Pin = Pin::new(
    Place::Tool("search"),
    &["not_shown", "offset"],
    "A caller can continue a search at its answer ceiling.",
);

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(SEARCH_CLOCK), SEARCH_CLOCK),
        (stringify!(EMPTY_TYPE_KEYS), EMPTY_TYPE_KEYS),
        (stringify!(SEARCH_CONTINUATION), SEARCH_CONTINUATION),
    ]);
}
