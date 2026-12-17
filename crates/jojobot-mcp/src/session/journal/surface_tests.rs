//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};

const JOURNAL_LESSON: Pin = Pin::new(
    Place::Tool("journal"),
    &[super::descriptions::pins::RENEW_ROLE],
    "A journal beat renews a held role under the same rule as other writes.",
);

#[test]
fn teaching_pins() {
    check(&[(stringify!(JOURNAL_LESSON), JOURNAL_LESSON)]);
}
