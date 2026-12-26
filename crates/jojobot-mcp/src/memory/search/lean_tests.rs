use super::*;
use crate::harness::with_args;
use crate::harness::*;
use crate::memory::testing::*;
use jojobot_domain::memory::FactId;
use jojobot_domain::testing::*;
use serde_json::json;

#[path = "setting_tests.rs"]
mod setting_tests;

async fn set_search_mode(jojobot: &Jojobot, sid: &str, value: &str) {
    let bot = jojobot.caller(Some(sid)).unwrap().unwrap().bot;
    setting_tests::set_mode(jojobot, sid, bot.as_str(), value).await;
}

const QUERIES: [(&str, &str); 3] = [
    (
        "one task per Codex session fresh agent wraps when its card is reported",
        "One task per Codex session: each card gets a fresh agent, which wraps when its card is reported.",
    ),
    (
        "size ratchet unknown base",
        "The size ratchet must not pass an unknown base.",
    ),
    (
        "numbered mention collection",
        "A numbered mention resolves the collection's numbered member.",
    ),
];

#[tokio::test]
async fn search_lean_part2_counts_and_pages_distinct_session_passages() {
    use jojobot_adapters::search::Retrieval;
    let mail_world = crate::harness::Served::bare();
    let indexed = mail_world.indexed().await;
    let jojobot = Jojobot::new(
        mail_world.ports(),
        Arc::new(Retrieval::new(indexed.index(), vec![indexed])),
        mail_world.mail.clone(),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    );
    let sid = writing_as(&jojobot);
    let shared = "damper ".repeat(100);
    let passage = |at| {
        let text = format!("ending {at:02} {shared}");
        jojobot_domain::memory::search::excerpt::snippet(
            &text,
            &jojobot_domain::memory::search::excerpt::literal_matches(&text, "damper"),
        )
    };
    assert_eq!(passage(0), passage(41), "the shown passage is identical");
    for at in 0..2 {
        crate::session::testing::journal_entry(&jojobot, &sid, &format!("ending {at:02} {shared}"))
            .await;
    }
    let body = answer(&jojobot, "damper", Some(sid.clone())).await;
    assert_eq!(body["results"].as_array().unwrap().len(), 2, "{body}");
    assert_eq!(
        body["total"], 2,
        "two beats with different text are two passages, though one window shows both alike"
    );

    for at in 2..42 {
        crate::session::testing::journal_entry(&jojobot, &sid, &format!("ending {at:02} {shared}"))
            .await;
    }
    for at in (0..6).chain(0..1) {
        crate::session::testing::journal_entry(&jojobot, &sid, &format!("damper setting {at}"))
            .await;
    }
    let first = answer(&jojobot, "damper", Some(sid.clone())).await;
    assert_eq!(first["results"].as_array().unwrap().len(), 5, "{first}");
    assert_eq!(
        first["total"], 48,
        "beats with equal text count once: {first}"
    );
    assert_eq!(first["not_shown"]["count"], 43, "{first}");
    let mut shown: Vec<String> = first["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| result["snippet"].as_str().unwrap().to_string())
        .collect();
    for offset in (5..48).step_by(5) {
        let page = answer_args(
            &jojobot,
            with_args(
                search_args(),
                json!({"query": "damper","sid": sid.clone(),"offset": offset}),
            ),
        )
        .await;
        assert_eq!(page["total"], 48, "{page}");
        shown.extend(
            page["results"]
                .as_array()
                .unwrap()
                .iter()
                .map(|result| result["snippet"].as_str().unwrap().to_string()),
        );
    }
    assert_eq!(
        shown.len(),
        48,
        "every passage is shown once across the pages"
    );
    let mut settings = std::collections::BTreeSet::new();
    for snippet in shown.iter().filter(|s| s.starts_with("damper setting")) {
        assert!(settings.insert(snippet), "a page repeated {snippet}");
    }
    assert_eq!(settings.len(), 6, "{shown:?}");
}

fn fact(content: &str, details: Option<String>) -> Fact {
    build_fact(
        FactId("f1".into()),
        EntityId("person:alpha".into()),
        content,
        jiff::civil::date(2026, 7, 1),
    )
    .with_details(details)
    .with_provenance(Provenance::Testimony)
    .with_standing(Standing::Settled)
    .with_inserted_at(Some("2026-07-01T00:00:00Z".parse().unwrap()))
}

fn hit(fact: Fact) -> Hit {
    let parent = EntityRef {
        id: fact.subject.clone(),
        kind: Some(EntityKind::PERSON),
        name: Some("Alpha".into()),
        aliases: Vec::new(),
    };
    Hit::Fact {
        fact: Box::new(fact),
        subject: parent.clone(),
        home: parent,
        source: None,
        superseded_by: None,
    }
}

fn corpus(passage: &str) -> Vec<Hit> {
    let mut answer = fact(
        "A heading",
        Some(format!(
            "{}\n{passage}\n{}",
            "Background. ".repeat(80),
            "Appendix. ".repeat(80)
        )),
    );
    answer.fields.insert("order".into(), "V".into());
    answer.fields.insert("level".into(), "2".into());
    answer.fields.insert("edges".into(), ";;".into());
    let mut hits = vec![hit(answer)];
    for at in 2..=12 {
        let mut noise = fact("A neighboring record", None);
        noise.id = FactId(format!("f{at}"));
        hits.push(hit(noise));
    }
    hits
}

async fn answer(jojobot: &Jojobot, query: &str, sid: Option<String>) -> serde_json::Value {
    answer_args(
        jojobot,
        with_args(search_args(), json!({"query": query,"sid": sid})),
    )
    .await
}

async fn answer_args(jojobot: &Jojobot, args: serde_json::Value) -> serde_json::Value {
    let mut input = json!({
        "query": args["query"],
        "kind": args["kind"],
        "status": args["status"],
        "provenance": args["provenance"],
        "standing": args["standing"],
        "subject": args["subject"],
        "edge": args["edge"],
        "answers_type": args["answers_type"],
        "fits_type": args["fits_type"],
        "include_mail": args["include_mail"],
        "include_links": args["include_links"],
        "include_history": args["include_history"],
        "limit": args["limit"],
        "offset": args["offset"],
        "details": args["details"],
        "review_marks": args["review_marks"],
        "clock": args["clock"],
        "reship": args["reship"],
        "sid": args["sid"],
    });
    for key in ["answers_type", "fits_type"] {
        if input[key].is_null() {
            input.as_object_mut().unwrap().remove(key);
        }
    }
    served_answer(jojobot, "search", input).await
}

async fn served_answer(
    jojobot: &Jojobot,
    verb: &str,
    args: serde_json::Value,
) -> serde_json::Value {
    use rmcp::model::{ClientCapabilities, ClientInfo, Implementation, ProtocolVersion};

    let request = serde_json::from_value(json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": verb, "arguments": args},
    }))
    .expect("a tool request");
    let (transport, mut replies) =
        rmcp::transport::OneshotTransport::<rmcp::RoleServer>::new(request);
    let mut info = ClientInfo::new(
        ClientCapabilities::default(),
        Implementation::new("read-case", "0.0.1"),
    );
    info.protocol_version = ProtocolVersion::V_2024_11_05;
    let server = rmcp::service::serve_directly(jojobot.clone(), transport, Some(info));
    let reply = tokio::time::timeout(std::time::Duration::from_secs(5), replies.recv())
        .await
        .expect("the tool response wait is bounded")
        .expect("a tool response");
    server.waiting().await.expect("the request ends");
    let reply = serde_json::to_value(reply).expect("a JSON response");
    serde_json::from_str(
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("an answer: {reply}")),
    )
    .expect("an answer body")
}

