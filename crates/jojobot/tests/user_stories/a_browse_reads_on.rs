//! "I asked for a page. Does the next one start where this one stopped?"
//!
//! A page is cut by one bound, says how to read on, and the call it names reads
//! exactly what was left. A damaged thing is served as itself, says so, and costs
//! the page nothing.

use jojobot_domain::text::ANSWER_CEILING;
use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn asked(s: &Session, mut args: Value) -> Value {
    args["reship"] = json!(true);
    s.call("recall", args).await.json()
}

fn ids(objects: &Value) -> Vec<String> {
    let objects = objects.as_array().into_iter().flatten();
    objects
        .filter_map(|object| object["id"].as_str().map(str::to_string))
        .collect()
}

/// **A thing whose claim points at damage is served once, as every other thing is.**
#[tokio::test]
async fn pages_serve_a_thing_whose_claim_points_at_damage() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "The shed").await;
    s.add("project:beta", "The kitchen").await;
    s.add("project:gamma", "The garden").await;
    s.add("thing:gamma", "The bent wheel").await;
    s.add("thing:theta", "The spare tarp").await;
    s.fact_about("project:alpha", "needs the wheel", "about", "thing:gamma")
        .await;
    s.fact("project:beta", "the door sticks").await;
    s.fact("project:gamma", "the fence leans").await;
    story.merge_loop("thing:gamma", "thing:theta").await;

    let (mut read, mut offset) = (Vec::new(), 0);
    for _ in 0..6 {
        let args = json!({"kind": "project", "facts": true, "limit": 1, "offset": offset});
        let page = asked(&s, args).await;
        read.extend(ids(&page["objects"]));
        match page["not_shown"]["offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert_eq!(
        read,
        ["project:alpha", "project:beta", "project:gamma"],
        "each thing comes once"
    );
    let damaged = asked(&s, json!({"subject": "thing:gamma"})).await;
    let damaged = &damaged["objects"][0];
    assert_eq!(damaged["name"], "The bent wheel", "{damaged}");
    let line = damaged["fields"]["merge_loop"].as_str().unwrap_or_default();
    assert!(
        line.contains("thing:gamma") && line.contains("thing:theta"),
        "the line names what its merges name: {damaged}"
    );
}

/// **A neighbour that points at damage is reached beside the others.**
#[tokio::test]
async fn a_neighbour_that_points_at_damage_is_reached_beside_the_others() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "The shed").await;
    s.add("project:beta", "The kitchen").await;
    s.add("project:gamma", "The garden").await;
    s.add("thing:gamma", "The bent wheel").await;
    s.add("thing:theta", "The spare tarp").await;
    let takes = json!({"after": "project:alpha", "takes": "thing:gamma"});
    let one_claim = json!({"subject": "project:beta", "content": "comes later", "fields": takes});
    s.call("capture", one_claim).await;
    s.fact_about(
        "project:gamma",
        "comes after the shed",
        "about",
        "project:alpha",
    )
    .await;
    story.merge_loop("thing:gamma", "thing:theta").await;

    let args = json!({"subject": "project:alpha", "follow": {"direction": "in"}});
    let found = asked(&s, args).await;
    assert_eq!(ids(&found["objects"]), ["project:alpha"], "{found}");
    let mut reached = ids(&found["objects"][0]["connected"]);
    reached.sort();
    assert_eq!(reached, ["project:beta", "project:gamma"], "{found}");

    let page = story.page("project:alpha").await;
    page.says("project:gamma").says("project:beta");
}

/// Work that waits on damaged work waits on it as on any other, and the damaged work is
/// ready or not by what it holds itself.
#[tokio::test]
async fn ready_work_is_served_beside_work_that_waits_on_damage() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    for (slug, name) in [
        ("sigma", "Hang the door"),
        ("phi", "Sand the floor"),
        ("zeta", "Buy a hinge"),
        ("kappa", "Rent a saw"),
    ] {
        s.call(
            "add_entity",
            json!({"kind": "work", "handle": slug, "name": name,
            "source": "user-named", "sets": {"status": "next"}}),
        )
        .await;
    }
    let waits = json!({"handle": "work:sigma", "sets": {"depends_on": "work:zeta"}});
    s.call("update_entity", waits).await;
    story.merge_loop("work:zeta", "work:kappa").await;

    let found = asked(&s, json!({"view": "ready"})).await;
    let mut ready = ids(&found["objects"]);
    ready.sort();
    assert_eq!(ready, ["work:kappa", "work:phi", "work:zeta"], "{found}");
}

