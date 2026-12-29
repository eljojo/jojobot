//! Recall's history reads: the writes behind a key, a record or a thing, a run's
//! chronology through `history`, and the wording a part keeps when the ceiling cuts it.

use super::*;
use crate::harness::with_args;
use serde_json::json;

#[tokio::test]
async fn a_runs_charter_history_names_never_told_and_then_the_reading_time() {
    let jojobot = handler();
    make_bot(&jojobot, "otto").await;
    let sid = writing_as(&jojobot);
    let written = json_of(
        &jojobot
            .call(
                "set_charter",
                json!({"bot": "otto","prose": "Read the alpha charter.","sid": sid.clone()}),
            )
            .await
            .expect("the charter is written"),
    );
    assert_ne!(written["status"], "blocked", "{written}");
    // A run started as new is not handed its charter.
    let begun = boot_answering(&jojobot, "otto", "new").await;
    let sid = sid_of(&begun).expect("a key");
    let entry = json!({"entry": "before the charter", "sid": sid.clone()});
    let journal = json_of(
        &jojobot
            .call("journal", entry)
            .await
            .expect("the entry is written"),
    );
    let handle = format!("session:{}", journal["session"].as_str().unwrap());
    let history = |sid: String| {
        with_args(
            recall_args(&handle),
            json!({"sid": sid,"history": "charter_told"}),
        )
    };
    let before = recall_json(&jojobot, history(sid.clone())).await;
    let writes = before["objects"][0]["history"]["writes"]
        .as_array()
        .unwrap();
    assert_eq!(writes.len(), 1, "{before}");
    assert_eq!(writes[0]["value"], "never told", "{before}");

    let charter = jojobot
        .call(
            "recall",
            with_args(
                recall_args("bot:otto"),
                json!({"sid": sid.clone(),"charter": true}),
            ),
        )
        .await
        .expect("the charter read answers");
    let served = delivered(&jojobot, charter, Some(&sid), "recall").await;
    assert!(served["objects"][0]["charter"].is_string(), "{served}");
    let after = recall_json(&jojobot, history(sid)).await;
    let writes = after["objects"][0]["history"]["writes"].as_array().unwrap();
    let latest = writes.last().unwrap()["value"].as_str().unwrap();
    assert!(
        latest
            .parse::<jiff::Timestamp>()
            .is_ok_and(|at| at.as_second() > 0),
        "{after}"
    );
}

/// **The writes behind a key come back on the read that already exists**,
/// and only when the call asks for them.
///
/// Both halves, because either alone is satisfied by the wrong build: a
/// history that is always there costs every caller who never asked, and one
/// that is never there is a capability nothing can reach. The count is
/// asserted beside the values because counting is what the whole substrate
/// is for, and the addresses because a history of one record's edits and a
/// history of a key written by many records are the two answers this could
/// have been.
#[tokio::test]
async fn recall_answers_with_the_writes_behind_a_key_when_asked() {
    let jojobot = handler();
    for nth in 1..=3 {
        capture_ok(
            &jojobot,
            with_args(
                capture_args("alpha", &format!("ate one, number {nth}")),
                json!({"sets": {"donuts_eaten": nth.to_string()}}),
            ),
        )
        .await;
    }

    let asked = recall_json(
        &jojobot,
        with_args(recall_args("alpha"), json!({"history": "donuts_eaten"})),
    )
    .await;
    let history = &asked["objects"][0]["history"];
    assert_eq!(history["key"], "donuts_eaten");
    assert_eq!(
        history["count"], 3,
        "the count of the writes is the answer to how many times: {history}"
    );
    assert_eq!(
        history["writes"]
            .as_array()
            .expect("the writes come back as a list")
            .iter()
            .map(|w| w["value"].as_str().unwrap_or_default().to_string())
            .collect::<Vec<_>>(),
        vec!["1", "2", "3"],
        "oldest first: {history}"
    );
    assert_eq!(
        history["writes"][0]["record"], "person:alpha#f1",
        "each write names the record it arrived in, and they differ: {history}"
    );
    assert_eq!(history["writes"][2]["record"], "person:alpha#f3");

    let plain = recall_json(&jojobot, recall_args("alpha")).await;
    assert!(
        plain["objects"][0].get("history").is_none(),
        "a call that asked for no key is not charged for one: {plain}"
    );
}

