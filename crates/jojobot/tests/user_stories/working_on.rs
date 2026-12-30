//! "Keeping track in a clean way of what a bot is doing is important to me."
//!
//! A bot's `working_on` points at the thing it is doing now. A session declares
//! or clears it through `journal`, and moving work the bot owns to `now` fills
//! it. A reader sees the thing only while the session that wrote it is live.
//!
//! The roster names are the cast: bots are Otto and the assistant the software ships, pieces of work are
//! written in Greek letters.

use serde_json::json;

use super::dsl::{Session, Story};

/// What the bot holds under `working_on` as a reader sees it, or none.
async fn working_on(reader: &Session, bot: &str) -> Option<String> {
    let read = reader.call("recall", json!({"subject": bot})).await;
    read.json()["objects"][0]["fields"]["working_on"]
        .as_str()
        .map(str::to_string)
}

/// Otto owns a piece of work and says in his journal that he is on it.
async fn otto_frames_the_walls(otto: &Session) {
    otto.add("work:frame-the-walls", "Frame the walls").await;
    otto.call(
        "journal",
        json!({"entry": "picked up the framing", "working_on": "work:frame-the-walls"}),
    )
    .await;
}

/// Otto wraps the session that wrote what he is working on.
async fn otto_wraps_up(otto: &Session) {
    otto.call("wrap_session", json!({"story": "done for now"}))
        .await;
}

/// **A session declares what its bot is doing, and any reader sees it.** The
/// paired negative is the bot before it declares: no key, not an empty one.
#[tokio::test]
async fn a_session_declares_what_its_bot_is_working_on() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("work:frame-the-walls", "Frame the walls").await;
    let reader = story.as_bot("bot:assistant").await;
    assert_eq!(working_on(&reader, "bot:otto").await, None);

    otto.call(
        "journal",
        json!({"entry": "picked up the framing", "working_on": "work:frame-the-walls"}),
    )
    .await;

    assert_eq!(
        working_on(&reader, "bot:otto").await.as_deref(),
        Some("work:frame-the-walls")
    );
}

/// **A session clears it with an empty `working_on`**, and the key goes away
/// rather than reading as an empty string.
#[tokio::test]
async fn a_session_clears_what_its_bot_was_working_on() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;
    otto_frames_the_walls(&otto).await;
    assert_eq!(
        working_on(&otto, "bot:otto").await.as_deref(),
        Some("work:frame-the-walls")
    );

    otto.call(
        "journal",
        json!({"entry": "put the framing down", "working_on": ""}),
    )
    .await;

    assert_eq!(working_on(&otto, "bot:otto").await, None);
}

/// A piece of work owned by `owner`, waiting its turn.
async fn owned_work(s: &Session, handle: &str, name: &str, owner: &str) -> String {
    s.add(handle, name).await;
    let made = s
        .call(
            "capture",
            json!({"subject": handle, "content": "waits its turn",
                   "sets": {"owner": owner, "status": "next"}}),
        )
        .await;
    made.json()["address"]
        .as_str()
        .expect("an address")
        .to_string()
}

/// **Moving work the bot owns to `now` points the bot at it**, with no call to
/// `journal`. The paired negative is a move to any other status.
#[tokio::test]
async fn capturing_owned_work_as_now_fills_working_on() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;
    owned_work(&otto, "work:frame-the-walls", "Frame the walls", "bot:otto").await;
    otto.call(
        "capture",
        json!({"subject": "work:frame-the-walls", "content": "queued behind others",
               "provenance": "testimony", "sets": {"status": "waiting"}}),
    )
    .await;
    assert_eq!(working_on(&otto, "bot:otto").await, None);

    otto.call(
        "capture",
        json!({"subject": "work:frame-the-walls", "content": "starting it",
               "provenance": "testimony", "sets": {"status": "now"}}),
    )
    .await;

    assert_eq!(
        working_on(&otto, "bot:otto").await.as_deref(),
        Some("work:frame-the-walls")
    );
}

