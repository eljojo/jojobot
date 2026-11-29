//! Contracts on the text this verb serves.

use crate::served::corpus::tool_description;

/// **The second wrap says it carries no code.** The window a code opens ends with
/// the second wrap, so the answer to it has none to hand back.
#[test]
fn wrap_session_says_the_second_wraps_answer_carries_no_code() {
    let wrap = tool_description("wrap_session");
    assert!(
        wrap.contains("second wrap's answer"),
        "wrap_session does not say what the answer to a second wrap holds: {wrap}"
    );
}

/// **A wrap ends a voucher, and so does picking a run up by `resume`.** The
/// behaviour is the wrap's `vouchers_voided` and the resume's refusal when a
/// voucher cannot be voided; the description says both so a session that holds
/// one knows what ends it.
#[test]
fn wrap_session_says_a_wrap_and_a_resume_each_end_a_voucher() {
    let described = tool_description("wrap_session");
    let from_the_voucher = described
        .split_once("voucher")
        .unwrap_or_else(|| panic!("wrap_session does not mention a voucher: {described}"))
        .1;
    // The sentence that names the voucher, not the rest of the description:
    // `resume` is named elsewhere in it, for a resume note.
    let sentence = from_the_voucher
        .split_once(". ")
        .map_or(from_the_voucher, |(sentence, _)| sentence);
    assert!(
        sentence.contains("resume") && sentence.contains("ask_for_code"),
        "the sentence on vouchers does not say a resume ends one too, or how to get one \
         again: {sentence}"
    );
}