/// **A thing comes back as one dense row, and the records it was folded
/// from say they are not here.**
///
/// The whole point of the read: a caller asking what a thing HOLDS gets one
/// value per key rather than every claim ever made about it. Both halves,
/// because a row that is always there and records that are always there is
/// a build where the caller was charged for both.
#[tokio::test]
async fn recall_answers_with_the_folded_row_and_names_what_it_left_out() {
    let jojobot = handler();
    for (key, value, content) in [
        ("weight", "11", "weighed at the bench"),
        ("wheel", "700c", "measured the rim"),
        ("weight", "12", "weighed again after the rebuild"),
    ] {
        capture_ok(
            &jojobot,
            with_args(
                capture_args("thing:gravel-bike", content),
                json!({"sets": {(key.to_string()): value.to_string()}}),
            ),
        )
        .await;
    }

    let dense = recall_json(
        &jojobot,
        with_args(recall_args("thing:gravel-bike"), json!({"facts": false})),
    )
    .await;
    let object = &dense["objects"][0];
    assert_eq!(
        object["fields"],
        serde_json::json!({"weight": "12", "wheel": "700c"}),
        "one row, the newest write winning a repeated key: {object}"
    );
    assert!(
        object.get("facts").is_none(),
        "the records were not asked for: {object}"
    );
    let note = object["records"]
        .as_str()
        .expect("an answer that left the records out says so");
    assert!(
        note.contains('3') && note.contains("facts"),
        "…how many there are, and the call that returns them: {note}"
    );

    // The other half: asked for, they come back — with the addresses that
    // make them editable, which is what a caller loses if the dense read
    // is the only one.
    let whole = recall_json(
        &jojobot,
        with_args(recall_args("thing:gravel-bike"), json!({"facts": true})),
    )
    .await;
    let object = &whole["objects"][0];
    assert_eq!(
        object["facts"].as_array().map(Vec::len),
        Some(3),
        "every record is reachable: {object}"
    );
    assert_eq!(object["facts"][0]["address"], "thing:gravel-bike#f1");
    assert!(
        object.get("records").is_none(),
        "…and nothing was left out, so nothing says it was: {object}"
    );
    assert_eq!(
        object["fields"], dense["objects"][0]["fields"],
        "the row does not change with the records"
    );
}

/// **The records are off unless the call asks**, and the fields are not.
///
/// The default itself, which every other case here states explicitly — so
/// a build that quietly shipped every claim would pass all of them and fail
/// this one. It reads a plain call, the one an agent makes when it knows
/// nothing about arguments.
#[tokio::test]
async fn a_plain_recall_ships_the_fields_and_not_the_records() {
    let jojobot = handler();
    capture_ok(
        &jojobot,
        with_args(
            capture_args("thing:gravel-bike", "weighed at the bench"),
            json!({"sets": {"weight": "11"}}),
        ),
    )
    .await;

    let plain = recall_json(
        &jojobot,
        with_args(of_nothing(), json!({"subject": "thing:gravel-bike"})),
    )
    .await;
    let object = &plain["objects"][0];
    assert_eq!(
        object["fields"],
        serde_json::json!({"weight": "11"}),
        "what the thing is comes back unasked: {object}"
    );
    assert!(
        object.get("facts").is_none(),
        "…and the claims behind it do not: {object}"
    );
    assert!(
        object["records"].as_str().is_some_and(|n| n.contains('1')),
        "…and the answer says they are there and how to read them: {object}"
    );
}

/// **A history longer than the window comes back cut, and the answer says
/// how many exist and how to reach the rest.**
///
/// A read whose job is the small answer must not be able to flood the
/// caller it serves. The short case is asserted beside it because a cap
/// that fires always and a cap that fires never look the same from one
/// call.
#[tokio::test]
async fn a_long_history_is_capped_on_the_wire_and_says_what_it_left_out() {
    let jojobot = handler();
    let written = jojobot_domain::memory::graph::WRITES_SHOWN + 5;
    for nth in 1..=written {
        capture_ok(
            &jojobot,
            with_args(
                capture_args("alpha", &format!("ate one, number {nth}")),
                json!({"sets": {"donuts_eaten": nth.to_string()}}),
            ),
        )
        .await;
    }

    let capped = recall_json(
        &jojobot,
        with_args(
            recall_args("alpha"),
            json!({"history": "donuts_eaten","facts": false}),
        ),
    )
    .await;
    let history = &capped["objects"][0]["history"];
    assert_eq!(
        history["count"], written,
        "the answer says how many writes exist: {history}"
    );
    assert_eq!(
        history["shown"],
        jojobot_domain::memory::graph::WRITES_SHOWN,
        "…and how many it handed over"
    );
    assert_eq!(
        history["writes"].as_array().map(Vec::len),
        Some(jojobot_domain::memory::graph::WRITES_SHOWN),
        "…which is what it actually handed over: {history}"
    );
    assert_eq!(
        history["writes"][0]["value"], "6",
        "the window is the newest writes, still oldest first: {history}"
    );
    let values: Vec<&str> = history["writes"]
        .as_array()
        .expect("the writes come as a list")
        .iter()
        .filter_map(|write| write["value"].as_str())
        .collect();
    assert_eq!(
        values,
        (6..=written).map(|nth| nth.to_string()).collect::<Vec<_>>(),
        "the whole window is in order, oldest first"
    );
    let older = &history["not_shown"];
    assert_eq!(
        (&older["count"], &older["offset"]),
        (&5.into(), &20.into()),
        "{history}"
    );
    let how = older["how_to_proceed"].as_str().expect("the way to them");
    assert!(how.contains("older") && how.contains("offset: 20"), "{how}");

    // A history inside the window comes back whole under the same default, and
    // says nothing was left out.
    for nth in 1..=3 {
        capture_ok(
            &jojobot,
            with_args(
                capture_args("alpha", &format!("shared one, number {nth}")),
                json!({"sets": {"donuts_shared": nth.to_string()}}),
            ),
        )
        .await;
    }
    let short = recall_json(
        &jojobot,
        with_args(
            recall_args("alpha"),
            json!({"history": "donuts_shared","facts": false}),
        ),
    )
    .await;
    let history = &short["objects"][0]["history"];
    assert_eq!(history["count"], 3, "{history}");
    assert_eq!(history["shown"], 3, "{history}");
    assert!(
        history.get("older").is_none(),
        "a history that fits leaves nothing out: {history}"
    );

    // Raising the window is that way, and it works — the whole history,
    // and no note, because nothing was left out.
    let whole = recall_json(
        &jojobot,
        with_args(
            recall_args("alpha"),
            json!({"history": "donuts_eaten","history_most": written as u32,"facts": false}),
        ),
    )
    .await;
    let history = &whole["objects"][0]["history"];
    assert_eq!(history["writes"].as_array().map(Vec::len), Some(written));
    assert_eq!(history["writes"][0]["value"], "1");
    assert!(
        history.get("older").is_none(),
        "a history that came back whole carries no elision noise: {history}"
    );
}

