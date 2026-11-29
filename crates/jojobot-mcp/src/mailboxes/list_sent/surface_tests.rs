//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};

const DELIVERY_READER: Pin = Pin::new(
    Place::Tool("list_sent"),
    &["taken_by", "posting"],
    "A sender can distinguish delivery through a post from a mailbox read.",
);

#[test]
fn teaching_pins() {
    check(&[(stringify!(DELIVERY_READER), DELIVERY_READER)]);
}
