//! Native candidates, call-end selection and served delivery contracts.

use super::delivery_tests::{composed, finished, served};
use crate::harness::TEST_SID;
use crate::memory::testing::{capture_args, capture_ok, ensure};
use jojobot_domain::log::{
    Append, LogError, LogStore, Position, SealedBatch, ValidatedSnapshot, Validity,
};
use rmcp::model::{
    CallToolRequestParams, ClientCapabilities, ClientInfo, Implementation, ProtocolVersion,
};
use serde_json::{Value, json};
use std::sync::Arc;

async fn native_answer_teaching_once(joined: bool) {
    use crate::answer::compose::{Answer, Budget, Tier};
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning};
    use rmcp::handler::server::wrapper::Parameters;

    let (mut handler, world) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    let core = json_of(
        &handler
            .read_mailbox(Parameters(
                serde_json::from_value(json!({"sid": reader, "counts_only": true})).unwrap(),
            ))
            .await
            .unwrap(),
    );
    assert_eq!(core["delivered"], false);
    let caller = handler.caller(Some(&reader)).unwrap().unwrap();
    let teachings = std::sync::Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        std::sync::Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(
                std::sync::Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                &[],
            )
            .await
            .unwrap()
            .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
    let native = crate::answer::teaching_layer(
        "claims_note",
        Tier::Medium,
        "recall",
        crate::teaching::CLAIMS_TEACHING,
    )
    .taught_once(crate::teaching::CLAIMS_DOMAIN);
    let expected = native.body.clone();
    let following = crate::answer::teaching_layer(
        "following_claims_note",
        Tier::High,
        "recall",
        core["note"].as_str().unwrap(),
    )
    .taught_once(crate::teaching::CLAIMS_DOMAIN);
    assert_ne!(native.body, following.body);
    assert!(native.cost + following.cost <= Budget::of_setting(false).layers);
    let selection = Answer::new(core, vec![native]);
    let selection = if joined {
        selection.with_layers(&[following])
    } else {
        selection
    };
    let first = handler
        .select_native_answer(selection.clone(), &caller)
        .await;
    let second = handler.select_native_answer(selection, &caller).await;
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&2));
    assert_eq!(first["teaching"].as_array().map(Vec::len), Some(1));
    assert_eq!(first["teaching"], json!([expected]));
    assert!(second.get("teaching").is_none(), "{second}");
    assert!(second.get("left_out").is_none(), "{second}");
    assert!(
        !handler
            .untaught(crate::teaching::CLAIMS_DOMAIN, &caller)
            .await
    );
}

#[tokio::test]
async fn s6_interface_spends_native_answer_teaching_once() {
    native_answer_teaching_once(false).await;
}

#[tokio::test]
async fn s6_interface_spends_joined_native_and_following_teaching_once() {
    native_answer_teaching_once(true).await;
}

#[tokio::test]
async fn s6_interface_counts_the_joined_status_in_the_final_floor() {
    use crate::answer::compose::Budget;
    use crate::mailboxes::testing::{mailbox_world, owning, send};
    use crate::settings::{CALL_BUDGET, TokenSaving};
    use rmcp::handler::server::wrapper::Parameters;

    let (mut handler, world) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    send(&handler, "otto", "epsilon", "an errand").await;
    let result = handler
        .read_mailbox(Parameters(
            serde_json::from_value(json!({"sid": reader, "counts_only": true})).unwrap(),
        ))
        .await
        .unwrap();
    let core = result.candidates();
    assert_eq!(core["counts"]["new"], 1, "{core}");
    let caller = handler.caller(Some(&reader)).unwrap().unwrap();
    let selection = crate::Answer::new(core, Vec::new()).with_layers(
        &handler
            .status_bar_candidate(handler.caller(Some(&reader)).unwrap().as_ref())
            .await
            .layers(&Default::default()),
    );
    let teachings = std::sync::Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        std::sync::Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(
                std::sync::Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                &[],
            )
            .await
            .unwrap()
            .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
    let body = CALL_BUDGET
        .scope(
            TokenSaving::with_budget(Budget {
                layers: 0,
                ceiling: 1,
            }),
            handler.select_native_answer(selection, &caller),
        )
        .await;
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
    assert_eq!(body["counts"]["new"], 1, "{body}");
    assert_eq!(body["delivered"], false, "{body}");
    assert_eq!(body["status_bar"]["mail_waiting"], 1, "{body}");
    let mut floor = body.clone();
    let measured = floor.as_object_mut().unwrap().remove("over_budget");
    assert_eq!(
        measured,
        Some(crate::answer::served_len(&floor).into()),
        "the writer must compose the core and joined status at the caller's ceiling: {body}",
    );
}

#[test]
fn s6_interface_keeps_an_earlier_floor_account() {
    use crate::answer::compose::{Answer, Budget, Kind, Layer, Tier, compose};
    let earlier = compose(
        &Answer::new(
            json!({"status": "ok"}),
            vec![Layer::new(
                "detail",
                Kind::Detail,
                Tier::Low,
                "recall",
                json!("x".repeat(200)),
            )],
        ),
        Budget {
            layers: 0,
            ceiling: 1,
        },
        &Default::default(),
    )
    .served;
    assert!(
        earlier["left_out"].is_object(),
        "the composer emitted its floor account: {earlier}"
    );
    let selected = composed(&crate::Answer::from_selected(earlier.clone()));
    assert_eq!(selected["status"], "ok");
    assert_eq!(selected["left_out"], earlier["left_out"]);
    assert!(
        selected.get("over_budget").is_none(),
        "the final budget fits this core: {selected}"
    );
}

#[tokio::test]
async fn s6_interface_keeps_native_page_forms_until_layers_join() {
    s6_interface_native_page(false).await;
}

#[tokio::test]
async fn s6_interface_counts_a_nested_native_page_under_its_parent() {
    s6_interface_native_page(true).await;
}

async fn s6_interface_native_page(nested: bool) {
    use crate::answer::compose::{Answer, Budget, Kind, Layer, Page, PageItem, Tier};
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning, send};
    use crate::settings::{CALL_BUDGET, TokenSaving};
    use jojobot_domain::mailbox::MessageId;
    use rmcp::handler::server::wrapper::Parameters;

    let (mut handler, world) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    owning(&handler, "epsilon").await;
    let sent = send(&handler, "otto", "epsilon", &"x".repeat(1_000)).await;
    let id = MessageId(sent["id"].as_str().unwrap().into());
    let result = if nested {
        handler
            .post_message(Parameters(
                serde_json::from_value(json!({
                    "sid": reader, "to": "epsilon", "body": "reporting in",
                }))
                .unwrap(),
            ))
            .await
            .unwrap()
    } else {
        handler
            .read_mailbox(Parameters(
                serde_json::from_value(json!({"sid": reader})).unwrap(),
            ))
            .await
            .unwrap()
    };
    let mut core = json_of(&result);
    assert_ne!(core["status"], "blocked", "{core}");
    let emitted = core.clone();
    let ceiling = crate::answer::served_len(&core);
    let fields = if nested {
        &mut core["your_mail"]
    } else {
        &mut core
    };
    let rows = fields.as_object_mut().unwrap().remove("messages").unwrap();
    fields.as_object_mut().unwrap().remove("count");
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{core}");
    assert_eq!(rows[0]["body"].as_str().map(str::len), Some(1_000));
    let stored = handler
        .mailboxes
        .messages_by_id(std::slice::from_ref(&id))
        .await
        .unwrap();
    let mut smaller = rows[0].clone();
    crate::mailboxes::wire::elide_body(&mut smaller, &stored[0].body);
    let page = Page {
        items: vec![PageItem::new(rows[0].clone()).degrade(smaller)],
        what: "messages",
        offset: 0,
        limit: 1,
        total: 1,
        not_shown: "not_shown",
        by_id: None,
    };
    let messages = Layer::items("messages", Kind::Core, Tier::High, "read_mailbox", page)
        .with_frame(|fields, selected| {
            fields.insert("count".into(), selected.len().into());
        });
    let messages = if nested {
        messages.under_object("your_mail")
    } else {
        messages
    };
    let selection = Answer::new(core, vec![messages]);
    let full_candidate = selection.clone();
    send(&handler, "otto", "epsilon", "another errand").await;
    let selection = selection.with_layers(
        &handler
            .status_bar_candidate(handler.caller(Some(&reader)).unwrap().as_ref())
            .await
            .layers(&Default::default()),
    );
    let caller = handler.caller(Some(&reader)).unwrap().unwrap();
    let teachings = std::sync::Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        std::sync::Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(
                std::sync::Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                &[],
            )
            .await
            .unwrap()
            .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
    let body = CALL_BUDGET
        .scope(
            TokenSaving::with_budget(Budget { layers: 0, ceiling }),
            handler.select_native_answer(selection, &caller),
        )
        .await;
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
    assert_eq!(body["status_bar"]["mail_waiting"], 1, "{body}");
    assert!(
        crate::answer::served_len(&body) <= ceiling,
        "the joined native page exceeds its observed {ceiling}-character ceiling: {body}",
    );
    let page = if nested { &body["your_mail"] } else { &body };
    assert_eq!(page["messages"][0]["id"], id.as_str(), "{body}");
    assert_eq!(page["messages"][0]["body_elided"], true, "{body}");
    assert_eq!(page["messages"][0].get("body"), Some(&Value::Null));
    assert_eq!(page["count"], 1, "{body}");
    assert_eq!(composed(&full_candidate).to_string(), emitted.to_string());
}