/// **An edit that moves owned work to `now` fills it the same way.**
#[tokio::test]
async fn editing_owned_work_to_now_fills_working_on() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;
    let address = owned_work(&otto, "work:frame-the-walls", "Frame the walls", "bot:otto").await;
    assert_eq!(working_on(&otto, "bot:otto").await, None);

    otto.call(
        "update_fact",
        json!({"address": address, "sets": {"status": "now"}}),
    )
    .await;

    assert_eq!(
        working_on(&otto, "bot:otto").await.as_deref(),
        Some("work:frame-the-walls")
    );
}

/// **An edit of the thing that moves owned work to `now` fills it the same
/// way**, and an edit that moves it to another status fills nothing.
#[tokio::test]
async fn editing_the_owned_thing_to_now_fills_working_on() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;
    owned_work(&otto, "work:frame-the-walls", "Frame the walls", "bot:otto").await;

    otto.call(
        "update_entity",
        json!({"handle": "work:frame-the-walls", "sets": {"status": "waiting"}}),
    )
    .await;
    assert_eq!(working_on(&otto, "bot:otto").await, None);

    otto.call(
        "update_entity",
        json!({"handle": "work:frame-the-walls", "sets": {"status": "now"}}),
    )
    .await;

    assert_eq!(
        working_on(&otto, "bot:otto").await.as_deref(),
        Some("work:frame-the-walls")
    );
}

/// **Work created at `now` by the bot that owns it fills it too**, and work
/// created at `now` for another owner fills nothing.
#[tokio::test]
async fn creating_owned_work_as_now_fills_working_on() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;

    otto.call(
        "add_entity",
        json!({"handle": "work:pour-the-slab", "kind": "work", "name": "Pour the slab",
               "source": "user-named", "sets": {"owner": "bot:assistant", "status": "now"}}),
    )
    .await;
    assert_eq!(working_on(&otto, "bot:otto").await, None);

    otto.call(
        "add_entity",
        json!({"handle": "work:frame-the-walls", "kind": "work", "name": "Frame the walls",
               "source": "user-named", "sets": {"owner": "bot:otto", "status": "now"}}),
    )
    .await;

    assert_eq!(
        working_on(&otto, "bot:otto").await.as_deref(),
        Some("work:frame-the-walls")
    );
}

/// **Another bot moving the work fills nothing for its owner**, and nothing for
/// itself, because it does not own the work.
#[tokio::test]
async fn another_bot_moving_the_work_fills_nothing() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    let address = owned_work(&otto, "work:frame-the-walls", "Frame the walls", "bot:otto").await;
    let other = story.as_bot("bot:assistant").await;

    other
        .call(
            "update_fact",
            json!({"address": address, "sets": {"status": "now"}}),
        )
        .await;

    assert_eq!(working_on(&other, "bot:otto").await, None);
    assert_eq!(working_on(&other, "bot:assistant").await, None);
}

/// **A rename of the thing keeps the link**, and the bot reads the new handle.
#[tokio::test]
async fn renaming_the_thing_keeps_working_on() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;
    otto_frames_the_walls(&otto).await;

    otto.call(
        "rename_entity",
        json!({"handle": "work:frame-the-walls", "to": "work:lay-the-tiles"}),
    )
    .await;

    assert_eq!(
        working_on(&otto, "bot:otto").await.as_deref(),
        Some("work:lay-the-tiles")
    );
}

