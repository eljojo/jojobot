//! "Why does every answer carry a dozen keys that say nothing?"
//!
//! **An answer says what is there, and a key with no value is not there.** A
//! claim recorded without a day, an entity with no parent, a boot with no
//! session yet: each used to arrive as `"key":null`, on every answer, for every
//! verb. An absent key says the same and costs nothing. The few nulls that mean
//! something stay, by name.
//!
//! The pin is over the ordinary answers of the ordinary verbs, because a
//! null-free recall proves nothing about a null-free capture.

use serde_json::json;

use super::dsl::Story;

#[tokio::test]
async fn the_ordinary_answers_of_the_ordinary_verbs_carry_no_null_keys() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;

    // A write of each shape the verbs have: an entity, a claim, a correction.
    let made = s
        .call(
            "add_entity",
            json!({"kind": "person", "handle": "lisa", "name": "Lisa", "source": "user-named"}),
        )
        .await;
    let captured = s
        .call(
            "capture",
            json!({"subject": "person:lisa", "content": "likes the diner", "provenance": "testimony"}),
        )
        .await;
    let recalled = s
        .call("recall", json!({"subject": "person:lisa", "facts": true}))
        .await;
    let found = s.call("search", json!({"query": "diner"})).await;
    let listed = s.call("list_entities", json!({"kind": "person"})).await;

    for (verb, answer) in [
        ("add_entity", &made),
        ("capture", &captured),
        ("recall", &recalled),
        ("search", &found),
        ("list_entities", &listed),
    ] {
        answer.never_says(":null");
        // The positive each absence rests on: the answer is not empty.
        assert!(
            answer.size() > 40,
            "{verb} answered nothing: {}",
            answer.raw()
        );
    }
    s.wrap("looked at what a plain answer carries").await;

    // The claim is there and says what it holds; what it does not hold is not
    // spelled out.
    recalled.says("likes the diner");
    recalled.never_says("happened_at");
}

/// "I read a lot before I wrote anything. Did I miss what the claims are for?"
/// You did not: the first answer that shows a session a claim carries the
/// teaching about claims, before it decides how to write one. It rides once, so
/// the next read and the first write after any number of reads do not repeat it.
#[tokio::test]
async fn a_session_that_reads_first_is_taught_on_its_first_read_of_a_claim() {
    let (story, writer) = Story::begin_with_session("bot:otto").await;
    writer.add("person:lisa", "Lisa").await;
    writer.fact("person:lisa", "likes the diner").await;
    writer.add("bot:sigma", "Sigma").await;
    let reader = story.as_bot("bot:sigma").await.asking_whole();

    // ── a read that shows no claim teaches nothing about claims ──────────────
    reader
        .call("recall", json!({"subject": "person:lisa"}))
        .await
        .never_says("\"teaching\"");

    // ── the first read that shows a claim carries it ─────────────────────────
    let first = reader
        .call("recall", json!({"subject": "person:lisa", "facts": true}))
        .await;
    first.says("likes the diner");
    let taught = first.teachings();
    assert!(!taught.is_empty(), "the first read of a claim teaches");

    // ── and no later answer does, whichever verb comes next ──────────────────
    let found = reader.call("search", json!({"query": "diner"})).await;
    found.says("likes the diner");
    found.never_says("\"teaching\"");
    // A capture may carry teachings of its own; the claims teaching is not among
    // them.
    let written = reader
        .call(
            "capture",
            json!({"subject": "person:lisa", "content": "orders the pie", "provenance": "testimony"}),
        )
        .await;
    for line in &taught {
        assert!(
            !written.teachings().contains(line),
            "a session taught about claims is not taught again: {}",
            written.raw()
        );
    }
}

