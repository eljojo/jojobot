//! "If the person changes in the meantime, I need the system to show me what's
//! updated."
//!
//! A session that was served a thing keeps how it stood. When another session
//! writes to it, the first session's next ordinary answer names the thing and
//! what changed; a search defers news unrelated to its hits. A session whose held
//! things did not change sees nothing extra, and its own writes are not news to it.
//!
//! The roster names are the cast: Homer and Lisa, and two bots.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// Otto holds Homer: he was recalled with his claims. Returns the story, Otto,
/// the other bot's session and the address of the claim on Homer.
async fn otto_holds_homer() -> (Story, Session, Session, String) {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("person:homer", "Homer").await;
    otto.add("person:lisa", "Lisa").await;
    let claim = otto
        .call(
            "capture",
            json!({"subject": "person:homer", "content": "likes donuts"}),
        )
        .await
        .json()["address"]
        .as_str()
        .expect("an address")
        .to_string();
    let other = story.as_bot("bot:assistant").await;
    otto.call("recall", json!({"subject": "person:homer", "facts": true}))
        .await;
    (story, otto, other, claim)
}

/// The edit most stories make to the claim on Homer: it now also likes beer.
async fn an_edit_to_the_claim(by: &Session, claim: &str) {
    by.call(
        "update_fact",
        json!({"address": claim, "content": "likes donuts and beer", "provenance": "inference"}),
    )
    .await;
}

/// A read that has nothing to do with Homer.
async fn some_other_read(otto: &Session) -> Value {
    otto.call("recall", json!({"subject": "person:lisa"}))
        .await
        .json()
}

/// **A claim edited by another session is named on the next answer**, with the
/// thing it is on and what changed. An unrelated search leaves it for the next
/// ordinary read; the same read before the edit carries nothing.
#[tokio::test]
async fn an_edit_by_another_session_is_named_on_the_next_answer() {
    let (_story, otto, other, claim) = otto_holds_homer().await;
    assert!(some_other_read(&otto).await.get("held_changed").is_none());

    an_edit_to_the_claim(&other, &claim).await;

    let searched = otto
        .call("search", json!({"query": "springfield"}))
        .await
        .json();
    assert!(searched.get("held_changed").is_none(), "{searched}");
    let next = some_other_read(&otto).await;
    let changed = next["held_changed"].as_array().expect("held_changed");
    assert_eq!(changed.len(), 1, "{next}");
    assert_eq!(changed[0]["handle"], "person:homer", "{next}");
    assert_eq!(changed[0]["claims_edited"], json!([claim]), "{next}");
}

/// **A claim added by another session is named as new.**
#[tokio::test]
async fn a_claim_added_by_another_session_is_named_as_new() {
    let (_story, otto, other, _) = otto_holds_homer().await;

    let added = other
        .call(
            "capture",
            json!({"subject": "person:homer", "content": "plays the saxophone"}),
        )
        .await
        .json()["address"]
        .as_str()
        .expect("an address")
        .to_string();

    let next = some_other_read(&otto).await;
    assert_eq!(next["held_changed"][0]["handle"], "person:homer", "{next}");
    assert_eq!(
        next["held_changed"][0]["claims_new"],
        json!([added]),
        "{next}"
    );
}

/// **A change is told once.** The answer after the one that carried it carries
/// nothing.
#[tokio::test]
async fn a_change_is_told_once() {
    let (_story, otto, other, claim) = otto_holds_homer().await;
    an_edit_to_the_claim(&other, &claim).await;
    assert!(some_other_read(&otto).await.get("held_changed").is_some());

    assert!(some_other_read(&otto).await.get("held_changed").is_none());
}

/// **A write to something the session does not hold adds nothing to its
/// answers.** The positive stands first: a write to Homer, whom Otto holds, is
/// named, so the silence after the write to Lisa is not a notice that never
/// comes.
#[tokio::test]
async fn an_unrelated_edit_adds_nothing() {
    let (_story, otto, other, claim) = otto_holds_homer().await;
    an_edit_to_the_claim(&other, &claim).await;
    let held = some_other_read(&otto).await;
    assert_eq!(held["held_changed"][0]["handle"], "person:homer", "{held}");

    // Bart is nobody Otto was shown, and the read above served Lisa, not Bart.
    other.add("person:bart", "Bart").await;
    other
        .call(
            "capture",
            json!({"subject": "person:bart", "content": "plays the saxophone"}),
        )
        .await;

    assert!(some_other_read(&otto).await.get("held_changed").is_none());
}

