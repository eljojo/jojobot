//! Contracts on the text this verb serves.

use crate::served::corpus::{argument_description, assert_description_names, served_for};
use crate::served::teaches::{Pin, Place, check};
use crate::*;

/// **`capture`'s `check_in` argument names the day a check-in is dated by, and
/// where a snooze names its own.** There is no `date` argument on capture: the
/// check-in's day is `recorded_at`, and an argument that named one that does not
/// exist sent a caller looking for it. The paragraph on the three outcomes says
/// what a snooze lasts until, in the key that carries it.
///
/// It pins identifiers rather than phrasing, and reads the argument's own
/// description out of the schema a client receives.
#[test]
fn the_check_in_argument_names_the_day_it_is_dated_by_and_the_snooze_day() {
    let tools = Jojobot::tool_router().list_all();
    let capture = tools
        .iter()
        .find(|t| t.name.as_ref() == "capture")
        .expect("the surface offers capture");
    let schema = serde_json::to_value(&capture.input_schema).expect("the schema serializes");
    assert!(
        schema["properties"]["recorded_at"].is_object(),
        "the day a check-in is dated by is a real argument of capture: {schema}"
    );
    assert!(
        schema["properties"]["date"].is_null(),
        "capture has no `date` argument, so the description must not name one"
    );
    let described = schema["properties"]["check_in"]["description"]
        .as_str()
        .expect("the check_in argument carries its own description");
    assert!(
        described.contains("`recorded_at`"),
        "the check-in's day is `recorded_at`, and the argument does not say so: {described}"
    );
    assert!(
        !described.contains("`date`"),
        "the argument names a `date` that capture does not take: {described}"
    );
    let on_the_outcomes = described
        .split("\n\n")
        .find(|paragraph| paragraph.contains("`snoozed`") && paragraph.contains("consume"))
        .expect("a paragraph describes the three outcomes");
    assert!(
        on_the_outcomes.contains("snoozed_until"),
        "the paragraph that says what a snooze does names the key carrying its day: \
         {on_the_outcomes}"
    );
}

/// **`capture`'s thought-room mechanics are documented on the arguments
/// that actually work it** — a connection edge on the caller's own handle,
/// `drop` paired with a required `drop_because`, `borrow` as the emergency
/// reserve, and `starred` as a boot's own seat — so a caller reads the
/// whole mechanism from the schema it already has, never only from this
/// crate's internal comments.
#[test]
fn capture_documents_its_thought_room_mechanics() {
    let tools = Jojobot::tool_router().list_all();
    let capture = tools
        .iter()
        .find(|t| t.name.as_ref() == "capture")
        .expect("the surface offers capture");
    let schema = serde_json::to_value(&capture.input_schema).expect("the schema serializes");
    let described = |field: &str| -> String {
        schema["properties"][field]["description"]
            .as_str()
            .unwrap_or_else(|| panic!("capture's {field} argument carries its own description"))
            .to_string()
    };
    let shape = described("shape");
    assert!(
        shape.contains("thought_capacity") && shape.to_lowercase().contains("own bot handle"),
        "the shape argument does not name a connection edge on the caller's own handle as what \
         makes a thought: {shape}"
    );
    assert!(
        shape.contains("drop"),
        "the shape argument does not point a caller at drop when the room is full: {shape}"
    );
    let drop_because = described("drop_because");
    assert!(
        drop_because.contains("Required whenever"),
        "drop_because does not say it is required whenever drop is: {drop_because}"
    );
    let borrow = described("borrow");
    assert!(
        borrow.to_lowercase().contains("over capacity"),
        "borrow does not name the emergency-reserve shape: {borrow}"
    );
    let fields = described("fields");
    assert!(
        fields.contains("starred"),
        "fields does not name the starred convention: {fields}"
    );
}

const ENTITLEMENT_KEYS: Pin = Pin::new(
    Place::Argument("capture", "fields"),
    &["admits", "valid_from", "valid_until"],
    "An entitlement uses the keys that the held block reads.",
);

/// **`capture`'s pass paragraph says which day `live` is judged on**: the block
/// carries the day as `as_of`, so a caller who reads "live" knows live as of when.
/// The paragraph is found by the `held` block it names, and the identifier asked
/// for is `as_of`; the words around it are free to change.
#[test]
fn the_capture_pass_paragraph_names_the_day_live_is_judged_on() {
    let served = served_for("capture");
    let paragraph = served
        // The argument docs are served inside JSON, so a paragraph break is the
        // two characters `\n` written twice.
        .split("\\n\\n")
        .find(|paragraph| paragraph.contains("`held` block") && paragraph.contains("admits"))
        .unwrap_or_else(|| panic!("capture's text has no paragraph on passes and the held block"));
    assert!(
        paragraph.contains("as_of"),
        "the pass paragraph does not name `as_of`: {paragraph}"
    );
}

