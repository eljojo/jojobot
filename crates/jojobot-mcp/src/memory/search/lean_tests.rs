use super::*;
use crate::harness::with_args;
use crate::harness::*;
use crate::memory::testing::*;
use jojobot_domain::memory::{NewEntity, NewFact};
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
    let mail_world = crate::harness::Served::bare();
    let jojobot = handler_on(&mail_world);
    let sid = writing_as(&jojobot);
    let shared = "damper ".repeat(100);
    for at in 0..2 {
        crate::session::testing::journal_entry(&jojobot, &sid, &format!("ending {at:02} {shared}"))
            .await;
    }
    let body = answer(&jojobot, "damper", Some(sid.clone())).await;
    assert_eq!(body["results"].as_array().unwrap().len(), 2, "{body}");
    assert_eq!(
        body["results"][0]["snippet"], body["results"][1]["snippet"],
        "the two passages are shown alike: {body}"
    );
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

/// A claim on `person:alpha` in the operator's words.
fn fact(content: &str, details: Option<String>) -> NewFact {
    let mut claim = build_new_fact(
        EntityId("person:alpha".into()),
        content,
        jiff::civil::date(2026, 7, 1),
    );
    claim.details = details;
    claim.provenance = Provenance::Testimony;
    claim.standing = Some(Standing::Settled);
    claim
}

fn corpus(passage: &str) -> Vec<NewFact> {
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
    let mut claims = vec![answer];
    claims.extend((2..=12).map(|_| fact("A neighboring record", None)));
    claims
}

async fn answer(jojobot: &Jojobot, query: &str, sid: Option<String>) -> serde_json::Value {
    answer_args(
        jojobot,
        with_args(search_args(), json!({"query": query,"sid": sid})),
    )
    .await
}

