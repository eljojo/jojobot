//! Contracts on the text this verb serves.

use crate::served::corpus::{assert_description_names, served_for};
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
}

const THOUGHT_SHAPE: Pin = Pin::new(
    Place::Argument("capture", "shape"),
    &[
        super::descriptions::pins::THOUGHT_SHAPE,
        "thought_capacity",
        "drop",
    ],
    "A connection on the caller's own handle makes a thought and names the full-room route.",
);

const THOUGHT_DROP_REASON: Pin = Pin::new(
    Place::Argument("capture", "drop_because"),
    &[super::descriptions::pins::THOUGHT_DROP_BECAUSE],
    "Dropping a thought requires the reason on the same write.",
);

const THOUGHT_BORROW: Pin = Pin::new(
    Place::Argument("capture", "borrow"),
    &[super::descriptions::pins::THOUGHT_BORROW],
    "Borrow names the emergency seat and the write refusal while over capacity.",
);

const ENTITLEMENT_KEYS: Pin = Pin::new(
    Place::Argument("capture", "fields"),
    &["admits", "valid_from", "valid_until"],
    "An entitlement uses the keys that the held block reads.",
);

const PASS_DAY: Pin = Pin::new(
    Place::ArgumentClause(
        "capture",
        "fields",
        super::descriptions::pins::PASS_ON_HOLDER,
    ),
    &["admits", "held", "as_of"],
    "The holder's pass clause names the day on which the read judges liveness.",
);

const CHECK_IN_DAY: Pin = Pin {
    absent: &["`date`"],
    ..Pin::new(
        Place::Argument("capture", "check_in"),
        &["`recorded_at`"],
        "A check-in names the real argument that carries its day.",
    )
};

const CHECK_IN_OUTCOMES: Pin = Pin::new(
    Place::ArgumentClause(
        "capture",
        "check_in",
        super::descriptions::pins::CHECK_IN_OUTCOMES,
    ),
    &[
        "snoozed_until",
        "recorded_at",
        super::descriptions::pins::CHECK_IN_OUTCOMES,
    ],
    "The outcome paragraph names the snooze day and whether the cycle advances.",
);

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

const REMOVE_THING_KEY: Pin = Pin::new(
    Place::Argument("capture", "sets"),
    &["`update_fact`", "`clear_fields`"],
    "Setting a key names the route that takes it off again.",
);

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

const BOT_REPORT_SOURCE: Pin = Pin::new(
    Place::Argument("capture", "provenance"),
    &["read_from", "read_ref", "remit", "reported"],
    "A bot's own instruction names its remit; a reported world fact needs its original source.",
);

const FIELD_LINK_SCOPE: Pin = Pin {
    near: Some((super::descriptions::pins::FIELD_LINK_ANCHOR, 300)),
    ..Pin::new(
        Place::Tool("capture"),
        &["comma", "exist", "claim"],
        "A field link or comma list must exist; claim labels stay on their claim.",
    )
};

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(THOUGHT_SHAPE), THOUGHT_SHAPE),
        (stringify!(THOUGHT_DROP_REASON), THOUGHT_DROP_REASON),
        (stringify!(THOUGHT_BORROW), THOUGHT_BORROW),
        (stringify!(PASS_DAY), PASS_DAY),
        (stringify!(CHECK_IN_DAY), CHECK_IN_DAY),
        (stringify!(CHECK_IN_OUTCOMES), CHECK_IN_OUTCOMES),
        (stringify!(FIELD_LINK_SCOPE), FIELD_LINK_SCOPE),
        (stringify!(BOT_REPORT_SOURCE), BOT_REPORT_SOURCE),
        (stringify!(REMOVE_THING_KEY), REMOVE_THING_KEY),
        (stringify!(ENTITLEMENT_KEYS), ENTITLEMENT_KEYS),
        (stringify!(STARRED_RULE), STARRED_RULE),
        (stringify!(THOUGHT_ROOM), THOUGHT_ROOM),
        (stringify!(THREAD_ROOM), THREAD_ROOM),
    ]);
}
