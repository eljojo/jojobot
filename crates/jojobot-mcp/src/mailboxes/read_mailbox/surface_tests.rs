//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};

const READ_MAILBOX_LESSON: Pin = Pin::new(
    Place::Tool("read_mailbox"),
    &["counts_only", super::descriptions::pins::POLL_OWES_NOTHING],
    "Polling the box takes no delivery and owes no work.",
);

#[test]
fn teaching_pins() {
    check(&[(stringify!(READ_MAILBOX_LESSON), READ_MAILBOX_LESSON)]);
}
