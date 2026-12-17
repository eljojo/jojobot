//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};

const CONFIRMATION_IS_TRUSTED: Pin = Pin::new(
    Place::Argument("update_fact", "confirmed_by_user"),
    &[super::descriptions::pins::CONFIRMATION_IS_TRUSTED],
    "A promotion flag reports the caller's confirmation, without verifying it.",
);

const CLAIM_REPLACEMENT: Pin = Pin::new(
    Place::Argument("update_fact", "address"),
    &["`derived_from`", "`fields`", "`sets`"],
    "Moving a claim preserves its source, claim labels and settings on the thing.",
);

const REMOVE_CLAIM_FIELDS: Pin = Pin::new(
    Place::Argument("update_fact", "clear_fields"),
    &[
        "`clear_fields`",
        "`recall`",
        "`backing`",
        "`history`",
        "`history_most`",
        "`sets`",
    ],
    "Removing a key names its backing claim, a counter's history and the replacement setting.",
);

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(CONFIRMATION_IS_TRUSTED), CONFIRMATION_IS_TRUSTED),
        (stringify!(CLAIM_REPLACEMENT), CLAIM_REPLACEMENT),
        (stringify!(REMOVE_CLAIM_FIELDS), REMOVE_CLAIM_FIELDS),
    ]);
}
