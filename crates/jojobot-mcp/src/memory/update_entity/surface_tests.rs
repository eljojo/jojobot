//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};

const STAR_RULE_ROUTE: Pin = Pin::new(
    Place::Tool("update_entity"),
    &["update_fact", "starred"],
    "An entity update points to the claim operation that stars a rule.",
);

#[test]
fn teaching_pins() {
    check(&[(stringify!(STAR_RULE_ROUTE), STAR_RULE_ROUTE)]);
}