const STARRED_RULE: Pin = Pin::new(
    Place::Argument("capture", "fields"),
    &["`starred`"],
    "The claim labels name the mark that spends a bot boot seat.",
);

/// **`capture` says which ticks are refused and that one refused tick refuses a
/// whole batch.** The act names the refused ticks, and the batch argument says a
/// tick that changes nothing refuses the whole call.
#[test]
fn capture_names_the_refused_ticks_and_the_whole_batch_refusal() {
    // The acts and the batch argument are named elsewhere in the text, so naming
    // them proves nothing. The refusal is the one sentence that says "refused"
    // beside the acts it turns on and the list setting `back`.
    let served = served_for("capture");
    let refusal = served.split('.').find(|sentence| {
        sentence.contains("refused")
            && ["`undone`", "`done`", "`rotated`", "dropped", "`back`"]
                .iter()
                .all(|act| sentence.contains(act))
    });
    assert!(
        refusal.is_some(),
        "no sentence of capture's text says which ticks are refused: {served}"
    );
    assert_description_names("capture", &["`ticks`", "`request_id`"]);
}

/// **`capture`'s `sets` says how a key comes off the thing again**, in the place
/// that explains how a key gets onto it.
#[test]
fn the_capture_sets_argument_names_the_route_that_takes_a_key_off() {
    let described = argument_description("capture", "sets");
    for name in ["`update_fact`", "`clear_fields`"] {
        assert!(
            described.contains(name),
            "capture's sets does not name {name}: {described}"
        );
    }
}

const THOUGHT_ROOM: Pin = Pin::new(
    Place::Tool("capture"),
    &[
        "`thought`",
        "`thought_capacity`",
        "`drop`",
        "`drop_because`",
        "`borrow`",
    ],
    "A thought write names its ceiling and both ways to admit one more.",
);

const THREAD_ROOM: Pin = Pin::new(
    Place::Argument("capture", "borrow"),
    &[
        "`record_capacity`",
        "`rewrite`",
        "`archive`",
        "`split`",
        "`document`",
    ],
    "A full thread names its ceiling and the routes that make room.",
);

/// **capture's `provenance` says what a bot's instruction is, and what a bot's
/// report is not.** A claim that records what another bot instructed or decided
/// within its own remit is an observation read from that bot, and a world fact
/// the bot only reported is not covered by it. Pinned on the two words only
/// those points carry, read out of the schema a client receives, and on the key
/// that names the message the claim was read from.
#[test]
fn capture_provenance_says_what_a_bots_instruction_is_and_what_its_report_is_not() {
    let tools = Jojobot::tool_router().list_all();
    let capture = tools
        .iter()
        .find(|t| t.name.as_ref() == "capture")
        .expect("the surface offers capture");
    let schema = serde_json::to_value(&capture.input_schema).expect("the schema serializes");
    let described = schema["properties"]["provenance"]["description"]
        .as_str()
        .expect("the provenance argument carries its own description");
    for word in ["read_from", "read_ref", "remit", "reported"] {
        assert!(
            described.contains(word),
            "the provenance description does not say `{word}`: {described}"
        );
    }
}

/// **capture's tool description says what becomes of a handle in a field.** It
/// is the text a model reads on every capture, and it said fields are stored
/// and never interpreted. A handle or a comma list of handles is a link and must
/// exist, and six keys stay on their claim.
///
/// Pinned on the words only that sentence carries, within a short window after
/// the sentence it corrects: `link` alone also sits in the next clause, which is
/// about `refs`.
#[test]
fn the_capture_description_says_a_handle_in_a_field_is_a_link() {
    let tools = Jojobot::tool_router().list_all();
    let capture = tools
        .iter()
        .find(|t| t.name.as_ref() == "capture")
        .expect("the surface offers capture");
    let description = capture.description.as_deref().unwrap_or_default();
    let at = description
        .find("`fields` is a flat bag")
        .expect("capture's description gives fields their own sentence");
    let window: String = description[at..].chars().take(300).collect();
    for word in ["comma", "exist", "claim"] {
        assert!(
            window.contains(word),
            "`{word}` is not within 300 characters after the sentence on `fields`: {window}"
        );
    }
}

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(ENTITLEMENT_KEYS), ENTITLEMENT_KEYS),
        (stringify!(STARRED_RULE), STARRED_RULE),
        (stringify!(THOUGHT_ROOM), THOUGHT_ROOM),
        (stringify!(THREAD_ROOM), THREAD_ROOM),
    ]);
}