/// **A session's own write is not news to it.** Otto edits the claim and hears
/// nothing; the other session then adds a claim, and Otto's next answer names
/// that one alone, so the silence about Otto's own edit sits beside a notice
/// that does come.
#[tokio::test]
async fn a_session_is_not_told_of_its_own_edit() {
    let (_story, otto, other, claim) = otto_holds_homer().await;

    let edit = otto
        .call(
            "update_fact",
            json!({"address": claim, "content": "likes donuts and beer",
                   "provenance": "inference"}),
        )
        .await
        .json();
    assert!(edit.get("held_changed").is_none(), "{edit}");

    let added = other
        .call(
            "capture",
            json!({"subject": "person:homer", "content": "plays the saxophone"}),
        )
        .await
        .json()["address"]
        .as_str()
        .expect("an address")
        .to_string();
    let next = some_other_read(&otto).await;
    assert_eq!(
        next["held_changed"][0]["claims_new"],
        json!([added]),
        "{next}"
    );
    assert!(
        next["held_changed"][0].get("claims_edited").is_none(),
        "Otto's own edit is not named beside the other session's claim: {next}"
    );
}

/// **A report of compaction clears what the session holds**, so a change made
/// before it is not told after it. The positive stands first: the same kind of
/// change, made and read without a compaction between, is told.
#[tokio::test]
async fn a_compaction_report_clears_what_is_held() {
    let (_story, otto, other, claim) = otto_holds_homer().await;
    an_edit_to_the_claim(&other, &claim).await;
    let told = some_other_read(&otto).await;
    assert_eq!(told["held_changed"][0]["handle"], "person:homer", "{told}");

    other
        .call(
            "update_fact",
            json!({"address": claim, "content": "likes donuts and lager",
                   "provenance": "inference"}),
        )
        .await;

    let reported = otto
        .call("start_here", json!({"compacted": true, "brief": true}))
        .await
        .json();

    assert!(reported.get("held_changed").is_none(), "{reported}");
    assert!(some_other_read(&otto).await.get("held_changed").is_none());
}

/// **A resent request id answers with its first receipt and carries no notice.**
/// The first answer told Otto what changed; the repeat is the receipt as it was
/// stored, which holds no notice.
#[tokio::test]
async fn a_repeat_of_a_write_carries_no_notice() {
    let (_story, otto, other, claim) = otto_holds_homer().await;
    an_edit_to_the_claim(&other, &claim).await;
    let write = json!({"subject": "person:lisa", "content": "plays the clarinet",
                       "request_id": "lisa-clarinet"});

    let first = otto.call("capture", write.clone()).await.json();
    let repeat = otto.call("capture", write).await.json();

    assert!(first.get("held_changed").is_some(), "{first}");
    assert!(repeat.get("held_changed").is_none(), "{repeat}");
    assert_eq!(repeat["repeat"], true, "{repeat}");
}

/// **A held thing that this answer serves again is not also named.** It comes
/// back whole, and the notice would only repeat what the answer shows.
#[tokio::test]
async fn a_thing_served_again_is_not_named_beside_itself() {
    let (_story, otto, other, claim) = otto_holds_homer().await;
    an_edit_to_the_claim(&other, &claim).await;

    let again = otto
        .call("recall", json!({"subject": "person:homer", "facts": true}))
        .await
        .json();

    assert_eq!(again["objects"][0]["id"], "person:homer", "{again}");
    assert!(again.get("held_changed").is_none(), "{again}");
}

/// **A rename and an archive by another session are named.**
#[tokio::test]
async fn a_rename_and_an_archive_by_another_session_are_named() {
    let (_story, otto, other, _) = otto_holds_homer().await;
    other
        .call(
            "update_entity",
            json!({"handle": "person:homer", "name": "Homer J. Simpson"}),
        )
        .await;
    let renamed = some_other_read(&otto).await;
    assert_eq!(
        renamed["held_changed"][0]["handle"], "person:homer",
        "{renamed}"
    );
    assert_eq!(
        renamed["held_changed"][0]["name"], "Homer J. Simpson",
        "{renamed}"
    );

    other
        .call(
            "archive_entity",
            json!({"handle": "person:homer", "reason": "a test"}),
        )
        .await;
    let archived = some_other_read(&otto).await;
    assert_eq!(archived["held_changed"][0]["archived"], true, "{archived}");
}

