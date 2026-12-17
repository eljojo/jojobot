//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};

const RANKING_FALLBACK: Pin = Pin::new(
    Place::Argument("search", "clock"),
    &["rank_fallbacks"],
    "Choosing a ranking clock names the count of fallback dates.",
);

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
        (stringify!(MATCHING_THRESHOLD), MATCHING_THRESHOLD),
        (stringify!(TOOL_MATCHING), TOOL_MATCHING),
        (stringify!(SCHEMA_MATCHING), SCHEMA_MATCHING),
        (stringify!(RANKING_FALLBACK), RANKING_FALLBACK),
        (stringify!(SEARCH_CLOCK), SEARCH_CLOCK),
        (stringify!(EMPTY_TYPE_KEYS), EMPTY_TYPE_KEYS),
        (stringify!(SEARCH_CONTINUATION), SEARCH_CONTINUATION),
    ]);
}

const MATCHING_THRESHOLD: Pin = Pin::new(
    Place::Surface("search"),
    &[
        super::descriptions::pins::MATCHING_THRESHOLD,
        "at least half",
        "stem",
    ],
    "Search teaches the threshold and stemming that the answer uses.",
);
const TOOL_MATCHING: Pin = Pin {
    absent: &["ALL words must match"],
    ..Pin::new(
        Place::Tool("search"),
        &[],
        "The tool does not promise an all-terms match.",
    )
};
const SCHEMA_MATCHING: Pin = Pin {
    absent: &["All words must match"],
    ..Pin::new(
        Place::Schema("search"),
        &[],
        "The raw schema does not promise an all-terms match.",
    )
};