/// 🚨 **A corrected claim's own writes come back on the same read**, named
/// by the record's address, and only when the call asks for them.
///
/// The trace exists in the store and this is the way a caller reaches it.
/// Three halves, because each alone passes on a build that is useless:
/// a read that always carries a chain costs every caller who never asked;
/// a read that never carries one is a capability nothing can reach; and a
/// chain on a claim nobody corrected must be the ONE write that claim has,
/// or the answer says every record in the store was rewritten.
///
/// **No write carries a moment.** Every write of a claim keeps the moment
/// the claim first entered the store, so a moment per write would report
/// corrections made months apart as one instant.
#[tokio::test]
async fn recall_answers_with_the_writes_behind_a_record_when_asked() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "works at the old place")).await;
    capture_ok(&jojobot, capture_args("alpha", "rides to work")).await;
    jojobot
        .call(
            "update_fact",
            with_args(
                update_args("person:alpha#f1"),
                json!({"provenance": "inference","content": "works at the new place"}),
            ),
        )
        .await
        .expect("update ok");

    let asked = recall_json(
        &jojobot,
        with_args(
            recall_args("alpha"),
            json!({"history_record": "person:alpha#f1","facts": false}),
        ),
    )
    .await;
    let chain = &asked["objects"][0]["record_history"];
    assert_eq!(chain["record"], "person:alpha#f1");
    assert_eq!(
        chain["count"], 2,
        "the claim was written twice and the answer says so: {chain}"
    );
    assert_eq!(
        chain["writes"]
            .as_array()
            .expect("the writes come back as a list")
            .iter()
            .map(|w| w["content"].as_str().unwrap_or_default().to_string())
            .collect::<Vec<_>>(),
        vec!["works at the old place", "works at the new place"],
        "oldest first, so what the claim used to say is readable: {chain}"
    );
    assert_eq!(
        chain["writes"][0]["nth"], 1,
        "each write carries its place in the order: {chain}"
    );
    assert_eq!(chain["writes"][1]["nth"], 2);
    // **Each write says when it happened**, and the two differ — a claim
    // corrected months later did not have both writes made at once.
    let moment = |nth: usize| {
        chain["writes"][nth]["written_at"]
            .as_str()
            .unwrap_or_else(|| panic!("a write says when it happened: {chain}"))
            .to_string()
    };
    assert!(
        moment(0) < moment(1),
        "both writes report one moment, so the chain reads as corrections made at once: \
             {chain}"
    );
    // ⚠️ **And it is not the claim's own first-recorded moment**, which
    // answers when jojobot took the record in and is on the claim.
    assert!(
        chain["writes"][0].get("inserted_at").is_none(),
        "the claim's own moment is repeated onto its writes: {chain}"
    );

    // **A claim nobody corrected has one write.** Asked of the second
    // record, on the same object, through the same call.
    let untouched = recall_json(
        &jojobot,
        with_args(
            recall_args("alpha"),
            json!({"history_record": "person:alpha#f2","facts": false}),
        ),
    )
    .await;
    let alone = &untouched["objects"][0]["record_history"];
    assert_eq!(
        alone["count"], 1,
        "a claim nobody corrected reads as one somebody rewrote: {alone}"
    );
    assert_eq!(alone["writes"][0]["content"], "rides to work");

    let plain = recall_json(&jojobot, recall_args("alpha")).await;
    assert!(
        plain["objects"][0].get("record_history").is_none(),
        "a call that asked for no record is not charged for one: {plain}"
    );
}

