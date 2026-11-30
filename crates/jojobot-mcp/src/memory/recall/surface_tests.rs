//! Contracts on the text this verb serves.

use crate::served::corpus::{argument_description, tool_description};
use crate::served::teaches::{Pin, Place, check};
use crate::*;

const SNOOZE_ANSWER: Pin = Pin::new(
    Place::Tool("recall"),
    &["in_force", "`snooze`"],
    "The read names the snooze block and its current effect.",
);

const OVERDUE_WRITE_CONFIRMATION: Pin = Pin::new(
    Place::Argument("recall", "overdue"),
    &[super::descriptions::OVERDUE_WRITE_CONFIRMATION],
    "Leaving an overdue list does not confirm that a write changed the target.",
);

const RUNS_DAY: Pin = Pin {
    absent: &["the one clock read"],
    ..Pin::new(
        Place::Schema("recall"),
        &[super::descriptions::RUNS_DAY],
        "The overdue question uses the day of the run.",
    )
};

const SESSION_RUNS: Pin = Pin::new(
    Place::Argument("recall", "kind"),
    &["`session`", "`withheld`"],
    "A caller can read past runs and identify those withheld.",
);

const USAGE_KIND: Pin = Pin::new(
    Place::Argument("recall", "kind"),
    &["`usage`", "`withheld`"],
    "The read names weekly usage and whose records the caller can see.",
);

const USAGE_VIEW: Pin = Pin::new(
    Place::Argument("recall", "view"),
    &["`usage`"],
    "A caller can find the named view for weekly usage.",
);

const THOUGHT_ROOM: Pin = Pin::new(
    Place::Argument("recall", "facts"),
    &["`room`", "aged_out"],
    "A bot read names its thought room and aged-out count.",
);

const HELD_ITEM_KEYS: Pin = Pin::new(
    Place::Argument("recall", "facts"),
    &["liveness", "left_out", "holder"],
    "The held block names each item owner, its liveness and the omitted count.",
);

const EMPTY_TYPE_KEYS: Pin = Pin::new(
    Place::Argument("recall", "answers_type"),
    &["type_keys", "teaching"],
    "An empty type query still teaches the keys it searched.",
);

const ENTITY_CONTINUATION: Pin = Pin::new(
    Place::Tool("recall"),
    &["not_shown", "offset"],
    "A caller can continue an entity answer at its ceiling.",
);

const FACT_CONTINUATION: Pin = Pin::new(
    Place::Argument("recall", "offset"),
    &["facts_not_shown"],
    "A caller can continue claims omitted from a subject answer.",
);

const FIELD_DATES: Pin = Pin::new(
    Place::Argument("recall", "keys"),
    &["`as_of`", "`fields_as_of`", "`overdue`'s `as_of`"],
    "A read distinguishes the field dates from the overdue question date.",
);

const SELECTOR_LIST: Pin = Pin::new(
    Place::Surface("recall"),
    &[super::descriptions::SELECTOR_LIST],
    "The surface keeps the query-selector lesson; its identifiers are checked within the bounded clause.",
);

const CLAIM_STATUS_SCOPE: Pin = Pin {
    near: Some((super::descriptions::CLAIM_STATUS_ANCHOR, 140)),
    ..Pin::new(
        Place::Tool("recall"),
        &["`status`"],
        "The claim-status lesson names its filter in the same window.",
    )
};

const FOLLOW_FIELD_LINK: Pin = Pin {
    near: Some((super::descriptions::FOLLOW_ANCHOR, 200)),
    ..Pin::new(
        Place::Schema("recall"),
        &["comma"],
        "The follow field-link definition includes comma lists in the serialized schema.",
    )
};

const WALK_FIELD_LINK: Pin = Pin {
    near: Some((super::descriptions::FOLLOW_ARGS_ANCHOR, 200)),
    ..Pin::new(
        Place::Schema("recall"),
        &["comma"],
        "The walk's type description includes comma lists in the serialized schema.",
    )
};

const VIEW_KEYS_RECOVERY: Pin = Pin {
    near: Some((super::descriptions::VIEW_KEYS_ANCHOR, 260)),
    ..Pin::new(
        Place::Argument("recall", "keys"),
        &[super::descriptions::VIEW_KEYS_KIND],
        "The recovery lesson asks for the view's kind when its keys are left out.",
    )
};

/// **`recall`'s own description names the argument that narrows each object's
/// keys, what an answer says when it left some out, and the view key that
/// carries it.** A new argument the verb's description does not mention is the
/// commonest way a capability goes unfound. The argument is pinned by the
/// published schema, so a rename fails here, and the two words only the answer
/// and a view record carry are pinned in the description.
#[test]
fn recall_names_the_keys_argument_and_what_an_answer_says_it_left_out() {
    let tools = Jojobot::tool_router().list_all();
    let recall = tools
        .iter()
        .find(|t| t.name == "recall")
        .expect("recall is a tool");
    let description = recall.description.as_deref().unwrap_or_default();
    let schema = serde_json::Value::Object((*recall.input_schema).clone());
    assert!(
        schema["properties"].get("keys").is_some(),
        "recall publishes no `keys`: {schema}"
    );
    for word in ["narrowed", "fields_left_out", "shows_keys"] {
        assert!(
            description.contains(word),
            "recall's description does not name `{word}`: {description}"
        );
    }
}

