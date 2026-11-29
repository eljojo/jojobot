//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};

const RESTORE_ENTITY: Pin = Pin::new(
    Place::Tool("list_entities"),
    &["archive_entity", "restore"],
    "An entity list points to the operation that restores an archived entity.",
);

#[test]
fn teaching_pins() {
    check(&[(stringify!(RESTORE_ENTITY), RESTORE_ENTITY)]);
}