/// 🚨 **A thing's own history comes back on the same read, named by its handle
/// alone**, and each version names the run that made it.
///
/// Every verb that changes a thing's own row is run through the served surface:
/// creation, a rename of the display name, a new alias set, a page, an archive
/// and its restore, and a move of the handle. The history asked of the handle,
/// with no `#`, holds one version per write, oldest first, each with the values
/// the row held then. **The run is the run's public name, never the key the
/// caller sent**, and the plain read of the same thing is not charged for any of
/// it.
#[tokio::test]
async fn recall_answers_with_the_writes_behind_a_thing_when_its_handle_is_the_history_record() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    let run = TEST_RUN;
    jojobot
        .call(
            "add_entity",
            with_args(
                add_args("person", "teddy", "Teddy"),
                json!({"sid": sid.clone()}),
            ),
        )
        .await
        .expect("add ok");
    jojobot
        .call("update_entity", json!({"handle": "person:teddy","name": "Theodore","aliases": ["Ted"],"sid": sid.clone()}))
        .await
        .expect("update ok");
    jojobot
        .call(
            "archive_entity",
            json!({"handle": "person:teddy","reason": "entered twice","sid": sid.clone()}),
        )
        .await
        .expect("archive ok");
    jojobot
        .call("archive_entity", json!({"handle": "person:teddy","reason": "it was real","restore": true,"sid": sid.clone()}))
        .await
        .expect("restore ok");

    jojobot
        .call(
            "rename_entity",
            json!({"handle": "person:teddy","to": "person:lisa","sid": sid.clone()}),
        )
        .await
        .expect("rename ok");

    // Asked by the handle it wears now; the thing was made as person:teddy.
    let asked = recall_json(
        &jojobot,
        with_args(
            recall_args("person:lisa"),
            json!({"history_record": "person:lisa","facts": false,"subject": null}),
        ),
    )
    .await;
    let chain = &asked["objects"][0]["entity_history"];
    assert_eq!(chain["entity"], "person:lisa");
    assert_eq!(chain["count"], 5, "one version per write: {chain}");
    let versions = chain["versions"].as_array().expect("a list of versions");
    assert_eq!(
        versions
            .iter()
            .map(|v| v["nth"].as_u64())
            .collect::<Vec<_>>(),
        vec![Some(1), Some(2), Some(3), Some(4), Some(5)],
        "oldest first: {chain}"
    );
    assert!(
        versions.iter().all(|v| v["run"] == run),
        "each version names the run that made it, by its public name: {chain}"
    );
    assert!(
        !chain.to_string().contains(TEST_SID),
        "the key the caller sent is nowhere in the answer: {chain}"
    );
    assert_eq!(versions[0]["name"], "Teddy");
    assert_eq!(versions[1]["name"], "Theodore");
    assert_eq!(versions[1]["aliases"], serde_json::json!(["Ted"]));
    assert_eq!(versions[2]["archived_reason"], "entered twice");
    assert!(
        versions[3]["archived_reason"].is_null(),
        "the second write of the row took the reason off: {chain}"
    );
    assert_eq!(versions[4]["name"], "Theodore");
    assert!(versions[0]["written_at"].is_string());
    assert!(
        chain.get("values_not_kept").is_none() && chain.get("not_shown").is_none(),
        "a history that came back whole carries no elision noise: {chain}"
    );

    // **A window cuts from the old end and says so.**
    let cut = recall_json(
        &jojobot,
        with_args(recall_args("person:lisa"), json!({"history_record": "person:lisa","history_most": 2,"facts": false,"subject": null})),
    )
    .await;
    let newest = &cut["objects"][0]["entity_history"];
    assert_eq!(newest["shown"], 2);
    assert_eq!(newest["versions"][0]["nth"], 4, "the newest two: {newest}");
    assert_eq!(newest["not_shown"]["count"], 3, "a cut says so: {newest}");

    // **A subject beside the handle has to be the same thing.**
    let refused = recall_json(
        &jojobot,
        with_args(
            recall_args("person:alpha"),
            json!({"history_record": "person:lisa"}),
        ),
    )
    .await;
    assert!(
        refused
            .to_string()
            .contains("history_record names person:lisa"),
        "two arguments pointing at two things is refused: {refused}"
    );

    let plain = recall_json(&jojobot, recall_args("person:lisa")).await;
    assert!(
        plain["objects"][0].get("entity_history").is_none(),
        "a call that asked for no history is not charged for one: {plain}"
    );
}

/// 🚨 **An ordinary read of a claim says it has been written more than
/// once — without a caller having to already hold its address and ask for
/// `history_record`.**
///
/// A claim rewritten twice comes back field-for-field identical to one
/// written once unless something says otherwise; this is the signal that
/// says otherwise. Paired with a claim nobody corrected: the untouched
/// fact's silence is what a build that marks everything "revised" fails.
#[tokio::test]
async fn an_ordinary_read_says_a_claim_was_written_more_than_once() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "lent the drill to Ralph")).await;
    capture_ok(&jojobot, capture_args("alpha", "rides to work")).await;
    jojobot
        .call(
            "update_fact",
            with_args(
                update_args("person:alpha#f1"),
                json!({"provenance": "inference","content": "Ralph gave the drill back"}),
            ),
        )
        .await
        .expect("update ok");

    let read = recall_json(&jojobot, recall_args("alpha")).await;
    let facts = read["objects"][0]["facts"].as_array().expect("a list");
    let corrected = facts
        .iter()
        .find(|f| f["address"] == "person:alpha#f1")
        .expect("the corrected claim is in the answer");
    assert_eq!(corrected["revised"], true, "{corrected}");
    assert_eq!(corrected["revision_count"], 2, "{corrected}");
    // The count says the door is worth opening; the sentence that said where the
    // door is is the argument's own description, so a record does not repeat it.
    assert!(corrected.get("revision_note").is_none(), "{corrected}");

    // **The negative that gives it meaning.** A claim nobody rewrote is
    // silent on all three keys, not `false`/`1` — the same convention
    // `stale` already uses.
    let untouched = facts
        .iter()
        .find(|f| f["address"] == "person:alpha#f2")
        .expect("the untouched claim is in the answer");
    assert!(
        untouched.get("revised").is_none()
            && untouched.get("revision_count").is_none()
            && untouched.get("revision_note").is_none(),
        "a claim written once carries none of these keys: {untouched}"
    );
}

