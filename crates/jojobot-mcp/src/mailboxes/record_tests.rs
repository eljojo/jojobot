//! **One message is one record through import, permissions and replay.** A posted
//! message keeps its posting facts, its state changes beside them, and each
//! audience reads what its grant allows, on the live server and on a second one
//! that replays the same log.

use super::*;
use crate::harness::*;
use crate::mailboxes::testing::*;
use crate::memory::search::SearchArgs;
use crate::memory::testing::{capture_args, capture_as, search_args};
use jojobot_adapters::search::Retrieval;
use jojobot_adapters::testing::log_harness::LogHarness;
use jojobot_domain::actor::Actor;
use jojobot_domain::app::{AppPrincipal, AppStamp};
use jojobot_domain::clock::Clock;
use jojobot_domain::log::ObjectId;
use jojobot_domain::log::mail::{
    BoxId, Imported, ImportedState, ImportedStep, Mail, MailEvent, Posted, Sender, To,
};
use jojobot_domain::log::{LogStore, Position};
use jojobot_domain::mailbox::MessageState;

/// What the recipient writes on a message and nobody below it reads.
const NOTE: &str = "privatenote";
const REASON: &str = "privatecause";

/// The world's mail with push on, as the server wires it for a person's box.
fn with_push(mut served: Served) -> Served {
    served.mail = Arc::new(
        Mail::over_log(served.writer().family_port(), Clock::Real)
            .serialised_by(served.writer().serial())
            .pushing(),
    );
    served
}

async fn handler_over(served: &Served) -> Jojobot {
    let indexed = served.indexed().await;
    let retrieval = Arc::new(Retrieval::new(indexed.index(), vec![indexed]));
    Jojobot::new(
        served.ports(),
        retrieval,
        served.mail.clone(),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    )
    .with_reads(served.reads.clone())
    .with_writes(served.writes.clone())
    .with_requests(served.requests())
}

async fn reports_to(jojobot: &Jojobot, bot: &str, manager: &str) {
    let assistant = as_bot(jojobot, "assistant");
    capture_as(
        jojobot,
        &assistant,
        crate::memory::capture::CaptureArgs {
            sets: Some([("reports_to".into(), format!("bot:{manager}"))].into()),
            ..capture_args(&format!("bot:{bot}"), "who manages this bot")
        },
    )
    .await;
}

/// A message as the import carries it from a stored row.
#[allow(clippy::too_many_arguments)]
fn imported(
    served: &Served,
    box_id: &BoxId,
    id: &str,
    sender: &str,
    to: &str,
    body: &str,
    state: ImportedState,
    history: Vec<ImportedStep>,
) -> MailEvent {
    MailEvent::MessageImported(Box::new(Imported {
        posted: Posted {
            message: MessageId(id.into()),
            box_id: box_id.clone(),
            sender: Sender::Object(ObjectId(served.key_of(sender))),
            recipient: ObjectId(served.key_of(to)),
            subject: None,
            body: body.into(),
            in_reply_to: None,
            thread_root: MessageId(id.into()),
            supersedes: None,
            sent_at: "2026-01-01T00:00:00Z".parse().expect("a time"),
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
        },
        state,
        taken_by: None,
        notes: None,
        history,
    }))
}

fn box_of(served: &Served, name: &str) -> BoxId {
    let mut found = None;
    let name = MailboxName(name.into());
    assert!(served.writer().family_port().lend(&mut |view| {
        found = view.mail.box_named(&name).cloned();
    }));
    found.expect("the box is held")
}

/// Every mail event the log holds.
async fn mail_log(served: &Served) -> Vec<MailEvent> {
    served
        .log()
        .read_from(Position(0), 100_000)
        .await
        .expect("the log reads")
        .iter()
        .flat_map(|batch| batch.members().iter())
        .filter_map(|member| {
            jojobot_adapters::family_codec::decode_own::<MailEvent>(member)
                .expect("a mail event decodes")
        })
        .map(|event| event.payload)
        .collect()
}