const DEPENDENCY_PICTURE: Pin = Pin::new(
    Place::Argument("recall", "view"),
    &[
        super::descriptions::DEPENDENCY_PICTURE,
        "dependencies",
        "unread",
        "left_out",
    ],
    "A cut picture names unread nodes, counts an omitted picture, or omits the whole block.",
);

/// 🚨 **The recall description lists every way a call can narrow.** A call that
/// narrows nothing is refused, so a way the code counts that the text leaves out
/// reads as refused when it is not. The ways are `Narrowing::ALL`; a view holds
/// some as keys and a call holds the others as arguments. `overdue` is not one
/// of them for a call: it filters what another way chose.
#[test]
fn the_recall_description_names_every_way_a_call_narrows() {
    let described = tool_description("recall");
    let start = described
        .find(super::descriptions::SELECTOR_ANCHOR)
        .expect("recall says what makes a call a question");
    let rest = &described[start..];
    let end = rest
        .find("built_on")
        .expect("the sentence ends at built_on");
    let sentence = &rest[..end];
    for word in [
        "subject",
        "kind",
        "parent",
        "roots",
        "answers_type",
        "fields",
        "where",
        "view",
        "unreviewed",
        "near",
    ] {
        assert!(
            sentence.contains(word),
            "the sentence names `{word}`: {sentence}"
        );
    }
}

/// The shipped views, read through the served surface: each view's slug.
async fn shipped_view_slugs() -> Vec<String> {
    let jojobot = crate::harness::handler_shipped();
    let mut args = crate::memory::testing::recall_args("view:colleagues");
    args.subject = None;
    args.kind = Some("view".into());
    args.facts = None;
    let answer = crate::harness::json_of(
        &jojobot
            .recall(rmcp::handler::server::wrapper::Parameters(args))
            .await
            .expect("the views read"),
    );
    answer["objects"]
        .as_array()
        .expect("the views")
        .iter()
        .filter_map(|view| view["id"].as_str())
        .filter_map(|id| id.strip_prefix("view:"))
        .map(str::to_string)
        .collect()
}

/// **`recall`'s `view` argument lists every view the build ships.** A shipped view
/// the list leaves out is one a caller has to guess. The positive is the views
/// that were always in the list.
#[tokio::test]
async fn the_view_argument_names_every_shipped_view() {
    let argument = argument_description("recall", "view");
    let slugs = shipped_view_slugs().await;
    assert!(
        slugs.iter().any(|slug| slug == "colleagues") && slugs.len() >= 8,
        "the build ships its views: {slugs:?}"
    );
    for slug in slugs {
        assert!(
            argument.contains(&slug),
            "recall's `view` argument does not name the shipped view `{slug}`: {argument}"
        );
    }
}

/// **The colleagues view shows what each bot is working on**, beside the two keys
/// the directory was for.
#[tokio::test]
async fn the_colleagues_view_shows_working_on() {
    let jojobot = crate::harness::handler_shipped();
    let args = crate::memory::testing::recall_args("view:colleagues");
    let answer = crate::harness::json_of(
        &jojobot
            .recall(rmcp::handler::server::wrapper::Parameters(args))
            .await
            .expect("the view reads"),
    );
    let shows = answer["objects"][0]["fields"]["shows_keys"]
        .as_str()
        .expect("the colleagues view says which keys it shows");
    assert!(shows.contains("working_on"), "{shows}");
    assert!(shows.contains("one_liner"), "{shows}");
}

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(RUNS_DAY), RUNS_DAY),
        (stringify!(SELECTOR_LIST), SELECTOR_LIST),
        (stringify!(VIEW_KEYS_RECOVERY), VIEW_KEYS_RECOVERY),
        (stringify!(CLAIM_STATUS_SCOPE), CLAIM_STATUS_SCOPE),
        (stringify!(FOLLOW_FIELD_LINK), FOLLOW_FIELD_LINK),
        (stringify!(WALK_FIELD_LINK), WALK_FIELD_LINK),
        (stringify!(SNOOZE_ANSWER), SNOOZE_ANSWER),
        (stringify!(DEPENDENCY_PICTURE), DEPENDENCY_PICTURE),
        (stringify!(FIELD_DATES), FIELD_DATES),
        (
            stringify!(OVERDUE_WRITE_CONFIRMATION),
            OVERDUE_WRITE_CONFIRMATION,
        ),
        (stringify!(SESSION_RUNS), SESSION_RUNS),
        (stringify!(USAGE_KIND), USAGE_KIND),
        (stringify!(USAGE_VIEW), USAGE_VIEW),
        (stringify!(THOUGHT_ROOM), THOUGHT_ROOM),
        (stringify!(HELD_ITEM_KEYS), HELD_ITEM_KEYS),
        (stringify!(EMPTY_TYPE_KEYS), EMPTY_TYPE_KEYS),
        (stringify!(ENTITY_CONTINUATION), ENTITY_CONTINUATION),
        (stringify!(FACT_CONTINUATION), FACT_CONTINUATION),
    ]);
}