/// **The front page holds back nothing for damage**: a thread that names a damaged thing
/// is owed as before.
#[tokio::test]
async fn the_front_page_shows_what_names_a_damaged_thing() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:gamma", "The bent wheel").await;
    s.add("thing:theta", "The spare tarp").await;
    s.call(
        "add_entity",
        json!({"kind": "thread", "handle": "alpha", "name": "The flea market",
        "source": "user-named", "sets": {"decide_by": "2020-01-01", "stall": "thing:gamma"}}),
    )
    .await;
    story.merge_loop("thing:gamma", "thing:theta").await;

    let front = story.follow("/").await;
    front.says("thread:alpha");
}

/// **A thing the session knows by name does not carry its unread book past the ceiling.**
#[tokio::test]
async fn a_name_the_session_holds_does_not_push_its_book_past_the_ceiling() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "The shed").await;
    s.add("project:beta", "The kitchen").await;
    for n in 0..40 {
        let words = format!("plank {n}: {}", "it is cut and painted ".repeat(45));
        s.call(
            "capture",
            json!({"subject": "project:alpha", "content": words.trim(),
            "provenance": "testimony"}),
        )
        .await;
    }
    s.call("recall", json!({"subject": "project:alpha"})).await;

    let args = json!({"kind": "project", "facts": true});
    let (first, size) = s.answer_and_size("recall", args).await;
    assert!(size <= ANSWER_CEILING, "{size} characters");
    let shown = first["objects"][0]["facts"]
        .as_array()
        .expect("facts")
        .len();
    assert!(shown > 0 && shown < 40, "a part of the book: {shown}");
    let left = &first["objects"][0]["facts_not_shown"];
    assert_eq!(left["count"].as_u64(), Some(40 - shown as u64), "{left}");
}

/// **A book the session has read without its details is new to it when it asks for them**, so it
/// comes in parts again.
#[tokio::test]
async fn a_book_read_without_its_details_comes_in_parts_when_they_are_asked_for() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "The shed").await;
    s.add("project:beta", "The kitchen").await;
    for n in 0..40 {
        let details = "it is cut and painted ".repeat(45);
        s.call(
            "capture",
            json!({"subject": "project:alpha", "content": format!("plank {n}"),
            "details": details.trim(), "provenance": "testimony"}),
        )
        .await;
    }
    s.call("recall", json!({"kind": "project", "facts": true}))
        .await;

    let args = json!({"kind": "project", "facts": true, "details": true});
    let (first, size) = s.answer_and_size("recall", args).await;
    assert!(size <= ANSWER_CEILING, "{size} characters");
    let facts = &first["objects"][0]["facts"];
    let shown = facts.as_array().expect("facts").len();
    assert!(shown > 0 && shown < 40, "a part of the book: {shown}");
    let left = &first["objects"][0]["facts_not_shown"];
    assert_eq!(left["count"].as_u64(), Some(40 - shown as u64), "{left}");
}