/// "My first look at the diner was a search." A search that surfaces a claim
/// carries the same teaching once, and a session that first met a claim there is
/// not taught again by the recall that follows.
#[tokio::test]
async fn a_session_whose_first_look_at_a_claim_is_a_search_is_taught_there() {
    let (story, writer) = Story::begin_with_session("bot:otto").await;
    writer.add("person:lisa", "Lisa").await;
    writer.fact("person:lisa", "likes the diner").await;
    writer.add("bot:sigma", "Sigma").await;
    let reader = story.as_bot("bot:sigma").await;

    // The teaching about claims, as a session that meets a claim by recall
    // first is handed it: the reference this search is held to.
    writer.add("bot:gamma", "Gamma").await;
    let claims = story
        .as_bot("bot:gamma")
        .await
        .call("recall", json!({"subject": "person:lisa", "facts": true}))
        .await
        .teachings();
    assert!(!claims.is_empty(), "a first read of a claim teaches");

    let found = reader.call("search", json!({"query": "diner"})).await;
    found.says("likes the diner");
    let taught = found.teachings();
    let recalled = reader
        .call("recall", json!({"subject": "person:lisa", "facts": true}))
        .await;
    recalled.says("likes the diner");
    for line in &claims {
        if taught.contains(line) {
            assert!(!recalled.teachings().contains(line), "{}", recalled.raw());
        } else {
            assert!(
                found.json()["left_out"]
                    .as_array()
                    .is_some_and(|omissions| omissions
                        .iter()
                        .any(|item| item["layer"] == "claims_note")),
                "{}",
                found.raw()
            );
            assert!(recalled.teachings().contains(line), "{}", recalled.raw());
        }
    }
}

/// "I searched twice and it said the same long caveat twice." It says it once:
/// the caveat about what matching can miss rides the first search of a session,
/// and a later answer leaves it out, an empty one included; the empty one says
/// what it looked through.
#[tokio::test]
async fn a_second_full_search_leaves_the_caveats_out_and_an_empty_one_says_what_it_searched() {
    let (story, writer) = Story::begin_with_session("bot:otto").await;
    for slug in ["alpha", "beta", "gamma"] {
        writer
            .add(&format!("place:{slug}"), &format!("The {slug} Diner"))
            .await;
    }
    writer.add("bot:sigma", "Sigma").await;
    let reader = story.as_bot("bot:sigma").await;

    // Three hits is a full answer; the first of the session carries the caveat.
    let first = reader.call("search", json!({"query": "diner"})).await;
    first.number("/count", 3).says("\"corpus\"");
    // The second does not, and still says what the query was.
    let second = reader.call("search", json!({"query": "diner"})).await;
    second.number("/count", 3).never_says("\"corpus\"");
    second.says("\"exact\"");
    // Notes are taught once for each session and wording, so an empty answer does
    // not teach the caveat again; it says what it looked through and left out.
    let empty = reader
        .call("search", json!({"query": "zzzqxnomatch"}))
        .await;
    empty.number("/count", 0).never_says("\"corpus\"");
    assert!(
        empty.json()["searched"].is_string(),
        "an empty answer says what it looked through: {}",
        empty.raw()
    );
}

