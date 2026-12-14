//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};

const PAST_THE_END: Pin = Pin::new(
    Place::Argument("list_runs", "offset"),
    &["`past_the_end`"],
    "Paging names the note returned beyond the last run.",
);

const RUN_CHRONOLOGY: Pin = Pin::new(
    Place::Tool("list_runs"),
    &["recall", "kind: session"],
    "A caller can find the read that returns a run chronology.",
);

const OVERSIZED_FIRST_RUN: Pin = Pin::new(
    Place::Argument("list_runs", "limit"),
    &["`over_budget`"],
    "A caller knows an answer can pass the ceiling to carry one run.",
);

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(OVERSIZED_FIRST_RUN), OVERSIZED_FIRST_RUN),
        (stringify!(PAST_THE_END), PAST_THE_END),
        (stringify!(RUN_CHRONOLOGY), RUN_CHRONOLOGY),
    ]);
}