#[tokio::test]
async fn s6_a_full_status_bar_and_delivery_share_the_served_ceiling() {
    use crate::harness::{as_bot, json_of};
    use crate::mailboxes::testing::{mailbox_handler, owning, send};
    use rmcp::handler::server::wrapper::Parameters;

    for slug in ["otto".to_string(), format!("alpha{}", "x".repeat(59))] {
        let handler = mailbox_handler();
        let reader = owning(&handler, &slug).await;
        for n in 0..19 {
            send(&handler, &slug, "epsilon", &format!("earlier {n}")).await;
        }
        handler
            .read_mailbox(Parameters(crate::ReadMailboxArgs {
                counts_only: None,
                new_only: None,
                sid: Some(reader.clone()),
            }))
            .await
            .expect("the earlier mail is taken");
        let refused = json_of(
            &handler
                .post_message(Parameters(crate::PostMessageArgs {
                    request_id: None,
                    to: slug.clone(),
                    sid: as_bot(&handler, "epsilon"),
                    subject: None,
                    body: "x".repeat(40_000),
                    in_reply_to: None,
                    supersedes: None,
                }))
                .await
                .expect("the size guard answers"),
        );
        let room: usize = refused["how_to_proceed"]
            .as_str()
            .and_then(|said| said.split("about ").nth(1))
            .and_then(|rest| {
                rest.chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .ok()
            })
            .expect("the guard names the accepted body size");
        let posted = send(&handler, &slug, "epsilon", &"x".repeat(room)).await;
        handler
            .set_charter(Parameters(
                serde_json::from_value(json!({
                    "bot": format!("bot:{slug}"),
                    "prose": "Holds the plan.",
                    "sid": as_bot(&handler, "epsilon"),
                }))
                .expect("charter arguments"),
            ))
            .await
            .expect("another bot changes the charter");

        let body = served(&handler, "read_mailbox", json!({"sid": reader})).await;
        assert_eq!(body["status_bar"]["mail_pile"]["read_and_not_closed"], 20);
        assert!(body["status_bar"]["charter_changed"].is_object());
        assert_eq!(body["messages"][0]["id"], posted["id"]);
        let size = crate::answer::served_len(&body);
        assert!(
            size <= jojobot_domain::text::ANSWER_CEILING,
            "a {}-character bot handle served {size} characters",
            slug.len() + 4,
        );
        let message = &body["messages"][0];
        if message["body_elided"] == true {
            assert!(
                body["how_to_read"]
                    .as_str()
                    .is_some_and(|how| how.contains("read_message"))
            );
            let read = served(
                &handler,
                "read_message",
                json!({"sid": reader, "message_id": posted["id"]}),
            )
            .await;
            assert_eq!(read["body"].as_str().map(str::len), Some(room));
        } else {
            assert_eq!(message["body"].as_str().map(str::len), Some(room));
        }
    }
}

#[tokio::test]
async fn s6_delivery_and_status_use_the_call_owners_actual_budget() {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning, send};
    use crate::settings::{CALL_BUDGET, TokenSaving};
    use rmcp::handler::server::wrapper::Parameters;

    let (mut handler, world) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    for n in 0..19 {
        send(&handler, "otto", "epsilon", &format!("earlier {n}")).await;
    }
    let read = || crate::ReadMailboxArgs {
        counts_only: None,
        new_only: None,
        sid: Some(reader.clone()),
    };
    handler.read_mailbox(Parameters(read())).await.unwrap();
    let posted = send(&handler, "otto", "epsilon", &"x".repeat(1_000)).await;
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(
                Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                &[],
            )
            .await
            .unwrap()
            .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
    let request: CallToolRequestParams = serde_json::from_value(json!({
        "name": "read_mailbox", "arguments": {"sid": reader},
    }))
    .expect("the native call owner reads the request");
    let (body, ceiling) = async {
        let result = handler
            .read_mailbox(Parameters(read()))
            .await
            .expect("the delivery answers");
        let preview = result.candidates();
        assert_eq!(
            preview["messages"][0]["body"].as_str().map(str::len),
            Some(1_000)
        );
        let ceiling = crate::answer::served_len(&preview);
        let answered = result;
        let body = CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget {
                    layers: ceiling,
                    ceiling,
                }),
                async {
                    let answered = finished(&handler, answered, &request, Some(&reader)).await;
                    let crate::CallToolResponse::Complete(result) = answered else {
                        panic!("the call completed");
                    };
                    json_of(&result)
                },
            )
            .await;
        (body, ceiling)
    }
    .await;
    assert_eq!(body["status_bar"]["mail_pile"]["read_and_not_closed"], 20);
    assert_eq!(body["count"], 1);
    assert_eq!(body["messages"][0]["id"], posted["id"]);
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
    assert!(
        crate::answer::served_len(&body) <= ceiling,
        "the final call has {} characters, above its declared ceiling",
        crate::answer::served_len(&body),
    );
    assert_eq!(body["messages"][0]["body_elided"], true);
    assert!(
        body["how_to_read"]
            .as_str()
            .is_some_and(|how| how.contains("read_message"))
    );
}

#[tokio::test]
async fn s6_list_runs_keeps_candidates_until_the_final_status_bar() {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning, send};
    use crate::session::testing::{fixture_sid, seed_run};
    use crate::settings::{CALL_BUDGET, TokenSaving};
    use rmcp::handler::server::wrapper::Parameters;

    let (mut handler, world) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    owning(&handler, "epsilon").await;
    send(&handler, "otto", "epsilon", "an errand").await;
    for nth in 0..3 {
        seed_run(
            &handler,
            "otto",
            fixture_sid(nth).as_str(),
            &"x".repeat(200),
            jiff::Timestamp::now() - jiff::SignedDuration::from_hours(48)
                + jiff::SignedDuration::from_secs(i64::from(nth)),
        )
        .await;
    }
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(
                Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                &[],
            )
            .await
            .unwrap()
            .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
    let args = json!({"sid": reader, "limit": 20});
    let request: CallToolRequestParams = serde_json::from_value(json!({
        "name": "list_runs", "arguments": args,
    }))
    .unwrap();
    let (body, ceiling, ids) = async {
        let result = handler
            .list_runs(Parameters(serde_json::from_value(args).unwrap()))
            .await
            .unwrap();
        let preview = result.candidates();
        let runs = preview["runs"].as_array().expect("actual listed runs");
        assert_eq!(runs.len(), 4, "{preview}");
        let ids: Vec<_> = runs.iter().map(|run| run["run"].clone()).collect();
        let ceiling = crate::answer::served_len(&preview);
        let answered = result;
        let body = CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget { layers: 0, ceiling }),
                async {
                    let answered = finished(&handler, answered, &request, Some(&reader)).await;
                    let crate::CallToolResponse::Complete(result) = answered else {
                        panic!("the run list completed");
                    };
                    json_of(&result)
                },
            )
            .await;
        (body, ceiling, ids)
    }
    .await;
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
    assert_eq!(body["status_bar"]["mail_waiting"], 1, "{body}");
    assert!(
        crate::answer::served_len(&body) <= ceiling,
        "the final run list exceeds its {ceiling}-character ceiling: {body}",
    );
    let runs = body["runs"].as_array().expect("selected runs");
    assert!((1..4).contains(&runs.len()), "{body}");
    assert_eq!(body["count"], runs.len(), "{body}");
    assert_eq!(body["runs_total"], 4, "{body}");
    assert_eq!(body["not_shown"]["offset"], runs.len(), "{body}");
    assert_eq!(body["not_shown"]["count"], 4 - runs.len(), "{body}");
    assert_eq!(
        runs.iter()
            .map(|run| run["run"].clone())
            .collect::<Vec<_>>(),
        ids[..runs.len()],
    );
}

#[tokio::test]
async fn s6_list_sent_counts_only_the_final_prefix_and_pointer() {
    s6_sent_page_with_status(false).await;
}