/// "I asked who backs two keys of the pump and got the whole pedigree, with
/// one long note shipped four times." Backing obeys `keys` as the fields do,
/// and a claim that backs several keys says its note once.
#[tokio::test]
async fn backing_answers_the_keys_asked_for_and_a_shared_claims_note_arrives_once() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;

    s.add("thing:floor-pump", "The Floor Pump").await;
    // One claim backs four keys and carries a long note; a second claim backs
    // a fifth key and carries none.
    let shared = s
        .call(
            "capture",
            json!({
                "subject": "thing:floor-pump",
                "content": "what the pump is",
                "provenance": "testimony",
                "details": "read off the box in the shed, and wobbleprobe is the one word to count",
                "sets": {
                    "pressure": "90",
                    "hose": "braided",
                    "valve": "presta",
                    "gauge": "dial",
                },
            }),
        )
        .await
        .field("address");
    s.call(
        "capture",
        json!({
            "subject": "thing:floor-pump",
            "content": "what colour the pump is",
            "provenance": "testimony",
            "sets": {"colour": "red"},
        }),
    )
    .await;

    // ── two keys asked for: backing for those two, the note once ────────────
    let asked = s
        .shape(
            "who backs the pressure and the hose",
            json!({"subject": "thing:floor-pump", "keys": ["pressure", "hose"], "backing": true}),
        )
        .await;
    let object = &asked.json()["objects"][0];
    let claim = shared.rsplit('#').next().expect("an address names a claim");
    let mut backed: Vec<&str> = object["fields_backing"]
        .as_object()
        .expect("backing was asked for")
        .keys()
        .map(String::as_str)
        .collect();
    backed.sort_unstable();
    assert_eq!(backed, ["hose", "pressure"], "{}", asked.raw());
    for key in ["pressure", "hose"] {
        assert_eq!(
            object["fields_backing"][key]["claim"],
            claim,
            "each key names the claim that backs it: {}",
            asked.raw(),
        );
    }
    assert_eq!(
        asked.raw().matches("wobbleprobe").count(),
        1,
        "the shared claim's note is shipped once, and it is shipped: {}",
        asked.raw(),
    );
    assert!(
        object["fields_backing_notes"][claim]
            .as_str()
            .is_some_and(|note| note.contains("wobbleprobe")),
        "the note is found by the claim that carries it: {}",
        asked.raw(),
    );
    // The keys left out are named once, for the answer, and no object repeats it.
    for place in ["fields_left_out", "fields_backing_left_out"] {
        assert!(
            object.get(place).is_none(),
            "{place} on the object: {}",
            asked.raw()
        );
    }
    assert_eq!(
        asked.json()["narrowed"]["left_out_keys"],
        json!(["colour", "gauge", "valve"]),
        "{}",
        asked.raw(),
    );

    // ── no keys asked for: all five are backed, the note is still once ──────
    let whole = s
        .shape(
            "who backs everything about the pump",
            json!({"subject": "thing:floor-pump", "backing": true}),
        )
        .await;
    let all = whole.json()["objects"][0]["fields_backing"]
        .as_object()
        .expect("backing was asked for")
        .len();
    assert_eq!(all, 5, "{}", whole.raw());
    assert_eq!(
        whole.raw().matches("wobbleprobe").count(),
        1,
        "{}",
        whole.raw()
    );
    assert!(
        whole.json()["objects"][0]
            .get("fields_backing_left_out")
            .is_none(),
        "nothing was narrowed, so nothing is said to be left out: {}",
        whole.raw(),
    );
}

/// "You told me that the first time." The line that says the backing is not in
/// the answer, and search's list of what it leaves out by default, each reach a
/// session once. An empty search keeps the list, which is what tells absent from
/// not looked at.
#[tokio::test]
async fn a_session_is_told_once_what_a_recall_and_a_search_leave_out() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:lisa", "Lisa").await;
    s.call(
        "capture",
        json!({"subject": "person:lisa", "content": "likes the diner",
               "provenance": "testimony", "sets": {"table": "booth"}}),
    )
    .await;

    let read = json!({"subject": "person:lisa"});
    let first = s.call("recall", read.clone()).await.json();
    let second = s.call("recall", read).await.json();
    assert!(first["fields_backing_note"].is_string(), "{first}");
    assert_eq!(second["objects"][0]["fields"]["table"], "booth", "{second}");
    assert!(
        !second.to_string().contains("\"fields_backing_note\""),
        "{second}"
    );

    // Another list is another thing to say, so it is told once too.
    for query in [
        json!({"query": "diner"}),
        json!({"query": "diner", "status": "active"}),
    ] {
        let first = s.call("search", query.clone()).await.json();
        let second = s.call("search", query).await.json();
        assert!(
            first["left_out"]
                .as_array()
                .is_some_and(|list| !list.is_empty()),
            "{first}"
        );
        assert_ne!(second["count"], 0, "{second}");
        assert_eq!(second["count"], first["count"], "{second}");
        assert!(second.get("left_out").is_none(), "{second}");
    }

    // A page past the last hit is empty, so it keeps the list too.
    let past = s
        .call("search", json!({"query": "diner", "offset": 50}))
        .await
        .json();
    assert!(past["past_the_end"].is_string(), "{past}");
    assert!(past["left_out"].is_array(), "{past}");

    for _ in 0..2 {
        let empty = s.call("search", json!({"query": "zeppelin"})).await.json();
        assert_eq!(empty["count"], 0, "{empty}");
        assert!(
            empty["left_out"]
                .as_array()
                .is_some_and(|list| !list.is_empty()),
            "{empty}"
        );
    }
}

