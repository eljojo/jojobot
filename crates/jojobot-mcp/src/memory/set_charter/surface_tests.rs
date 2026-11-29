//! Contracts on the text this verb serves.

use crate::served::corpus::assert_description_names;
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

/// **The org chart's key is named beside the one-liner.** `view:colleagues`
/// shows who each bot reports to from `reports_to`, so the surface that points
/// a bot at `one_liner` for its self-description points at `reports_to` for
/// who it answers to, and says which verb writes both. The key is pinned as a
/// literal, since it is stored and nothing outside this process declares it.
#[test]
fn the_colleagues_reports_to_key_is_named_where_the_one_liner_is() {
    let tools = Jojobot::tool_router().list_all();
    let set_charter = tools
        .iter()
        .find(|t| t.name == "set_charter")
        .expect("set_charter is a tool");
    let description = set_charter.description.as_deref().unwrap_or_default();
    assert!(
        description.contains("reports_to"),
        "the key view:colleagues shows the chart from must be named where a bot describing \
         itself would read it: {description}"
    );
}

/// **`set_charter` says who may write `reports_to`.** The key is guarded: the
/// bot it is written about cannot set it, and a bot above it on the chart does.
/// A description that teaches only "capture reports_to on this bot" sends a bot
/// to write its own manager and be refused. Pinned on the two words only that
/// sentence carries.
#[test]
fn the_set_charter_description_says_a_bot_above_writes_reports_to() {
    assert_description_names("set_charter", &["above", "adopts", "places itself"]);
}