/// **The call a browse names for older writes reads older writes**, on a list whose entries a
/// read of it alone counts first.
#[tokio::test]
async fn the_call_a_browse_names_reads_the_older_writes_of_a_key() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("list:packing", "Packing").await;
    s.add("list:tools", "Tools").await;
    for entry in ["the tent", "the lamp", "the stove"] {
        s.fact("list:packing", entry).await;
    }
    for color in ["red", "green", "blue"] {
        s.call(
            "update_entity",
            json!({"handle": "list:packing", "sets": {"tag": color}}),
        )
        .await;
    }
    let browse = json!({"kind": "list", "history": "tag", "history_most": 1});
    let found = asked(&s, browse).await;
    let history = &found["objects"][0]["history"];
    assert_eq!(history["writes"][0]["value"], "blue", "{found}");
    let left = &history["not_shown"];
    assert_eq!(left["count"], 2, "{found}");
    let how = left["how_to_proceed"].as_str().expect("words");
    assert!(
        how.contains("repeat this call with subject: list:packing and offset:"),
        "{how}"
    );
    assert!(how.ends_with(" to read them"), "{how}");

    let next = json!({"subject": "list:packing", "history": "tag", "offset": left["offset"]});
    let rest = asked(&s, next).await;
    let writes = rest["objects"][0]["history"]["writes"]
        .as_array()
        .expect("the older writes");
    let values: Vec<_> = writes.iter().map(|write| &write["value"]).collect();
    assert_eq!(values, ["red", "green"], "{rest}");
}

/// **A browse of runs is cut by the ceiling too**, and says how many wordings it left out.
#[tokio::test]
async fn a_browse_of_runs_cuts_a_long_journal_and_says_so() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.journal(&"k".repeat(1_000)).await;
    for n in 1..40 {
        let words = format!("{n:02} {}", "k".repeat(1_000));
        s.call("amend_journal", json!({"entry": words})).await;
    }
    let args =
        json!({"kind": "session", "history": "journal", "history_most": 100, "reship": true});
    let (found, size) = s.answer_and_size("recall", args).await;
    assert!(size <= ANSWER_CEILING, "{size} characters");
    let history = &found["objects"][0]["history"];
    let (shown, all) = (history["shown"].as_u64(), history["count"].as_u64());
    assert!(
        shown.is_some_and(|shown| shown > 0) && shown < all,
        "{shown:?} of {all:?}"
    );
    let left = history["not_shown"]["count"].as_u64();
    assert_eq!(
        left,
        all.zip(shown).map(|(all, shown)| all - shown),
        "{}",
        history["not_shown"]
    );
}

/// Runs answer to the filters every other kind answers to.
#[tokio::test]
async fn a_browse_of_runs_takes_the_filters_every_kind_takes() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.journal("mended the tarps").await;
    let roots = asked(&s, json!({"kind": "session", "roots": true})).await;
    assert_eq!(roots["count"], 0, "a run sits under its bot: {roots}");

    let order = json!({"kind": "session", "order": {"key": "never_seen"}});
    s.refused("recall", order).await.says("never_seen");
}

/// A run found by a type says which of its keys it lacks.
#[tokio::test]
async fn a_run_found_by_a_type_says_what_it_lacks() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.journal("mended the tarps").await;
    s.call(
        "declare_type",
        json!({"name": "outing", "fields": [
            {"key": "state", "holds": "text"}, {"key": "weather", "holds": "text"},
        ]}),
    )
    .await;
    let found = asked(&s, json!({"kind": "session", "answers_type": "outing"})).await;
    let answers = &found["objects"][0]["answers"];
    assert!(answers.to_string().contains("weather"), "{found}");
}

/// A space around a key names the key.
#[tokio::test]
async fn a_space_around_the_key_of_a_census_changes_nothing() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.call(
        "add_entity",
        json!({"kind": "thing", "handle": "red-kite", "name": "The red kite",
        "source": "user-named", "sets": {"color": "red"}}),
    )
    .await;
    let found = asked(&s, json!({"kind": "thing", "values": " color "})).await;
    assert_eq!(found["values"]["in_use"][0]["value"], "red", "{found}");
}

/// A browse by the source of its claims counts the details it left out.
#[tokio::test]
async fn a_browse_of_what_rests_on_a_claim_counts_the_details_left_out() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "The shed").await;
    let source = s.fact("project:alpha", "the roof leaks").await;
    let rests = json!({"subject": "project:alpha", "content": "a tarp is needed",
        "details": "two metres by three", "provenance": "inference", "derived_from": source});
    s.call("capture", rests).await;
    let found = asked(&s, json!({"kind": "project", "built_on": source})).await;
    assert_eq!(found["details_left_out"]["count"], 1, "{found}");
}

