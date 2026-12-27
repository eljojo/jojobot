//! `capture` with `entries` or `ticks`: many entries, or many ticks, on one list in one call.

use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use jojobot_domain::testing::*;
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
    async fn sealed_batch_a_legacy_document_chunk_receipt_blocks_duplicate_replay() {
        use jojobot_domain::memory::document;
        use jojobot_domain::request::RequestId;

        let (jojobot, ledger) = handler_with_ledger().await;
        ensure(&jojobot, "document:alpha").await;
        let anchor = served(
            &jojobot,
            "put_document",
            serde_json::json!({
                "document": "document:alpha", "markdown": "# Gamma\n\nanchor\n",
            }),
        )
        .await;
        assert_eq!(anchor["sections"], 1, "{anchor}");
        let anchored = jojobot
            .reads
            .recall(&EntityId("document:alpha".into()))
            .unwrap();
        assert_eq!(anchored.len(), 1);
        let markdown = "# Alpha\n\nfirst\n\n# Beta\n\nsecond\n";
        let args = serde_json::json!({
            "document": "document:alpha", "markdown": markdown,
            "after": anchor["first"],
            "request_id": "legacy-document-alpha", "sid": TEST_SID,
        });
        let call = serde_json::from_value(serde_json::json!({
            "name": "put_document", "arguments": args.clone(),
        }))
        .unwrap();
        let crate::request::Begun::Fresh(scope, flight) = jojobot
            .begin_request(
                &call,
                &jojobot.call_context(Some(TEST_SID), &call.name, false),
            )
            .await
        else {
            panic!("a new document request has a scope");
        };
        let sections = document::split(markdown).unwrap();
        let orders = jojobot_domain::memory::order::spread(
            Some(&anchored[0].fields["order"]),
            None,
            sections.len(),
        )
        .unwrap();
        let plan = serde_json::json!({
            "orders": orders,
            "ordinal": anchored.len() + markdown.len(),
            "edges": sections.iter().map(|section| document::record_fields(section, "V")[document::EDGES].clone()).collect::<Vec<_>>(),
        }).to_string();
        let section = &sections[0];
        let mut new = build_new_fact(
            EntityId("document:alpha".into()),
            section.first_line.clone(),
            jiff::civil::Date::constant(2026, 11, 18),
        );
        new.details = Some(section.body.clone());
        new.fields = document::record_fields(section, &orders[0]);
        new.session = Some(TEST_SID.into());
        // The former put writer sent computed section fields straight to the
        // memory port. The public capture door correctly refuses those fields.
        let first = jojobot_domain::request::within(
            scope,
            jojobot_domain::request::armed_part("chunk-0", Some(plan), jojobot.writes.capture(new)),
        )
        .await
        .unwrap()
        .written()
        .expect("the former section writer lands its first chunk");
        drop(flight);
        let parts = ledger
            .parts(
                &jojobot.run_opened(TEST_SID).unwrap().bot,
                &RequestId::parse("legacy-document-alpha").unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(parts.len(), 1, "{parts:?}");
        assert_eq!(parts[0].part, "chunk-0");
        let landed: serde_json::Value = serde_json::from_str(&parts[0].recorded.landed).unwrap();
        assert_eq!(landed["address"], first.address().to_string());
        let before = jojobot
            .reads
            .recall(&EntityId("document:alpha".into()))
            .unwrap();
        assert_eq!(before.len(), 2);
        let repeated = served(&jojobot, "put_document", args).await;
        assert_eq!(
            repeated["status"], "blocked",
            "a pending legacy chunk receipt must block a new grouped put: {repeated}"
        );
        assert_eq!(
            jojobot
                .reads
                .recall(&EntityId("document:alpha".into()))
                .unwrap(),
            before,
            "a legacy receipt must never duplicate the document's first section"
        );
    }

    #[tokio::test]
    async fn sealed_batch_same_request_returns_the_first_receipt_for_both_doors() {
        let (jojobot, ledger) = handler_with_ledger().await;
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
            let parts = jojobot_domain::request::Ledger::parts(
                &ledger,
                &jojobot.run_opened(TEST_SID).unwrap().bot,
                &jojobot_domain::request::RequestId::parse(args["request_id"].as_str().unwrap())
                    .unwrap(),
            )
            .await
            .unwrap();
            assert!(
                parts.is_empty(),
                "an ordinary group keeps no request parts: {parts:?}"
            );
        }
    }

    #[tokio::test]
    async fn sealed_batch_over_the_real_writer_a_refusal_keeps_the_log_unchanged() {
        let scratch = jojobot_adapters::testing::Scratch::new("sealed-batch-alpha");
        let store =
            jojobot_adapters::dolt::Dolt::start(&scratch.0, jojobot_adapters::testing::free_port())
                .await
                .unwrap();
        jojobot_adapters::dolt::migrate::run(store.pool())
            .await
            .unwrap();
        let world = jojobot_adapters::testing::TestStore::open(store.pool()).await;
        world
            .writes
            .add_entity(jojobot_domain::memory::NewEntity::new(
                EntityId("bot:gamma".into()),
                "Gamma",
                "fixture",
            ))
            .await
            .unwrap()
            .written()
            .unwrap();
        let jojobot = Jojobot::new(
            crate::MemoryPorts {
                reads: world.reads.clone(),
                writes: world.writes.clone(),
                sessions: world.mail.sessions(),
                counting: Arc::new(jojobot_adapters::counting::Counting::new(
                    world.mail.sessions(),
                    jojobot_domain::clock::Clock::Real,
                )),
            },
            Arc::new(SpySearch::default()),
            Arc::new(
                jojobot_domain::log::mail::Mail::over_log(
                    world.writer().family_port(),
                    jojobot_domain::clock::Clock::Real,
                )
                .serialised_by(world.writer().serial()),
            ),
            Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
            seeded_registry(),
        );
        for document in ["document:alpha", "document:beta"] {
            world
                .writes
                .add_entity(jojobot_domain::memory::NewEntity::new(
                    EntityId(document.into()),
                    document,
                    "fixture",
                ))
                .await
                .unwrap()
                .written()
                .unwrap();
        }
        // This world has its own log, so the cases send the key of a session it booted.
        let sid = crate::harness::booted(&jojobot, "gamma").await;
        capture_ok(
            &jojobot,
            with_args(
                capture_args("document:alpha", "the document holds three records"),
                json!({"sets": {"record_capacity": "3"}, "sid": sid.clone()}),
            ),
        )
        .await;
        let before = jojobot
            .reads
            .recall(&EntityId("document:alpha".into()))
            .unwrap();
        assert_eq!(before.len(), 1);
        let count = || async {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM event_log WHERE first_position IS NOT NULL",
            )
            .fetch_one(store.pool())
            .await
            .unwrap()
        };
        let before_log = count().await;
        let text = "# Alpha\n\nkumquat\n\n# Beta\n\npersimmon\n\n# Gamma\n\nloquat\n";
        let refused = served(
            &jojobot,
            "put_document",
            serde_json::json!({
                "document": "document:alpha", "markdown": text, "sid": sid.clone(),
            }),
        )
        .await;
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert_eq!(count().await, before_log, "a refusal appends no batch");
        assert_eq!(
            jojobot
                .reads
                .recall(&EntityId("document:alpha".into()))
                .unwrap(),
            before
        );
        let written = served(
            &jojobot,
            "put_document",
            serde_json::json!({
                "document": "document:beta", "markdown": text, "sid": sid.clone(),
            }),
        )
        .await;
        assert_eq!(written["sections"], 3, "{written}");
        // The call also saves the run's own account, so the batches that hold a
        // section are counted and not every batch.
        let pool = store.pool();
        let holding = |filter: &'static str| async move {
            sqlx::query_scalar::<_, i64>(filter)
                .fetch_one(pool)
                .await
                .unwrap()
        };
        let any = holding(
            "SELECT COUNT(*) FROM event_log WHERE first_position IS NOT NULL AND \
             (payload LIKE '%kumquat%' OR payload LIKE '%persimmon%' OR payload LIKE '%loquat%')",
        )
        .await;
        let all = holding(
            "SELECT COUNT(*) FROM event_log WHERE first_position IS NOT NULL AND \
             payload LIKE '%kumquat%' AND payload LIKE '%persimmon%' AND payload LIKE '%loquat%'",
        )
        .await;
        assert_eq!(
            (any, all),
            (1, 1),
            "all three sections share one sealed batch"
        );
        let facts = jojobot
            .reads
            .recall(&EntityId("document:beta".into()))
            .unwrap();
        assert_eq!(
            facts
                .iter()
                .map(|fact| fact.id.0.as_str())
                .collect::<Vec<_>>(),
            ["f1", "f2", "f3"]
        );
    }

    /// A handler whose writes under a `request_id` are kept in the ledger its world holds, so
    /// a case can read the parts and the spent ids back. The bot the id belongs to is made.
    async fn handler_with_ledger() -> (Jojobot, Arc<jojobot_domain::request::Ledger>) {
        let (jojobot, world) = crate::harness::handler_staged();
        let ledger = world.requests();
        let jojobot = jojobot.with_requests(ledger.clone());
        ensure(&jojobot, "bot:otto").await;
        (jojobot, ledger)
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
        let (jojobot, _) = handler_with_ledger().await;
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
    #[tokio::test]
    async fn ticks_are_judged_in_order_and_a_batch_that_cannot_stand_writes_nothing() {
        let (jojobot, _) = handler_with_ledger().await;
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