fn indexed(hits: Vec<Hit>) -> Jojobot {
    indexed_on(hits, EntityId("person:alpha".into()))
}

fn indexed_on(hits: Vec<Hit>, home: EntityId) -> Jojobot {
    use jojobot_adapters::search::Retrieval;
    use jojobot_adapters::testing::index_over::IndexOver;
    use jojobot_domain::memory::{Boot, search::DocScan};
    let world = Served::plain();
    let entity = Entity {
        folded_names: Vec::new(),
        kind: home.kind().expect("fixture entity kind"),
        id: home,
        name: "Alpha".into(),
        aliases: Vec::new(),
        source: "user-named".into(),
        crm: None,
        parent: None,
        boot: Boot::OnDemand,
        merged_into: None,
        badge: None,
        archived: None,
    };
    let facts = hits
        .into_iter()
        .map(|hit| match hit {
            Hit::Fact { fact, .. } => *fact,
            _ => panic!("the fixture contains facts"),
        })
        .collect();
    let index = IndexOver::new(&[DocScan {
        doc_id: "alpha".into(),
        title: "Alpha".into(),
        prose: String::new(),
        entity: Some(entity),
        facts,
        fields: Default::default(),
        field_links: Default::default(),
        owner: None,
        unmapped: Vec::new(),
    }])
    .index();
    Jojobot::new(
        world.ports(),
        Arc::new(Retrieval::new(index, Vec::new())),
        world.mail.clone(),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    )
}

#[tokio::test]
async fn search_lean_measure_fixed_real_queries() {
    for (query, passage) in QUERIES {
        let mut hits = corpus(passage);
        let words: Vec<_> = query.split_whitespace().collect();
        for hit in hits.iter_mut().skip(1) {
            if let Hit::Fact { fact, .. } = hit {
                fact.content = words[..words.len().div_ceil(2)].join(" ");
            }
        }
        for token_saving in [false, true] {
            let jojobot = indexed(hits.clone());
            let sid = as_bot(&jojobot, "otto");
            set_search_mode(&jojobot, &sid, if token_saving { "on" } else { "off" }).await;
            let body = answer_args(
                &jojobot,
                with_args(search_args(), json!({"query": query,"sid": sid.clone()})),
            )
            .await;
            let matched = body["results"].as_array().unwrap().iter().any(|hit| {
                ["content", "snippet"]
                    .iter()
                    .any(|key| hit[key].as_str().is_some_and(|text| text.contains(passage)))
            });
            println!(
                "SEARCH_LEAN_MEASURE {}",
                serde_json::json!({"query":query,"token_saving":token_saving,"matched":matched,"answer":body})
            );
            assert!(matched, "{body}");
        }
    }
}