#[tokio::test]
async fn s6_list_sent_degrades_bodies_only_at_final_selection() {
    s6_sent_page_with_status(true).await;
}

async fn s6_sent_page_with_status(include_bodies: bool) {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{a_persons_box, mailbox_world, owning, send, send_titled};
    use crate::settings::{CALL_BUDGET, TokenSaving};
    use rmcp::handler::server::wrapper::Parameters;

    let (mut handler, world) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    owning(&handler, "epsilon").await;
    a_persons_box(&handler, "milhouse").await;
    let ordinary = send(&handler, "epsilon", "otto", &"x".repeat(2000)).await;
    let private = send_titled(&handler, "person:milhouse", "otto", Some("beta"), "kappa").await;
    send(&handler, "otto", "epsilon", "an errand").await;
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(
                Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                &[],
            )
            .await
            .unwrap()
            .with_writer(world.writer()),
        ),
    ));
    let args = json!({"sid": reader, "limit": 20, "include_bodies": include_bodies});
    let request: CallToolRequestParams = serde_json::from_value(json!({
        "name": "list_sent", "arguments": args,
    }))
    .unwrap();
    let full = async {
        let answered = handler
            .list_sent(Parameters(serde_json::from_value(args.clone()).unwrap()))
            .await
            .unwrap();
        let answered = finished(&handler, answered, &request, Some(&reader)).await;
        let crate::CallToolResponse::Complete(result) = answered else {
            panic!("the full sent list completed");
        };
        json_of(&result)
    }
    .await;
    assert_eq!(full["messages"].as_array().map(Vec::len), Some(2), "{full}");
    let ceiling = crate::answer::served_len(&full) - 1;
    handler.teachings = teachings.clone();
    let (body, ceiling) = async {
        let result = handler
            .list_sent(Parameters(serde_json::from_value(args).unwrap()))
            .await
            .unwrap();
        let preview = result.candidates();
        let messages = preview["messages"]
            .as_array()
            .expect("actual sent messages");
        assert_eq!(messages.len(), 2, "{preview}");
        assert_eq!(messages[0]["id"], private["id"], "{preview}");
        assert_eq!(messages[1]["id"], ordinary["id"], "{preview}");
        if include_bodies {
            assert_eq!(messages[1]["body"].as_str().map(str::len), Some(2000));
        }
        let answered = result;
        let body = CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget { layers: 0, ceiling }),
                async {
                    let answered = finished(&handler, answered, &request, Some(&reader)).await;
                    let crate::CallToolResponse::Complete(result) = answered else {
                        panic!("the sent list completed");
                    };
                    json_of(&result)
                },
            )
            .await;
        (body, ceiling)
    }
    .await;
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
    assert_eq!(body["status_bar"]["mail_waiting"], 1, "{body}");
    assert!(
        crate::answer::served_len(&body) <= ceiling,
        "the final sent list exceeds its {ceiling}-character ceiling: {body}",
    );
    let messages = body["messages"].as_array().expect("selected messages");
    assert_eq!(messages[0]["id"], private["id"], "{body}");
    assert_eq!(messages[0]["private"], true, "{body}");
    assert!(!body.to_string().contains("kappa"), "{body}");
    assert_eq!(body["count"], messages.len(), "{body}");
    assert_eq!(body["sent_total"], 2, "{body}");
    if include_bodies {
        assert_eq!(messages.len(), 2, "{body}");
        assert_eq!(messages[1]["id"], ordinary["id"], "{body}");
        assert_eq!(messages[1]["body_elided"], true, "{body}");
        assert!(messages[1]["body"].is_null(), "{body}");
        assert!(body["not_shown"].is_null(), "{body}");
        assert!(body["how_to_read"].is_null(), "{body}");
    } else {
        assert_eq!(messages.len(), 1, "{body}");
        assert_eq!(body["not_shown"]["offset"], 1, "{body}");
        assert_eq!(body["not_shown"]["count"], 1, "{body}");
        let pointer = body["how_to_read"].as_str().expect("selected body pointer");
        assert!(!pointer.contains("include_bodies"), "{body}");
    }
}

#[tokio::test]
async fn s6_native_candidates_keep_the_unfitted_requested_page() {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{a_persons_box, mailbox_world, owning, send, send_titled};
    use crate::settings::{CALL_BUDGET, TokenSaving};
    use rmcp::handler::server::wrapper::Parameters;

    let (handler, _) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    owning(&handler, "epsilon").await;
    a_persons_box(&handler, "milhouse").await;
    let older = send(&handler, "epsilon", "otto", "gamma").await;
    let ordinary = send(&handler, "epsilon", "otto", &"x".repeat(2000)).await;
    let private = send_titled(&handler, "person:milhouse", "otto", Some("beta"), "kappa").await;
    let args = json!({"sid": reader, "limit": 2, "include_bodies": true});
    let expected = json_of(
        &handler
            .list_sent(Parameters(serde_json::from_value(args.clone()).unwrap()))
            .await
            .unwrap(),
    );
    assert_eq!(expected["messages"].as_array().map(Vec::len), Some(2));
    assert_eq!(expected["messages"][0]["id"], private["id"]);
    assert_eq!(expected["messages"][1]["id"], ordinary["id"]);
    assert_ne!(expected["messages"][1]["id"], older["id"]);
    assert_eq!(
        expected["messages"][1]["body"].as_str().map(str::len),
        Some(2000)
    );
    assert!(!expected.to_string().contains("kappa"));

    let candidates = async {
        CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget {
                    layers: 0,
                    ceiling: 1,
                }),
                async {
                    let result = handler
                        .list_sent(Parameters(serde_json::from_value(args).unwrap()))
                        .await
                        .unwrap();
                    let preview = result.candidates();
                    assert_eq!(preview["messages"], expected["messages"]);
                    let selection = result.with_layers(
                        &handler
                            .status_bar_candidate(handler.caller(Some(&reader)).unwrap().as_ref())
                            .await
                            .layers(&Default::default()),
                    );
                    let fitted = composed(&selection);
                    assert_eq!(fitted["messages"].as_array().map(Vec::len), Some(1));
                    selection.candidates()
                },
            )
            .await
    }
    .await;
    assert_eq!(candidates["messages"], expected["messages"]);
    assert_eq!(candidates["count"], 2);
    assert_eq!(candidates["sent_total"], 3);
    assert_eq!(candidates["not_shown"]["offset"], 2);
    assert_eq!(candidates["not_shown"]["count"], 1);
    assert!(candidates.get("over_budget").is_none());
    assert!(!candidates.to_string().contains("kappa"));
}

#[test]
fn s6_an_earlier_floor_account_survives_final_selection() {
    use crate::answer::compose::{Answer, Budget, Kind, Layer, Tier, compose};
    let earlier = compose(
        &Answer::new(
            json!({"status": "ok"}),
            vec![Layer::new(
                "detail",
                Kind::Detail,
                Tier::Low,
                "recall",
                json!("x".repeat(200)),
            )],
        ),
        Budget {
            layers: 0,
            ceiling: 1,
        },
        &Default::default(),
    )
    .served;
    assert!(
        earlier["left_out"].is_object(),
        "the composer emitted its floor account: {earlier}"
    );
    let selected = composed(&crate::Answer::from_selected(earlier.clone()));
    assert_eq!(selected["status"], "ok");
    assert_eq!(selected["left_out"], earlier["left_out"]);
    assert!(
        selected.get("over_budget").is_none(),
        "the final budget fits this core: {selected}"
    );
}