/// Journal an entry with a focus, put onto the log as a journal call leaves it.
async fn journal_with_focus(
    jojobot: &Jojobot,
    sid: &str,
    entry: &str,
    focus: &str,
) -> serde_json::Value {
    seeded_journal(jojobot, sid, entry, Some(focus)).await
}

/// Amend the newest entry of the run on the log.
async fn amend_newest(jojobot: &Jojobot, sid: &str, entry: &str) {
    seeded_amend(jojobot, sid, entry).await;
}

/// **A run's own history is recalled through `history`, as a thing's key is.**
/// `history: "focus"` traces the field and returns each change oldest first with
/// its time and value, the key a run works through is traced as changed and never
/// valued, and `history: "journal"` returns the wordings of each amended entry.
/// Paired with the ordinary read of the same run, which answers as it always did.
///
/// **The same cap on the changes of a field of a run.** `focus` changes with each
/// beat that moves it; a limit of one carries one change a page, `not_shown` counts
/// the rest exactly, and reading on reaches every change once.
#[tokio::test]
async fn a_runs_history_is_recalled_through_the_history_argument() {
    let jojobot = crate::harness::handler();
    let sid = writing_as(&jojobot);
    journal_with_focus(&jojobot, &sid, "first beat", "reading the card").await;
    let receipt = journal_with_focus(&jojobot, &sid, "second beat", "writing the fix").await;
    amend_newest(&jojobot, &sid, "second beat, said better").await;
    amend_newest(&jojobot, &sid, "second beat, said best").await;
    let handle = format!(
        "session:{}",
        receipt["session"].as_str().expect("the run it landed in")
    );
    let traced = |key: &'static str, offset: Option<u32>, limit: Option<u32>| {
        let (jojobot, sid, handle) = (&jojobot, sid.clone(), handle.clone());
        async move {
            recall_json(
                jojobot,
                with_args(
                    recall_args(&handle),
                    json!({"sid": sid,"history": key,"offset": offset,"limit": limit}),
                ),
            )
            .await
        }
    };

    let plain = recall_json(
        &jojobot,
        with_args(recall_args(&handle), json!({"sid": sid.clone()})),
    )
    .await;

    // The field's changes, oldest first, each with its place, its kind, its
    // moment and the focus it set. The run began with the focus the first
    // journal carried, and each journal after it sets one.
    let focus = traced("focus", None, None).await;
    let object = &focus["objects"][0];
    assert_eq!(object["history"]["key"], "focus", "{focus}");
    assert_eq!(object["history"]["count"], 3, "{focus}");
    let writes = object["history"]["writes"]
        .as_array()
        .expect("the changes come back as a list");
    assert_eq!(
        writes
            .iter()
            .map(|w| w["change"].as_str())
            .collect::<Vec<_>>(),
        [Some("begin"), Some("focus"), Some("focus")],
        "{focus}"
    );
    assert_eq!(
        writes
            .iter()
            .map(|w| w["value"].as_str())
            .collect::<Vec<_>>(),
        [
            Some("reading the card"),
            Some("reading the card"),
            Some("writing the fix")
        ],
        "{focus}"
    );
    let ordinals: Vec<u64> = writes
        .iter()
        .map(|w| w["position"].as_u64().unwrap())
        .collect();
    assert!(ordinals.windows(2).all(|w| w[0] < w[1]), "{ordinals:?}");
    assert!(
        writes.iter().all(|w| w["written_at"].is_string()),
        "{focus}"
    );
    // The ordinary read of the same run is what it was: the same fields, and no
    // `history` unless asked for.
    assert_eq!(object["fields"], plain["objects"][0]["fields"]);
    assert!(plain["objects"][0].get("history").is_none(), "{plain}");

    // The wordings of the entry that was amended twice, and only that entry.
    let journal = traced("journal", None, None).await;
    let history = &journal["objects"][0]["history"];
    assert_eq!(history["key"], "journal", "{journal}");
    assert_eq!(
        history["count"], 3,
        "the three wordings of the one entry written more than once"
    );
    let wordings = history["entries"][0]["wordings"]
        .as_array()
        .expect("the wordings come back as a list");
    assert_eq!(
        wordings
            .iter()
            .map(|w| w["text"].as_str())
            .collect::<Vec<_>>(),
        [
            Some("second beat"),
            Some("second beat, said better"),
            Some("second beat, said best")
        ],
        "{journal}"
    );
    assert_eq!(
        wordings
            .iter()
            .map(|w| w["revision"].as_u64())
            .collect::<Vec<_>>(),
        [Some(1), Some(2), Some(3)]
    );

    // A field nobody changed comes back as no writes, as a key nobody wrote does.
    let unwritten = traced("colour", None, None).await;
    assert_eq!(
        unwritten["objects"][0]["history"]["count"], 0,
        "{unwritten}"
    );

    journal_with_focus(&jojobot, &sid, "third beat", "third focus").await;
    let read = |offset, limit| traced("focus", offset, limit);
    let whole = read(None, None).await;
    let total = whole["objects"][0]["history"]["count"]
        .as_u64()
        .expect("a count") as usize;
    assert!(
        total >= 3,
        "the focus changed at least three times: {whole}"
    );
    assert_eq!(whole["objects"][0]["history"]["shown"], total, "{whole}");

    let mut positions: Vec<u64> = Vec::new();
    let mut offset = None;
    let mut parts = 0;
    loop {
        let answer = read(offset, Some(1)).await;
        parts += 1;
        assert!(parts <= total + 1, "the parts never end: {answer}");
        let history = &answer["objects"][0]["history"];
        assert_eq!(history["shown"], 1, "a page of one: {answer}");
        positions.extend(
            history["writes"]
                .as_array()
                .expect("the changes")
                .iter()
                .map(|write| write["position"].as_u64().expect("a position")),
        );
        match history.get("not_shown") {
            Some(left) => {
                let next = left["offset"].as_u64().expect("an offset");
                assert_eq!(
                    left["count"].as_u64(),
                    Some(total as u64 - next),
                    "{answer}"
                );
                offset = Some(next as u32);
            }
            None => break,
        }
    }
    assert_eq!(parts, total, "one change a part");
    positions.sort_unstable();
    positions.dedup();
    assert_eq!(positions.len(), total, "every change once: {positions:?}");

    // The key: a wrap takes it away, the history says it changed and when, and no
    // value of any kind is in the answer. Read by a second run of the same bot,
    // because the wrapped run's own key is gone.
    jojobot
        .call("wrap_session", json!({"story": "done", "sid": sid}))
        .await
        .expect("the wrap answers");
    let reader = key_of_a_run(&jojobot, "bot:otto");
    let keyed = recall_json(
        &jojobot,
        with_args(
            recall_args(&handle),
            json!({"sid": reader,"history": "key"}),
        ),
    )
    .await;
    let writes = keyed["objects"][0]["history"]["writes"]
        .as_array()
        .unwrap_or_else(|| panic!("the key's changes come back: {keyed}"));
    assert!(!writes.is_empty(), "wrapping changed the key: {keyed}");
    for write in writes {
        assert_eq!(write["change"], "key", "{keyed}");
        assert_eq!(write["changed"], true, "{keyed}");
        assert!(
            write.get("value").is_none(),
            "a value is in the key's history: {keyed}"
        );
    }
    assert!(
        !keyed.to_string().contains(&sid),
        "the key is in the answer: {keyed}"
    );
}

