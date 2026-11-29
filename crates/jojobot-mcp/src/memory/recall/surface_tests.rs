//! Contracts on the text this verb serves.

use crate::served::corpus::{argument_description, assert_description_names, tool_description};
use crate::served::teaches::{Pin, Place, check};
use crate::*;

/// **`recall`'s own description names the snooze answer and its `in_force`.** A
/// capability only a reader of the diff knows about has no path.
#[test]
fn the_recall_description_names_the_snooze_answer() {
    let tools = Jojobot::tool_router().list_all();
    let recall = tools
        .iter()
        .find(|t| t.name.as_ref() == "recall")
        .expect("the surface offers recall");
    let described = recall.description.as_deref().unwrap_or_default();
    assert!(
        described.contains("in_force") && described.contains("`snooze`"),
        "the recall description does not name the snooze answer: {described}"
    );
}

/// **The `overdue` argument tells a caller not to read a write's success off
/// this filter.** A model that just edited something and checked it against
/// this list, rather than reading the record back, took a coincidence as
/// confirmation — the failure this sentence exists to head off, at the one
/// place a caller stands right before making that mistake.
#[test]
fn the_overdue_argument_says_absence_is_not_a_writes_confirmation() {
    let tools = Jojobot::tool_router().list_all();
    let recall = tools
        .iter()
        .find(|t| t.name.as_ref() == "recall")
        .expect("the surface offers recall");
    let schema = serde_json::to_value(&recall.input_schema).expect("the schema serializes");
    let described = schema["properties"]["overdue"]["description"]
        .as_str()
        .expect("the overdue argument carries its own description");
    assert!(
        described.contains("not proof a write landed"),
        "the overdue argument does not say that leaving this list is not the same claim as a \
         write taking effect: {described}"
    );
}

/// **`recall` says the overdue question is asked about the run's day**: the day
/// the run stated, else today in its zone. The argument used to say "the one
/// clock read", which names a clock the run has no say over and says nothing
/// of the day a run states.
#[test]
fn recall_names_the_runs_day_as_the_day_overdue_is_asked_about() {
    let tools = Jojobot::tool_router().list_all();
    let recall = tools
        .iter()
        .find(|t| t.name.as_ref() == "recall")
        .expect("the surface offers recall");
    let schema = serde_json::to_string(&recall.input_schema).expect("the schema serializes");
    assert!(
        schema.contains("the run's day"),
        "recall's arguments do not say the overdue day is the run's day: {schema}"
    );
    assert!(
        !schema.contains("the one clock read"),
        "recall's arguments still call the overdue day the one clock read"
    );
}

const SESSION_RUNS: Pin = Pin::new(
    Place::Argument("recall", "kind"),
    &["`session`", "`withheld`"],
    "A caller can read past runs and identify those withheld.",
);