/// The same search with the hits this run already holds served in full again.
async fn answer_again(jojobot: &Jojobot, query: &str, sid: Option<String>) -> serde_json::Value {
    answer_args(
        jojobot,
        with_args(
            search_args(),
            json!({"query": query, "sid": sid, "reship": true}),
        ),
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

/// Write the claim, after the things it names.
async fn write(jojobot: &Jojobot, claim: NewFact) {
    let drawn = claim.edge.as_ref().map(|edge| edge.object.clone());
    for named in std::iter::once(&claim.subject)
        .chain(&claim.refs)
        .chain(drawn.as_ref())
    {
        ensure(jojobot, named.as_str()).await;
    }
    jojobot
        .writes
        .capture(claim)
        .await
        .expect("the claim is taken")
        .written()
        .expect("the claim is not blocked");
}

/// A handler that holds these claims, numbered in the order they are written.
async fn indexed(claims: Vec<NewFact>) -> Jojobot {
    let jojobot = handler();
    for claim in claims {
        write(&jojobot, claim).await;
    }
    jojobot
}

#[tokio::test]
async fn search_lean_measure_fixed_real_queries() {
    for (query, passage) in QUERIES {
        let mut hits = corpus(passage);
        let words: Vec<_> = query.split_whitespace().collect();
        for noise in hits.iter_mut().skip(1) {
            noise.content = words[..words.len().div_ceil(2)].join(" ");
        }
        for token_saving in [false, true] {
            let jojobot = indexed(hits.clone()).await;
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
                fact(passage, None)
            };
            let jojobot = indexed(vec![record]).await;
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
    let jojobot = indexed(vec![fact("# Workflow", Some(passage.into()))]).await;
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
    let jojobot = indexed((0..37).map(|_| fact(query, None)).collect()).await;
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
    let dense = fact(
        &format!(
            "{} size ratchet unknown base {}",
            "background ".repeat(120),
            "background ".repeat(120)
        ),
        None,
    );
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
    sparse.recorded_at = scattered.recorded_at;
    let jojobot = indexed(vec![scattered, sparse, dense]).await;
    let body = answer(&jojobot, QUERIES[1].0, None).await;
    let addresses: Vec<_> = body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| result["address"].as_str().unwrap())
        .collect();
    assert_eq!(
        addresses,
        ["person:alpha#f3", "person:alpha#f1", "person:alpha#f2"],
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
    let jojobot = indexed(vec![record]).await;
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
}

#[tokio::test]
async fn search_lean_part4_teaches_each_note_once_without_spending_anonymous_notes() {
    use jojobot_domain::memory::document;
    let section = document::split("# Damper\n\nThe damper stays open.\n")
        .unwrap()
        .remove(0);
    let home = EntityId("document:alpha".into());
    let mut record = fact(&section.first_line, Some(section.body.clone()));
    record.subject = home;
    record.fields = document::record_fields(&section, "V");
    let jojobot = indexed(vec![record]).await;
    let sid = writing_as(&jojobot);
    let first = answer(&jojobot, "damper", Some(sid.clone())).await;
    assert!(first["mail"]["note"].is_string(), "{first}");
    assert!(first["read_the_document"].is_string(), "{first}");
    assert!(!first["left_out"].as_array().unwrap().is_empty(), "{first}");
    assert!(
        first["details_left_out"]["how_to_ask"].is_string(),
        "{first}"
    );
    let second = answer_again(&jojobot, "damper", Some(sid.clone())).await;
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
async fn search_lean_part4_keeps_news_about_a_hits_parent() {
    let jojobot = handler();
    let sid = as_bot(&jojobot, "otto");
    let other = as_bot(&jojobot, "gamma");
    let claim = capture_as(
        &jojobot,
        &other,
        capture_args("person:alpha", "kiln before"),
    )
    .await;
    let address = address_of(&claim);
    served_answer(
        &jojobot,
        "recall",
        json!({"sid": sid, "subject": "person:alpha", "facts": true}),
    )
    .await;
    capture_as(
        &jojobot,
        &other,
        capture_args("person:alpha", "damper result"),
    )
    .await;
    jojobot
        .call(
            "update_fact",
            with_args(
                update_args(&address),
                json!({"sid": other,"content": "kiln after","provenance": "inference"}),
            ),
        )
        .await
        .unwrap();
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
    assert!(
        lean["held_changed"]
            .as_array()
            .is_some_and(|notices| notices.iter().any(|notice| notice["address"] == address)),
        "news about the parent was served: {lean}"
    );
}

#[tokio::test]
async fn search_lean_part4_keeps_news_about_an_entity_hits_parent() {
    let jojobot = handler();
    let sid = as_bot(&jojobot, "otto");
    let other = as_bot(&jojobot, "gamma");
    let claim = capture_as(&jojobot, &other, capture_args("person:beta", "kiln before")).await;
    let address = address_of(&claim);
    served_answer(
        &jojobot,
        "recall",
        json!({"sid": sid, "subject": "person:beta", "facts": true}),
    )
    .await;
    let mut child = NewEntity::new(EntityId::person("person:alpha"), "Damper", "user-named");
    child.parent = Some(EntityId::person("person:beta"));
    jojobot
        .writes
        .add_entity(child)
        .await
        .expect("the log takes the person")
        .written()
        .expect("the person is not blocked");
    jojobot
        .call(
            "update_fact",
            with_args(
                update_args(&address),
                json!({"sid": other,"content": "kiln after","provenance": "inference"}),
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
    let jojobot = indexed(vec![fact("damper stays open", Some("reason".into()))]).await;
    let sid = writing_as(&jojobot);
    crate::session::testing::journal_entry(&jojobot, &sid, "begin the lookup").await;
    let run = jojobot.caller(Some(&sid)).unwrap().unwrap().sid;
    set_search_mode(&jojobot, &sid, "on").await;
    jojobot.counting.settle().await;
    let before = crate::session::testing::run_named(&jojobot, run.as_str()).served;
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
    let after = crate::session::testing::run_named(&jojobot, run.as_str()).served;
    assert_eq!(after - before, lean.to_string().chars().count() as u64);
    set_search_mode(&jojobot, &sid, "off").await;
    let normal = answer_again(&jojobot, "damper", Some(sid.clone())).await;
    assert_eq!(normal["results"], lean["results"]);
    assert!(normal["matching"]["note"].is_string(), "{normal}");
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
        !jojobot
            .untaught(crate::teaching::CLAIMS_DOMAIN, &caller)
            .await,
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
async fn search_lean_part5_an_empty_type_is_taught_once_under_token_saving() {
    let jojobot = handler_shipped();
    let sid = writing_as(&jojobot);
    set_search_mode(&jojobot, &sid, "on").await;
    let expected = crate::teaching::empty_shipped_type_teaching("trip");
    let teaches = |body: &serde_json::Value| {
        body["teaching"]
            .as_array()
            .is_some_and(|notes| notes.iter().any(|note| note.as_str() == Some(&expected)))
    };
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
        assert!(!teaches(&narrowed), "{narrowed}");
    }
    let lean = answer_args(
        &jojobot,
        with_args(
            search_args(),
            json!({"answers_type": "trip","sid": sid.clone()}),
        ),
    )
    .await;
    assert_eq!(lean["results"], serde_json::json!([]));
    assert!(teaches(&lean), "{lean}");
    set_search_mode(&jojobot, &sid, "off").await;
    let normal = answer_args(
        &jojobot,
        with_args(search_args(), json!({"answers_type": "trip","sid": sid})),
    )
    .await;
    assert!(!teaches(&normal), "{normal}");
}

#[tokio::test]
async fn search_lean_part5_keeps_a_cut_claims_teaching_unspent() {
    // A spawned transport does not inherit this component case's task-local budget.
    async fn native_answer_args(jojobot: &Jojobot, args: serde_json::Value) -> serde_json::Value {
        let sid = args["sid"].as_str().map(str::to_string);
        let answer = jojobot.call("search", args).await.expect("search answers");
        crate::harness::delivered(jojobot, answer, sid.as_deref(), "search").await
    }

    // The page says both asked words and the claim one, so the page ranks first.
    let jojobot = indexed(vec![fact("damper stays open", None)]).await;
    jojobot
        .writes
        .set_prose(&EntityId::person("person:alpha"), "damper notes", None)
        .await
        .expect("the prose is stored");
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
                with_args(
                    search_args(),
                    json!({"query": "damper notes","sid": sid.clone()}),
                ),
            ),
        )
        .await;
    assert_eq!(first["results"].as_array().unwrap().len(), 1, "{first}");
    assert_eq!(first["results"][0]["hit"], "prose", "{first}");
    assert_eq!(first["not_shown"]["offset"], 1, "{first}");
    assert!(
        jojobot
            .untaught(crate::teaching::CLAIMS_DOMAIN, &caller)
            .await,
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
                    json!({"query": "damper notes","sid": sid,"offset": 1}),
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
        !jojobot
            .untaught(crate::teaching::CLAIMS_DOMAIN, &caller)
            .await,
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
    let jojobot = indexed(vec![
        fact("damper stays open", Some("first reason".into())),
        fact("damper stays shut", Some("second reason".into())),
    ])
    .await;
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

/// The claim and the section of a document that both match, the claim first.
async fn a_claim_above_a_document_hit() -> (Jojobot, String) {
    // The claim says both asked words and the section one, so the claim ranks first.
    let jojobot = indexed(vec![fact("damper stays open", None)]).await;
    let mut section = fact("damper section", None);
    section.subject = EntityId("document:beta".into());
    section.fields.insert("order".into(), "V".into());
    section.fields.insert("level".into(), "2".into());
    section.fields.insert("edges".into(), ";;".into());
    write(&jojobot, section).await;
    let sid = writing_as(&jojobot);
    (jojobot, sid)
}

/// **The note that points at a document follows a document hit that stayed.**
#[tokio::test]
async fn a_cut_document_hit_takes_its_document_note_with_it() {
    let asked = |sid: &str| with_args(search_args(), json!({"query": "damper open", "sid": sid}));
    // The answer cuts its notes before its hits, so the case walks the ceiling down from
    // the whole answer to the first one at which a hit goes. Each step has a world of its
    // own, because a served answer spends its notes.
    let (measured, sid) = a_claim_above_a_document_hit().await;
    let whole = handed(&measured, asked(&sid), None).await;
    assert_eq!(whole["results"].as_array().unwrap().len(), 2, "{whole}");
    assert!(whole["read_the_document"].is_string(), "{whole}");
    let mut ceiling = whole.to_string().chars().count();
    let (jojobot, sid, cut) = loop {
        ceiling = ceiling.checked_sub(100).expect("a ceiling cuts a hit");
        let (jojobot, sid) = a_claim_above_a_document_hit().await;
        let cut = handed(&jojobot, asked(&sid), Some(ceiling)).await;
        if cut["results"].as_array().unwrap().len() < 2 {
            break (jojobot, sid, cut);
        }
    };
    assert_eq!(cut["results"].as_array().unwrap().len(), 1, "{cut}");
    // Neither served nor named as left out: the note was not a candidate.
    assert!(!cut.to_string().contains("read_the_document"), "{cut}");

    let next = handed(
        &jojobot,
        with_args(
            search_args(),
            json!({"query": "damper open", "sid": sid, "offset": 1}),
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
    let jojobot = indexed(vec![archived]).await;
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
        jojobot
            .untaught(crate::teaching::CLAIMS_DOMAIN, &caller)
            .await,
        "{answer}"
    );
}

/// **A typed search that leaves mail out names the argument the call sent.** Each of the two
/// type arguments is asked, so a note that always names one of them fails.
#[tokio::test]
async fn a_typed_search_that_leaves_mail_out_names_the_argument_it_was_sent() {
    let jojobot = handler_shipped();
    let sid = writing_as(&jojobot);
    for (sent, other) in [("answers_type", "fits_type"), ("fits_type", "answers_type")] {
        let mut asked = json!({"include_mail": true, "sid": sid.clone()});
        asked[sent] = json!("trip");
        let answer = answer_args(&jojobot, with_args(search_args(), asked)).await;
        let mail = answer["mail"].to_string();
        assert_eq!(answer["mail"]["searched"], false, "{answer}");
        assert!(mail.contains(sent), "{answer}");
        assert!(!mail.contains(other), "{answer}");
    }
}

/// **A search with no sid can reach no mail and no run, and says so.** Both answers name the
/// call that gives a sid. The same search with a sid searches both.
#[tokio::test]
async fn a_search_with_no_sid_says_it_searched_no_mail_and_no_run() {
    let jojobot = handler_shipped();
    let asked = json!({"query": "damper", "include_mail": true});
    let without = answer_args(&jojobot, with_args(search_args(), asked.clone())).await;
    let mut signed = asked;
    signed["sid"] = json!(writing_as(&jojobot));
    let with = answer_args(&jojobot, with_args(search_args(), signed)).await;
    for part in ["mail", "sessions"] {
        assert_eq!(without[part]["searched"], false, "{without}");
        let said = without[part].to_string();
        assert!(said.contains("start_here"), "{without}");
        assert_eq!(with[part]["searched"], true, "{with}");
        assert!(with[part]["note"].is_null(), "{with}");
    }
}

/// **A search narrowed away from past runs says it read none, and names the argument.** A run
/// is no claim, carries no keys and has no kind, so each of these reaches no run.
#[tokio::test]
async fn a_search_narrowed_away_from_past_runs_says_it_read_none() {
    let jojobot = handler_shipped();
    let sid = writing_as(&jojobot);
    for (argument, value) in [
        ("status", "active"),
        ("answers_type", "trip"),
        ("fits_type", "trip"),
        ("kind", "person"),
    ] {
        let mut asked = json!({"query": "damper", "sid": sid.clone()});
        asked[argument] = json!(value);
        let answer = answer_args(&jojobot, with_args(search_args(), asked)).await;
        assert_eq!(answer["sessions"]["searched"], false, "{answer}");
        let said = answer["sessions"]["note"].as_str().unwrap_or_default();
        assert!(said.contains(argument), "{answer}");
    }
}