/// **A run's journal history reads back in parts under the ceiling, and every
/// wording is reached.** An entry amended until it has sixty wordings of a
/// thousand characters each is larger than one answer may be. Each part is under
/// the ceiling, carries the newest wordings not yet read, and names how many
/// older ones it left out and the offset that reads on. Reading on until nothing
/// is left out reaches every wording once. Paired with a small entry, which still
/// comes back whole in one answer with no paging block.
///
/// **A page of a run's history holds at most `limit` of what `offset` counts**,
/// and reading on reaches each once. The journal of a run is counted in wordings:
/// an entry amended once has two. With a limit of one, each part carries one
/// wording, names the older ones it left out and the offset that reads on, and the
/// two parts together carry both once. **Paired** with the same call that sends no
/// limit, which carries both whole and names nothing left out.
#[tokio::test]
async fn a_large_journal_history_reads_back_in_parts_and_a_small_one_whole() {
    use jojobot_domain::text::ANSWER_CEILING;
    let jojobot = crate::harness::handler();
    let sid = writing_as(&jojobot);
    let wording = |n: usize| format!("wording {n:02} {}", "x".repeat(1_000));
    let receipt = journal_with_focus(&jojobot, &sid, &wording(1), "amending one beat").await;
    for n in 2..=60 {
        amend_newest(&jojobot, &sid, &wording(n)).await;
    }
    let handle = format!(
        "session:{}",
        receipt["session"].as_str().expect("the run it landed in")
    );
    let part = |offset: Option<u32>, history_most: Option<u32>| {
        let (jojobot, sid, handle) = (&jojobot, sid.clone(), handle.clone());
        async move {
            recall_json(
                jojobot,
                with_args(recall_args(&handle), json!({"sid": sid,"history": "journal","history_most": history_most,"offset": offset})),
            )
            .await
        }
    };

    // Read on from the default part size, which `history_most` cuts, and from a
    // part size of a hundred, which only the ceiling can cut.
    for history_most in [None, Some(100)] {
        let mut revisions: Vec<u64> = Vec::new();
        let mut offset = None;
        let mut parts = 0;
        loop {
            let answer = part(offset, history_most).await;
            parts += 1;
            assert!(parts <= 60, "the parts never end: {answer}");
            assert!(
                crate::answer::served_len(&answer) <= ANSWER_CEILING,
                "part {parts} is over the ceiling: {} characters",
                crate::answer::served_len(&answer)
            );
            let history = &answer["objects"][0]["history"];
            assert_eq!(
                history["count"], 60,
                "the history counts wordings: {history}"
            );
            let shown: Vec<u64> = history["entries"]
                .as_array()
                .expect("the entries come back as a list")
                .iter()
                .flat_map(|entry| entry["wordings"].as_array().expect("wordings").clone())
                .map(|w| w["revision"].as_u64().expect("a revision"))
                .collect();
            assert!(
                !shown.is_empty(),
                "part {parts} carries no wording: {history}"
            );
            assert_eq!(history["shown"], shown.len(), "{history}");
            revisions.extend(shown);
            match history.get("not_shown") {
                Some(left) => {
                    let next = left["offset"].as_u64().expect("the offset that reads on");
                    assert_eq!(
                        left["count"].as_u64(),
                        Some(60 - next),
                        "the part names how many older wordings it left out: {left}"
                    );
                    offset = Some(next as u32);
                }
                None => break,
            }
        }
        assert!(parts > 1, "sixty thousand characters came back in one part");
        revisions.sort_unstable();
        assert_eq!(
            revisions,
            (1..=60).collect::<Vec<u64>>(),
            "every wording once"
        );
    }

    // A small entry on a second run comes back whole, with no paging block.
    let other = key_of_a_run(&jojobot, "bot:otto");
    let small = journal_with_focus(&jojobot, &other, "a short beat", "a small run").await;
    amend_newest(&jojobot, &other, "a short beat, said again").await;
    let small_handle = format!(
        "session:{}",
        small["session"].as_str().expect("the run it landed in")
    );
    let read = |offset: Option<u32>, limit: Option<u32>| {
        let (jojobot, sid, handle) = (&jojobot, other.clone(), small_handle.clone());
        async move {
            recall_json(
                jojobot,
                with_args(
                    recall_args(&handle),
                    json!({"sid": sid,"history": "journal","offset": offset,"limit": limit}),
                ),
            )
            .await
        }
    };
    let revisions = |answer: &serde_json::Value| -> Vec<u64> {
        answer["objects"][0]["history"]["entries"]
            .as_array()
            .map(|entries| {
                entries
                    .iter()
                    .flat_map(|entry| entry["wordings"].as_array().cloned().unwrap_or_default())
                    .map(|wording| wording["revision"].as_u64().expect("a revision"))
                    .collect()
            })
            .unwrap_or_default()
    };

    let whole = read(None, None).await;
    let history = &whole["objects"][0]["history"];
    assert_eq!(history["count"], 2, "{whole}");
    assert_eq!(history["shown"], 2, "{whole}");
    assert!(history.get("not_shown").is_none(), "{whole}");
    assert!(whole.get("not_shown").is_none(), "{whole}");
    let first = read(None, Some(1)).await;
    let history = &first["objects"][0]["history"];
    assert_eq!(history["count"], 2, "{first}");
    assert_eq!(history["shown"], 1, "a page of one: {first}");
    assert_eq!(history["not_shown"]["count"], 1, "{first}");
    let next = history["not_shown"]["offset"].as_u64().expect("an offset");
    assert_eq!(next, 1, "{first}");

    let second = read(Some(next as u32), Some(1)).await;
    let history = &second["objects"][0]["history"];
    assert_eq!(history["shown"], 1, "{second}");
    assert!(history.get("not_shown").is_none(), "{second}");

    let mut reached = revisions(&first);
    reached.extend(revisions(&second));
    reached.sort_unstable();
    let mut every = revisions(&whole);
    every.sort_unstable();
    assert_eq!(reached, every, "each wording once");
    assert_eq!(reached.len(), 2, "{reached:?}");
}