/// **`recall`'s description names the kind that reads what each bot's runs add
/// up to, and the view that asks for it.**
#[test]
fn the_recall_description_names_usage_weeks_and_their_view() {
    // The schema is served as JSON, so the quotes of an example are escaped.
    assert_description_names("recall", &["`usage`", "`withheld`", r#"view: \"usage\""#]);
}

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

/// **`recall` says how old what an object holds is.** The answer's `as_of` and
/// `fields_as_of` are explained here or nowhere, and `overdue` takes an `as_of`
/// of its own, so the description has to say which is which.
#[test]
fn the_recall_description_says_how_old_what_an_object_holds_is() {
    assert_description_names(
        "recall",
        &["`as_of`", "`fields_as_of`", "`overdue`'s `as_of`"],
    );
}

/// **`recall`'s refusal of a query that narrows nothing lists `parent` among the
/// ways to select**, as the selection itself counts it: a bot's children are a
/// question on their own, and a list that leaves the argument out sends a
/// caller to a kind or a subject it did not need.
#[test]
fn the_recall_description_lists_parent_among_the_ways_to_select() {
    assert_description_names(
        "recall",
        &[
            "subject, kind, parent, roots (the things under nothing standing), answers_type, fields, where, view, unreviewed or near",
        ],
    );
}

/// **`recall` says what its three newest behaviours are, where a caller reads
/// them.** A view's keys come back by asking without the view, a status filter
/// narrows the claims an answer lists, and a comma list of handles is a field
/// link beside a whole value.
///
/// Each is pinned on the identifier only that behaviour carries, within a short
/// window after the sentence it corrects, because the same words appear
/// elsewhere in the description and a search over the whole text would pass on
/// the wrong sentence. The `keys` argument and the `follow` argument are read
/// from the published schema, which is where a client reads them.
#[test]
fn the_recall_description_says_the_view_the_status_filter_and_the_handle_list() {
    let tools = Jojobot::tool_router().list_all();
    let recall = tools
        .iter()
        .find(|t| t.name.as_ref() == "recall")
        .expect("the surface offers recall");
    let description = recall.description.as_deref().unwrap_or_default();
    let schema = serde_json::to_string(&*recall.input_schema).expect("the schema serializes");
    let keys_argument = serde_json::to_value(&*recall.input_schema).expect("the schema serializes")
        ["properties"]["keys"]["description"]
        .as_str()
        .expect("recall's keys argument carries a description")
        .to_string();
    // The window starts at the anchor and is counted in characters, so a
    // multi-byte character cannot split it.
    let near = |text: &str, anchor: &str, width: usize, needle: &str| {
        let at = text
            .find(anchor)
            .unwrap_or_else(|| panic!("`{anchor}` is not in: {text}"));
        let window: String = text[at..].chars().take(width).collect();
        assert!(
            window.contains(needle),
            "`{needle}` is not within {width} characters after `{anchor}`: {window}"
        );
    };
    near(&keys_argument, "asking again without", 260, "its kind");
    near(description, "claims of EVERY status", 140, "`status`");
    near(&schema, "FIELD LINK", 200, "comma");
    near(&schema, "a field link (an entity", 200, "comma");
}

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

/// **recall's description says what the dependency picture does when the answer has no room
/// for it**, in the three ways the code does it: the nodes it cut are counted under `unread`,
/// a picture with room for a count only comes back as `left_out`, and when not even the count
/// fits the `dependencies` key is left out altogether. A served sentence cannot describe a
/// marker the code does not write, so the third is pinned by the one word only it carries.
#[test]
fn recall_says_what_becomes_of_the_picture_when_the_answer_has_no_room() {
    let tools = Jojobot::tool_router().list_all();
    let recall = tools
        .iter()
        .find(|t| t.name == "recall")
        .expect("recall is a tool");
    // The picture rides on the `view` argument's own description.
    let schema = serde_json::Value::Object((*recall.input_schema).clone());
    let description = schema["properties"]["view"]["description"]
        .as_str()
        .unwrap_or_default();
    for word in ["dependencies", "unread", "left_out", "altogether"] {
        assert!(
            description.contains(word),
            "recall's `view` does not name `{word}`: {description}"
        );
    }
}

/// 🚨 **The recall description lists every way a call can narrow.** A call that
/// narrows nothing is refused, so a way the code counts that the text leaves out
/// reads as refused when it is not. The ways are `Narrowing::ALL`; a view holds
/// some as keys and a call holds the others as arguments. `overdue` is not one
/// of them for a call: it filters what another way chose.
#[test]
fn the_recall_description_names_every_way_a_call_narrows() {
    let described = tool_description("recall");
    let start = described
        .find("A call that narrows nothing is refused")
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
        (stringify!(SESSION_RUNS), SESSION_RUNS),
        (stringify!(THOUGHT_ROOM), THOUGHT_ROOM),
        (stringify!(HELD_ITEM_KEYS), HELD_ITEM_KEYS),
        (stringify!(EMPTY_TYPE_KEYS), EMPTY_TYPE_KEYS),
        (stringify!(ENTITY_CONTINUATION), ENTITY_CONTINUATION),
        (stringify!(FACT_CONTINUATION), FACT_CONTINUATION),
    ]);
}
