//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};

const MARK_PROCESSED_LESSON: Pin = Pin::new(
    Place::Tool("mark_processed"),
    &[
        super::descriptions::pins::CRASH_CONTRACT,
        super::descriptions::pins::READING_IS_ACTING,
    ],
    "The message is retired only after acting; reading alone can be that act.",
);

#[test]
fn teaching_pins() {
    check(&[(stringify!(MARK_PROCESSED_LESSON), MARK_PROCESSED_LESSON)]);
}