/// **A message another run of the bot processed is named, and one the session
/// processed itself is not.**
#[tokio::test]
async fn a_message_another_run_processed_is_named_and_one_this_run_processed_is_not() {
    let (story, first) = Story::begin_with_session("bot:otto").await;
    let second = story.as_bot("bot:otto").await;
    let sender = story.as_bot("bot:assistant").await;
    let mut ids = Vec::new();
    for subject in ["first note", "second note"] {
        let posted = sender
            .call(
                "post_message",
                json!({"to": "otto", "subject": subject, "body": "read me"}),
            )
            .await
            .json();
        ids.push(posted["id"].as_str().expect("an id").to_string());
    }
    first.call("read_mailbox", json!({})).await;

    second
        .call("mark_processed", json!({"message_id": ids[0]}))
        .await;
    let searched = first
        .call("search", json!({"query": "springfield"}))
        .await
        .json();
    assert!(searched.get("held_changed").is_none(), "{searched}");
    let told = first
        .call("recall", json!({"subject": "bot:otto"}))
        .await
        .json();
    assert_eq!(told["held_changed"][0]["message"], ids[0], "{told}");
    assert_eq!(told["held_changed"][0]["state"], "processed", "{told}");

    first
        .call("mark_processed", json!({"message_id": ids[1]}))
        .await;
    assert!(
        first
            .call("recall", json!({"subject": "bot:otto"}))
            .await
            .json()
            .get("held_changed")
            .is_none()
    );
}

/// **A message another run of the bot quarantined is named, with its state and
/// nothing of what it said, and it is named once.** A quarantined card is not
/// readable, so the run that holds it cannot read its state; the history still
/// answers for it. The paired negative is a message the other run only reads
/// again, which changes nothing for the first run.
#[tokio::test]
async fn a_message_another_run_quarantined_is_named_once_without_its_words() {
    let (story, first) = Story::begin_with_session("bot:otto").await;
    let second = story.as_bot("bot:otto").await;
    let sender = story.as_bot("bot:assistant").await;
    let mut ids = Vec::new();
    for subject in ["first note", "second note"] {
        let posted = sender
            .call(
                "post_message",
                json!({"to": "otto", "subject": subject, "body": "read me"}),
            )
            .await
            .json();
        ids.push(posted["id"].as_str().expect("an id").to_string());
    }
    first.call("read_mailbox", json!({})).await;

    second
        .call("read_message", json!({"message_id": ids[1]}))
        .await;
    assert!(
        first
            .call("recall", json!({"subject": "bot:otto"}))
            .await
            .json()
            .get("held_changed")
            .is_none(),
        "a message the other run only read again is no news"
    );

    second
        .call(
            "mark_processed",
            json!({"message_id": ids[0], "quarantine": "posted twice by mistake"}),
        )
        .await;
    let searched = first
        .call("search", json!({"query": "springfield"}))
        .await
        .json();
    assert!(searched.get("held_changed").is_none(), "{searched}");
    let told = first
        .call("recall", json!({"subject": "bot:otto"}))
        .await
        .json();
    assert_eq!(told["held_changed"][0]["message"], ids[0], "{told}");
    assert_eq!(told["held_changed"][0]["state"], "quarantined", "{told}");
    assert!(
        told["held_changed"][0].get("subject").is_none()
            && told["held_changed"][0].get("body").is_none(),
        "the notice names the state and none of the words: {told}"
    );

    assert!(
        first
            .call("recall", json!({"subject": "bot:otto"}))
            .await
            .json()
            .get("held_changed")
            .is_none(),
        "a change is told once"
    );
}