/// **After the writing session wraps, a reader sees no `working_on`**, and the
/// answer says why the key is not there. The paired positive is the same read
/// before the wrap.
#[tokio::test]
async fn a_wrapped_session_leaves_working_on_unknown() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto_frames_the_walls(&otto).await;
    let reader = story.as_bot("bot:assistant").await;
    assert_eq!(
        working_on(&reader, "bot:otto").await.as_deref(),
        Some("work:frame-the-walls")
    );

    otto_wraps_up(&otto).await;

    let after = reader.call("recall", json!({"subject": "bot:otto"})).await;
    assert_eq!(
        after.json()["objects"][0]["fields"]["working_on"],
        json!(null)
    );
    assert!(
        after.json()["working_on_note"].is_string(),
        "{}",
        after.json()
    );
    let backed = reader
        .call("recall", json!({"subject": "bot:otto", "backing": true}))
        .await;
    assert_eq!(
        backed.json()["objects"][0]["fields_backing"]["working_on"],
        json!(null)
    );
}

/// **The bot's own page shows the key while the writing session is live and
/// says it is unknown after the wrap**, the same answer a `recall` gives.
#[tokio::test]
async fn the_page_of_a_bot_shows_working_on_only_while_its_session_is_live() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto_frames_the_walls(&otto).await;
    let live = story.page("bot:otto").await;
    live.section("fields")
        .says("working_on")
        .says("work:frame-the-walls");
    live.never_says("working-on-unknown");
    // The record that set it is listed, and while the session is live it carries
    // no stale mark.
    live.says("working_on = work:frame-the-walls");
    live.never_says("working_on_stale");

    otto_wraps_up(&otto).await;

    let after = story.page("bot:otto").await;
    after.never_says("history=working_on");
    after.says("working-on-unknown");
    // The page lists the record as `recall` does, marked stale, so the value it
    // still carries as history is not read as what the bot is doing now.
    after.says("working_on = work:frame-the-walls");
    after.says("working_on_stale");
}

/// **Only work fills it.** A project the bot owns, moved to `now`, points the
/// bot at nothing.
#[tokio::test]
async fn a_project_moved_to_now_does_not_fill_working_on() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("project:atlas", "Atlas").await;

    otto.call(
        "capture",
        json!({"subject": "project:atlas", "content": "starting it",
               "sets": {"owner": "bot:otto", "status": "now"}}),
    )
    .await;

    assert_eq!(working_on(&otto, "bot:otto").await, None);
}

/// **A handle that names nothing is refused with the entry unwritten**, so the
/// call can be sent again whole.
#[tokio::test]
async fn a_working_on_that_names_nothing_is_refused() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;

    otto.refused(
        "journal",
        json!({"entry": "picked up a ghost", "working_on": "work:ghost"}),
    )
    .await
    .says("\"wrote\":false")
    .says("work:ghost");

    assert_eq!(working_on(&otto, "bot:otto").await, None);
}

/// **Moving owned work to a word the instance maps to `now` fills `working_on`
/// as `now` does**, and a word mapped to anything else, or to nothing, fills
/// nothing.
#[tokio::test]
async fn a_word_the_instance_maps_to_now_fills_working_on_and_no_other_word_does() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;
    for (handle, name) in [
        ("work:frame-the-walls", "Frame the walls"),
        ("work:pour-the-slab", "Pour the slab"),
        ("work:paint-the-door", "Paint the door"),
    ] {
        owned_work(&otto, handle, name, "bot:otto").await;
    }
    otto.call(
        "capture",
        json!({"subject": "topic:instance", "content": "what the columns mean here",
               "sets": {"status_word/doing": "now", "status_word/later": "next"}}),
    )
    .await;
    let move_to = |thing: &'static str, word: &'static str| {
        let otto = &otto;
        async move {
            otto.call(
                "capture",
                json!({"subject": thing, "content": "moved", "sets": {"status": word}}),
            )
            .await;
        }
    };

    move_to("work:pour-the-slab", "later").await;
    move_to("work:paint-the-door", "whenever").await;
    assert_eq!(working_on(&otto, "bot:otto").await, None);

    move_to("work:frame-the-walls", "doing").await;
    assert_eq!(
        working_on(&otto, "bot:otto").await.as_deref(),
        Some("work:frame-the-walls")
    );
}