#[tokio::test]
async fn search_lean_part1_serves_matching_details_and_content_passages() {
    for (query, passage) in QUERIES {
        for in_details in [false, true] {
            let record = if in_details {
                corpus(passage).remove(0)
            } else {
                hit(fact(passage, None))
            };
            let jojobot = indexed(vec![record]);
            let body = answer(&jojobot, query, None).await;
            let result = &body["results"][0];
            assert!(
                ["content", "snippet"].iter().any(|key| result[key]
                    .as_str()
                    .is_some_and(|text| text.contains(passage))),
                "{body}"
            );
            assert!(result["address"].is_string());
        }
    }
}

#[tokio::test]
async fn search_lean_part1_heading_match_keeps_body_context() {
    let passage = QUERIES[0].1;
    let jojobot = indexed(vec![hit(fact("# Workflow", Some(passage.into())))]);
    let body = answer(&jojobot, "workflow", None).await;
    assert!(
        ["content", "snippet"]
            .iter()
            .any(|key| body["results"][0][key]
                .as_str()
                .is_some_and(|text| text.contains(passage))),
        "{body}"
    );
}

#[tokio::test]
async fn search_lean_part2_pages_five_and_counts_every_remaining_match() {
    let query = QUERIES[1].0;
    let mut hits = Vec::new();
    for at in (1..=37).rev() {
        let mut record = fact(query, None);
        record.id = FactId(format!("f{at}"));
        hits.push(hit(record));
    }
    let jojobot = indexed(hits);
    let first = answer(&jojobot, query, None).await;
    assert_eq!(first["count"], 5, "{first}");
    assert_eq!(first["total"], 37, "{first}");
    assert_eq!(first["not_shown"]["count"], 32, "{first}");
    assert_eq!(first["not_shown"]["offset"], 5, "{first}");
    let next = answer_args(
        &jojobot,
        with_args(search_args(), json!({"query": query,"offset": 5})),
    )
    .await;
    assert_eq!(next["count"], 5, "{next}");
    assert_eq!(next["total"], 37, "{next}");
    assert_eq!(next["not_shown"]["count"], 27, "{next}");
    for result in next["results"].as_array().unwrap() {
        assert!(
            !first["results"]
                .as_array()
                .unwrap()
                .iter()
                .any(|before| { before["address"] == result["address"] })
        );
    }
    let empty = answer(&jojobot, "penicillin", None).await;
    assert_eq!(empty["count"], 0);
    assert_eq!(empty["total"], 0);
    assert!(empty.get("not_shown").is_none(), "{empty}");
}

#[tokio::test]
async fn search_lean_part2_more_terms_then_closer_terms_outrank_a_newer_record() {
    let mut dense = fact(
        &format!(
            "{} size ratchet unknown base {}",
            "background ".repeat(120),
            "background ".repeat(120)
        ),
        None,
    );
    dense.id = FactId("f9".into());
    let mut scattered = fact(
        &format!(
            "size {} ratchet {} unknown {} base {}",
            "background ".repeat(60),
            "background ".repeat(60),
            "background ".repeat(60),
            "background ".repeat(60)
        ),
        None,
    );
    scattered.recorded_at = jiff::civil::date(2026, 10, 1);
    let mut sparse = fact(&format!("size ratchet {}", "background ".repeat(240)), None);
    sparse.id = FactId("f2".into());
    sparse.recorded_at = scattered.recorded_at;
    let jojobot = indexed(vec![hit(scattered), hit(sparse), hit(dense)]);
    let body = answer(&jojobot, QUERIES[1].0, None).await;
    let addresses: Vec<_> = body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| result["address"].as_str().unwrap())
        .collect();
    assert_eq!(
        addresses,
        ["person:alpha#f9", "person:alpha#f1", "person:alpha#f2"],
        "{body}"
    );
}