/// **A message is told on only to one who may still read its box.** Otto manages Homer and reads
/// two notes in Homer's box. Homer closes the first, and Otto is told. Then Homer answers to
/// another bot and closes the second, and Otto is told nothing of it.
#[tokio::test]
async fn a_former_manager_is_not_told_what_became_of_a_message() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    let assistant = story.as_bot("bot:assistant").await;
    let homer = json!({"kind": "bot", "handle": "homer", "name": "Homer", "source": "user-named"});
    assistant.call("add_entity", homer).await;
    let homer = story.as_bot("bot:homer").await;
    let answers_to = async |bot: &str, manager: &str| {
        let words = json!({
            "subject": bot,
            "content": "who manages this bot",
            "sets": {"reports_to": manager},
        });
        assistant.call("capture", words).await;
    };
    let news = async || {
        let read = otto.call("recall", json!({"subject": "bot:otto"})).await;
        read.json()["held_changed"].clone()
    };
    answers_to("bot:otto", "bot:assistant").await;
    answers_to("bot:homer", "bot:otto").await;
    let mut ids = Vec::new();
    for subject in ["first note", "second note"] {
        let words = json!({"to": "homer", "subject": subject, "body": "read me"});
        let posted = assistant.call("post_message", words).await.json();
        let id = posted["id"].as_str().expect("an id").to_string();
        let look = otto.call("read_message", json!({"message_id": id})).await;
        assert_eq!(look.json()["taken"], false, "{}", look.json());
        ids.push(id);
    }

    let close = async |id: &str| {
        let closed = homer.call("mark_processed", json!({"message_id": id}));
        assert_eq!(closed.await.json()["state"], "processed");
    };
    close(&ids[0]).await;
    let told = news().await;
    assert_eq!(told[0]["message"], ids[0], "{told}");
    assert_eq!(told[0]["state"], "processed", "{told}");

    answers_to("bot:homer", "bot:assistant").await;
    close(&ids[1]).await;
    let told = news().await;
    assert!(!told.to_string().contains(&ids[1]), "{told}");
    let refused = otto.refused("read_message", json!({"message_id": ids[1]}));
    let refused = refused.await.json();
    assert_eq!(refused["refusal_code"], "NotYours", "{refused}");
    assert_eq!(refused.get("held_changed"), None, "{refused}");
}

/// **A claim held on its own is told when another session wrote it before this
/// one did.** Otto reads one claim of Homer by its address, so Otto holds the
/// claim and not Homer. The other session edits it, and Otto edits it too
/// without reading it again. The newest write is Otto's own, and the answer to
/// Otto's edit still names the claim, because the other session wrote after the
/// version Otto held. The paired negative is the same read when only Otto wrote after it.
#[tokio::test]
async fn a_claim_another_session_wrote_before_this_one_did_is_named() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    // The other session makes Homer and the claim, so Otto is never served
    // Homer himself and holds the claim alone.
    let other = story.as_bot("bot:assistant").await;
    other.add("person:homer", "Homer").await;
    other.add("person:lisa", "Lisa").await;
    let claim = other
        .call(
            "capture",
            json!({"subject": "person:homer", "content": "likes donuts"}),
        )
        .await
        .json()["address"]
        .as_str()
        .expect("an address")
        .to_string();
    let edit = |content: &'static str| json!({"address": claim, "content": content, "provenance": "inference"});

    // Otto holds the claim and not Homer, and Otto alone writes after it.
    otto.call("recall", json!({"records": [claim.clone()]}))
        .await;
    otto.call("update_fact", edit("likes donuts and beer"))
        .await;
    let own = some_other_read(&otto).await;
    assert!(own.get("held_changed").is_none(), "{own}");

    // Otto holds it again, the other session edits it, and Otto edits it too.
    otto.call("recall", json!({"records": [claim.clone()]}))
        .await;
    other
        .call("update_fact", edit("likes donuts and lager"))
        .await;
    let next = otto
        .call("update_fact", edit("likes donuts and stout"))
        .await
        .json();
    let told: Vec<&Value> = next["held_changed"]
        .as_array()
        .map(|all| all.iter().filter(|n| n["address"] == claim).collect())
        .unwrap_or_default();
    assert_eq!(told.len(), 1, "the claim is named once: {next}");
    assert_eq!(told[0]["claim"], "edited", "{next}");
}