/// **A lesson about a claim waits for a page that shows one.**
#[tokio::test]
async fn an_empty_page_spends_no_lesson_about_claims() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:marge", "Marge").await;
    s.fact("person:marge", "rides the blue bike").await;
    s.add("bot:gamma", "Gamma").await;
    s.add("bot:delta", "Delta").await;
    let reader = story.as_bot("bot:gamma").await;
    let whole = reader
        .call("recall", json!({"subject": "person:marge", "facts": true}))
        .await;
    let taught = whole.teachings();
    assert!(
        !taught.is_empty(),
        "a first claim teaches something: {}",
        whole.raw()
    );

    let late = story.as_bot("bot:delta").await;
    let past =
        json!({"subject": "person:marge", "facts": true, "record_keys": ["content"], "offset": 1});
    late.call("recall", past).await;
    let whole = late
        .call("recall", json!({"subject": "person:marge", "facts": true}))
        .await;
    assert_eq!(whole.teachings(), taught, "{}", whole.raw());
}

/// **What a page counts as left out is of the whole thing**, and the page says so.
#[tokio::test]
async fn a_page_says_that_its_count_of_details_is_of_the_whole_thing() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "The shed").await;
    s.fact("project:alpha", "the roof leaks").await;
    let detailed = json!({"subject": "project:alpha", "content": "a tarp is needed",
        "details": "two metres by three", "provenance": "testimony"});
    s.call("capture", detailed).await;
    let ask = |limit: u32| json!({"subject": "project:alpha", "facts": true, "limit": limit});
    let page = asked(&s, ask(1)).await;
    assert_eq!(page["details_left_out"]["count"], 1, "{page}");
    assert!(
        page["details_left_out"]["of"]
            .as_str()
            .is_some_and(|of| of.contains("not this page"))
    );
    let whole = asked(&s, ask(5)).await;
    assert!(whole["details_left_out"].get("of").is_none(), "{whole}");
}

/// **A question that keeps one list reads that list by its entries**, as its name does.
#[tokio::test]
async fn a_browse_that_keeps_one_list_is_cut_by_its_entries() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("list:packing", "Packing").await;
    for entry in ["the tent", "the lamp", "the stove", "the rope", "the map"] {
        s.fact("list:packing", entry).await;
    }
    let texts = |found: &Value| -> Vec<String> {
        let entries = found["objects"][0]["entries"].as_array().expect("entries");
        entries
            .iter()
            .map(|entry| entry["text"].as_str().expect("words").to_string())
            .collect()
    };
    let first = asked(&s, json!({"kind": "list", "limit": 3})).await;
    assert_eq!(
        texts(&first),
        ["the tent", "the lamp", "the stove"],
        "{first}"
    );
    assert_eq!(first["not_shown"]["offset"], 3, "{first}");
    let rest = asked(&s, json!({"kind": "list", "limit": 3, "offset": 3})).await;
    assert_eq!(texts(&rest), ["the rope", "the map"], "{rest}");
    assert!(rest.get("not_shown").is_none(), "{rest}");

    s.add("list:errands", "Errands").await;
    let both = asked(&s, json!({"kind": "list", "limit": 1})).await;
    assert_eq!(
        ids(&both["objects"]),
        ["list:errands"],
        "two lists are counted as lists: {both}"
    );
    assert_eq!(both["not_shown"]["offset"], 1, "{both}");
}

/// A key that only the things under others hold is a key a browse of the roots may order by.
#[tokio::test]
async fn the_roots_are_ordered_by_a_key_that_only_their_children_hold() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:tent", "Tent").await;
    s.call(
        "add_entity",
        json!({"kind": "thing", "handle": "peg", "name": "Peg",
        "source": "user-named", "parent": "thing:tent", "sets": {"color": "red"}}),
    )
    .await;
    let order = json!({"kind": "thing", "roots": true, "order": {"key": "color"}});
    let found = asked(&s, order).await;
    assert_eq!(ids(&found["objects"]), ["thing:tent"], "{found}");
}

