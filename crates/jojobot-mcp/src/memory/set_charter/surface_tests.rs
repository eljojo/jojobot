//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};
use crate::*;

/// 🚨 **The colleagues view's one-liner key names itself nowhere a bot would
/// meet it.** `view:colleagues` reads `fields.one_liner`, but nothing
/// agent-facing ever told a bot the key exists or how to write it — a caller
/// reading `view:colleagues` sees a gap where a colleague's summary should
/// be, with no path from there to filling it in. `set_charter` is the
/// surface a bot reaches for to describe itself, so this is where the
/// pointer belongs.
#[test]
fn the_colleagues_one_liner_key_is_named_on_a_surface_a_bot_would_meet() {
    let tools = Jojobot::tool_router().list_all();
    let set_charter = tools
        .iter()
        .find(|t| t.name == "set_charter")
        .expect("set_charter is a tool");
    let description = set_charter.description.as_deref().unwrap_or_default();
    assert!(
        description.contains(crate::orientation::charter::ONE_LINER_KEY),
        "the exact key view:colleagues reads must be named where a bot writing about itself \
         would read it: {description}"
    );
    assert!(
        description.contains("capture"),
        "and it must say which verb writes it, since set_charter itself does not: {description}"
    );
}

const REPORTING_KEY: Pin = Pin::new(
    Place::Tool("set_charter"),
    &["reports_to"],
    "The self-description tool names the stored reporting key.",
);
const REPORTING_AUTHORITY: Pin = Pin::new(
    Place::Surface("set_charter"),
    &[
        "above",
        "adopts",
        super::descriptions::pins::REPORTING_AUTHORITY,
    ],
    "A bot above another adopts it; a bot does not place itself.",
);
#[test]
fn teaching_pins() {
    check(&[
        (stringify!(REPORTING_KEY), REPORTING_KEY),
        (stringify!(REPORTING_AUTHORITY), REPORTING_AUTHORITY),
    ]);
}