/// How often the log posts `id`, and how often it queues a push for it.
async fn posted_and_queued(served: &Served, id: &str) -> (usize, usize) {
    let log = mail_log(served).await;
    let posted = log
        .iter()
        .filter(|event| matches!(event, MailEvent::MessagePosted(p) if p.message.as_str() == id))
        .count();
    let queued = log
        .iter()
        .filter(
            |event| matches!(event, MailEvent::PushQueued { message, .. } if message.as_str() == id),
        )
        .count();
    (posted, queued)
}

/// **A post sent as the dispatch sends a call that carries a request id**: the id
/// is spent before the verb runs and finished with its receipt, so the same call
/// sent again is answered from the ledger.
async fn post_under(
    jojobot: &Jojobot,
    sid: &str,
    to: &str,
    body: &str,
    supersedes: Option<&str>,
    request_id: &str,
) -> serde_json::Value {
    let params = rmcp::model::CallToolRequestParams::new("post_message").with_arguments(
        serde_json::json!({
            "to": to, "body": body, "supersedes": supersedes, "request_id": request_id
        })
        .as_object()
        .expect("an object")
        .clone(),
    );
    let (scope, _flight) = match jojobot
        .begin_request(
            &params,
            &jojobot.call_context(Some(sid), &params.name, false),
        )
        .await
    {
        crate::request::Begun::Fresh(scope, flight) => (scope, flight),
        crate::request::Begun::Repeat(receipt) => return json_of(&receipt),
        _ => panic!("the id is new or spent"),
    };
    let ran = jojobot_domain::request::within(
        scope.clone(),
        jojobot.post_message(Parameters(PostMessageArgs {
            request_id: Some(request_id.into()),
            to: to.into(),
            body: body.into(),
            subject: None,
            in_reply_to: None,
            supersedes: supersedes.map(str::to_string),
            sid: sid.into(),
        })),
    )
    .await
    .expect("a post answers");
    let complete = jojobot
        .answer_call(ran, &jojobot.call_context(Some(sid), "post_message", false))
        .await;
    let _ = jojobot.end_request(&scope, &complete).await;
    let rmcp::model::CallToolResponse::Complete(result) = complete else {
        panic!("the call completes");
    };
    json_of(&result)
}

async fn post(
    jojobot: &Jojobot,
    sid: &str,
    to: &str,
    body: &str,
    supersedes: Option<&str>,
) -> serde_json::Value {
    json_of(
        &jojobot
            .post_message(Parameters(PostMessageArgs {
                request_id: None,
                to: to.into(),
                body: body.into(),
                subject: None,
                in_reply_to: None,
                supersedes: supersedes.map(str::to_string),
                sid: sid.into(),
            }))
            .await
            .expect("a post answers"),
    )
}

async fn take(jojobot: &Jojobot, sid: &str, new_only: Option<bool>) -> serde_json::Value {
    json_of(
        &jojobot
            .read_mailbox(Parameters(ReadMailboxArgs {
                counts_only: None,
                new_only,
                sid: Some(sid.into()),
            }))
            .await
            .expect("a take answers"),
    )
}

async fn close(
    jojobot: &Jojobot,
    sid: &str,
    id: &str,
    notes: Option<&str>,
    quarantine: Option<&str>,
) -> serde_json::Value {
    json_of(
        &jojobot
            .mark_processed(Parameters(MarkProcessedArgs {
                request_id: None,
                message_id: id.into(),
                notes: notes.map(str::to_string),
                sid: Some(sid.into()),
                quarantine: quarantine.map(str::to_string),
                message_ids: None,
            }))
            .await
            .expect("a close answers"),
    )
}

fn ids(answer: &serde_json::Value) -> Vec<String> {
    answer["messages"]
        .as_array()
        .unwrap_or_else(|| panic!("a list of messages: {answer}"))
        .iter()
        .map(|message| message["id"].as_str().expect("an id").to_string())
        .collect()
}

