//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};

const ARCHIVE_ALTERNATIVES: Pin = Pin::new(
    Place::Tool("archive_entity"),
    &["merge_entities", "overdue"],
    "Archiving names duplicate repair and the read that stops owing an archived loop.",
);

#[test]
fn teaching_pins() {
    check(&[(stringify!(ARCHIVE_ALTERNATIVES), ARCHIVE_ALTERNATIVES)]);
}
