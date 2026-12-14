//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};

const DELIVERY_READER: Pin = Pin::new(
    Place::Tool("list_sent"),
    &["taken_by", "posting"],
    "A sender can distinguish delivery through a post from a mailbox read.",
);

const OVERSIZED_FIRST_MESSAGE: Pin = Pin::new(
    Place::Argument("list_sent", "limit"),
    &["`over_budget`"],
    "A caller knows an answer can pass the ceiling to carry one message.",
);

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(OVERSIZED_FIRST_MESSAGE), OVERSIZED_FIRST_MESSAGE),
        (stringify!(DELIVERY_READER), DELIVERY_READER),
    ]);
}