/// How the session that said what a bot is working on is gone.
#[derive(Clone, Copy)]
enum Writer {
    /// Still running.
    Live,
    /// Wrapped, with its story told.
    Wrapped,
    /// Stopped without a wrap, and swept by a later boot.
    Abandoned,
}

/// A bot that said it works on `work:frame-the-walls`, and a reader of another bot. The
/// story is handed back so it outlives the reads.
async fn a_bot_on_the_framing(writer: Writer) -> (Story, Session) {
    match writer {
        Writer::Live | Writer::Wrapped => {
            let (story, otto) = Story::begin_with_session("bot:otto").await;
            otto.add("work:frame-the-walls", "Frame the walls").await;
            otto.call(
                "journal",
                json!({"entry": "picked up the framing", "working_on": "work:frame-the-walls"}),
            )
            .await;
            if matches!(writer, Writer::Wrapped) {
                otto.call("wrap_session", json!({"story": "done for now"}))
                    .await;
            }
            let reader = story.as_bot("bot:assistant").await;
            (story, reader)
        }
        Writer::Abandoned => {
            let june = Story::begin_pretending_it_is("bot:otto", "2026-06-01").await;
            let sitting = june.session().await;
            sitting.add("work:frame-the-walls", "Frame the walls").await;
            sitting
                .call(
                    "journal",
                    json!({"entry": "picked up the framing", "working_on": "work:frame-the-walls"}),
                )
                .await;
            // The sitting ends without a wrap. A boot a month later sweeps it.
            let july = june.restarted_pretending_it_is("2026-07-20").await;
            let _ = july.full_boot().await;
            let reader = july.as_bot("bot:assistant").await;
            (july, reader)
        }
    }
}

