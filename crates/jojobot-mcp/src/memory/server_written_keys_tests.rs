//! **A key jojobot writes itself is refused when a caller sends it through the verb**
//! (the decider's reservation, asked through the door a caller uses), and nothing of the
//! claim lands.

use crate::harness::*;
use crate::memory::CaptureArgs;
use crate::memory::testing::*;
use rmcp::handler::server::wrapper::Parameters;

/// **Each key the server writes is refused on a verb capture and leaves the thing without
/// it**, while an ordinary key written the same way lands, so the refusal is the key's.
#[tokio::test]
async fn a_verb_capture_of_a_server_written_key_is_refused_and_leaves_the_thing_unchanged() {
    let jojobot = handler();
    ensure(&jojobot, "thing:alpha").await;
    for key in [
        "due_on",
        "defragged_at",
        "review_mark",
        "settings_record",
        "engine_record",
        "release_notes_told",
        "archive_reason",
    ] {
        let sent = jojobot
            .capture(Parameters(CaptureArgs {
                sets: Some([(key.to_string(), "v".to_string())].into()),
                ..capture_args("thing:alpha", "a claim")
            }))
            .await;
        let refused = match &sent {
            Err(error) => format!("{error:?}"),
            Ok(answered) => json_of(answered).to_string(),
        };
        assert!(
            refused.contains(key),
            "{key}: the refusal names the key: {refused}"
        );
        let held = fields_of(&jojobot, "thing:alpha").await;
        assert!(
            held.get(key).is_none(),
            "{key}: a refused capture leaves no such key: {held}"
        );
    }
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("mood".to_string(), "quiet".to_string())].into()),
            ..capture_args("thing:alpha", "an ordinary key")
        },
    )
    .await;
    assert_eq!(fields_of(&jojobot, "thing:alpha").await["mood"], "quiet");
}