async fn open(jojobot: &Jojobot, sid: &str, id: &str, history: bool) -> serde_json::Value {
    json_of(
        &jojobot
            .read_message(Parameters(ReadMessageArgs {
                message_id: id.into(),
                sid: Some(sid.into()),
                history: Some(history),
            }))
            .await
            .expect("read answers"),
    )
}

async fn listed(jojobot: &Jojobot, sid: &str, sender: &str) -> serde_json::Value {
    json_of(
        &jojobot
            .list_sent(Parameters(ListSentArgs {
                sender: Some(sender.into()),
                to: None,
                limit: None,
                offset: None,
                include_bodies: Some(true),
                sid: Some(sid.into()),
            }))
            .await
            .expect("listing answers"),
    )
}

async fn found(jojobot: &Jojobot, sid: &str, needle: &str, offset: u32) -> serde_json::Value {
    json_of(
        &jojobot
            .search(Parameters(SearchArgs {
                query: Some(needle.into()),
                include_mail: Some(true),
                sid: Some(sid.into()),
                offset: Some(offset),
                limit: Some(1),
                ..search_args()
            }))
            .await
            .expect("search answers"),
    )
}

/// The memory of the four seeded messages and the two replacements, as the
/// domain holds it.
async fn memory(jojobot: &Jojobot, correction: &str, fixed: &str) -> Vec<(String, String)> {
    let mut states = Vec::new();
    for id in [
        "m-original",
        "m-neighbour",
        "m-read",
        "m-seven",
        correction,
        fixed,
    ] {
        let state = jojobot
            .mailboxes
            .message_by_id(&MessageId(id.into()))
            .await
            .expect("the message reads")
            .map(|message| message.state.as_token().to_string())
            .unwrap_or_else(|| "none".into());
        states.push((id.to_string(), state));
    }
    states
}

async fn ordinals(jojobot: &Jojobot, id: &str) -> Vec<usize> {
    jojobot
        .mailboxes
        .message_history(&MessageId(id.into()))
        .await
        .expect("the history reads")
        .iter()
        .map(|event| event.ordinal)
        .collect()
}

/// The changes of state the log holds for `id`, in order, with the words each
/// one carries.
async fn transitions(served: &Served, id: &str) -> Vec<(To, Option<String>, Option<String>)> {
    mail_log(served)
        .await
        .into_iter()
        .filter_map(|event| match event {
            MailEvent::MessageTransitioned(t) if t.message.as_str() == id => {
                Some((t.to, t.notes, t.reason))
            }
            _ => None,
        })
        .collect()
}