#[tokio::test]
async fn s6_a_post_budgets_its_collected_mail_with_the_status_bar() {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_world, owning, send};
    use crate::settings::{CALL_BUDGET, TokenSaving};
    use rmcp::handler::server::wrapper::Parameters;

    let (mut handler, world) = mailbox_world();
    let reader = owning(&handler, "otto").await;
    owning(&handler, "epsilon").await;
    for n in 0..19 {
        send(&handler, "otto", "epsilon", &format!("earlier {n}")).await;
    }
    handler
        .read_mailbox(Parameters(
            serde_json::from_value(json!({"sid": reader})).unwrap(),
        ))
        .await
        .unwrap();
    let fresh = send(&handler, "otto", "epsilon", &"x".repeat(1_000)).await;
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(
                Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
                &[],
            )
            .await
            .unwrap()
            .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
    let args = json!({"sid": reader, "to": "epsilon", "body": "reporting in"});
    let request: CallToolRequestParams = serde_json::from_value(json!({
        "name": "post_message", "arguments": args,
    }))
    .unwrap();
    let (body, ceiling) = async {
        let result = handler
            .post_message(Parameters(serde_json::from_value(args).unwrap()))
            .await
            .unwrap();
        let preview = result.candidates();
        assert_ne!(preview["status"], "blocked", "{preview}");
        assert_eq!(
            preview["your_mail"]["messages"][0]["body"]
                .as_str()
                .map(str::len),
            Some(1_000),
            "{preview}",
        );
        let ceiling = crate::answer::served_len(&preview);
        let answered = result;
        let body = CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget {
                    layers: ceiling,
                    ceiling,
                }),
                async {
                    let answered = finished(&handler, answered, &request, Some(&reader)).await;
                    let crate::CallToolResponse::Complete(result) = answered else {
                        panic!("the post completed");
                    };
                    json_of(&result)
                },
            )
            .await;
        (body, ceiling)
    }
    .await;
    assert_eq!(body["status_bar"]["mail_pile"]["read_and_not_closed"], 20);
    assert_eq!(body["your_mail"]["count"], 1);
    assert_eq!(body["your_mail"]["messages"][0]["id"], fresh["id"]);
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
    assert!(
        crate::answer::served_len(&body) <= ceiling,
        "the complete post has {} characters above its declared ceiling {ceiling}",
        crate::answer::served_len(&body),
    );
    assert_eq!(body["your_mail"]["messages"][0]["body_elided"], true);
    assert!(
        body["your_mail"]["how_to_read"]
            .as_str()
            .is_some_and(|how| how.contains("read_message"))
    );
}

#[tokio::test]
async fn s6_an_ended_keys_run_list_is_inside_the_final_floor() {
    s6_ended_key_floor().await;
}

async fn s6_ended_key_floor() {
    use crate::answer::compose::Budget;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{mailbox_handler, owning};
    use crate::settings::{CALL_BUDGET, TokenSaving};
    use rmcp::handler::server::wrapper::Parameters;

    let handler = mailbox_handler().quiet_after(jiff::SignedDuration::ZERO);
    let old = owning(&handler, "epsilon").await;
    let entry = serde_json::from_value(json!({
        "sid": old, "entry": "read the hand-off", "focus": "the dispatch",
    }))
    .unwrap();
    let written = json_of(&handler.journal(Parameters(entry)).await.unwrap());
    assert_ne!(written["status"], "blocked", "{written}");
    let run = handler.registry.lookup_key(&old).unwrap().name;
    let resume = serde_json::from_value(json!({
        "bot": "epsilon", "resume": run.as_str(), "brief": true,
    }))
    .unwrap();
    let resumed = json_of(&handler.start_here(Parameters(resume)).await.unwrap());
    assert_eq!(resumed["session"]["resumed"], true, "{resumed}");
    assert!(handler.registry.retired(&old).is_some());

    let request: CallToolRequestParams = serde_json::from_value(json!({
        "name": "read_mailbox", "arguments": {"sid": old},
    }))
    .unwrap();
    let body = async {
        CALL_BUDGET
            .scope(
                TokenSaving::with_budget(Budget {
                    layers: 0,
                    ceiling: 1,
                }),
                async {
                    let args = serde_json::from_value(json!({"sid": old})).unwrap();
                    let result = handler.read_mailbox(Parameters(args)).await.unwrap();
                    let answered = result;
                    let answered = finished(&handler, answered, &request, Some(&old)).await;
                    let crate::CallToolResponse::Complete(result) = answered else {
                        panic!("the refusal completed");
                    };
                    assert!(result.meta.is_none());
                    json_of(&result)
                },
            )
            .await
    }
    .await;
    assert_eq!(body["status"], "blocked", "{body}");
    assert_eq!(body["in_flight"]["next_call"]["tool"], "start_here");
    assert!(body.get("ended_key").is_none());
    let mut floor = body.clone();
    let measured = floor.as_object_mut().unwrap().remove("over_budget");
    assert_eq!(
        measured,
        Some(crate::answer::served_len(&floor).into()),
        "the complete refusal, including its run list, is the measured floor: {body}",
    );
}

async fn s3_fetch_core(key: &str, name: &str) {
    use crate::answer::compose::Budget;
    use crate::settings::{CALL_BUDGET, TokenSaving};
    let handler = crate::harness::handler();
    let args = serde_json::from_value(json!({key: name})).expect("fetch arguments");
    let reply = CALL_BUDGET
        .scope(
            TokenSaving::with_budget(Budget {
                layers: 10,
                ceiling: 10,
            }),
            async {
                let native = handler
                    .start_here(rmcp::handler::server::wrapper::Parameters(args))
                    .await
                    .expect("the fetch answers");
                assert!(native.candidates().get("over_budget").is_none());
                let crate::CallToolResponse::Complete(result) = handler
                    .finish_answer(native, &handler.call_context(None, "start_here", false))
                    .await
                else {
                    panic!("the fetch completes");
                };
                result
            },
        )
        .await;
    let body = crate::harness::json_of(&reply);
    assert_eq!(body[key]["name"], name, "{body}");
    assert!(
        body[key]["body"].as_str().is_some_and(|s| !s.is_empty()),
        "{body}"
    );
    assert!(
        body["over_budget"].as_u64().is_some_and(|n| n > 10),
        "the {key} fetch core passes through the composer: {body}"
    );
}

#[tokio::test]
async fn s3_start_here_skill_fetch_composes_its_mandatory_core() {
    s3_fetch_core("skill", "evidence").await;
}

#[tokio::test]
async fn s3_start_here_section_fetch_composes_its_mandatory_core() {
    s3_fetch_core("section", "opening").await;
}

#[tokio::test]
async fn s3_served_oversized_boot_keeps_both_ceiling_notices() {
    use jojobot_domain::memory::{EntityId, Guarded, NewFact};
    let handler = crate::harness::handler();
    crate::harness::make_bot(&handler, "gamma").await;
    let ordinary = served(
        &handler,
        "start_here",
        json!({"bot":"gamma","resume":"new"}),
    )
    .await;
    assert!(ordinary["session"]["sid"].is_string(), "{ordinary}");
    assert_eq!(
        ordinary["session"]["trust"]["gate"], "ungated",
        "{ordinary}"
    );
    assert_eq!(ordinary["timezone"]["zone"], "UTC", "{ordinary}");
    assert_eq!(ordinary["timezone"]["from"], "default", "{ordinary}");
    let operator = ordinary["operator"].as_str().expect("operator guidance");
    assert!(!operator.is_empty());
    assert!(!operator.contains(['\n', '\r']) && !operator.contains("  "));
    assert!(ordinary.get("over_budget").is_none(), "{ordinary}");
    assert!(ordinary.get("over_the_ceiling").is_none(), "{ordinary}");
    // The writer emits the stored rule shape that a build before the floor guard could keep.
    let mut rule = NewFact::about(
        EntityId("bot:gamma".into()),
        "x".repeat(jojobot_domain::text::ANSWER_CEILING),
        handler.clock().today_in(&jiff::tz::TimeZone::UTC),
    );
    rule.fields.insert("starred".into(), "true".into());
    let written = handler.writes.capture(rule).await.expect("the stored rule");
    assert!(
        matches!(written, Guarded::Written(_)),
        "the oversized fixture was written"
    );
    let body = served(
        &handler,
        "start_here",
        json!({"bot":"gamma","resume":"new"}),
    )
    .await;
    assert!(body["session"]["sid"].is_string(), "{body}");
    assert!(body["identity"]["rules"].is_array(), "{body}");
    assert!(
        body["over_the_ceiling"]["floor"]
            .as_u64()
            .is_some_and(|n| n > jojobot_domain::text::ANSWER_CEILING as u64),
        "the actual served boot is oversized: {body}"
    );
    assert_eq!(
        body["timezone"], ordinary["timezone"],
        "the boot keeps its zone: {body}"
    );
    assert_eq!(
        body["operator"], ordinary["operator"],
        "the boot keeps its operator: {body}"
    );
    assert_eq!(
        body["session"]["trust"], ordinary["session"]["trust"],
        "the boot keeps its trust: {body}"
    );
    assert!(
        body["over_budget"]
            .as_u64()
            .is_some_and(|n| n > jojobot_domain::text::ANSWER_CEILING as u64),
        "the oversized boot carries the composer floor marker: {body}"
    );
}