#[tokio::test]
async fn search_lean_part3_serves_one_parent_and_no_empty_or_internal_data() {
    let mut record = fact("A heading", Some("the damper stays open".into()));
    record.fields.extend([
        ("edges".into(), ";;".into()),
        ("order".into(), "V".into()),
        ("level".into(), "2".into()),
        ("color".into(), "blue".into()),
    ]);
    record.refs.push(EntityId("person:beta".into()));
    record.edge = Some(Edge::new(
        EdgeShape::Membership,
        EntityId("org:contract-guild".into()),
    ));
    let jojobot = indexed(vec![hit(record)]);
    let control = answer_args(
        &jojobot,
        serde_json::from_value(serde_json::json!({
            "query": "damper", "include_links": true, "details": true
        }))
        .unwrap(),
    )
    .await;
    let result = &control["results"][0];
    assert_eq!(result["content"], "A heading");
    assert_eq!(result["details"], "the damper stays open");
    assert_eq!(result["refs"][0], "person:beta");
    assert_eq!(result["edge"]["object"], "org:contract-guild");
    let body = answer(&jojobot, "damper", None).await;
    let result = &body["results"][0];
    assert_eq!(result["parent"]["id"], "person:alpha", "{body}");
    assert_eq!(result["address"], "person:alpha#f1");
    assert!(result["content"].as_str().unwrap().contains("damper"));
    for key in [
        "about",
        "home",
        "subject",
        "snippet",
        "inserted_at",
        "refs",
        "edge",
    ] {
        assert!(result.get(key).is_none(), "{key}: {body}");
    }
    assert_eq!(result["fields"]["color"], "blue");
    for key in ["edges", "order", "level"] {
        assert!(result["fields"].get(key).is_none(), "{key}: {body}");
    }
    fn no_empty(value: &serde_json::Value) {
        match value {
            serde_json::Value::Array(items) => {
                assert!(!items.is_empty());
                items.iter().for_each(no_empty);
            }
            serde_json::Value::Object(fields) => {
                assert!(!fields.is_empty());
                fields.values().for_each(no_empty);
            }
            serde_json::Value::String(text) => assert!(!text.is_empty()),
            serde_json::Value::Null => panic!("null result field"),
            _ => {}
        }
    }
    no_empty(result);

    let mut foreign = fact("damper", None);
    foreign.subject = EntityId("person:beta".into());
    let mut foreign_hit = hit(foreign);
    if let Hit::Fact { home, .. } = &mut foreign_hit {
        home.id = EntityId("person:alpha".into());
    }
    let foreign = handler_on_searching(
        &Served::plain(),
        Arc::new(SpySearch::over_memory(Coverage::Loaded, vec![foreign_hit])),
    );
    let body = answer(&foreign, "damper", None).await;
    assert_eq!(body["results"][0]["parent"]["id"], "person:alpha");
    assert_eq!(body["results"][0]["subject"]["id"], "person:beta");
    assert_eq!(body["results"][0]["address"], "person:alpha#f1");
}

#[tokio::test]
async fn search_lean_part4_teaches_each_note_once_without_spending_anonymous_notes() {
    use jojobot_domain::memory::document;
    let section = document::split("# Damper\n\nThe damper stays open.\n")
        .unwrap()
        .remove(0);
    let home = EntityId("document:alpha".into());
    let mut record = fact(&section.first_line, Some(section.body.clone()));
    record.home = home.clone();
    record.subject = home.clone();
    record.fields = document::record_fields(&section, "V");
    let jojobot = indexed_on(vec![hit(record)], home);
    let sid = writing_as(&jojobot);
    let first = answer(&jojobot, "damper", Some(sid.clone())).await;
    assert!(first["mail"]["note"].is_string(), "{first}");
    assert!(first["read_the_document"].is_string(), "{first}");
    assert!(!first["left_out"].as_array().unwrap().is_empty(), "{first}");
    assert!(
        first["details_left_out"]["how_to_ask"].is_string(),
        "{first}"
    );
    let second = answer(&jojobot, "damper", Some(sid.clone())).await;
    assert_eq!(first["results"], second["results"]);
    assert!(second.get("read_the_document").is_none(), "{second}");
    if first["corpus"]["note"].is_string() {
        assert!(
            second["corpus"].get("note").is_none(),
            "first: {first}; second: {second}"
        );
    } else {
        assert!(first["left_out"].to_string().contains("corpus"), "{first}");
        assert!(second["corpus"]["note"].is_string(), "{second}");
    }
    let third = answer(&jojobot, "damper", Some(sid.clone())).await;
    assert!(third["corpus"].get("note").is_none(), "{third}");
    assert!(second.get("left_out").is_none(), "{second}");
    assert!(second["mail"].get("note").is_none(), "{second}");
    assert!(second["matching"].get("note").is_none(), "{second}");
    assert!(
        second["details_left_out"]["how_to_ask"].is_string(),
        "{second}"
    );
    assert_eq!(second["details_left_out"]["count"], 1);
    assert_eq!(second["mail"]["searched"], false);
    let fresh = as_bot(&jojobot, "delta");
    let fresh = answer(&jojobot, "damper", Some(fresh)).await;
    assert!(fresh["read_the_document"].is_string(), "{fresh}");
    ensure(&jojobot, "document:alpha").await;
    let empty = answer(
        &jojobot,
        "alpha impossible absent nonexistent",
        Some(sid.clone()),
    )
    .await;
    assert!(empty["shares_a_word"]["note"].is_string(), "{empty}");
    let again = answer(
        &jojobot,
        "alpha impossible absent nonexistent",
        Some(sid.clone()),
    )
    .await;
    assert!(again["shares_a_word"].get("note").is_none(), "{again}");
    assert_eq!(
        again["shares_a_word"]["things"],
        empty["shares_a_word"]["things"]
    );
    for _ in 0..2 {
        let anonymous = answer(&jojobot, "damper", None).await;
        assert!(anonymous["mail"]["note"].is_string(), "{anonymous}");
        assert!(anonymous["read_the_document"].is_string(), "{anonymous}");
        assert!(anonymous["left_out"].is_array(), "{anonymous}");
    }
}