/// **"It shouldn't show me the same text twice."** Otto was served Homer and the
/// claim on him. Asked again, with nothing changed, the answer names Homer by his
/// handle alone and says how many it left out and how to have them whole. With
/// `reship: true` the same call returns Homer in full. When another session
/// changes him, he comes back whole beside the notice.
#[tokio::test]
async fn a_thing_the_session_holds_unchanged_comes_back_as_its_handle() {
    let (_story, otto, other, claim) = otto_holds_homer().await;
    // **No `reship` key, as a default session sends it**; the explicit `false`
    // below must read the same.
    let ask = json!({"subject": "person:homer", "facts": true});

    let again = otto.call("recall", ask.clone()).await.json();
    let explicit = otto
        .call(
            "recall",
            json!({"subject": "person:homer", "facts": true, "reship": false}),
        )
        .await
        .json();
    assert_eq!(
        again["objects"], explicit["objects"],
        "no key and false are one read: {again} {explicit}"
    );
    assert_eq!(
        again["objects"][0],
        json!({"id": "person:homer", "held": "unchanged since served"}),
        "{again}"
    );
    assert_eq!(again["held_collapsed"]["count"], 1, "{again}");
    assert!(!again.to_string().contains("likes donuts"), "{again}");

    let whole = otto
        .call(
            "recall",
            json!({"subject": "person:homer", "facts": true, "reship": true}),
        )
        .await
        .json();
    assert_eq!(whole["objects"][0]["name"], "Homer", "{whole}");
    assert!(whole.to_string().contains("likes donuts"), "{whole}");
    assert!(whole.get("held_collapsed").is_none(), "{whole}");

    an_edit_to_the_claim(&other, &claim).await;
    let changed = otto.call("recall", ask).await.json();
    assert_eq!(changed["objects"][0]["name"], "Homer", "{changed}");
    assert!(
        changed.to_string().contains("likes donuts and beer"),
        "{changed}"
    );
    assert!(changed.get("held_collapsed").is_none(), "{changed}");
}

/// **A second merge into a thing the session holds is news to it, even when the
/// read has the same parts as before.** Lisa already took Bart, so her `foldedNames`
/// is a part Otto was handed. Otto reads her without the claims and holds her. Then
/// Maggie, filed before the first merge, is folded into her: no part is new, only
/// the names in `foldedNames` change. The read after it must name Maggie and not
/// be Lisa's handle alone. The read before it is required to be the handle, so the
/// collapse is live and the whole read after the merge is the merge's doing.
///
/// **Its watched red is the testing build's collapse guard, not its own
/// assertions.** The one component that moves Lisa's version on a merge is the
/// account claim the merge writes on the survivor (it counts as a change of her
/// through `review::counts_as_a_change`). Sabotage that mover, so
/// `review::ledger_records` also takes the engine record `merge` for a ledger
/// and the account stops counting, and the version no longer moves: the read after
/// the merge would be a stub of a text Otto never received, and `assert_received`
/// in the collapse refuses it on Lisa's stale part before any assertion below
/// runs. Nobody counts the assertions below as watched.
#[tokio::test]
async fn a_second_merge_into_a_held_thing_comes_back_whole_without_a_new_part() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    let other = story.as_bot("bot:assistant").await;
    other.add("person:bart", "Bart").await;
    other.add("person:maggie", "Maggie").await;
    otto.add("person:lisa", "Lisa").await;
    other
        .call(
            "merge_entities",
            json!({"duplicate": "person:bart", "survivor": "person:lisa",
                   "reason": "the same person, filed twice"}),
        )
        .await;
    let ask = json!({"subject": "person:lisa"});
    let first = otto.call("recall", ask.clone()).await.json();
    assert_eq!(
        first["objects"][0]["foldedNames"],
        json!(["Bart"]),
        "{first}"
    );
    let unchanged = otto.call("recall", ask.clone()).await.json();
    assert_eq!(
        unchanged["objects"][0],
        json!({"id": "person:lisa", "held": "unchanged since served"}),
        "{unchanged}"
    );

    other
        .call(
            "merge_entities",
            json!({"duplicate": "person:maggie", "survivor": "person:lisa",
                   "reason": "the same person, filed twice"}),
        )
        .await;
    let merged = otto.call("recall", ask).await.json();
    assert_eq!(merged["objects"][0]["name"], "Lisa", "{merged}");
    assert!(
        merged["objects"][0]["foldedNames"]
            .to_string()
            .contains("Maggie"),
        "the name that came over is in the read: {merged}"
    );
    assert!(merged.get("held_collapsed").is_none(), "{merged}");
}