/// The handles of the bots a `recall` of kind bot returns.
async fn bots_answering(reader: &Session, asked: serde_json::Value) -> Vec<String> {
    let mut args = json!({"kind": "bot"});
    for (key, value) in asked.as_object().expect("an object") {
        args[key] = value.clone();
    }
    let answer = reader.call("recall", args).await;
    answer.json()["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .filter_map(|object| object["id"].as_str().map(str::to_string))
        .collect()
}

/// **A filter on `working_on` sees the gated value.** A bot whose writer is gone
/// is not returned by a filter that asks for the thing, in either form of it, and
/// is returned by one that asks for a bot working on nothing. While the writer is
/// live it is the other way round.
async fn the_filters_see_the_gated_value(writer: Writer) {
    let (_story, reader) = a_bot_on_the_framing(writer).await;
    let live = matches!(writer, Writer::Live);
    let asks_for_it = json!({"where": "working_on = work:frame-the-walls"});
    let asks_by_field = json!({"fields": [{"key": "working_on", "value": "work:frame-the-walls"}]});
    let asks_for_none = json!({"where": "!working_on"});

    for asked in [asks_for_it, asks_by_field] {
        let found = bots_answering(&reader, asked.clone()).await;
        assert_eq!(
            found.iter().any(|bot| bot == "bot:otto"),
            live,
            "{asked}: {found:?}"
        );
    }
    let found = bots_answering(&reader, asks_for_none).await;
    assert_eq!(
        found.iter().any(|bot| bot == "bot:otto"),
        !live,
        "a bot working on nothing: {found:?}"
    );
}

#[tokio::test]
async fn the_filters_return_a_bot_while_its_writer_is_live() {
    the_filters_see_the_gated_value(Writer::Live).await;
}

#[tokio::test]
async fn the_filters_do_not_return_a_bot_whose_writer_wrapped() {
    the_filters_see_the_gated_value(Writer::Wrapped).await;
}

#[tokio::test]
async fn the_filters_do_not_return_a_bot_whose_writer_was_abandoned() {
    the_filters_see_the_gated_value(Writer::Abandoned).await;
}

/// **A paged read of the bots working on a thing shows each once, whatever the
/// index says of a bot whose writer is gone.** The index holds the stored value,
/// so it returns the bot; the read of its fields leaves `working_on` out, the bot
/// fails the filter, and it is not an object of the answer. The pages go on from
/// where the walk stopped, so no object repeats and none is skipped.
#[tokio::test]
async fn a_paged_read_of_the_bots_on_a_thing_shows_each_once_past_a_bot_whose_writer_wrapped() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("work:frame-the-walls", "Frame the walls").await;
    for (handle, name) in [
        ("bot:alpha", "Alpha"),
        ("bot:gamma", "Gamma"),
        ("bot:omega", "Omega"),
        ("bot:upsilon", "Upsilon"),
    ] {
        otto.add(handle, name).await;
    }
    // Omega and upsilon hold enough claims that one page cannot hold both.
    for handle in ["bot:omega", "bot:upsilon"] {
        for n in 0..70 {
            otto.call(
                "capture",
                json!({"subject": handle, "provenance": "testimony",
                       "content": format!("note {n} on {handle}, long enough to take room in a page of the answer")}),
            )
            .await;
        }
    }
    for handle in ["bot:alpha", "bot:gamma", "bot:omega", "bot:upsilon"] {
        let bot = story.as_bot(handle).await;
        bot.call(
            "journal",
            json!({"entry": "picked up the framing", "working_on": "work:frame-the-walls"}),
        )
        .await;
        // Gamma's writer wraps, so its stored working_on is not shown.
        if handle == "bot:gamma" {
            bot.call("wrap_session", json!({"story": "done for now"}))
                .await;
        }
    }

    let reader = story.as_bot("bot:assistant").await;
    let mut seen: Vec<String> = Vec::new();
    let mut offset = 0u64;
    let mut pages = 0;
    loop {
        let page = reader
            .call(
                "recall",
                json!({"where": "working_on = work:frame-the-walls", "facts": true, "offset": offset}),
            )
            .await
            .json();
        for object in page["objects"].as_array().expect("objects") {
            seen.push(object["id"].as_str().expect("an id").to_string());
        }
        pages += 1;
        match page["not_shown"]["offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
        assert!(pages < 8, "the pages never end: {seen:?}");
    }
    assert!(pages > 1, "the setup: one page cannot hold the answer");
    assert_eq!(
        seen,
        ["bot:alpha", "bot:omega", "bot:upsilon"],
        "each bot working on the framing once, in order, and not the one whose writer wrapped"
    );
}

/// **The records of a bot do not serve a stale working-on record as current.**
/// The record that set the key says its session is gone, and while the writer is
/// live it says nothing of the kind.
async fn the_records_mark_a_stale_working_on(writer: Writer) {
    let (_story, reader) = a_bot_on_the_framing(writer).await;
    let live = matches!(writer, Writer::Live);

    let answer = reader
        .call("recall", json!({"subject": "bot:otto", "facts": true}))
        .await;
    let facts = answer.json()["objects"][0]["facts"].clone();
    let setting: Vec<&serde_json::Value> = facts
        .as_array()
        .expect("facts")
        .iter()
        .filter(|fact| fact["sets"]["working_on"].is_string())
        .collect();
    assert_eq!(setting.len(), 1, "one record sets it: {facts}");
    assert_eq!(
        setting[0]["working_on_stale"].as_bool().unwrap_or(false),
        !live,
        "{}",
        setting[0]
    );
}

#[tokio::test]
async fn the_records_do_not_mark_a_live_working_on() {
    the_records_mark_a_stale_working_on(Writer::Live).await;
}

#[tokio::test]
async fn the_records_mark_a_working_on_whose_writer_wrapped() {
    the_records_mark_a_stale_working_on(Writer::Wrapped).await;
}

#[tokio::test]
async fn the_records_mark_a_working_on_whose_writer_was_abandoned() {
    the_records_mark_a_stale_working_on(Writer::Abandoned).await;
}

/// **The page of a view that selects on `working_on` answers as `recall` does.**
/// The bot is on the page while its writer is live, and is not once it wrapped.
#[tokio::test]
async fn the_page_of_a_view_selecting_on_working_on_leaves_out_a_bot_whose_writer_wrapped() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto_frames_the_walls(&otto).await;
    otto.call(
        "add_entity",
        json!({"kind": "view", "root": true, "handle": "on-the-framing", "name": "On the framing",
               "source": "user-named",
               "sets": {"selects": "bot", "where": "working_on = work:frame-the-walls"}}),
    )
    .await;
    story.page("view:on-the-framing").await.says("bot:otto");

    otto_wraps_up(&otto).await;

    story
        .page("view:on-the-framing")
        .await
        .never_says("bot:otto");
}