/// **A page that ends before the thing whose claim was traced says so**, with the way to it.
#[tokio::test]
async fn a_page_without_the_writes_it_was_asked_for_says_where_they_are() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "The shed").await;
    s.add("project:beta", "The kitchen").await;
    let written = s.fact("project:beta", "the door sticks").await;
    let page = |offset: u64| {
        json!({
            "kind": "project", "facts": true, "history_record": written, "limit": 1, "offset": offset,
        })
    };
    let before = asked(&s, page(0)).await;
    assert_eq!(ids(&before["objects"]), ["project:alpha"], "{before}");
    let said = before["record_history_unreached"]
        .as_str()
        .expect("the note");
    assert!(said.contains("subject: project:beta"), "{said}");

    let there = asked(&s, page(1)).await;
    assert_eq!(there["objects"][0]["record_history"]["count"], 1, "{there}");
    assert!(there.get("record_history_unreached").is_none(), "{there}");
}

/// What a kind has to declare first is said in the words of the refusal, with no label before it.
#[tokio::test]
async fn why_a_kind_was_left_out_is_said_plainly() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:tent", "Tent").await;
    s.call(
        "update_entity",
        json!({"handle": "thing:tent", "sets": {"cadence_days": "7"}}),
    )
    .await;
    let found = asked(&s, json!({"where": "cadence_days > 5"})).await;
    let because = found["left_out_unlicensed"][0]["because"]
        .as_str()
        .expect("why");
    assert!(
        because.starts_with("'greater' (>) needs a type"),
        "{because}"
    );
}

/// Runs asked for under another bot leave the asker's own out, and say how many.
#[tokio::test]
async fn runs_asked_of_another_bot_count_the_ones_of_the_asker() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.journal("mended the tarps").await;
    s.add("bot:gamma", "Gamma").await;
    let found = asked(&s, json!({"kind": "session", "parent": "bot:gamma"})).await;
    assert_eq!(found["count"], 0, "{found}");
    assert_eq!(found["own_runs_excluded"], 1, "{found}");
    let looked = found["searched"].as_str().expect("what was looked through");
    assert!(
        looked.contains("1 of your own runs, which the filters do not match"),
        "{looked}"
    );
}

/// **The operator's own words are read from their record while it is damaged**: what they
/// call finished is neither ready nor owed, and the record says of itself what is wrong.
#[tokio::test]
async fn the_operators_words_still_decide_while_their_record_is_damaged() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.call(
        "add_entity",
        json!({"kind": "work", "handle": "sigma", "name": "Sand the floor",
        "source": "user-named", "sets": {"status": "shipped", "decide_by": "2020-01-01"}}),
    )
    .await;
    s.call(
        "capture",
        json!({"subject": "topic:instance", "content": "what finished means here",
        "provenance": "testimony", "sets": {"status_word/shipped": "done"}}),
    )
    .await;
    let ready = asked(&s, json!({"view": "ready"})).await;
    assert_eq!(
        ready["count"], 0,
        "it is finished in the operator's word: {ready}"
    );

    s.add("topic:flea", "Flea").await;
    story.merge_loop("topic:flea", "topic:instance").await;
    for question in [
        json!({"view": "ready"}),
        json!({"view": "plan"}),
        json!({"kind": "work", "overdue": {}}),
        json!({"subject": "work:sigma", "overdue": {}}),
    ] {
        let found = asked(&s, question.clone()).await;
        assert!(ids(&found["objects"]).is_empty(), "{question}: {found}");
    }
    let plain = asked(&s, json!({"kind": "work"})).await;
    assert_eq!(
        ids(&plain["objects"]),
        ["work:sigma"],
        "a plain read needs no words: {plain}"
    );
    let record = asked(&s, json!({"subject": "topic:instance"})).await;
    let record = &record["objects"][0];
    assert_eq!(record["fields"]["status_word/shipped"], "done", "{record}");
    assert!(record["fields"]["merge_loop"].is_string(), "{record}");
}