#[tokio::test]
async fn a6c_served_batch_metadata_survives_selection_and_replay() {
    let world = crate::harness::Served::plain();
    let handler = crate::harness::handler_on(&world).with_requests(world.requests());
    ensure(&handler, "bot:otto").await;
    ensure(&handler, "list:homer-chores").await;
    let args = json!({
        "subject":"list:homer-chores", "entries":["tent", "stove"],
        "provenance":"testimony", "request_id":"epsilon",
    });
    let first = served(&handler, "capture", args.clone()).await;
    let replayed = served(&handler, "capture", args).await;
    assert_eq!(first["count"], 2, "{first}");
    assert_eq!(replayed["repeat"], true, "{replayed}");
    for body in [&first, &replayed] {
        assert!(
            body["changed"]
                .as_array()
                .is_some_and(|changes| !changes.is_empty()),
            "batch changes survive selection and replay: {body}"
        );
        let postcondition = body["postcondition"]
            .as_str()
            .expect("the batch postcondition survives");
        assert!(postcondition.contains("list:homer-chores"), "{body}");
        assert!(
            !postcondition.contains('\n') && !postcondition.contains("  "),
            "{body}"
        );
    }
    assert_eq!(first["changed"], replayed["changed"]);
    assert_eq!(first["postcondition"], replayed["postcondition"]);
}

#[tokio::test]
async fn a6c_served_ping_keeps_mail_waiting_and_mail_pile() {
    use jojobot_domain::log::{LogStore, Position};
    let world = crate::harness::Served::plain();
    let mut handler = crate::harness::handler_on(&world);
    crate::mailboxes::testing::owning(&handler, "otto").await;
    crate::mailboxes::testing::owning(&handler, "gamma").await;
    ensure(&handler, "person:alpha").await;
    for _ in 0..20 {
        crate::mailboxes::testing::send(&handler, "otto", "gamma", "the shipment landed").await;
    }
    handler
        .read_mailbox(rmcp::handler::server::wrapper::Parameters(
            crate::ReadMailboxArgs {
                counts_only: None,
                new_only: None,
                sid: Some(TEST_SID.into()),
            },
        ))
        .await
        .expect("read mail");
    crate::mailboxes::testing::send(&handler, "otto", "gamma", "the next shipment landed").await;
    let log = Arc::new(jojobot_domain::log::testing::InMemoryLog::default());
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone(), &[])
                .await
                .unwrap()
                .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
    let body = served(&handler, "ping", json!({})).await;
    assert_eq!(body["status"], "ok", "{body}");
    assert_eq!(body["status_bar"]["mail_waiting"], 1, "{body}");
    assert_eq!(
        body["status_bar"]["mail_pile"]["read_and_not_closed"], 20,
        "{body}"
    );
    assert_eq!(
        teachings.calls.writes(),
        1,
        "ping and mail pile share one selection: {:?}; {body}",
        teachings.calls.seen()
    );
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
    assert_eq!(log.read_from(Position(0), 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a6c_a_served_recall_selects_primary_and_alias_teachings_once() {
    use jojobot_domain::log::{LogStore, Position};
    let world = crate::harness::Served::plain();
    let mut handler = crate::harness::handler_on(&world);
    capture_ok(&handler, capture_args("person:alpha", "plays chess")).await;
    let log = Arc::new(jojobot_domain::log::testing::InMemoryLog::default());
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone(), &[])
                .await
                .unwrap()
                .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
    let body = served(
        &handler,
        "recall",
        json!({"handle":"person:alpha", "facts":true}),
    )
    .await;
    assert_eq!(body["objects"][0]["id"], "person:alpha", "{body}");
    assert!(
        body["teaching"]
            .as_array()
            .is_some_and(|notes| !notes.is_empty()),
        "{body}"
    );
    assert_eq!(
        teachings.calls.writes(),
        1,
        "primary and alias teachings share one selection: {:?}; {body}",
        teachings.calls.seen()
    );
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
    assert_eq!(log.read_from(Position(0), 10).await.unwrap().len(), 1);
}

/// A log that counts every store call, the boundary where the real log runs SQL.
#[derive(Default)]
struct ReadCountingLog {
    log: jojobot_domain::log::testing::InMemoryLog,
    reads: std::sync::atomic::AtomicUsize,
}

impl ReadCountingLog {
    fn reads(&self) -> usize {
        self.reads.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl LogStore for ReadCountingLog {
    async fn validity(&self) -> Result<Validity, LogError> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.log.validity().await
    }

    async fn append(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.log.append(head, batch).await
    }

    async fn read_from(
        &self,
        position: Position,
        bound: usize,
    ) -> Result<Vec<SealedBatch>, LogError> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.log.read_from(position, bound).await
    }

    async fn load_snapshot(&self) -> Result<Option<ValidatedSnapshot>, LogError> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.log.load_snapshot().await
    }

    async fn store_snapshot(&self, snapshot: &ValidatedSnapshot) -> Result<(), LogError> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.log.store_snapshot(snapshot).await
    }
}

/// **An answered call that teaches nothing new runs no writer job and reads no
/// log.** The first served recall teaches its notes. The same recall again finds
/// every candidate already taught in memory, so it composes without the writer:
/// a writer job there queues every answer behind unrelated writes, on a path that
/// answers from the State in memory (decision log 292).
#[tokio::test]
async fn h1_an_answer_that_teaches_nothing_new_runs_no_writer_job_and_reads_no_log() {
    let world = crate::harness::Served::plain();
    let mut handler = crate::harness::handler_on(&world);
    capture_ok(&handler, capture_args("person:alpha", "plays chess")).await;
    // The ledger's own writer: the world's writer also runs the call counts, which no
    // caller waits for, and they would be counted here as teaching jobs.
    let writer = jojobot_adapters::writer::Writer::default();
    let log = Arc::new(ReadCountingLog::default());
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone(), &[])
                .await
                .unwrap()
                .with_writer(writer.clone()),
        ),
    ));
    handler.teachings = teachings.clone();
    assert!(log.reads() > 0, "the open reads the log, and is counted");
    let recall = json!({"handle":"person:alpha", "facts":true});
    let jobs = writer.submitted_jobs();
    let first = served(&handler, "recall", recall.clone()).await;
    assert!(
        first["teaching"]
            .as_array()
            .is_some_and(|notes| !notes.is_empty()),
        "{first}"
    );
    assert!(
        writer.submitted_jobs() > jobs,
        "a first teaching is a job of the writer"
    );
    let (jobs, reads) = (writer.submitted_jobs(), log.reads());
    let second = served(&handler, "recall", recall).await;
    assert_eq!(second["objects"][0]["id"], "person:alpha", "{second}");
    assert!(second.get("teaching").is_none(), "{second}");
    assert_eq!(
        (writer.submitted_jobs() - jobs, log.reads() - reads),
        (0, 0),
        "(writer jobs, log reads) of an answer that teaches nothing new"
    );
}

/// Unchanged served reads share the real counting and teaching writer. A separate
/// teaching writer hid count flushes in the original H1 case (Perf 1).
#[tokio::test]
async fn perf1_unchanged_served_reads_run_no_writer_jobs_or_log_io() {
    use jojobot_adapters::testing::log_harness::LogHarness;
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::watch::{End, Operation, Rail, Watch, Watched};
    #[derive(Default)]
    struct Observed(std::sync::Mutex<Vec<(Operation, End)>>);
    impl Watch for Observed {
        fn ended(&self, rail: Rail, operation: Operation, end: End, _: std::time::Duration) {
            if rail == Rail::Mailboxes {
                self.0.lock().unwrap().push((operation, end));
            }
        }
    }
    let log = Arc::new(ReadCountingLog::default());
    let shipped = jojobot_domain::memory::kinds::shipped_declarations()
        .into_iter()
        .chain(crate::seed::shipped_types())
        .collect::<Vec<_>>();
    let world = crate::harness::Served::of(
        LogHarness::boot_over_store_at(Clock::Real, log.clone(), &Default::default(), &shipped)
            .await,
    );
    let mut handler = crate::harness::handler_on(&world);
    let observed = Arc::new(Observed::default());
    handler.mailboxes = Arc::new(
        (*handler.mailboxes)
            .clone()
            .watched_by(Watched::by(observed.clone())),
    );
    let sid = crate::mailboxes::testing::owning(&handler, "otto").await;
    capture_ok(&handler, capture_args("person:alpha", "plays chess")).await;
    ensure(&handler, "document:beta").await;
    served(
        &handler,
        "put_document",
        json!({"document":"document:beta", "markdown":"Beta."}),
    )
    .await;
    let sent = crate::mailboxes::testing::send(&handler, "otto", "gamma", "Alpha.").await;
    let id = sent["id"].as_str().unwrap();
    handler.teachings = Arc::new(jojobot_adapters::teaching_log::LoggedTeachings::on_writer(
        world.writer(),
    ));
    tokio::time::pause();
    let mut jobs = Vec::new();
    for (verb, args) in [
        ("ping", json!({})),
        ("recall", json!({"subject":"person:alpha", "facts":true})),
        ("recall", json!({"kind":"session"})),
        ("recall", json!({"kind":"usage"})),
        ("list_runs", json!({})),
        ("list_entities", json!({"kind":"person"})),
        ("search", json!({"query":"chess"})),
        ("read_document", json!({"document":"document:beta"})),
        ("list_sent", json!({})),
        ("read_mailbox", json!({"counts_only":true})),
        ("read_mailbox", json!({})),
        ("read_message", json!({"message_id":id})),
        ("read_message", json!({"message_id":"alpha"})),
    ] {
        let mut args = args;
        args["sid"] = json!(sid);
        // The priming call leaves a count pending: usage reads must not flush it.
        super::delivery_tests::served_either(&handler, verb, args.clone()).await;
        let before = (world.writer().submitted_jobs(), log.reads());
        observed.0.lock().unwrap().clear();
        let refused = args["message_id"] == "alpha";
        let answer = super::delivery_tests::served_either(&handler, verb, args).await;
        tokio::task::yield_now().await;
        if refused {
            assert_eq!(answer["status"], "blocked", "{answer}");
            assert_eq!(answer["refusal_code"], "UnknownMessage", "{answer}");
            assert_eq!(answer["attempted"], "alpha", "{answer}");
            assert_eq!(
                observed
                    .0
                    .lock()
                    .unwrap()
                    .iter()
                    .copied()
                    .filter(|(operation, _)| *operation == Operation::Write)
                    .collect::<Vec<_>>(),
                vec![(Operation::Write, End::Refused)],
            );
        } else {
            assert_ne!(answer["status"], "blocked", "{answer}");
        }
        assert!(answer.get("teaching").is_none(), "{verb}: {answer}");
        let after = (world.writer().submitted_jobs(), log.reads());
        if after != before {
            jobs.push((verb, before, after));
        }
    }
    assert!(
        jobs.is_empty(),
        "writer jobs and log IO (before, after): {jobs:?}"
    );
}