/// **What each audience reads**, asserted on its own, on whichever server holds
/// the log.
async fn audiences(jojobot: &Jojobot, served: &Served, sids: &Sids, correction: &str) {
    // The owner of the box reads everything it wrote on the mail.
    for history in [false, true] {
        let seen = open(jojobot, &sids.homer, "m-seven", history).await;
        assert!(seen.to_string().contains(NOTE), "owner: {seen}");
        assert!(seen["notes_withheld"].is_null(), "owner: {seen}");
    }
    let hit = found(jojobot, &sids.homer, "needleoriginal", 0).await;
    assert_eq!(hit["total"], 1, "owner: {hit}");
    let own = listed(jojobot, &sids.homer, "bot:lisa").await;
    assert_eq!(own["sent_total"], 4, "owner: {own}");
    assert!(own.to_string().contains(NOTE), "owner: {own}");
    // It reads why the correction was set aside, and by which box.
    let aside = open(jojobot, &sids.homer, correction, false).await;
    assert_eq!(aside["quarantine_reason"], REASON, "owner: {aside}");
    assert_eq!(aside["quarantined_by"], "homer", "owner: {aside}");

    // A replacement that stands is linked from both ends. One that was set aside
    // no longer marks the message it replaced.
    let replaced = open(jojobot, &sids.homer, "m-read", false).await;
    let fixed = replaced["superseded_by"]
        .as_str()
        .unwrap_or_else(|| panic!("a replaced message: {replaced}"))
        .to_string();
    let replacement = open(jojobot, &sids.homer, &fixed, false).await;
    assert_eq!(replacement["supersedes"], "m-read", "{replacement}");
    let restored = open(jojobot, &sids.homer, "m-original", false).await;
    assert_eq!(restored["body"], "needleoriginal", "{restored}");
    assert!(restored["superseded_by"].is_null(), "{restored}");

    // A set-aside message is on no search, for its owner or for its author.
    for (who, sid) in [("owner", &sids.homer), ("author", &sids.author)] {
        let hit = found(jojobot, sid, "needlecorrection", 0).await;
        assert_eq!(hit["total"], 0, "{who}: {hit}");
    }

    // The author keeps what it sent after its own fold, in a box above it, and
    // reads none of what the recipient wrote there.
    let body = open(jojobot, &sids.author, "m-original", false).await;
    assert_eq!(body["body"], "needleoriginal", "author: {body}");
    for history in [false, true] {
        let seen = open(jojobot, &sids.author, "m-seven", history).await;
        let text = seen.to_string();
        assert!(!text.contains(NOTE), "author: {seen}");
        assert!(text.contains("notes_withheld"), "author: {seen}");
    }
    let hit = found(jojobot, &sids.author, "needleseven", 0).await;
    assert_eq!(hit["total"], 1, "author: {hit}");
    assert!(!hit.to_string().contains(NOTE), "author: {hit}");
    let sent = listed(jojobot, &sids.author, "bot:lisa").await;
    assert_eq!(sent["sent_total"], 6, "author: {sent}");
    let text = sent.to_string();
    assert!(!text.contains(NOTE), "author: {sent}");
    assert!(text.contains("notes_withheld"), "author: {sent}");

    // The survivor of the fold inherits no outbox, and neither does a bot
    // beside the box: no body, note, reason, run or count.
    for (who, sid) in [("survivor", &sids.bart), ("unrelated", &sids.marge)] {
        for id in ["m-original", "m-seven", correction] {
            for history in [false, true] {
                let refused = open(jojobot, sid, id, history).await;
                assert_eq!(refused["status"], "blocked", "{who}: {refused}");
                let text = refused.to_string();
                for secret in ["needle", NOTE, sids.run.as_str()] {
                    assert!(!text.contains(secret), "{who} reads {secret}: {text}");
                }
                // A set-aside message is refused before the box is asked about,
                // and that refusal names the reason to any caller.
                if id != correction {
                    assert!(!text.contains(REASON), "{who} reads {REASON}: {text}");
                }
            }
        }
        for needle in ["needleoriginal", "needleseven", "needlecorrection"] {
            let hit = found(jojobot, sid, needle, 0).await;
            assert_eq!(hit["total"], 0, "{who}: {hit}");
        }
        let outbox = listed(jojobot, sid, "bot:lisa").await;
        assert_eq!(outbox["messages"], serde_json::json!([]), "{who}: {outbox}");
        assert_eq!(outbox["sent_total"], 0, "{who}: {outbox}");
        let text = outbox.to_string();
        for secret in ["needle", NOTE, REASON, sids.run.as_str()] {
            assert!(!text.contains(secret), "{who} lists {secret}: {text}");
        }
    }

    // The survivor's own list holds nothing the folded bot sent.
    let inherited = json_of(
        &jojobot
            .list_sent(Parameters(ListSentArgs {
                sender: None,
                to: None,
                limit: None,
                offset: None,
                include_bodies: Some(true),
                sid: Some(sids.bart.clone()),
            }))
            .await
            .expect("listing answers"),
    );
    assert_eq!(inherited["messages"], serde_json::json!([]), "{inherited}");
    assert_eq!(inherited["sent_total"], 0, "{inherited}");

    // **The author above keeps the run and the box of each change**, and reads
    // neither its note nor its reason.
    let owned = open(jojobot, &sids.homer, "m-seven", true).await;
    let seen = open(jojobot, &sids.author, "m-seven", true).await;
    let mut expected = owned["history"]["events"].clone();
    for event in expected.as_array_mut().expect("events") {
        let event = event.as_object_mut().expect("an event");
        event.remove("notes");
        event.remove("reason");
    }
    assert_eq!(seen["history"]["events"], expected, "{seen}");
    let closed = &seen["history"]["events"][1];
    let closed_by = closed["run"].as_str().expect("the run that closed it");
    assert!(closed["box"].is_string(), "{seen}");

    // The operator's page reads the whole box; a bot beside it reads none of it.
    let rail = super::operator_rail::rail(served.reads.clone(), served.mail.clone());
    let homer = MailboxName("homer".into());
    let page = rail
        .messages(&Actor::Operator, Some(&homer))
        .await
        .expect("the page reads");
    let original = page
        .messages
        .iter()
        .find(|message| message.id.as_str() == "m-original")
        .expect("the page holds the original");
    assert_eq!(original.body, "needleoriginal");
    let seven = page
        .messages
        .iter()
        .find(|message| message.id.as_str() == "m-seven")
        .expect("the page holds the processed message");
    assert_eq!(seven.notes.as_deref(), Some(NOTE));
    assert!(page.notes_withheld.is_empty(), "{:?}", page.notes_withheld);
    // The page holds no message that was set aside.
    assert!(
        page.messages
            .iter()
            .all(|message| message.id.as_str() != correction),
        "{:?}",
        page.messages
    );
    let beside = rail
        .messages(&Actor::Bot(EntityId("bot:bart".into())), Some(&homer))
        .await
        .expect("the page reads");
    assert!(beside.messages.is_empty(), "{:?}", beside.messages);

    // An app with a counting grant reads counts and no text.
    let spec = serde_json::from_value(serde_json::json!({
        "name": "alpha", "operations": [{"operation": "mailbox_counts"}]
    }))
    .expect("an app spec");
    let answer = crate::app_ops::Registry::shipped()
        .get("mailbox_counts")
        .expect("the operation is served")
        .run(crate::app_ops::Call {
            handler: jojobot.clone(),
            app: AppPrincipal::from_spec(&spec, &"a".repeat(64)).expect("an app"),
            stamp: AppStamp {
                app: "alpha".into(),
                grant: "mailbox_counts".into(),
                received_at: "2026-09-01T00:00:00Z".into(),
            },
            body: serde_json::json!({}),
        })
        .await;
    let crate::app_ops::Answer::Done(counted) = answer else {
        panic!("counts were not served: {answer:?}");
    };
    // It counts the set-aside message and gives no private box.
    let row = counted["boxes"]
        .as_array()
        .expect("rows")
        .iter()
        .find(|row| row["bot"] == "bot:homer")
        .unwrap_or_else(|| panic!("the box is counted: {counted}"));
    assert_eq!(
        row,
        &serde_json::json!({
            "bot": "bot:homer",
            "new": 0,
            "quarantined": 1,
            "oldest_new_sent_at": null
        }),
    );
    let text = counted.to_string();
    assert!(!text.contains("milhouse"), "{counted}");
    for secret in [
        "needle",
        NOTE,
        REASON,
        "m-original",
        sids.run.as_str(),
        closed_by,
    ] {
        assert!(!text.contains(secret), "the app reads {secret}: {text}");
    }
}

