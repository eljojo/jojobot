//! "I write links in the middle of awkward text. What I wrote is what I read,
//! however it went in."
//!
//! Each text goes in four ways: a claim saved, a claim edited (a whole
//! replacement, and a find and replace), a message posted and a document put.
//! In a text, `{m}` is a link to a thing. It is read back as written, then the
//! thing is renamed: a link follows the new name, and a handle inside code
//! stays the words that were typed. **The rename is what makes the first read
//! mean something**: without it, a build that linked nothing reads back the
//! same text too.

use serde_json::json;

use super::dsl::{Session, Story};

const COLLECTION: &str = "topic:contract-ordinances";
const WRITTEN: &str = "@person:milhouse";
const RENAMED: &str = "@person:bart";

/// One text: a claim's one line, and what sits under it.
type Text = (&'static str, Option<&'static str>);

/// A document for each text of a story, so that each text is a whole document.
const DOCUMENTS: [&str; 9] = [
    "homer", "lisa", "marge", "moe", "barney", "lenny", "carl", "apu", "ralph",
];

/// Where one text went, to read it again.
struct Written {
    content: String,
    details: Option<String>,
    claims: Vec<String>,
    message: String,
    document: String,
}

/// The one text a message or a document holds.
fn whole(content: &str, details: Option<&str>) -> String {
    match details {
        Some(details) => format!("{content}\n\n{details}"),
        None => content.to_string(),
    }
}

async fn claim(s: &Session, content: &str, details: Option<&str>) -> String {
    let mut args = json!({"subject": "thing:kettle", "content": content,
                          "provenance": "inference"});
    if let Some(details) = details {
        args["details"] = details.into();
    }
    s.call("capture", args).await.json()["address"]
        .as_str()
        .expect("a capture hands back its address")
        .to_string()
}

async fn write(s: &Session, document: &str, content: &str, details: Option<&str>) -> Written {
    let text = whole(content, details);
    let saved = claim(s, content, details).await;

    let replaced = claim(s, "held", details.map(|_| "held")).await;
    let mut args = json!({"address": replaced, "content": content});
    if let Some(details) = details {
        args["details"] = details.into();
    }
    s.call("update_fact", args).await;

    let found = claim(s, "held", details.map(|_| "held")).await;
    for (field, replace) in [("content", Some(content)), ("details", details)] {
        if let Some(replace) = replace {
            s.call(
                "update_fact",
                json!({"address": found, "field": field, "find": "held", "replace": replace}),
            )
            .await;
        }
    }

    let message = s.post("gamma", "a text", &text).await;

    let handle = format!("document:{document}");
    s.add(&handle, document).await;
    s.call(
        "put_document",
        json!({"document": handle, "markdown": text}),
    )
    .await;

    Written {
        content: content.to_string(),
        details: details.map(str::to_string),
        claims: vec![saved, replaced, found],
        message,
        document: handle,
    }
}

async fn reads_back(s: &Session, written: &Written, link: &str) {
    let content = written.content.replace("{m}", link);
    let details = written.details.as_ref().map(|d| d.replace("{m}", link));
    let text = whole(&content, details.as_deref());

    let claims = s
        .call(
            "recall",
            json!({"records": written.claims, "details": true, "reship": true}),
        )
        .await
        .json();
    for (at, way) in ["saved", "replaced", "found and replaced"]
        .into_iter()
        .enumerate()
    {
        let record = &claims["records"][at];
        assert_eq!(
            (record["content"].as_str(), record["details"].as_str()),
            (Some(content.as_str()), details.as_deref()),
            "the claim {way} from {text:?}: {record}"
        );
    }
    let message = s
        .call("read_message", json!({"message_id": written.message}))
        .await
        .json();
    assert_eq!(message["body"], text, "the message: {message}");
    let document = s
        .call("read_document", json!({"document": written.document}))
        .await
        .json();
    assert_eq!(document["markdown"], text, "the document: {document}");
}

/// The things the texts name: a person to link, and a collection that numbers
/// its members, so that a number can be one nobody holds.
async fn setting() -> (Story, Session) {
    let story = Story::begin("bot:gamma").await;
    let s = story.session().await.asking_whole();
    s.add("person:milhouse", "Milhouse").await;
    s.add("thing:kettle", "Kettle").await;
    s.add(COLLECTION, "Town ordinances").await;
    s.numbers_its_members(COLLECTION).await;
    (story, s)
}

async fn come_back_the_same(s: &Session, texts: &[Text]) {
    assert!(texts.len() <= DOCUMENTS.len(), "a text for each document");
    // Written with the link in place of `{m}`, and kept with `{m}`, so that the
    // second read can ask for the new name.
    let mut written = Vec::new();
    for (&(content, details), document) in texts.iter().zip(DOCUMENTS) {
        let sent = |part: &str| part.replace("{m}", WRITTEN);
        let mut one = write(s, document, &sent(content), details.map(sent).as_deref()).await;
        one.content = content.to_string();
        one.details = details.map(str::to_string);
        written.push(one);
    }
    for one in &written {
        reads_back(s, one, WRITTEN).await;
    }
    s.call(
        "rename_entity",
        json!({"handle": "person:milhouse", "to": "person:bart"}),
    )
    .await;
    for one in &written {
        reads_back(s, one, RENAMED).await;
    }
}