#[tokio::test]
async fn a6c_a_served_receipt_and_mail_pile_share_one_selection() {
    use jojobot_domain::log::{LogStore, Position};
    let world = crate::harness::Served::plain();
    let mut handler = crate::harness::handler_on(&world);
    crate::mailboxes::testing::owning(&handler, "otto").await;
    crate::mailboxes::testing::owning(&handler, "gamma").await;
    ensure(&handler, "person:alpha").await;
    for _ in 0..20 {
        crate::mailboxes::testing::send(&handler, "otto", "gamma", "the shipment landed").await;
    }
    handler
        .read_mailbox(rmcp::handler::server::wrapper::Parameters(
            crate::ReadMailboxArgs {
                counts_only: None,
                new_only: None,
                sid: Some(TEST_SID.into()),
            },
        ))
        .await
        .expect("read mail");
    let log = Arc::new(jojobot_domain::log::testing::InMemoryLog::default());
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone(), &[])
                .await
                .unwrap()
                .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
    let body = served(
        &handler,
        "capture",
        json!({"subject":"person:alpha", "content":"plays chess"}),
    )
    .await;
    assert!(
        body["address"]
            .as_str()
            .is_some_and(|address| address.starts_with("person:alpha#")),
        "{body}"
    );
    assert_eq!(
        body["status_bar"]["mail_pile"]["read_and_not_closed"], 20,
        "{body}"
    );
    assert_eq!(
        teachings.calls.writes(),
        1,
        "receipt and mail pile share one selection: {:?}; {body}",
        teachings.calls.seen()
    );
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
    assert_eq!(log.read_from(Position(0), 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a6c_concurrent_recalls_teach_each_domain_once() {
    use jojobot_domain::log::{LogStore, Position};
    let world = crate::harness::Served::plain();
    let mut handler = crate::harness::handler_on(&world);
    capture_ok(&handler, capture_args("person:alpha", "plays chess")).await;
    let log = Arc::new(jojobot_domain::log::testing::InMemoryLog::default());
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone(), &[])
                .await
                .unwrap()
                .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
    let args = json!({"handle":"person:alpha", "facts":true});
    let (left, right) = tokio::join!(
        served(&handler, "recall", args.clone()),
        served(&handler, "recall", args),
    );
    for body in [&left, &right] {
        assert_eq!(body["objects"][0]["id"], "person:alpha", "{body}");
    }
    let notes = |body: &Value| body["teaching"].as_array().map_or(0, Vec::len);
    assert_eq!(notes(&left) + notes(&right), 2, "{left}; {right}");
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&2));
    assert_eq!(teachings.calls.writes(), 2, "{:?}", teachings.calls.seen());
    assert_eq!(log.read_from(Position(0), 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a6b_a_served_batch_spends_its_delivered_domains_once() {
    use jojobot_domain::log::{LogStore, Position};
    let world = crate::harness::Served::plain();
    let mut handler = crate::harness::handler_on(&world);
    ensure(&handler, "list:homer-chores").await;
    let log = Arc::new(jojobot_domain::log::testing::InMemoryLog::default());
    let teachings = Arc::new(jojobot_adapters::counted_rails::CountedTeachings::new(
        Arc::new(
            jojobot_adapters::teaching_log::LoggedTeachings::open(log.clone(), &[])
                .await
                .unwrap()
                .with_writer(world.writer()),
        ),
    ));
    handler.teachings = teachings.clone();
    let body = served(&handler, "capture", json!({"subject":"list:homer-chores", "provenance":"testimony", "entries":["tent", "stove"]})).await;
    assert_eq!(body["count"], 2, "{body}");
    assert!(
        body["teaching"]
            .as_array()
            .is_some_and(|notes| !notes.is_empty()),
        "{body}"
    );
    assert_eq!(
        teachings.calls.writes(),
        1,
        "{:?}; {body}",
        teachings.calls.seen()
    );
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
    assert_eq!(log.read_from(Position(0), 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a6b_stored_receipt_and_alias_domains_stay_taught() {
    let handler = crate::harness::handler();
    ensure(&handler, "person:alpha").await;
    let caller = handler.caller(Some(TEST_SID)).unwrap().unwrap();
    for domain in [
        "receipt-note:how_to_read",
        "receipt-note:revision_note",
        "argument-name:add_entity:slug",
    ] {
        handler
            .teachings
            .first_contact(&caller.sid, domain, handler.clock().now())
            .await
            .unwrap();
    }
    let captured = served(
        &handler,
        "capture",
        json!({"subject":"person:alpha", "content":"plays chess"}),
    )
    .await;
    assert!(captured.get("how_to_read").is_none(), "{captured}");
    let edited = served(
        &handler,
        "update_fact",
        json!({"address":captured["address"], "content":"plays go"}),
    )
    .await;
    assert!(edited.get("revision_note").is_none(), "{edited}");
    let created = served(
        &handler,
        "add_entity",
        json!({"kind":"person", "slug":"beta", "name":"Beta", "source":"fixture"}),
    )
    .await;
    assert!(created.get("teaching").is_none(), "{created}");
}

#[tokio::test]
async fn a4_strict_write_keeps_success_address_and_derivation() {
    let handler = crate::harness::handler();
    ensure(&handler, "bot:otto").await;
    ensure(&handler, "person:alpha").await;
    served(
        &handler,
        "capture",
        json!({
            "subject":"bot:otto", "content":"Use a strict layer budget",
            "sets":{"setting_token_saving":"on"}
        }),
    )
    .await;
    let receipt = served(
        &handler,
        "capture",
        json!({
            "subject":"person:alpha", "content":"Reads the map"
        }),
    )
    .await;
    assert_eq!(receipt["success"], true, "{receipt}");
    assert_eq!(receipt["id"], "person:alpha", "{receipt}");
    assert!(
        receipt["address"]
            .as_str()
            .is_some_and(|address| address.starts_with("person:alpha#")),
        "{receipt}"
    );
    assert!(receipt["derived"].is_object(), "{receipt}");
    assert!(receipt["derived"]["recorded_at"].is_string(), "{receipt}");
}

#[tokio::test]
async fn parentless_placement_is_said_once_in_each_receipt_mode() {
    for lean in [false, true] {
        let handler = crate::harness::handler();
        ensure(&handler, "bot:otto").await;
        served(
            &handler,
            "capture",
            json!({"subject":"bot:otto", "content":"Choose receipt mode",
                "sets":{"setting_token_saving":if lean { "on" } else { "off" }}}),
        )
        .await;
        let made = served(
            &handler,
            "add_entity",
            json!({"kind":"thing", "handle":"delta", "name":"Delta", "source":"user-named"}),
        )
        .await;
        assert_eq!(made["id"], "thing:delta", "{made}");
        assert_eq!(made["derived"]["parent"], "bot:otto", "{made}");
        assert!(made.get("parent_defaulted").is_none(), "{made}");
        let rooted = served(
            &handler,
            "add_entity",
            json!({"kind":"thing", "handle":"epsilon", "name":"Epsilon",
                "source":"user-named", "root":true}),
        )
        .await;
        assert_eq!(rooted["id"], "thing:epsilon", "{rooted}");
        // A root creation has no derived placement in either budget.
        assert!(
            rooted["derived"].get("parent").is_none(),
            "lean {lean}: {rooted}"
        );
        assert!(
            rooted.get("parent_defaulted").is_none(),
            "lean {lean}: {rooted}"
        );
    }
}

/// A caller copying a served account learns which keys the server ignored.
#[tokio::test]
async fn read_keys_written_back_lean_receipt_names_the_copy() {
    let handler = crate::harness::handler();
    ensure(&handler, "bot:otto").await;
    ensure(&handler, "thing:kettle").await;
    served(
        &handler,
        "update_entity",
        json!({"handle":"thing:kettle", "sets":{"colour":"blue"}}),
    )
    .await;
    let read = served(
        &handler,
        "recall",
        json!({"subject":"thing:kettle", "facts":true}),
    )
    .await;
    let fields = &read["objects"][0]["facts"][0]["fields"];
    assert_eq!(fields["settings_record"], "true", "{read}");
    served(
        &handler,
        "capture",
        json!({"subject":"bot:otto", "content":"Use lean receipts", "sets":{"setting_token_saving":"on"}}),
    )
    .await;
    let copied = served(
        &handler,
        "capture",
        json!({"subject":"thing:kettle", "content":"The kettle is blue", "fields":fields}),
    )
    .await;
    assert_eq!(
        copied["derived"]["dropped_keys"],
        json!(["settings_record"]),
        "{copied}"
    );
    let note = copied["derived"]["dropped_keys_note"]
        .as_str()
        .expect("why the key was dropped");
    assert!(
        !note.is_empty() && !note.contains(['\n', '\r']) && !note.contains("  "),
        "{note}"
    );
    assert_eq!(copied["success"], true, "{copied}");
    assert!(copied["address"].is_string(), "{copied}");
    let read = served(
        &handler,
        "recall",
        json!({"subject":"thing:kettle", "facts":true}),
    )
    .await;
    let claim = read["objects"][0]["facts"]
        .as_array()
        .expect("claims")
        .iter()
        .find(|claim| claim["content"] == "The kettle is blue")
        .expect("copied words landed");
    assert!(claim["fields"].get("settings_record").is_none(), "{claim}");
}

async fn counter_derivation(lean: bool) {
    let handler = crate::harness::handler();
    ensure(&handler, "person:homer").await;
    served(
        &handler,
        "declare_type",
        json!({
            "name":"donut-counter", "fields":[{"key":"donuts", "holds":"number", "folds":"sum"}]
        }),
    )
    .await;
    served(
        &handler,
        "capture",
        json!({
            "subject":"person:homer", "content":"ate seven donuts", "sets":{"donuts":"7"}
        }),
    )
    .await;
    let second = served(
        &handler,
        "capture",
        json!({
            "subject":"person:homer", "content":"ate two donuts", "sets":{"donuts":"2"}
        }),
    )
    .await;
    if lean {
        capture_ok(
            &handler,
            crate::memory::capture::CaptureArgs {
                sets: Some([("setting_token_saving".into(), "on".into())].into()),
                ..capture_args("bot:otto", "Use lean receipts")
            },
        )
        .await;
    }
    let receipt = served(
        &handler,
        "update_fact",
        json!({
            "address":second["address"], "sets":{"donuts":"3"}
        }),
    )
    .await;
    let recalled = served(&handler, "recall", json!({"subject":"person:homer"})).await;
    assert_eq!(
        recalled["objects"][0]["fields"]["donuts"], "12",
        "{recalled}"
    );
    assert_eq!(receipt["derived"]["donuts"], "12", "{receipt}");
    assert_eq!(receipt["success"], true, "{receipt}");
    assert_eq!(receipt["address"], second["address"], "{receipt}");
}

#[tokio::test]
async fn normal_receipts_keep_a_counter_total_when_a_claim_echoes_the_input() {
    counter_derivation(false).await;
}

#[tokio::test]
async fn lean_receipts_keep_a_counter_total_when_a_claim_echoes_the_input() {
    counter_derivation(true).await;
}

/// The body of the receipt `handler` answers a served `capture` with, or `None`
/// when the call was refused.
async fn served_capture_body(handler: crate::Jojobot) -> Option<Value> {
    let request = serde_json::from_value(json!({
        "jsonrpc":"2.0", "id":1, "method":"tools/call",
        "params":{"name":"capture", "arguments":{
            "subject":"person:alpha", "content":"Reads the map", "sid":TEST_SID
        }}
    }))
    .expect("a tool request");
    let (transport, mut replies) =
        rmcp::transport::OneshotTransport::<rmcp::RoleServer>::new(request);
    let mut info = ClientInfo::new(
        ClientCapabilities::default(),
        Implementation::new("receipt-case", "0.0.1"),
    );
    info.protocol_version = ProtocolVersion::V_2024_11_05;
    let server = rmcp::service::serve_directly(handler, transport, Some(info));
    let reply = replies.recv().await.expect("a tool response");
    server.waiting().await.expect("the request ends");
    let reply = serde_json::to_value(reply).expect("a JSON response");
    let text = reply["result"]["content"][0]["text"].as_str()?;
    Some(serde_json::from_str(text).expect("a receipt body"))
}

/// **A lean receipt over a State that cannot read the setting says so.** The
/// setting is read once the write has landed; with the State uncertain from
/// that one read, the write lands, the receipt is normal and names the setting
/// as not read. Each count of reads is tried over a store of its own, and a write
/// refused for a failed guard read is not the case.
#[tokio::test]
async fn lean_receipts_explain_an_unreadable_setting_over_the_served_tools() {
    use crate::memory::testing::healthy_and_blind_at;
    let mut explained = false;
    for reads in 0..64 {
        let (healthy, blind) = healthy_and_blind_at(reads);
        ensure(&healthy, "person:alpha").await;
        capture_ok(
            &healthy,
            crate::memory::capture::CaptureArgs {
                sets: Some([("setting_token_saving".into(), "on".into())].into()),
                ..capture_args("bot:otto", "Use lean receipts")
            },
        )
        .await;
        if reads == 0 {
            let readable = served_capture_body(healthy.clone())
                .await
                .expect("a receipt over a State that answers");
            assert_eq!(readable["id"], "person:alpha", "{readable}");
            assert_eq!(readable["success"], true, "{readable}");
            assert!(readable["address"].is_string(), "{readable}");
        }
        let Some(body) = served_capture_body(blind).await else {
            continue;
        };
        if body["token_saving"]["setting_read"] != false {
            continue;
        }
        assert_eq!(body["id"], "person:alpha", "{body}");
        assert_eq!(body["success"], true, "{body}");
        assert_eq!(body["token_saving"]["mode"], "normal", "{body}");
        let note = body["token_saving"]["note"]
            .as_str()
            .expect("an explanation");
        assert!(!note.is_empty() && !note.contains('\n') && !note.contains("  "));
        explained = true;
        break;
    }
    assert!(
        explained,
        "no count of reads lands the write and leaves only the setting unread"
    );
}
/// **A lean receipt replays over a State that cannot read the setting, and a readable State
/// replays its receipt whole.** A write sent under a request id and sent again answers the
/// first receipt: over a readable State the lean receipt is the same both times; over a
/// State that cannot read the setting both answers are normal receipts that name the setting
/// as not read, and the second says it is a repeat. Each request id writes once.
/// Judge PORT: lean_receipts_replay_a_faulted_setting_with_a_readable_control.
/// Sabotage: serve the replay of a request id as a new write, or drop the repeat mark.
#[tokio::test]
async fn lean_receipts_replay_an_unreadable_setting_with_a_readable_control() {
    let world = crate::harness::Served::plain();
    let healthy = crate::harness::handler_on(&world).with_requests(world.requests());
    ensure(&healthy, "person:alpha").await;
    capture_ok(
        &healthy,
        crate::memory::capture::CaptureArgs {
            sets: Some([("setting_token_saving".into(), "on".into())].into()),
            ..capture_args("bot:otto", "Use lean receipts")
        },
    )
    .await;
    let blind = healthy
        .clone()
        .with_reads(world.reads.clone().with_read_fault(|read| match read {
            "image_field" => Err(jojobot_domain::memory::MemoryError::Store(
                "the setting cannot be read".into(),
            )),
            _ => Ok(()),
        }));
    for (readable, handler) in [(true, &healthy), (false, &blind)] {
        let args = json!({
            "request_id":format!("setting-replay-{readable}"),
            "subject":"person:alpha", "content":format!("Reads the map, readable={readable}")
        });
        let first = served(handler, "capture", args.clone()).await;
        let replayed = served(handler, "capture", args).await;
        assert_eq!(replayed["id"], "person:alpha", "{replayed}");
        if readable {
            let mut kept = replayed.clone();
            for key in ["repeat", "repeat_note"] {
                kept.as_object_mut().unwrap().remove(key);
            }
            assert_eq!(first, kept, "the stored receipt is preserved");
            assert_eq!(replayed["repeat"], true, "{replayed}");
            assert_eq!(replayed["success"], true, "{replayed}");
            assert!(replayed["address"].is_string(), "{replayed}");
        } else {
            for receipt in [&first, &replayed] {
                assert_eq!(receipt["success"], true, "{receipt}");
                assert_eq!(receipt["token_saving"]["mode"], "normal", "{receipt}");
                assert_eq!(receipt["token_saving"]["setting_read"], false, "{receipt}");
            }
            assert_eq!(replayed["repeat"], true, "{replayed}");
        }
    }
    let read = served(
        &healthy,
        "recall",
        json!({"subject":"person:alpha", "facts":true}),
    )
    .await;
    assert_eq!(
        read["objects"][0]["facts"].as_array().map(Vec::len),
        Some(2),
        "each request id writes once: {read}"
    );
}

#[tokio::test]
async fn s3_ping_call_keeps_its_core_and_marks_a_composer_floor() {
    let day = "2026-06-01".parse().expect("a stated day");
    let handler = crate::harness::handler().on_clock(jojobot_domain::clock::Clock::stating(day));
    let reply = crate::settings::CALL_BUDGET
        .scope(
            crate::settings::TokenSaving::with_budget(crate::answer::compose::Budget {
                layers: 10,
                ceiling: 10,
            }),
            async {
                let native = handler
                    .ping(rmcp::handler::server::wrapper::Parameters(
                        crate::orientation::ping::PingArgs {
                            sid: Some(TEST_SID.into()),
                        },
                    ))
                    .await
                    .expect("the handler answers");
                assert!(native.candidates().get("over_budget").is_none());
                let crate::CallToolResponse::Complete(result) = handler
                    .finish_answer(native, &handler.call_context(Some(TEST_SID), "ping", false))
                    .await
                else {
                    panic!("the ping completes");
                };
                result
            },
        )
        .await;
    let body = crate::harness::json_of(&reply);
    assert_eq!(body["server"], "jojobot", "{body}");
    assert_eq!(body["carried_session"], "held", "{body}");
    assert_eq!(body["clock"]["stated_day"], "2026-06-01", "{body}");
    assert!(
        body["over_budget"].as_u64().is_some_and(|size| size > 10),
        "the ping call core passes through the composer: {body}"
    );
}

#[tokio::test]
async fn s3_served_ping_keeps_the_composed_clock_and_session() {
    let day = "2026-06-01".parse().expect("a stated day");
    let handler = crate::harness::handler().on_clock(jojobot_domain::clock::Clock::stating(day));
    let body = served(&handler, "ping", json!({})).await;
    assert_eq!(body["server"], "jojobot", "{body}");
    assert_eq!(body["carried_session"], "held", "{body}");
    assert_eq!(body["clock"]["stated_day"], "2026-06-01", "{body}");
    assert!(body.get("over_budget").is_none(), "{body}");
}

/// Ordinary single-write cores omit the narrative; a bulk receipt still carries it.
#[tokio::test]
async fn s7_only_a_bulk_receipt_keeps_its_postcondition() {
    for lean in [false, true] {
        let handler = crate::harness::handler();
        crate::harness::make_bot(&handler, "otto").await;
        ensure(&handler, "person:alpha").await;
        ensure(&handler, "list:homer-chores").await;
        if lean {
            served(
                &handler,
                "capture",
                json!({
                    "subject":"bot:otto", "content":"Use lean receipts",
                    "sets":{"setting_token_saving":"on"},
                }),
            )
            .await;
        }
        let ordinary = served(
            &handler,
            "capture",
            json!({
                "subject":"person:alpha", "content":"A current note.",
            }),
        )
        .await;
        assert_eq!(ordinary["success"], true, "{ordinary}");
        assert!(ordinary["address"].is_string(), "{ordinary}");
        assert!(
            ordinary.get("postcondition").is_none(),
            "an ordinary receipt keeps its compact core: {ordinary}"
        );
        let bulk = served(
            &handler,
            "capture",
            json!({
                "subject":"list:homer-chores", "entries":["first entry", "second entry"],
            }),
        )
        .await;
        assert_eq!(bulk["count"], 2, "{bulk}");
        assert!(
            bulk["postcondition"].is_string(),
            "a bulk receipt keeps its postcondition: {bulk}"
        );
    }
}

/// The change-list continuation owns the shared recovery domain before the claim echo.
#[tokio::test]
async fn s7_a_cut_change_list_keeps_its_recovery_route() {
    let handler = crate::harness::handler();
    ensure(&handler, "person:alpha").await;
    let sets: serde_json::Map<String, Value> = (0..24)
        .map(|at| (format!("value_{at}"), Value::from("held")))
        .collect();
    let body = served(
        &handler,
        "capture",
        json!({
            "subject":"person:alpha", "content":"A current note.", "sets":sets,
        }),
    )
    .await;
    assert_eq!(body["success"], true, "{body}");
    assert!(
        body["changed_left_out"]["count"]
            .as_u64()
            .is_some_and(|count| count > 0),
        "the real write exceeded the change-list prefix: {body}"
    );
    assert!(
        body["changed_left_out"]["how_to_read"].is_string(),
        "the cut change list keeps its recovery route: {body}"
    );
    assert!(
        body.get("how_to_read").is_none(),
        "the shared recovery domain is said once: {body}"
    );
}

#[tokio::test]
async fn a_post_with_waiting_mail_and_its_replay_fit_the_answer_ceiling() {
    use crate::mailboxes::testing::{mailbox_world, owning, send};

    for (size, count) in [(16, 3), (16, 150)]
        .into_iter()
        .chain((1_000..=1_300).step_by(10).map(|size| (size, 25)))
    {
        let (handler, world) = mailbox_world();
        let handler = handler.with_requests(world.requests());
        let reader = owning(&handler, "otto").await;
        owning(&handler, "epsilon").await;
        for _ in 0..count {
            send(&handler, "otto", "epsilon", &"x".repeat(size)).await;
        }
        let args = json!({"sid": reader, "to": "epsilon", "body": "report",
            "request_id": "alpha"});
        let first = served(&handler, "post_message", args.clone()).await;
        assert_eq!(
            first["your_mail"]["messages"].as_array().unwrap().len() as u64
                + first["your_mail"]["not_shown"]["count"]
                    .as_u64()
                    .unwrap_or(0),
            count
        );
        let replay = served(&handler, "post_message", args.clone()).await;
        assert_eq!(replay["repeat"], true);
        let mut changed = args;
        changed["body"] = "another report".into();
        let changed = served(&handler, "post_message", changed).await;
        assert_eq!(changed["arguments_differed"], true);
        let ids = |body: &Value| {
            let mail = &body["your_mail"];
            mail["messages"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m["id"].as_str().unwrap())
                .chain(
                    mail["not_shown"]["ids"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|id| id.as_str().unwrap()),
                )
                .map(str::to_string)
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(ids(&first).len() as u64, count);
        assert_eq!(ids(&first), ids(&replay));
        assert_eq!(ids(&first), ids(&changed));
        assert_eq!(first["id"], replay["id"]);
        if count == 3 {
            let mut unmarked = replay.clone();
            for key in ["repeat", "repeat_note"] {
                unmarked.as_object_mut().unwrap().remove(key);
            }
            assert_eq!(first, unmarked);
        }
        for (name, body) in [("first", first), ("replay", replay), ("changed", changed)] {
            let mail = &body["your_mail"];
            let omitted = mail["not_shown"]["ids"].as_array().map_or(0, Vec::len) as u64;
            assert_eq!(
                mail["not_shown"]["count"].as_u64().unwrap_or(0),
                omitted,
                "{name}, mail bodies {size}: omitted count matches its ids"
            );
            assert_eq!(
                mail["messages"].as_array().unwrap().len() as u64 + omitted,
                count,
                "{name}, mail bodies {size}: every message occurs once"
            );
            let length = crate::answer::served_len(&body);
            assert!(
                length <= 28_000,
                "{name}, mail bodies {size}: {length} characters"
            );
        }
    }
}