struct Sids {
    homer: String,
    author: String,
    bart: String,
    marge: String,
    /// The public name of the run that posted the correction.
    run: String,
}

#[tokio::test]
async fn one_record_holds_through_import_fold_set_aside_and_replay() {
    let served = with_push(Served::bare());
    let jojobot = handler_over(&served).await;
    owning(&jojobot, "assistant").await;
    let homer = owning(&jojobot, "homer").await;
    let lisa = owning(&jojobot, "lisa").await;
    owning(&jojobot, "bart").await;
    let marge = owning(&jojobot, "marge").await;
    for (bot, manager) in [("homer", "assistant"), ("lisa", "homer"), ("bart", "homer")] {
        reports_to(&jojobot, bot, manager).await;
    }
    name_the_operator(&jojobot, "milhouse").await;

    let inbox = box_of(&served, "homer");
    let seed = |id: &str, from: &str, body: &str, state, history| {
        imported(&served, &inbox, id, from, "bot:homer", body, state, history)
    };
    served
        .submit_mail(vec![
            seed(
                "m-original",
                "bot:lisa",
                "needleoriginal",
                ImportedState::New,
                Vec::new(),
            ),
            seed(
                "m-neighbour",
                "bot:marge",
                "needleneighbour",
                ImportedState::New,
                Vec::new(),
            ),
            seed(
                "m-read",
                "bot:lisa",
                "needleread",
                ImportedState::Read,
                Vec::new(),
            ),
            seed(
                "m-seven",
                "bot:lisa",
                "needleseven",
                ImportedState::Read,
                vec![ImportedStep {
                    ordinal: 7,
                    from: Some(MessageState::New),
                    to: To::Read,
                    by_box: None,
                    notes: None,
                    reason: None,
                    session: None,
                    at: "2026-01-02T00:00:00Z".parse().expect("a time"),
                }],
            ),
        ])
        .await;

    // Enough other mail that a take leaves bodies out.
    let filler = "filler ".repeat(jojobot_domain::text::ANSWER_CEILING / 21);
    let mut fillers = Vec::new();
    for _ in 0..5 {
        let posted = post(&jojobot, &marge, "homer", &filler, None).await;
        fillers.push(posted["id"].as_str().expect("an id").to_string());
    }

    // The sender corrects its unread message, then sends the same call again.
    let corrected = format!("needlecorrection {filler}");
    let first = post_under(
        &jojobot,
        &lisa,
        "homer",
        &corrected,
        Some("m-original"),
        "correct-original",
    )
    .await;
    let correction = first["id"].as_str().expect("an id").to_string();
    let logged = mail_log(&served).await.len();
    let again = post_under(
        &jojobot,
        &lisa,
        "homer",
        &corrected,
        Some("m-original"),
        "correct-original",
    )
    .await;
    assert_eq!(again["id"], correction.as_str(), "{again}");
    assert_eq!(again["repeat"], true, "{again}");
    assert_eq!(mail_log(&served).await.len(), logged);
    assert_eq!(posted_and_queued(&served, &correction).await, (1, 0));

    // The same for a post that reaches the operator, which queues a push.
    let told = post(&jojobot, &lisa, "person:milhouse", "figure", None).await;
    let told = told["id"].as_str().expect("an id").to_string();
    let better = post_under(
        &jojobot,
        &lisa,
        "person:milhouse",
        "better figure",
        Some(&told),
        "correct-figure",
    )
    .await;
    let better = better["id"].as_str().expect("an id").to_string();
    let logged = mail_log(&served).await.len();
    post_under(
        &jojobot,
        &lisa,
        "person:milhouse",
        "better figure",
        Some(&told),
        "correct-figure",
    )
    .await;
    assert_eq!(mail_log(&served).await.len(), logged);
    assert_eq!(posted_and_queued(&served, &better).await, (1, 1));

    // A replacement of a read message leaves the original read.
    let fixed = post(&jojobot, &lisa, "homer", "needlefixed", Some("m-read")).await;
    let fixed = fixed["id"].as_str().expect("an id").to_string();

    let folded = json_of(
        &jojobot
            .merge_entities(Parameters(crate::memory::merge_entities::MergeArgs {
                duplicate: "bot:lisa".into(),
                survivor: "bot:bart".into(),
                reason: Some("one bot, two records".into()),
                recorded_at: None,
                sid: Some(as_bot(&jojobot, "assistant")),
                request_id: None,
            }))
            .await
            .expect("the fold answers"),
    );
    assert_eq!(folded["now_resolves_to"], "bot:bart", "{folded}");

    let delivery = take(&jojobot, &homer, None).await;
    assert!(
        !ids(&delivery).contains(&"m-original".to_string()),
        "{delivery}"
    );
    let cut = delivery["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .any(|m| m["id"] == correction.as_str() && m["body_elided"] == true)
        || delivery["not_shown"]["ids"]
            .as_array()
            .is_some_and(|left| left.iter().any(|id| id == correction.as_str()));
    assert!(cut, "the take leaves the correction's body out: {delivery}");

    // Nobody has read the original, so setting the correction aside brings it back.
    let aside = close(&jojobot, &homer, &correction, None, Some(REASON)).await;
    assert_ne!(aside["status"], "blocked", "{aside}");
    let next = take(&jojobot, &homer, None).await;
    assert_eq!(ids(&next), ["m-original"], "{next}");
    assert_eq!(next["messages"][0]["body"], "needleoriginal", "{next}");

    close(&jojobot, &homer, "m-seven", Some(NOTE), None).await;
    assert_eq!(ordinals(&jojobot, "m-seven").await, [7, 8]);

    let states = [
        ("m-original", "read"),
        ("m-neighbour", "read"),
        ("m-read", "read"),
        ("m-seven", "processed"),
        (correction.as_str(), "none"),
        (fixed.as_str(), "read"),
    ]
    .map(|(id, state)| (id.to_string(), state.to_string()));
    let mut held_in_order = vec!["m-original".to_string(), "m-neighbour".to_string()];
    held_in_order.push("m-read".to_string());
    held_in_order.extend(fillers.clone());
    held_in_order.push(fixed.clone());

    let run = run_name(&jojobot, &lisa);
    let check = async |jojobot: &Jojobot, served: &Served, author: String| {
        assert_eq!(memory(jojobot, &correction, &fixed).await, states);
        assert_eq!(ordinals(jojobot, "m-seven").await, [7, 8]);
        let homer = as_bot(jojobot, "homer");
        let counted = counts(jojobot, "homer").await;
        assert_eq!(counted["counts"]["new"], 0, "{counted}");
        assert_eq!(counted["counts"]["read"], 9, "{counted}");
        assert_eq!(counted["counts"]["processed"], 1, "{counted}");
        assert!(counted["counts"]["superseded"].is_null(), "{counted}");
        assert_eq!(counted["quarantined"]["count"], 1, "{counted}");
        let held = take(jojobot, &homer, Some(false)).await;
        assert_eq!(ids(&held), held_in_order, "{held}");
        assert_eq!(
            transitions(served, &correction).await,
            [
                (To::Read, None, None),
                (To::Quarantined, None, Some(REASON.to_string()))
            ]
        );
        assert_eq!(
            transitions(served, "m-seven").await,
            [(To::Processed, Some(NOTE.to_string()), None)]
        );
        assert_eq!(
            transitions(served, "m-original").await,
            [(To::Read, None, None)]
        );
        assert_eq!(transitions(served, "m-read").await, []);
        let sids = Sids {
            homer,
            author,
            bart: as_bot(jojobot, "bart"),
            marge: as_bot(jojobot, "marge"),
            run: run.clone(),
        };
        audiences(jojobot, served, &sids, &correction).await;
    };
    check(&jojobot, &served, lisa.clone()).await;

    let replayed = with_push(Served::of(
        LogHarness::boot_over(
            served.log().clone(),
            &jojobot_domain::memory::owned::Provisions::default(),
            &[],
        )
        .await,
    ));
    let cold = handler_over(&replayed).await;
    let author = as_bot(&cold, "lisa");
    check(&cold, &replayed, author).await;
}