/// **A follow that reaches a bot shows its `working_on` only while the session
/// that said it is live.** The piece of work names the bot as its owner, so a
/// walk out from the work reaches the bot by a link that does not depend on
/// `working_on` itself. The bot is reached in every case; what it holds under
/// `working_on` is the question.
async fn a_follow_reaches_a_bot(writer: Writer) {
    let (_story, reader) = a_bot_on_the_framing(writer).await;
    reader
        .call(
            "capture",
            json!({"subject": "work:frame-the-walls", "content": "owned by otto",
                   "sets": {"owner": "bot:otto"}}),
        )
        .await;
    let walked = reader
        .call(
            "recall",
            json!({"subject": "work:frame-the-walls", "follow": {"direction": "out"}}),
        )
        .await;
    let body = walked.json();
    let reached = body["objects"][0]["connected"]
        .as_array()
        .and_then(|all| all.iter().find(|one| one["id"] == "bot:otto"))
        .unwrap_or_else(|| panic!("the walk reaches the bot: {body}"));
    let live = matches!(writer, Writer::Live);
    assert_eq!(
        reached["fields"]["working_on"].as_str(),
        live.then_some("work:frame-the-walls"),
        "{reached}"
    );
}

#[tokio::test]
async fn a_follow_shows_working_on_on_a_bot_whose_writer_is_live() {
    a_follow_reaches_a_bot(Writer::Live).await;
}

#[tokio::test]
async fn a_follow_shows_no_working_on_on_a_bot_whose_writer_wrapped() {
    a_follow_reaches_a_bot(Writer::Wrapped).await;
}

#[tokio::test]
async fn a_follow_shows_no_working_on_on_a_bot_whose_writer_was_abandoned() {
    a_follow_reaches_a_bot(Writer::Abandoned).await;
}

/// **The page of a bot answers as `recall` does after its writer was abandoned.**
/// The stored link is history, so the page says the current work is unknown.
#[tokio::test]
async fn the_page_of_a_bot_says_working_on_is_unknown_after_its_writer_was_abandoned() {
    let (story, _reader) = a_bot_on_the_framing(Writer::Abandoned).await;
    let page = story.page("bot:otto").await;
    page.never_says("history=working_on");
    page.says("working-on-unknown");
}

/// **Two bots that each said what they work on, one whose writer then wrapped.**
/// Otto's stored value sorts before Alpha's, so an order that read it would put
/// Otto first. The claim on the thread names both, so a walk reaches both.
async fn a_stale_bot_beside_a_live_one() -> (Story, Session) {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:alpha", "Alpha").await;
    otto.add("thread:gamma", "Gamma").await;
    otto_frames_the_walls(&otto).await;
    otto.add("work:pour-the-slab", "Pour the slab").await;
    let alpha = story.as_bot("bot:alpha").await;
    alpha
        .call(
            "journal",
            json!({"entry": "picked up the slab", "working_on": "work:pour-the-slab"}),
        )
        .await;
    otto.call(
        "capture",
        json!({"subject": "thread:gamma", "content": "both are on the site",
               "refs": ["bot:alpha", "bot:otto"]}),
    )
    .await;
    otto_wraps_up(&otto).await;
    let reader = story.as_bot("bot:assistant").await;
    (story, reader)
}

