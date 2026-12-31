//! `capture` with `entries` or `ticks`: many entries, or many ticks, on one list in one call.

use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use serde_json::json;

    use crate::harness::*;
    use crate::memory::testing::*;

    #[tokio::test]
    async fn sealed_batch_a_list_store_refusal_keeps_every_entry_unwritten() {
        let (healthy, world) = handler_staged();
        ensure(&healthy, "list:alpha").await;
        let failing = handler_on(&world.over(FailsFromCommit::wrapping(1)));
        let answered = failing
            .call(
                "capture",
                with_args(
                    capture_args("list:alpha", ""),
                    json!({"entries": ["alpha", "beta", "gamma"]}),
                ),
            )
            .await;
        assert!(
            answered.is_err() || json_of(&answered.unwrap())["wrote"] != true,
            "the refused group is not answered as landed"
        );
        assert!(
            world
                .reads
                .recall(&EntityId("list:alpha".into()))
                .unwrap()
                .is_empty(),
            "a store refusal leaves no entry from its call"
        );
    }

    async fn served(
        server: &Jojobot,
        verb: &str,
        mut args: serde_json::Value,
    ) -> serde_json::Value {
        use rmcp::{RoleServer, model::*, service::serve_directly, transport::OneshotTransport};
        if args["sid"].is_null() {
            args["sid"] = TEST_SID.into();
        }
        let request = serde_json::from_value(serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": verb, "arguments": args}
        }))
        .unwrap();
        let (transport, mut replies) = OneshotTransport::<RoleServer>::new(request);
        let running = serve_directly(server.clone(), transport, Some(ClientInfo::default()));
        let reply = replies.recv().await.unwrap();
        let reply = serde_json::to_value(reply).unwrap();
        running.cancel().await.unwrap();
        if let Some(error) = reply.get("error") {
            return serde_json::json!({"error": error});
        }
        let text = reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("a tool body: {reply}"));
        serde_json::from_str(text).unwrap()
    }

    #[tokio::test]
    async fn sealed_batch_grouped_captures_keep_the_overlay_key_guard() {
        let jojobot = handler_with_mentions();
        ensure(&jojobot, "list:alpha").await;
        let single = served(
            &jojobot,
            "capture",
            serde_json::json!({
                "subject": "list:alpha", "content": "alpha",
                "fields": {"overlay_name": "Alpha"},
            }),
        )
        .await;
        assert_eq!(single["status"], "blocked", "{single}");
        assert!(
            single["how_to_proceed"]
                .as_str()
                .unwrap()
                .contains("overlay_name"),
            "the refusal identifies the protected key: {single}"
        );
        let grouped = served(
            &jojobot,
            "capture",
            serde_json::json!({
                "subject": "list:alpha", "entries": ["alpha", "beta"],
                "fields": {"overlay_name": "Alpha"},
            }),
        )
        .await;
        assert_eq!(
            grouped["status"], "blocked",
            "grouped captures must keep the overlay-key guard: {grouped}"
        );
        assert!(
            grouped["how_to_proceed"]
                .as_str()
                .unwrap()
                .contains("overlay_name"),
            "a generic bulk refusal is not the overlay-key guard: {grouped}"
        );
        assert!(
            jojobot
                .reads
                .recall(&EntityId("list:alpha".into()))
                .unwrap()
                .is_empty(),
            "a refused group writes none of its entries"
        );
        let ordinary = served(
            &jojobot,
            "capture",
            serde_json::json!({"subject": "list:alpha", "entries": ["alpha", "beta"]}),
        )
        .await;
        assert_eq!(ordinary["count"], 2, "{ordinary}");
    }

    #[tokio::test]
    async fn sealed_batch_same_request_returns_the_first_receipt_for_both_doors() {
        let jojobot = handler_of_a_bot().await;
        ensure(&jojobot, "list:alpha").await;
        ensure(&jojobot, "document:beta").await;
        for (verb, subject, args) in [
            (
                "capture",
                "list:alpha",
                serde_json::json!({
                    "subject": "list:alpha", "entries": ["alpha", "beta", "gamma"],
                    "request_id": "list-alpha",
                }),
            ),
            (
                "put_document",
                "document:beta",
                serde_json::json!({
                    "document": "document:beta", "markdown": "# Alpha\n\nfirst\n\n# Beta\n\nsecond\n\n# Gamma\n\nthird\n",
                    "request_id": "document-alpha",
                }),
            ),
        ] {
            let mut first = served(&jojobot, verb, args.clone()).await;
            assert!(first.get("error").is_none(), "{first}");
            assert_ne!(first["status"], "blocked", "{first}");
            let mut repeated = served(&jojobot, verb, args.clone()).await;
            assert_eq!(repeated["repeat"], true, "{repeated}");
            for key in ["repeat", "repeat_note", "held_changed", "status_bar"] {
                first.as_object_mut().unwrap().remove(key);
                repeated.as_object_mut().unwrap().remove(key);
            }
            assert_eq!(repeated, first, "{verb} replays the receipt");
            let facts = jojobot.reads.recall(&EntityId(subject.into())).unwrap();
            assert_eq!(facts.len(), 3, "{verb} writes once");
            let orders: std::collections::BTreeSet<_> = facts
                .iter()
                .map(|fact| fact.fields["order"].clone())
                .collect();
            assert_eq!(orders.len(), 3, "each item has its own place");
        }
    }

    /// The store takes the group and the answer is lost. That ends the server, so the caller
    /// sends the call again to the one that starts next.
    #[tokio::test]
    async fn a_batch_whose_outcome_is_unknown_is_written_once_by_its_resend() {
        use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};

        let log = InMemoryLog::default();
        let started = || {
            let log = std::sync::Arc::new(log.clone());
            crate::session::testing::handler_over_store(log)
        };
        let jojobot = started().await;
        ensure(&jojobot, "bot:otto").await;
        ensure(&jojobot, "list:alpha").await;
        let mut args = capture_args("list:alpha", "");
        args["entries"] = json!(["alpha", "beta", "gamma"]);
        args["request_id"] = json!("list-alpha");

        log.inject(Fault::LandedWithNoFence).await;
        let lost = served(&jojobot, "capture", args.clone()).await;
        assert!(lost["wrote"] != true, "the outcome is not known: {lost}");

        let ending = served(&jojobot, "capture", args.clone()).await;
        assert!(ending.get("error").is_some(), "{ending}");

        let jojobot = started().await;
        let resent = served(&jojobot, "capture", args).await;
        assert!(resent.get("error").is_none(), "{resent}");
        let facts = jojobot
            .reads
            .recall(&EntityId("list:alpha".into()))
            .unwrap();
        assert_eq!(facts.len(), 3, "the group is written once: {resent}");
    }

    /// A handler with the bot whose request ids it is sent.
    async fn handler_of_a_bot() -> Jojobot {
        let (jojobot, _) = crate::harness::handler_staged();
        ensure(&jojobot, "bot:otto").await;
        jojobot
    }

    /// A list with two chores, and their addresses.
    async fn two_chores(jojobot: &Jojobot) -> (String, String) {
        let mut addresses = Vec::new();
        for text in ["mow the lawn", "wash the car"] {
            let landed = capture_ok(
                jojobot,
                with_args(
                    capture_args("list:homer-chores", text),
                    json!({"provenance": "testimony"}),
                ),
            )
            .await;
            addresses.push(
                landed["address"]
                    .as_str()
                    .unwrap_or_else(|| panic!("a capture answers with its address: {landed}"))
                    .to_string(),
            );
        }
        (addresses[0].clone(), addresses[1].clone())
    }

    fn ticking(ticks: &[(&str, &str)], request_id: Option<&str>) -> serde_json::Value {
        with_args(
            capture_args("list:homer-chores", ""),
            json!({"provenance": "testimony","ticks": ticks
                    .iter()
                    .map(|(entry, act)| json!({"entry": entry.to_string(),"act": act.to_string()}))
                    .collect::<Vec<_>>(),"request_id": request_id.map(str::to_string)}),
        )
    }

    /// The ticks the list holds and the state each entry reads, by text.
    async fn the_list(jojobot: &Jojobot) -> (usize, Vec<String>) {
        let read = json_of(
            &jojobot
                .call(
                    "recall",
                    with_args(recall_args("list:homer-chores"), json!({"ticks": true})),
                )
                .await
                .expect("recall ok"),
        );
        let object = &read["objects"][0];
        let ticks = object["ticks"].as_array().map_or(0, Vec::len);
        let states = object["entries"]
            .as_array()
            .unwrap_or_else(|| panic!("a list answers with its entries: {read}"))
            .iter()
            .map(|entry| {
                format!(
                    "{}:{}",
                    entry["text"].as_str().unwrap_or_default(),
                    entry["state"].as_str().unwrap_or_default()
                )
            })
            .collect();
        (ticks, states)
    }

    /// A batch of entries on the chores list, as one call.
    fn entries_of(words: &[&str], request_id: Option<&str>) -> serde_json::Value {
        with_args(
            capture_args("list:homer-chores", ""),
            json!({"provenance": "testimony","entries": words
                    .iter()
                    .map(|text| text.to_string())
                    .collect::<Vec<_>>(),"request_id": request_id.map(str::to_string)}),
        )
    }

    /// The paragraphs of a batch's `possible_subject_note`, none when it has none.
    fn note_paragraphs(answered: &serde_json::Value) -> usize {
        answered["possible_subject_note"]
            .as_str()
            .map_or(0, |note| note.split("\n\n").count())
    }

    /// **A whole batch spends a note once and delivers it once; a repeat batch
    /// naming the same person spends nothing.** Two entries name Marge: the receipt
    /// carries one note about her, not two and not none. The same words sent as a
    /// second batch are told nothing, because the first delivered what it spent.
    #[tokio::test]
    async fn a_whole_batch_spends_a_note_once_and_a_repeat_batch_spends_nothing() {
        let jojobot = handler_of_a_bot().await;
        ensure(&jojobot, "list:homer-chores").await;
        ensure(&jojobot, "person:marge").await;
        // The session's first-contact teaching is outside the budget and crowds
        // a suggestion out of a receipt; an earlier capture says it, so the batch
        // under test carries the note and nothing else.
        let first_contact = jojobot
            .call("capture", capture_args("person:marge", "plays go"))
            .await
            .expect("the first capture answers");
        delivered(&jojobot, first_contact, Some(TEST_SID), "capture").await;

        let first = jojobot
            .call("capture", entries_of(&["call marge", "email marge"], None))
            .await
            .expect("the batch answers");
        let first = delivered(&jojobot, first, Some(TEST_SID), "capture").await;
        assert!(
            first["possible_subject_note"]
                .as_str()
                .is_some_and(|note| note.contains("person:marge")),
            "the batch names the person its items name: {first}"
        );
        assert_eq!(note_paragraphs(&first), 1, "once, not once for each item");

        let repeat = jojobot
            .call("capture", entries_of(&["phone marge", "text marge"], None))
            .await
            .expect("the batch answers");
        let repeat = delivered(&jojobot, repeat, Some(TEST_SID), "capture").await;
        assert_eq!(
            note_paragraphs(&repeat),
            0,
            "a batch that was already told spends nothing: {repeat}"
        );
    }

    /// **Each tick of a batch is judged against the list the ticks before it
    /// leave**, so a batch that cannot stand is refused whole, naming the item,
    /// and one that only stands in order lands in order.
    /// **A tick keeps all that its call says beside it**: the details, and the link it draws.
    #[tokio::test]
    async fn a_tick_in_a_batch_keeps_its_details_and_its_link() {
        let jojobot = handler_of_a_bot().await;
        ensure(&jojobot, "list:alpha").await;
        ensure(&jojobot, "topic:beta").await;
        let mut two = capture_args("list:alpha", "");
        two["entries"] = json!(["tent", "stove"]);
        served(&jojobot, "capture", two).await;
        let ticks = |object: &str| {
            json!({"subject": "list:alpha", "details": "because it rains", "shape": "about",
                   "object": object, "ticks": [{"entry": "list:alpha#f1", "act": "done"}]})
        };
        let list = EntityId("list:alpha".into());

        let unknown = served(&jojobot, "capture", ticks("topic:sigma")).await;
        assert_eq!(unknown["status"], "blocked", "{unknown}");
        let bare = json!({"subject": "list:alpha",
                          "tick": {"entry": "list:alpha#f2", "act": "done"}});
        let bare = served(&jojobot, "capture", bare).await;
        assert_eq!(bare["status"], "blocked", "{bare}");
        assert_eq!(jojobot.reads.recall(&list).unwrap().len(), 2, "{bare}");

        served(&jojobot, "capture", ticks("topic:beta")).await;
        let held = jojobot.reads.recall(&list).unwrap();
        let tick = held.last().expect("the tick");
        assert_eq!(tick.content, "done");
        assert_eq!(tick.details.as_deref(), Some("because it rains"));
        let edge = tick.edge.as_ref().map(|edge| edge.object.to_string());
        assert_eq!(edge.as_deref(), Some("topic:beta"));
    }

    #[tokio::test]
    async fn ticks_are_judged_in_order_and_a_batch_that_cannot_stand_writes_nothing() {
        let jojobot = handler_of_a_bot().await;
        let (lawn, car) = two_chores(&jojobot).await;

        for second in ["dropped", "done"] {
            let refused = blocked(
                &jojobot
                    .call(
                        "capture",
                        ticking(&[(&lawn, "dropped"), (&lawn, second)], None),
                    )
                    .await
                    .expect("a refusal is an answer"),
            );
            assert_eq!(refused["wrote"], false, "{refused}");
            assert!(
                refused["how_to_proceed"]
                    .as_str()
                    .is_some_and(|how| how.contains("item 2")),
                "the refusal names the second item: {refused}"
            );
            assert_eq!(
                the_list(&jojobot).await.0,
                0,
                "dropped then {second} wrote nothing"
            );
        }

        // The pair: ticks that stand only in order land.
        capture_ok(
            &jojobot,
            with_args(
                capture_args("list:homer-chores", "not the lawn"),
                json!({"tick": {"entry": lawn.clone(),"act": "dropped"},"provenance": "testimony"}),
            ),
        )
        .await;
        capture_ok(
            &jojobot,
            ticking(&[(&lawn, "undone"), (&lawn, "done")], None),
        )
        .await;
        capture_ok(&jojobot, ticking(&[(&car, "done"), (&car, "undone")], None)).await;
        let (ticks, states) = the_list(&jojobot).await;
        assert_eq!(ticks, 5);
        assert_eq!(states, ["wash the car:open", "mow the lawn:done"]);
    }
    /// **A single capture under a request id wears the class of the store error
    /// that refused it**, as it does without one: a rule the store enforces is a
    /// `change` and an outage is a `retry`. The id changes neither. Paired in one case so a build that answered every cause
    /// the same word would not pass.
    #[tokio::test]
    async fn a_capture_under_an_id_wears_the_class_of_the_store_error() {
        use crate::memory::testing::{Cause, ensure};
        for (cause, word) in [
            (Cause::Outage, "retry"),
            (Cause::Refusal("a constraint"), "change"),
        ] {
            for id in [None, Some("single-r1")] {
                let (healthy, blind) = healthy_and_down(Down::WritesAfter(0, cause));
                ensure(&healthy, "person:homer").await;
                // A request is filed under its bot, so the bot has to be there.
                ensure(&healthy, "bot:gamma").await;
                let call = blind.call(
                    "capture",
                    with_args(
                        capture_args("person:homer", "likes donuts"),
                        json!({"request_id": id}),
                    ),
                );
                let answered = match id {
                    Some(id) => {
                        let scope =
                            jojobot_domain::request::Scope::new(jojobot_domain::request::Request {
                                bot: jojobot_domain::memory::EntityId("bot:gamma".into()),
                                id: jojobot_domain::request::RequestId::parse(id)
                                    .expect("a valid id"),
                                verb: "capture".into(),
                                digest: "digest".into(),
                            });
                        jojobot_domain::request::within(scope, call).await
                    }
                    None => call.await,
                };
                let said = match answered {
                    Ok(answer) => json_of(&answer)["fix_by"].clone(),
                    Err(error) => error.data.expect("a stamped error")["fix_by"].clone(),
                };
                assert_eq!(said, word, "{id:?} under {word}");
            }
        }
    }
}

#[cfg(test)]
mod capacity_cases;
#[cfg(test)]
mod due_cases;
#[cfg(test)]
mod notes_cases;
#[cfg(test)]
mod refusal_cases;