/// "Stop telling me that nothing points at it." The held block's note reaches a
/// session once for each distinct note, and the block keeps what it lists. A new
/// session is told again.
#[tokio::test]
async fn a_session_is_told_each_held_note_once() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:lisa", "Lisa").await;
    s.add("person:bart", "Bart").await;
    s.add("place:moes", "Moe's").await;
    s.event_with(
        "person:bart",
        "goes back for his slingshot",
        json!({"departs_from": "place:moes"}),
        &[],
    )
    .await;

    let lisa = json!({"subject": "person:lisa"});
    let moes = json!({"subject": "place:moes"});
    let first = s.call("recall", lisa.clone()).await.json();
    let second = s.call("recall", lisa.clone()).await.json();
    assert!(
        first["held_note"].to_string().contains("nothing"),
        "{first}"
    );
    assert_eq!(second["objects"][0]["held"]["count"], 0, "{second}");
    assert!(second.get("held_note").is_none(), "{second}");
    assert!(
        second["objects"][0]["held"].get("note").is_none(),
        "{second}"
    );

    // Another note is another thing to say, so it is told once too.
    let first = s.call("recall", moes.clone()).await.json();
    let second = s.call("recall", moes).await.json();
    assert!(
        first["held_note"].to_string().contains("mention"),
        "{first}"
    );
    assert_eq!(second["objects"][0]["held"]["count"], 1, "{second}");
    assert!(second.get("held_note").is_none(), "{second}");

    let again = story.session_in("UTC", Some("new")).await.asking_whole();
    let told = again.call("recall", lisa).await.json();
    assert!(told["held_note"].to_string().contains("nothing"), "{told}");
}

/// A walk that reaches nothing lists no mention of the thing. The plain read
/// after it must not count that block as served.
#[tokio::test]
async fn a_walk_does_not_stand_for_the_plain_read_of_what_points_at_a_thing() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("place:moes", "Moe's").await;
    s.add("thing:the-couch", "The Couch").await;
    s.event_with(
        "thing:the-couch",
        "the couch goes on a trip",
        json!({"departs_from": "place:moes"}),
        &[],
    )
    .await;

    s.call(
        "recall",
        json!({"subject": "place:moes",
               "follow": {"shape": "attendance", "direction": "in"}}),
    )
    .await;
    // No `facts`: a part the walk never served would keep the thing whole.
    let plain = s.call("recall", json!({"subject": "place:moes"})).await;
    plain.says("the couch goes on a trip");
}

/// Homer may use the hall, nothing points at the couch, and Bart's record only
/// mentions the kettle.
async fn a_held_thing_a_bare_thing_and_a_mentioned_thing(s: &super::dsl::Session) {
    s.add("person:homer", "Homer").await;
    s.add("person:bart", "Bart").await;
    s.add("thing:springfield-hall", "Springfield Hall").await;
    s.add("thing:the-couch", "The Couch").await;
    s.add("thing:kettle", "The kettle").await;
    s.event_with(
        "person:homer",
        "holds a key to the hall",
        json!({"admits": "thing:springfield-hall"}),
        &[],
    )
    .await;
    s.event_with(
        "person:bart",
        "left a slingshot beside it",
        json!({"departs_from": "thing:kettle"}),
        &[],
    )
    .await;
}

/// The handle of the only thing a page shows.
fn only_thing(page: &serde_json::Value) -> String {
    let objects = page["objects"].as_array().expect("a page of objects");
    assert_eq!(objects.len(), 1, "{page}");
    objects[0]["id"].as_str().unwrap_or_default().to_string()
}

/// "I asked for one and you told me nothing points at it." A held note describes
/// the things the page shows. A thing on a later page keeps its note for the call
/// that shows it.
#[tokio::test]
async fn a_held_note_describes_only_the_things_a_limited_page_shows() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    a_held_thing_a_bare_thing_and_a_mentioned_thing(&s).await;

    let mut told = std::collections::BTreeMap::new();
    for offset in 0..3 {
        let page = s
            .call(
                "recall",
                json!({"kind": "thing", "limit": 1, "offset": offset}),
            )
            .await
            .json();
        told.insert(only_thing(&page), page["held_note"].to_string());
    }
    assert_eq!(told["thing:springfield-hall"], "null", "{told:?}");
    assert!(told["thing:the-couch"].contains("`count` 0"), "{told:?}");
    assert!(
        !told["thing:the-couch"].contains("marked `related`"),
        "{told:?}"
    );
    assert!(
        told["thing:kettle"].contains("marked `related`"),
        "{told:?}"
    );
    assert!(!told["thing:kettle"].contains("`count` 0"), "{told:?}");
}