/// **Every verb that can hand a handle back publishes the call that returns the
/// thing whole.** Otto lists the people, then lists them again with nothing
/// changed: the second listing carries Homer's handle and no name, and says how
/// many it left out. The same call with `reship: true` lists him in full.
#[tokio::test]
async fn a_listing_the_session_holds_unchanged_collapses_and_reship_lists_it_whole() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("person:homer", "Homer").await;
    // **No `reship` key, as a default session sends it.**
    let ask = json!({"kind": "person"});

    let first = otto.call("list_entities", ask.clone()).await.json();
    assert!(first.to_string().contains("Homer"), "{first}");

    let again = otto.call("list_entities", ask.clone()).await.json();
    assert!(again.to_string().contains("person:homer"), "{again}");
    assert!(!again.to_string().contains("Homer"), "{again}");
    assert!(
        again["held_collapsed"]["count"].as_u64() >= Some(1),
        "{again}"
    );

    let whole = otto
        .call("list_entities", json!({"kind": "person", "reship": true}))
        .await
        .json();
    assert!(whole.to_string().contains("Homer"), "{whole}");
    assert!(whole.get("held_collapsed").is_none(), "{whole}");
}

/// **A notice names a change and serves none of the new words.** Otto holds
/// Homer, another session edits a claim on him, and Otto reads Lisa, which
/// brings the notice. Reading Homer next serves the edited claim in full: the
/// notice did not give Otto the new text, so it is not text Otto already holds.
#[tokio::test]
async fn a_notice_of_a_change_does_not_stand_for_the_changed_text() {
    let (_story, otto, other, claim) = otto_holds_homer().await;
    an_edit_to_the_claim(&other, &claim).await;
    let notice = some_other_read(&otto).await;
    assert_eq!(
        notice["held_changed"][0]["handle"], "person:homer",
        "{notice}"
    );

    let read = otto
        .call("recall", json!({"subject": "person:homer", "facts": true}))
        .await
        .json();
    assert!(read.to_string().contains("likes donuts and beer"), "{read}");
    assert!(read.get("held_collapsed").is_none(), "{read}");
}

/// **A search that reaches a thing the session was already served, unchanged,
/// names it by its handle alone.** Otto recalled Homer with his claims; a search
/// that finds Homer again carries his handle and not his body, and says how to
/// have him whole. The same search with `reship: true` returns him whole.
#[tokio::test]
async fn a_search_hit_on_a_thing_already_recalled_comes_back_as_its_handle() {
    let (_story, otto, _other, _claim) = otto_holds_homer().await;

    // **No `reship` key, as a default session sends it**; the explicit `false`
    // below must read the same.
    let found = otto.call("search", json!({"query": "homer"})).await.json();
    let explicit = otto
        .call("search", json!({"query": "homer", "reship": false}))
        .await
        .json();
    assert_eq!(
        found["results"], explicit["results"],
        "no key and false are one read: {found} {explicit}"
    );
    let hit = found["results"]
        .as_array()
        .and_then(|hits| {
            hits.iter()
                .find(|hit| hit["hit"] == "entity" || hit["id"] == "person:homer")
        })
        .unwrap_or_else(|| panic!("no hit on Homer: {found}"));
    assert_eq!(
        *hit,
        json!({"id": "person:homer", "held": "unchanged since served"}),
        "{found}"
    );
    assert!(
        found["held_collapsed"]["count"].as_u64() >= Some(1),
        "{found}"
    );
    assert!(!found.to_string().contains("likes donuts"), "{found}");

    let whole = otto
        .call("search", json!({"query": "homer", "reship": true}))
        .await
        .json();
    assert!(whole.get("held_collapsed").is_none(), "{whole}");
    // **The positive of the same read**: Homer is in the answer, whole, with his
    // claim, so a search that returns nothing does not pass.
    let homer = whole["results"]
        .as_array()
        .and_then(|hits| hits.iter().find(|hit| hit["id"] == "person:homer"))
        .unwrap_or_else(|| panic!("no hit on Homer in the whole read: {whole}"));
    assert!(
        homer.as_object().is_some_and(|keys| keys.len() > 2),
        "Homer comes back with more than his handle: {homer}"
    );
    assert!(whole.to_string().contains("likes donuts"), "{whole}");
}

/// **A wider window of a history the session was already served is served.** A
/// key written three times, read with a window of one, then with a window of two
/// by the same session and with nothing changed in between: the second answer
/// carries the write the first left out, and is not a handle.
#[tokio::test]
async fn a_wider_history_window_of_an_unmoved_thing_is_served() {
    let (_story, otto, _other, _claim) = otto_holds_homer().await;
    for mood in ["mood-a", "mood-b", "mood-c"] {
        otto.call(
            "capture",
            json!({
                "subject": "person:homer",
                "content": format!("{mood} was written"),
                "sets": {"mood": mood},
            }),
        )
        .await;
    }

    let narrow = otto
        .call(
            "recall",
            json!({"subject": "person:homer", "history": "mood", "history_most": 1}),
        )
        .await
        .json();
    assert!(narrow.to_string().contains("mood-c"), "{narrow}");
    assert!(!narrow.to_string().contains("mood-b"), "{narrow}");

    let wider = otto
        .call(
            "recall",
            json!({"subject": "person:homer", "history": "mood", "history_most": 2}),
        )
        .await
        .json();
    assert!(wider.get("held_collapsed").is_none(), "{wider}");
    assert!(wider.to_string().contains("mood-b"), "{wider}");
}