#[tokio::test]
async fn a_page_of_no_changes_is_refused_and_one_moves_forward() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    let mut handle = String::new();
    for focus in ["reading", "writing", "checking"] {
        let answer = journal_with_focus(&jojobot, &sid, focus, focus).await;
        handle = format!("session:{}", answer["session"].as_str().unwrap());
    }
    let args = |most, offset| {
        with_args(
            recall_args(&handle),
            json!({"sid": sid.clone(),"history": "focus","history_most": most,"offset": offset}),
        )
    };
    let zero = recall_json(&jojobot, args(0, None)).await;
    assert_eq!(zero["status"], "blocked", "{zero}");
    assert!(zero.to_string().contains("history_most"), "{zero}");
    let first = recall_json(&jojobot, args(1, None)).await;
    let history = &first["objects"][0]["history"];
    assert_eq!(history["writes"][0]["value"], "checking", "{first}");
    let offset = history["not_shown"]["offset"].as_u64().unwrap() as u32;
    let second = recall_json(&jojobot, args(1, Some(offset))).await;
    assert_ne!(
        second["objects"][0]["history"]["writes"][0]["value"], history["writes"][0]["value"],
        "{second}"
    );
}

/// **An imported entry keeps the numbers its wordings were stored under**, and an edit made
/// after it counts on from the newest of them.
#[tokio::test]
async fn an_imported_entrys_wordings_keep_their_stored_numbers_through_an_edit() {
    use crate::session::testing::{as_run, connection_sharing};
    use jojobot_domain::log::sessions::{
        Imported, ImportedEntry, ImportedWording, SessionEvent, Started, Window,
    };
    use jojobot_domain::log::{RunId, SessionCardId};
    use jojobot_domain::session::{EntryId, JournalEntry, SessionId, SessionState};

    let memory = crate::harness::Served::before_the_sessions_import();
    let jojobot = connection_sharing(memory.clone(), crate::harness::seeded_registry());
    seed_bot_in(&memory, "gamma").await;
    let at = jiff::Timestamp::now();
    memory
        .sessions
        .put(move |_, claims| {
            let bot = claims.resolve("bot:gamma").cloned().expect("the bot");
            let wording = |ordinal, text: &str| ImportedWording {
                ordinal,
                text: text.into(),
                touched: None,
                at,
            };
            let image = Imported {
                started: Started {
                    run: RunId("kappa".into()),
                    card: SessionCardId("kappa".into()),
                    bot,
                    focus: "alpha".into(),
                    started_at: at,
                    timezone: None,
                    started_on: None,
                },
                stored_sid: None,
                state: SessionState::Active,
                agent: None,
                stated_day: None,
                window: Window::Closed,
                charter_told: None,
                displaced_by: None,
                key: None,
                entries: vec![ImportedEntry {
                    ordinal: 1,
                    entry: JournalEntry::new(EntryId("e1".into()), "beta", at, None),
                    wordings: vec![wording(3, "alpha"), wording(4, "beta")],
                }],
                history: Vec::new(),
                unreadable: Vec::new(),
                served_total: 0,
                served_days: Vec::new(),
            };
            vec![
                SessionEvent::SessionImported(Box::new(image)),
                SessionEvent::SessionsImportCompleted,
            ]
        })
        .await;
    let sid = as_run(&jojobot, "gamma", &SessionId("kappa".into()));

    let amended = json_of(
        &jojobot
            .call(
                "amend_journal",
                json!({"entry": "gamma", "sid": sid.clone()}),
            )
            .await
            .expect("the entry is amended"),
    );
    assert_ne!(amended["status"], "blocked", "{amended}");
    let read = recall_json(
        &jojobot,
        with_args(
            recall_args("session:kappa"),
            json!({"sid": sid, "history": "journal"}),
        ),
    )
    .await;
    let entry = &read["objects"][0]["history"]["entries"][0];
    let wordings: Vec<_> = entry["wordings"]
        .as_array()
        .expect("the wordings")
        .iter()
        .map(|wording| (wording["revision"].as_u64(), wording["text"].as_str()))
        .collect();
    assert_eq!(
        wordings,
        [
            (Some(3), Some("alpha")),
            (Some(4), Some("beta")),
            (Some(5), Some("gamma")),
        ],
        "{read}"
    );
    assert_eq!(entry["count"], 3, "three wordings are held: {read}");
}