#[tokio::test]
async fn search_lean_part4_leaves_unrelated_held_news_for_the_next_answer() {
    use crate::mailboxes::testing::{counting_handler, owning, send};
    let (jojobot, _) = counting_handler();
    let sid = owning(&jojobot, "otto").await;
    owning(&jojobot, "gamma").await;
    let sent = send(&jojobot, "otto", "gamma", "the errand is ready").await;
    let id = sent["id"].as_str().unwrap().to_string();
    let read = served_answer(&jojobot, "read_mailbox", json!({"sid": sid})).await;
    assert!(
        read["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["id"] == id)
    );
    let other = as_bot(&jojobot, "otto");
    let retired = jojobot
        .call(
            "mark_processed",
            json!({"message_id": id.clone(),"sid": other}),
        )
        .await
        .unwrap();
    assert_eq!(json_of(&retired)["state"], "processed");
    let refused = answer_args(
        &jojobot,
        with_args(
            search_args(),
            json!({"query": "damper","answers_type": "contract-no-such-type","sid": sid.clone()}),
        ),
    )
    .await;
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert!(refused.get("held_changed").is_none(), "{refused}");
    let searched = answer(&jojobot, "damper", Some(sid.clone())).await;
    assert!(searched.get("held_changed").is_none(), "{searched}");
    ensure(&jojobot, "person:alpha").await;
    let read = served_answer(
        &jojobot,
        "recall",
        json!({"sid": sid, "subject": "person:alpha", "facts": true}),
    )
    .await;
    assert!(
        read["held_changed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|notice| { notice["message"] == id && notice["state"] == "processed" }),
        "the search must not spend news it did not show: {read}"
    );
}

#[tokio::test]
async fn search_lean_part4_keeps_news_about_a_hits_parent_and_subject() {
    let spy = Arc::new(SpySearch::default());
    let jojobot = handler_with(spy.clone());
    let sid = as_bot(&jojobot, "otto");
    let other = as_bot(&jojobot, "gamma");
    let mut addresses = Vec::new();
    for home in ["person:alpha", "person:beta"] {
        let claim = capture_as(&jojobot, &other, capture_args(home, "damper before")).await;
        addresses.push(address_of(&claim));
        served_answer(
            &jojobot,
            "recall",
            json!({"sid": sid, "subject": home, "facts": true}),
        )
        .await;
    }
    let shown = capture_as(
        &jojobot,
        &other,
        capture_args("person:alpha", "damper result"),
    )
    .await;
    let doc = jojobot
        .reads
        .scan_entity(&EntityId::person("person:alpha"))
        .unwrap()
        .unwrap();
    let result = doc
        .facts
        .into_iter()
        .find(|fact| fact.address().to_string() == address_of(&shown))
        .unwrap();
    let mut result = hit(result);
    if let Hit::Fact { subject, .. } = &mut result {
        subject.id = EntityId::person("person:beta");
        subject.name = Some("Beta".into());
    }
    spy.answer_with(vec![result]);
    for address in &addresses {
        jojobot
            .call("update_fact", with_args(update_args(address), json!({"sid": other.clone(),"content": "damper after","provenance": "inference"})))
            .await
            .unwrap();
    }
    set_search_mode(&jojobot, &sid, "on").await;
    let lean = answer_args(
        &jojobot,
        serde_json::from_value(serde_json::json!({
            "query": "damper", "sid": sid
        }))
        .unwrap(),
    )
    .await;
    assert!(lean["total"].is_number(), "{lean}");
    assert!(
        lean["left_out"].is_array() || lean["left_out"].is_object(),
        "{lean}"
    );
    assert_eq!(lean["results"].as_array().unwrap().len(), 1, "{lean}");
    set_search_mode(&jojobot, &sid, "off").await;
    let _body = answer(&jojobot, "damper", Some(sid)).await;
    for address in addresses {
        assert!(
            lean["held_changed"]
                .as_array()
                .is_some_and(|notices| notices.iter().any(|notice| notice["address"] == address)),
            "parent and subject news were served: {lean}"
        );
    }
}

#[tokio::test]
async fn search_lean_part4_keeps_news_about_an_entity_hits_parent() {
    let spy = Arc::new(SpySearch::default());
    let jojobot = handler_with(spy.clone());
    let sid = as_bot(&jojobot, "otto");
    let other = as_bot(&jojobot, "gamma");
    let claim = capture_as(
        &jojobot,
        &other,
        capture_args("person:beta", "damper before"),
    )
    .await;
    let address = address_of(&claim);
    served_answer(
        &jojobot,
        "recall",
        json!({"sid": sid, "subject": "person:beta", "facts": true}),
    )
    .await;
    ensure(&jojobot, "person:alpha").await;
    let mut entity = jojobot
        .reads
        .scan_entity(&EntityId::person("person:alpha"))
        .unwrap()
        .unwrap()
        .entity
        .unwrap();
    entity.parent = Some(EntityId::person("person:beta"));
    spy.answer_with(vec![Hit::Entity {
        entity,
        doc_id: "alpha".into(),
        edges: Vec::new(),
        answers: None,
    }]);
    jojobot
        .call(
            "update_fact",
            with_args(
                update_args(&address),
                json!({"sid": other,"content": "damper after","provenance": "inference"}),
            ),
        )
        .await
        .unwrap();
    let body = answer(&jojobot, "damper", Some(sid)).await;
    assert_eq!(body["results"][0]["parent"], "person:beta");
    assert!(
        body["held_changed"]
            .as_array()
            .is_some_and(|notices| notices.iter().any(|notice| {
                notice["address"] == address
                    || notice["claims_edited"]
                        .as_array()
                        .is_some_and(|claims| claims.iter().any(|claim| claim == &address))
            })),
        "a parent named as a handle is related too: {body}"
    );
}

#[tokio::test]
async fn search_lean_part5_budget_keeps_notes_unspent_and_counts_actual_text() {
    let jojobot = indexed(vec![hit(fact("damper stays open", Some("reason".into())))]);
    let sid = writing_as(&jojobot);
    crate::session::testing::journal_entry(&jojobot, &sid, "begin the lookup").await;
    let run = jojobot.caller(Some(&sid)).unwrap().unwrap().sid;
    set_search_mode(&jojobot, &sid, "on").await;
    jojobot.counting.settle().await;
    let before = crate::session::testing::run_named(&jojobot, run.as_str()).served_chars;
    let lean = answer_args(
        &jojobot,
        serde_json::from_value(serde_json::json!({
            "query": "damper", "sid": sid
        }))
        .unwrap(),
    )
    .await;
    assert!(lean["total"].is_number(), "{lean}");
    assert!(
        lean["left_out"].is_array() || lean["left_out"].is_object(),
        "{lean}"
    );
    assert_eq!(lean["results"][0]["content"], "damper stays open\n\nreason");
    jojobot.counting.settle().await;
    let after = crate::session::testing::run_named(&jojobot, run.as_str()).served_chars;
    assert_eq!(after - before, lean.to_string().chars().count() as u64);
    set_search_mode(&jojobot, &sid, "off").await;
    let normal = answer(&jojobot, "damper", Some(sid.clone())).await;
    assert_eq!(normal["results"], lean["results"]);
    assert!(normal["mail"]["note"].is_string(), "{normal}");
    assert!(
        normal["details_left_out"]["how_to_ask"].is_string(),
        "{normal}"
    );
    let claims_shipped = normal["teaching"].as_array().is_some_and(|notes| {
        notes
            .iter()
            .any(|note| note.as_str() == Some(crate::teaching::CLAIMS_TEACHING))
    });
    if !claims_shipped {
        assert!(
            normal["left_out"].to_string().contains("claims_note"),
            "{normal}"
        );
    }
    let caller = jojobot.caller(Some(&sid)).unwrap().unwrap();
    assert_eq!(
        jojobot
            .teachings
            .has_contact(&caller.sid, crate::teaching::CLAIMS_DOMAIN)
            .await
            .unwrap(),
        claims_shipped
    );
    let explicit_false = answer_args(
        &jojobot,
        serde_json::from_value(serde_json::json!({
            "query": "damper", "sid": sid
        }))
        .unwrap(),
    )
    .await;
    assert_eq!(explicit_false["total"], 1, "{explicit_false}");
    assert!(
        explicit_false["mail"].get("note").is_none(),
        "{explicit_false}"
    );
    let anonymous = answer_args(
        &jojobot,
        serde_json::from_value(serde_json::json!({
            "query": "nonexistent"
        }))
        .unwrap(),
    )
    .await;
    assert_eq!(anonymous["results"], serde_json::json!([]));
    assert!(anonymous["matching"].is_object(), "{anonymous}");
    let refused = answer_args(
        &jojobot,
        serde_json::from_value(serde_json::json!({
            "query": "damper", "answers_type": "contract-no-such-type"
        }))
        .unwrap(),
    )
    .await;
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert!(refused["how_to_proceed"].is_string(), "{refused}");
}

#[tokio::test]
async fn search_lean_part5_an_empty_type_does_not_spend_unshown_teaching() {
    let jojobot = handler_shipped();
    let sid = writing_as(&jojobot);
    set_search_mode(&jojobot, &sid, "on").await;
    let lean = answer_args(
        &jojobot,
        serde_json::from_value(serde_json::json!({
            "answers_type": "trip", "sid": sid
        }))
        .unwrap(),
    )
    .await;
    assert_eq!(lean["results"], serde_json::json!([]));
    assert!(
        lean["left_out"].is_array() || lean["left_out"].is_object(),
        "{lean}"
    );
    set_search_mode(&jojobot, &sid, "off").await;
    for (query, kind) in [
        (None, Some("person".to_string())),
        (Some("damper".to_string()), None),
    ] {
        let narrowed = answer_args(
            &jojobot,
            with_args(
                search_args(),
                json!({"answers_type": "trip","query": query,"kind": kind,"sid": sid.clone()}),
            ),
        )
        .await;
        assert_eq!(narrowed["results"], serde_json::json!([]), "{narrowed}");
        assert_eq!(narrowed["type_keys"][0]["name"], "trip", "{narrowed}");
        assert!(
            !narrowed["teaching"]
                .as_array()
                .is_some_and(|notes| notes.iter().any(|note| note.as_str()
                    == Some(&crate::teaching::empty_shipped_type_teaching("trip")))),
            "{narrowed}"
        );
    }
    let normal = answer_args(
        &jojobot,
        with_args(search_args(), json!({"answers_type": "trip","sid": sid})),
    )
    .await;
    let expected = crate::teaching::empty_shipped_type_teaching("trip");
    assert!(
        normal["teaching"]
            .as_array()
            .unwrap()
            .iter()
            .any(|note| note.as_str() == Some(&expected)),
        "{normal}"
    );
}

#[tokio::test]
async fn search_lean_part5_waiting_mail_is_independent_of_the_layer_budget() {
    use crate::mailboxes::testing::{counting_handler, owning, send};
    let (jojobot, _) = counting_handler();
    let sid = owning(&jojobot, "otto").await;
    owning(&jojobot, "gamma").await;
    send(&jojobot, "otto", "gamma", "the errand is ready").await;
    set_search_mode(&jojobot, &sid, "off").await;
    let normal = answer(&jojobot, "damper", Some(sid.clone())).await;
    assert_eq!(normal["status_bar"]["mail_waiting"], 1, "{normal}");
    assert!(normal["mail"]["note"].is_string(), "{normal}");
    set_search_mode(&jojobot, &sid, "on").await;
    let lean = answer_args(
        &jojobot,
        serde_json::from_value(serde_json::json!({
            "query": "damper", "sid": sid
        }))
        .unwrap(),
    )
    .await;
    assert_eq!(lean["results"], serde_json::json!([]));
    assert_eq!(lean["status_bar"]["mail_waiting"], 1, "{lean}");
    assert!(
        lean["left_out"].is_array() || lean["left_out"].is_object(),
        "{lean}"
    );
}

#[tokio::test]
async fn search_lean_part5_keeps_a_cut_claims_teaching_unspent() {
    // A spawned transport does not inherit this component case's task-local budget.
    async fn native_answer_args(jojobot: &Jojobot, args: serde_json::Value) -> serde_json::Value {
        let sid = args["sid"].as_str().map(str::to_string);
        let answer = jojobot.call("search", args).await.expect("search answers");
        crate::harness::delivered(jojobot, answer, sid.as_deref(), "search").await
    }

    let jojobot = handler_with(Arc::new(SpySearch::answering(vec![
        Hit::Prose {
            doc_id: "doc-alpha".into(),
            title: "alpha".into(),
            entity: None,
            edges: Vec::new(),
            snippet: "damper notes".into(),
        },
        hit(fact("damper stays open", None)),
    ])));
    let sid = writing_as(&jojobot);
    let caller = jojobot.caller(Some(&sid)).unwrap().unwrap();
    let first = crate::settings::CALL_BUDGET
        .scope(
            crate::settings::TokenSaving::with_budget(crate::answer::compose::Budget {
                layers: usize::MAX,
                ceiling: 1,
            }),
            native_answer_args(
                &jojobot,
                with_args(search_args(), json!({"query": "damper","sid": sid.clone()})),
            ),
        )
        .await;
    assert_eq!(first["results"].as_array().unwrap().len(), 1, "{first}");
    assert_eq!(first["results"][0]["hit"], "prose", "{first}");
    assert_eq!(first["not_shown"]["offset"], 1, "{first}");
    assert!(
        !jojobot
            .teachings
            .has_contact(&caller.sid, crate::teaching::CLAIMS_DOMAIN)
            .await
            .unwrap(),
        "a cut claim spent its teaching: {first}"
    );

    let next = crate::settings::CALL_BUDGET
        .scope(
            crate::settings::TokenSaving::with_budget(crate::answer::compose::Budget {
                layers: usize::MAX,
                ..crate::answer::compose::Budget::of_setting(false)
            }),
            native_answer_args(
                &jojobot,
                with_args(
                    search_args(),
                    json!({"query": "damper","sid": sid,"offset": 1}),
                ),
            ),
        )
        .await;
    assert_eq!(next["results"][0]["hit"], "fact", "{next}");
    assert!(
        next["teaching"]
            .as_array()
            .is_some_and(|notes| !notes.is_empty()),
        "{next}"
    );
    assert!(
        jojobot
            .teachings
            .has_contact(&caller.sid, crate::teaching::CLAIMS_DOMAIN)
            .await
            .unwrap(),
        "the served teaching was not spent: {next}"
    );
}

/// One search read as the session is handed it, under `ceiling` when one is given.
async fn handed(
    jojobot: &Jojobot,
    args: serde_json::Value,
    ceiling: Option<usize>,
) -> serde_json::Value {
    let sid = args["sid"].as_str().map(str::to_string);
    let normal = crate::answer::compose::Budget::of_setting(false);
    let budget = crate::answer::compose::Budget {
        ceiling: ceiling.unwrap_or(normal.ceiling),
        ..normal
    };
    crate::settings::CALL_BUDGET
        .scope(crate::settings::TokenSaving::with_budget(budget), async {
            let answer = jojobot.call("search", args).await.expect("search answers");
            crate::harness::delivered(jojobot, answer, sid.as_deref(), "search").await
        })
        .await
}

/// **The counts of a search describe the hits that stayed**: a hit the ceiling
/// cut adds nothing to the fallback count or to the details left out.
#[tokio::test]
async fn search_counts_describe_only_the_hits_that_stay() {
    let mut second = fact("damper stays shut", Some("second reason".into()));
    second.id = FactId("f2".into());
    let jojobot = handler_with(Arc::new(SpySearch::answering(vec![
        hit(fact("damper stays open", Some("first reason".into()))),
        hit(second),
    ])));
    let args = with_args(
        search_args(),
        json!({"query": "damper", "clock": "happened_at"}),
    );

    let whole = handed(&jojobot, args.clone(), None).await;
    assert_eq!(whole["rank_fallbacks"], 2, "{whole}");
    assert_eq!(whole["details_left_out"]["count"], 2, "{whole}");

    let cut = handed(&jojobot, args, Some(1)).await;
    assert_eq!(cut["results"].as_array().unwrap().len(), 1, "{cut}");
    assert_eq!(cut["rank_fallbacks"], 1, "{cut}");
    assert_eq!(cut["details_left_out"]["count"], 1, "{cut}");
}

/// **The note that points at a document follows a document hit that stayed.**
#[tokio::test]
async fn a_cut_document_hit_takes_its_document_note_with_it() {
    let mut section = fact("damper section", None);
    section.id = FactId("f2".into());
    section.home = EntityId("document:alpha".into());
    section.fields.insert("order".into(), "V".into());
    section.fields.insert("level".into(), "2".into());
    section.fields.insert("edges".into(), ";;".into());
    let mut long = hit(section);
    if let Hit::Fact { home, .. } = &mut long {
        home.id = EntityId("document:alpha".into());
        home.kind = Some(EntityKind::DOCUMENT);
        home.name = Some("A".repeat(8_000));
    }
    let jojobot = handler_with(Arc::new(SpySearch::answering(vec![
        hit(fact("damper stays open", None)),
        long,
    ])));
    let sid = writing_as(&jojobot);
    let args = with_args(search_args(), json!({"query": "damper", "sid": sid}));

    let cut = handed(&jojobot, args, Some(12_000)).await;
    assert_eq!(cut["results"].as_array().unwrap().len(), 1, "{cut}");
    // Neither served nor named as left out: the note was not a candidate.
    assert!(!cut.to_string().contains("read_the_document"), "{cut}");

    let next = handed(
        &jojobot,
        with_args(
            search_args(),
            json!({"query": "damper", "sid": sid, "offset": 1}),
        ),
        None,
    )
    .await;
    assert!(next["read_the_document"].is_string(), "{next}");
}

/// **An archived claim hit earns no teaching about claims**, and leaves it for
/// the first active claim the session is handed.
#[tokio::test]
async fn an_archived_claim_hit_does_not_spend_the_teaching_about_claims() {
    let mut archived = fact("damper stayed open", None);
    archived.status = jojobot_domain::memory::FactStatus::Archived;
    let jojobot = handler_with(Arc::new(SpySearch::answering(vec![hit(archived)])));
    let sid = writing_as(&jojobot);
    let caller = jojobot.caller(Some(&sid)).unwrap().unwrap();

    let answer = handed(
        &jojobot,
        with_args(
            search_args(),
            json!({"query": "damper", "status": "archived", "sid": sid}),
        ),
        None,
    )
    .await;
    assert_eq!(answer["results"][0]["status"], "archived", "{answer}");
    assert!(
        !answer
            .to_string()
            .contains(&serde_json::json!(crate::teaching::CLAIMS_TEACHING).to_string()),
        "{answer}"
    );
    assert!(!answer.to_string().contains("claims_note"), "{answer}");
    assert!(
        !jojobot
            .teachings
            .has_contact(&caller.sid, crate::teaching::CLAIMS_DOMAIN)
            .await
            .unwrap(),
        "{answer}"
    );
}