/// **A thing an empty search offers was not served, so its change is still told.** Otto holds
/// Wonder Wharf and another session writes about it. A search that finds nothing names the wharf
/// for a word it shares with the query, which hands Otto none of what the wharf holds. The next
/// ordinary answer names the change.
#[tokio::test]
async fn a_thing_an_empty_search_offers_is_still_told_as_changed() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("person:lisa", "Lisa").await;
    let other = story.as_bot("bot:assistant").await;
    other.add("place:wonder-wharf", "Wonder Wharf").await;
    otto.call("recall", json!({"subject": "place:wonder-wharf"}))
        .await;
    let added = other
        .call(
            "capture",
            json!({"subject": "place:wonder-wharf", "content": "has a ferris wheel"}),
        )
        .await
        .json()["address"]
        .clone();

    let empty = otto
        .call("search", json!({"query": "commute bridge wharf road"}))
        .await
        .json();
    assert_eq!(empty["count"], 0, "{empty}");
    assert_eq!(
        empty["shares_a_word"]["things"][0]["id"], "place:wonder-wharf",
        "{empty}"
    );

    let next = some_other_read(&otto).await;
    assert_eq!(
        next["held_changed"][0]["handle"], "place:wonder-wharf",
        "{next}"
    );
    assert_eq!(
        next["held_changed"][0]["claims_new"],
        json!([added]),
        "{next}"
    );
}

/// **A claim whose words moved with no write to it brings its thing back whole.** A claim on
/// Homer names a topic in one of its own fields, or rests on a claim about Bart. Another session
/// renames the topic, or archives the claim about Bart. Nobody wrote to Homer, so no notice
/// names him, and an unrelated answer comes between. Homer read again is served whole: the
/// answer Otto had before does not say what his claims say now.
#[tokio::test]
async fn a_claim_that_moved_with_no_write_to_it_is_served_again_with_its_thing() {
    for renamed in [true, false] {
        let (story, otto) = Story::begin_with_session("bot:otto").await;
        let other = story.as_bot("bot:assistant").await;
        for (handle, name) in [
            ("person:homer", "Homer"),
            ("person:bart", "Bart"),
            ("topic:flea", "Flea market"),
            ("person:maggie", "Maggie"),
        ] {
            other.add(handle, name).await;
        }
        let source = other
            .call(
                "capture",
                json!({"subject": "person:bart", "content": "rides a skateboard"}),
            )
            .await
            .json()["address"]
            .clone();
        let claim = match renamed {
            true => json!({"subject": "person:homer", "content": "sells old records",
                           "fields": {"sold_at": "topic:flea"}}),
            false => json!({"subject": "person:homer", "content": "pays for a broken window",
                            "derived_from": source}),
        };
        other.call("capture", claim).await;
        let ask = json!({"subject": "person:homer", "facts": true});
        otto.call("recall", ask.clone()).await;
        let unmoved = otto.call("recall", ask.clone()).await.json();
        assert_eq!(unmoved["held_collapsed"]["count"], 1, "{unmoved}");

        match renamed {
            true => {
                let rename = json!({"handle": "topic:flea", "to": "topic:tarps"});
                other.call("rename_entity", rename).await
            }
            false => {
                let archive = json!({"address": source, "status": "archived",
                                     "details": "it was a scooter"});
                other.call("update_fact", archive).await
            }
        };
        otto.call("recall", json!({"subject": "person:maggie"}))
            .await;

        let again = otto.call("recall", ask).await.json();
        assert_eq!(again["objects"][0]["name"], "Homer", "{renamed} {again}");
        assert!(again.get("held_collapsed").is_none(), "{renamed} {again}");
        if renamed {
            let says = again["objects"][0]["facts"].to_string();
            assert!(says.contains("topic:tarps"), "{again}");
        }
    }
}
