//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};

const SECOND_WRAP_ANSWER: Pin = Pin::new(
    Place::Tool("wrap_session"),
    &[super::descriptions::pins::SECOND_WRAP_ANSWER, "wrap_code"],
    "The second wrap ends the window and returns no code.",
);

const VOUCHER_ENDINGS: Pin = Pin::new(
    Place::ToolSentence("wrap_session", "voucher"),
    &["resume", "ask_for_code"],
    "The first voucher sentence names both endings and how to ask for another code.",
);

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(SECOND_WRAP_ANSWER), SECOND_WRAP_ANSWER),
        (stringify!(VOUCHER_ENDINGS), VOUCHER_ENDINGS),
    ]);
}