#[tokio::test]
async fn a_filter_on_the_working_on_key_leaves_out_a_stale_bot() {
    let (_story, reader) = a_stale_bot_beside_a_live_one().await;
    let found = bots_answering(&reader, json!({"fields": [{"key": "working_on"}]})).await;
    assert_eq!(found, ["bot:alpha"]);
}

/// **A value asked under any key does not match a value the answer would hide.**
#[tokio::test]
async fn a_filter_on_a_value_under_any_key_does_not_match_a_stale_bot() {
    let (_story, reader) = a_stale_bot_beside_a_live_one().await;
    let stale = bots_answering(
        &reader,
        json!({"fields": [{"value": "work:frame-the-walls"}]}),
    )
    .await;
    assert_eq!(stale, Vec::<String>::new());
    let live = bots_answering(
        &reader,
        json!({"fields": [{"value": "work:pour-the-slab"}]}),
    )
    .await;
    assert_eq!(live, ["bot:alpha"]);
}

#[tokio::test]
async fn a_where_membership_on_working_on_leaves_out_a_stale_bot() {
    let (_story, reader) = a_stale_bot_beside_a_live_one().await;
    let found = bots_answering(
        &reader,
        json!({"where": "working_on in (work:frame-the-walls, work:pour-the-slab)"}),
    )
    .await;
    assert_eq!(found, ["bot:alpha"]);
}

/// **A type whose key is `working_on` is answered by the gated value.**
#[tokio::test]
async fn a_type_on_working_on_is_not_answered_by_a_stale_bot() {
    let (_story, reader) = a_stale_bot_beside_a_live_one().await;
    reader
        .call(
            "declare_type",
            json!({"name": "busy", "fields": [{"key": "working_on", "holds": "text"}]}),
        )
        .await;
    let found = bots_answering(&reader, json!({"answers_type": "busy"})).await;
    assert_eq!(found, ["bot:alpha"]);
}

#[tokio::test]
async fn an_order_by_working_on_sorts_a_stale_bot_as_holding_none() {
    let (_story, reader) = a_stale_bot_beside_a_live_one().await;
    let found = bots_answering(&reader, json!({"order": {"key": "working_on"}})).await;
    assert_eq!(
        found.first().map(String::as_str),
        Some("bot:alpha"),
        "{found:?}"
    );
    assert!(found.iter().any(|bot| bot == "bot:otto"), "{found:?}");
}

#[tokio::test]
async fn the_values_of_working_on_do_not_count_a_stale_bot() {
    let (_story, reader) = a_stale_bot_beside_a_live_one().await;
    let answer = reader
        .call("recall", json!({"kind": "bot", "values": "working_on"}))
        .await;
    let in_use = answer.json()["values"]["in_use"].to_string();
    assert!(in_use.contains("work:pour-the-slab"), "{in_use}");
    assert!(!in_use.contains("work:frame-the-walls"), "{in_use}");
}

/// **A walk keeps by the gated value.** Without the filter it reaches both bots.
#[tokio::test]
async fn a_walk_kept_by_working_on_does_not_keep_a_stale_bot() {
    let (_story, reader) = a_stale_bot_beside_a_live_one().await;
    let reached = |keeping: serde_json::Value| {
        let reader = &reader;
        async move {
            let answer = reader
                .call(
                    "recall",
                    json!({"subject": "thread:gamma",
                           "follow": {"direction": "out", "keeping": keeping}}),
                )
                .await;
            let mut ids: Vec<String> = answer.json()["objects"][0]["connected"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|one| one["id"].as_str())
                .filter(|id| id.starts_with("bot:"))
                .map(str::to_string)
                .collect();
            ids.sort();
            ids
        }
    };
    assert_eq!(reached(json!([])).await, ["bot:alpha", "bot:otto"]);
    assert_eq!(reached(json!([{"key": "working_on"}])).await, ["bot:alpha"]);
}