/// **An imported entry with one stored wording that differs from its text shows that wording**
/// in the journal history, though the entry was never rewritten.
#[tokio::test]
async fn an_imported_entrys_one_differing_wording_is_read() {
    use crate::session::testing::{as_run, connection_sharing};
    use jojobot_domain::log::sessions::{
        Imported, ImportedEntry, ImportedWording, SessionEvent, Started, Window,
    };
    use jojobot_domain::log::{RunId, SessionCardId};
    use jojobot_domain::session::{EntryId, JournalEntry, SessionId, SessionState};

    let memory = crate::harness::Served::before_the_sessions_import();
    let jojobot = connection_sharing(memory.clone(), crate::harness::seeded_registry());
    seed_bot_in(&memory, "gamma").await;
    let at = jiff::Timestamp::now();
    memory
        .sessions
        .put(move |_, claims| {
            let bot = claims.resolve("bot:gamma").cloned().expect("the bot");
            let wording = |ordinal, text: &str| ImportedWording {
                ordinal,
                text: text.into(),
                touched: None,
                at,
            };
            let image = Imported {
                started: Started {
                    run: RunId("kappa".into()),
                    card: SessionCardId("kappa".into()),
                    bot,
                    focus: "alpha".into(),
                    started_at: at,
                    timezone: None,
                    started_on: None,
                },
                stored_sid: None,
                state: SessionState::Active,
                agent: None,
                stated_day: None,
                window: Window::Closed,
                charter_told: None,
                displaced_by: None,
                key: None,
                entries: vec![ImportedEntry {
                    ordinal: 1,
                    entry: JournalEntry::new(EntryId("e1".into()), "beta", at, None),
                    wordings: vec![wording(3, "alpha")],
                }],
                history: Vec::new(),
                unreadable: Vec::new(),
                served_total: 0,
                served_days: Vec::new(),
            };
            vec![
                SessionEvent::SessionImported(Box::new(image)),
                SessionEvent::SessionsImportCompleted,
            ]
        })
        .await;
    let sid = as_run(&jojobot, "gamma", &SessionId("kappa".into()));
    let read = recall_json(
        &jojobot,
        with_args(
            recall_args("session:kappa"),
            json!({"sid": sid, "history": "journal"}),
        ),
    )
    .await;
    let entry = &read["objects"][0]["history"]["entries"][0];
    assert_eq!(entry["wordings"][0]["text"], "alpha", "{read}");
    assert_eq!(entry["wordings"][0]["revision"], 3, "{read}");
    assert_eq!(entry["count"], 1, "one wording is held: {read}");
}

/// **A run that an older build stored under no name is listed by its own id.**
#[tokio::test]
async fn a_run_with_no_stored_name_is_listed_by_its_own_id() {
    use crate::session::testing::{as_run, connection_sharing, import_legacy_run};
    use jojobot_domain::session::SessionId;

    let memory = crate::harness::Served::before_the_sessions_import();
    let jojobot = connection_sharing(memory.clone(), crate::harness::seeded_registry());
    seed_bot_in(&memory, "gamma").await;
    import_legacy_run(&memory, "gamma", "kappa", "from before handles were stored").await;
    let sid = as_run(&jojobot, "gamma", &SessionId("kappa".into()));

    let listed = json_of(
        &jojobot
            .call("list_runs", json!({"sid": sid}))
            .await
            .expect("list_runs answers"),
    );
    assert_eq!(listed["runs"][0]["run"], "kappa", "{listed}");
}