/// The same when the answer ceiling cuts the page, and no limit was sent.
#[tokio::test]
async fn a_held_note_describes_only_the_things_a_full_page_shows() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:bart", "Bart").await;
    s.add("thing:kettle", "The kettle").await;
    s.add("thing:the-couch", "The Couch").await;
    // Each thing holds three long values, so two of them pass one answer.
    let long = "the long afternoon set-up and the clear-down after it ".repeat(100);
    for thing in ["thing:kettle", "thing:the-couch"] {
        for key in ["first", "second", "third"] {
            s.event_with(thing, "what happened to it", json!({key: long}), &[])
                .await;
        }
    }
    s.event_with(
        "person:bart",
        "left a slingshot beside it",
        json!({"departs_from": "thing:kettle"}),
        &[],
    )
    .await;

    let first = s.call("recall", json!({"kind": "thing"})).await.json();
    let shown = only_thing(&first);
    let offset = first["not_shown"]["offset"]
        .as_u64()
        .expect("a second page");
    let second = s
        .call("recall", json!({"kind": "thing", "offset": offset}))
        .await
        .json();
    let mut told = std::collections::BTreeMap::new();
    told.insert(shown, first["held_note"].to_string());
    told.insert(only_thing(&second), second["held_note"].to_string());
    assert!(
        told["thing:kettle"].contains("marked `related`"),
        "{told:?}"
    );
    assert!(!told["thing:kettle"].contains("`count` 0"), "{told:?}");
    assert!(told["thing:the-couch"].contains("`count` 0"), "{told:?}");
}

/// Several things in one answer get each note once, and each note says which
/// block it is about. A caller with no session is told on every call.
#[tokio::test]
async fn a_caller_with_no_session_is_told_each_held_note_of_the_answer_every_time() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    a_held_thing_a_bare_thing_and_a_mentioned_thing(&s).await;

    for _ in 0..2 {
        let answer = story
            .call("recall", json!({"kind": "thing"}))
            .await
            .0
            .json();
        assert_eq!(answer["count"], 3, "{answer}");
        let notes: Vec<&str> = answer["held_note"]
            .as_array()
            .expect("the answer's held notes")
            .iter()
            .filter_map(|note| note.as_str())
            .collect();
        assert_eq!(notes.len(), 2, "{answer}");
        assert!(
            notes.iter().any(|note| note.contains("`count` 0")),
            "{answer}"
        );
        assert!(
            notes.iter().any(|note| note.contains("marked `related`")),
            "{answer}"
        );
    }
}

/// "It said a count of 0 means nothing points there, and then a walk showed me a
/// 0." A session keeps a note after the answer that carried it, so each note for
/// a `count` of 0 starts with the read it is true of.
#[tokio::test]
async fn a_held_note_for_a_count_of_zero_names_the_read_it_is_true_of() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("thing:the-couch", "The Couch").await;
    let plain = json!({"subject": "thing:the-couch"});
    let walk = json!({"subject": "thing:the-couch",
                      "follow": {"shape": "attendance", "direction": "in"}});
    let notes = |answer: &serde_json::Value| -> Vec<String> {
        answer["held_note"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|note| note.as_str().map(str::to_string))
            .collect()
    };

    let told = notes(&s.call("recall", plain).await.json());
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with("on a recall without `follow`"),
        "{told:?}"
    );

    let told = notes(&s.call("recall", walk.clone()).await.json());
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("on a recall with `follow`"), "{told:?}");

    let again = s.call("recall", walk).await.json();
    assert_eq!(again["objects"][0]["held"]["count"], 0, "{again}");
    assert!(again.get("held_note").is_none(), "{again}");
}