#[tokio::test]
async fn a_link_beside_a_letter_of_several_bytes_comes_back_the_same() {
    let (_story, s) = setting().await;
    come_back_the_same(
        &s,
        &[
            ("é{m}", None),
            ("{m}é", None),
            ("界{m}界", None),
            ("né {m}, né", None),
            ("界", Some("é{m}界")),
            ("é`@person:nelson`é", None),
            ("界`@person:nelson`界 and {m}", None),
            ("user@é.example and {m}", None),
            ("@é, @person: and {m}", Some("界@界 {m}é")),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_handle_between_backticks_comes_back_the_same() {
    let (_story, s) = setting().await;
    come_back_the_same(
        &s,
        &[
            ("``@person:nelson``", None),
            ("``a ` @person:nelson`` then {m}", None),
            ("```@person:nelson``` then {m}", None),
            ("`@person:milhouse` stays and {m} moves", None),
            ("`` {m} ` has no partner, nor has {m}", None),
            ("an open tick `", Some("{m} after a blank line `")),
            (
                "two spans",
                Some("`@person:nelson` {m} ``@person:milhouse``"),
            ),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_handle_in_and_around_a_fence_comes_back_the_same() {
    let (_story, s) = setting().await;
    come_back_the_same(
        &s,
        &[
            ("a sample", Some("```\n@person:nelson\n```\n\n{m}")),
            ("tildes", Some("~~~\n@person:nelson\n~~~")),
            (
                "a fence in a fence",
                Some("````\n```\n@person:nelson\n```\n````"),
            ),
            (
                "an indented fence",
                Some("see:\n  ```text\n  @person:milhouse\n  ```\n{m}"),
            ),
            ("never closed", Some("```\n{m}")),
            ("closed by another mark", Some("~~~\n{m}\n```")),
            (
                "an indented line is no code",
                Some("as follows:\n\n    {m}"),
            ),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_fence_from_a_claims_line_into_its_details_comes_back_the_same() {
    let (_story, s) = setting().await;
    come_back_the_same(
        &s,
        &[
            ("```", Some("@person:nelson\n```")),
            ("```text", Some("@person:milhouse\n```\nthen {m}")),
            ("~~~", Some("é@person:nelson界\n~~~")),
            ("````", Some("```\n@person:nelson\n````\n{m}")),
            ("```", Some("{m}")),
        ],
    )
    .await;
}

#[tokio::test]
async fn an_at_and_a_hash_that_make_no_stored_mark_come_back_the_same() {
    let (_story, s) = setting().await;
    come_back_the_same(
        &s,
        &[
            ("@# alone", None),
            ("@#Label and @#-7 and {m}", None),
            ("`@#` then {m}", None),
            ("界@#é", Some("```\n@#\n```")),
        ],
    )
    .await;
}

/// **A mark typed by hand, with a badge nothing wears, is refused by every way
/// in**, inside code too.
#[tokio::test]
async fn a_stored_mark_typed_by_hand_is_refused_by_every_way_in() {
    let (_story, s) = setting().await;
    s.add("document:homer", "homer").await;
    let held = claim(&s, "held", None).await;
    for text in ["see @#k7h2mn", "`@#k7h2mn`", "é@#k7h2mn界"] {
        for (tool, args) in ways_in(&held, text) {
            s.refused(tool, args).await;
        }
    }
}

/// **A number nobody holds is no link.** Inside code it is text on every way
/// in. Outside code a claim and a document refuse it, and a message keeps the
/// words and says that nothing answers.
#[tokio::test]
async fn a_number_nobody_holds_is_kept_in_code_and_never_linked_outside_it() {
    let (_story, s) = setting().await;
    come_back_the_same(
        &s,
        &[
            ("`@topic:contract-ordinances/999` and {m}", None),
            ("```", Some("@topic:contract-ordinances/999\n```")),
        ],
    )
    .await;

    s.add("document:marge", "marge").await;
    let held = claim(&s, "held", None).await;
    let text = format!("é@{COLLECTION}/999 first");
    for (tool, args) in ways_in(&held, &text)
        .into_iter()
        .filter(|(tool, _)| *tool != "post_message")
    {
        let mut args = args;
        if tool == "put_document" {
            args["document"] = "document:marge".into();
        }
        s.refused(tool, args).await;
    }
    let message = s.post("gamma", "a number", &text).await;
    let read = s
        .call("read_message", json!({"message_id": message}))
        .await
        .json();
    assert_eq!(
        read["body"],
        format!("é@{COLLECTION}/999 (no such handle) first"),
        "{read}"
    );
}

/// Each way in, carrying `text`.
fn ways_in(held: &str, text: &str) -> Vec<(&'static str, serde_json::Value)> {
    vec![
        (
            "capture",
            json!({"subject": "thing:kettle", "content": text, "provenance": "inference"}),
        ),
        ("update_fact", json!({"address": held, "content": text})),
        (
            "update_fact",
            json!({"address": held, "field": "content", "find": "held", "replace": text}),
        ),
        (
            "post_message",
            json!({"to": "gamma", "subject": "a text", "body": text}),
        ),
        (
            "put_document",
            json!({"document": "document:homer", "markdown": text}),
        ),
    ]
}
