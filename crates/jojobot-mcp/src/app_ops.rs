//! **What an app can do, as itself.**
//!
//! An app does not speak the tool protocol bots use (rule 732). It calls an
//! operation of [`Op`] by name with JSON. An operation decodes its typed input,
//! asks [`jojobot_domain::app::operations::permit`] whether the app's grant
//! covers the call, runs the write function the tool handler also runs, with
//! [`Actor::App`] as the actor, and answers with what that function returned.
//! A deploy event is one more operation, with a route of its own.
//!
//! An operation not extracted yet is not in [`Op`] and is never written by hand
//! (rule 676).

use crate::memory::Halt;
use jojobot_domain::actor::{Actor, Attribution};
use jojobot_domain::app::operations::{Op, Operation, permit};
use jojobot_domain::app::{
    AppError, AppOutcome, AppPrincipal, AppReceipt, AppStamp, DeployEvent, RECORD_DEPLOY_EVENT,
    authorize,
};
use jojobot_domain::memory::{EntityId, Guarded, MemoryError};
use jojobot_domain::request::in_time;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::Jojobot;

/// **What one call to an operation carries.**
pub struct Call {
    /// The handler the write functions run on.
    pub handler: Jojobot,
    /// The app and its grants.
    pub app: AppPrincipal,
    /// The mark the app's claim carries.
    pub stamp: AppStamp,
    /// The request body.
    pub body: Value,
}

impl Call {
    fn actor(&self) -> Actor {
        Actor::App(self.app.id.clone())
    }

    fn attribution<'a>(&'a self, actor: &'a Actor) -> Attribution<'a> {
        Attribution {
            actor,
            app_stamp: Some(&self.stamp),
        }
    }

    /// The names of the arguments the caller sent with a value.
    fn args_sent(&self) -> Vec<String> {
        match &self.body {
            Value::Object(map) => map
                .iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, _)| k.clone())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The body as the operation's typed input.
    fn input<I: DeserializeOwned>(&self) -> Result<I, Answer> {
        serde_json::from_value(self.body.clone()).map_err(|e| Answer::Invalid(e.to_string()))
    }

    fn permit(&self, call: &Operation) -> Result<(), Answer> {
        permit(&self.app, call).map_err(Answer::from)
    }
}

/// **How an operation ended**, which the route maps to a status.
#[derive(Debug)]
pub enum Answer {
    /// The call ran and this is what it serves.
    Done(Value),
    /// The call recorded a new event and this is what it serves.
    Created(Value),
    /// The grant does not cover the call. Nothing was written.
    Outside(String),
    /// The input is not the shape the operation takes.
    Invalid(String),
    /// The write was refused. This is the whole body. Nothing was written.
    Refused(Value),
    /// The store could not take the call, in these words.
    Unavailable(String),
}

impl From<AppError> for Answer {
    fn from(error: AppError) -> Self {
        match error {
            AppError::OutsideGrant(why) => Answer::Outside(why),
            AppError::Invalid(why) | AppError::Config(why) => Answer::Invalid(why),
        }
    }
}

/// The verb's native refusal, restricted to the app's grant.
fn refusal(result: &crate::Answer) -> Answer {
    Answer::Refused(json!({ "refused": for_an_app(result.core()) }))
}

/// **A refusal that names other things is rewritten for an app.** A near-name, a
/// taken-handle or an unknown-handle refusal lists candidate handles of any kind
/// and offers an `override_token` that `permit` refuses an app, so it names things
/// the grant never judged and a route the app may not take (rule 731). It is read
/// by its refusal code, never by its prose; every other refusal passes whole.
fn for_an_app(mut body: Value) -> Value {
    if body["status"] != "blocked" {
        return body;
    }
    let advice = match body["refusal_code"].as_str() {
        Some("NearName") => {
            "Nothing was written. The name is too close to something already recorded. Send a \
             distinct name or handle, or ask the operator."
        }
        Some("HandleTaken") => {
            "Nothing was written. The handle is already in use. Send a different handle."
        }
        Some("UnknownEntity") => {
            "Nothing was written. The handle names nothing this app may reach. Check the \
             handle, or ask the operator."
        }
        _ => return body,
    };
    if let Some(refusal) = body.as_object_mut() {
        refusal.remove("candidates");
        refusal.insert("how_to_proceed".into(), advice.into());
    }
    body
}

fn unavailable(error: impl std::fmt::Display) -> Answer {
    Answer::Unavailable(error.to_string())
}

/// **What a verb's protocol error means to an app.** A verb that parses its input
/// answers a caller's mistake as invalid params, and that is the caller's to fix:
/// a 422 that says what was wrong. Any other error is the store's, and the same
/// call can be sent again.
fn mistaken(error: rmcp::model::ErrorData) -> Answer {
    if error.code == rmcp::model::ErrorCode::INVALID_PARAMS {
        Answer::Invalid(error.message.to_string())
    } else {
        unavailable(error)
    }
}

/// **Run one operation as the app.**
pub async fn run(op: Op, call: Call) -> Answer {
    // **Only an object names its arguments.** A list would fill an input's fields by their places,
    // and the grant would be judged over no argument.
    if !call.body.is_object() {
        return Answer::Invalid("the body of an app call is a JSON object".into());
    }
    match op {
        Op::Recall => recall(call).await,
        Op::Capture => capture(call).await,
        Op::AddEntity => add_entity(call).await,
        Op::PostMessage => post_message(call).await,
        Op::MailboxCounts => mailbox_counts(call).await,
    }
}

/// The most objects one app read returns when the call names no limit, and the most it may name.
const RECALL_DEFAULT_LIMIT: usize = 50;
const RECALL_MOST: usize = 200;
/// What an answer needs beside one card for its other keys and the count of blockers left out.
const ROOM_FOR_THE_ENVELOPE: usize = 1_000;

/// **`recall` for an app**: the verb's own question, prepared with no asker, so the
/// app reads what nobody owns and never a run, a usage record or a bot's own
/// thing. The grant is yes or no.
async fn recall(call: Call) -> Answer {
    let operation = Operation {
        name: "recall".into(),
        // A null argument counts too: a read takes no argument it does not list.
        args_sent: call
            .body
            .as_object()
            .into_iter()
            .flat_map(|body| body.keys().cloned())
            .collect(),
        ..Operation::default()
    };
    if let Err(answer) = call.permit(&operation) {
        return answer;
    }
    let args: crate::memory::recall::RecallArgs = match call.input() {
        Ok(args) => args,
        Err(answer) => return answer,
    };
    // **The one view an app may ask is `ready`**, on work: the shelf a program
    // that nudges a stopped line reads. Any other is refused naming it.
    if let Some(view) = &args.view
        && view.trim().trim_start_matches("view:") != "ready"
    {
        return Answer::Invalid(format!(
            "an app may ask the view `ready` only, not `{}`",
            view.trim()
        ));
    }
    let limit = args
        .limit
        .map_or(RECALL_DEFAULT_LIMIT, |limit| limit as usize)
        .clamp(1, RECALL_MOST);
    let backed = args.backing == Some(true);
    let handler = &call.handler;
    let refused = |error| match crate::memory::declined::memory_declined("recall", error) {
        Ok(refused) => refusal(&refused),
        Err(error) => mistaken(error),
    };
    let now = handler.moment(None);
    // **A kind or a key filter that does not read is a mistake in the input**, like an argument of
    // the wrong type, and no refusal of the question.
    let kind = args.kind.as_deref();
    let kind = kind.map_or(Ok(()), |kind| now.kind_asked(kind).map(drop));
    let filters = args.fields.as_deref().unwrap_or_default();
    let read = kind.and_then(|()| crate::memory::recall::key_filters(filters).map(drop));
    if let Err(MemoryError::InvalidQuery(words)) = read {
        return Answer::Invalid(words);
    }
    let query = match args.question(&now, handler.clock().today_in(&now.frame())) {
        Ok(query) => query,
        Err(error) => return refused(error),
    };
    let mut view = match jojobot_query_api::RecalledView::of(&now, &query, backed, limit) {
        Ok(view) => view,
        Err(MemoryError::InvalidQuery(words)) => return Answer::Invalid(words),
        // **A handle the app cannot read is as good as a handle nothing wears**, and is refused
        // so, naming no near handle: that would name things the app may not read.
        Err(MemoryError::UnknownEntity { attempted, .. }) => {
            return Answer::Refused(json!({ "refused": { "unknown_entity": attempted } }));
        }
        Err(declined @ MemoryError::Declined(_)) => return refused(declined),
        Err(other) => return unavailable(other),
    };
    // **A card that is blocked says so and what stops it**, by the words the verb uses.
    for (served, blockers) in view.objects.iter_mut().zip(view.blockers) {
        if let Some(blockers) = blockers {
            let beside = crate::answer::served_len(served) + ROOM_FOR_THE_ENVELOPE;
            let room = jojobot_domain::text::ANSWER_CEILING.saturating_sub(beside);
            crate::memory::ready::render(served, &blockers, room);
        }
    }
    let mut body = json!({ "objects": view.objects, "left_out": view.left_out });
    if let Some(marker) = crate::memory::left_out::ready_left_out(view.ready_left_out, None) {
        body["ready_left_out"] = marker;
    }
    Answer::Done(body)
}

async fn capture(call: Call) -> Answer {
    let args_sent = call.args_sent();
    let args: crate::memory::capture::CaptureArgs = match call.input() {
        Ok(args) => args,
        Err(answer) => return answer,
    };
    let handler = &call.handler;
    // **The kind the store holds now**, never the spelling the caller used.
    let subject = EntityId::person(&args.subject);
    let kind = handler.kind_now(&subject).await;
    let operation = Operation {
        name: "capture".into(),
        args_sent,
        kind,
        keys: args.sets.iter().flatten().map(|(k, _)| k.clone()).collect(),
        to_operator: false,
        recipient: None,
        // **Read for a kind that binds an app only**: the status keys are that app's.
        // A thing that is not there binds nobody, so a status write is refused.
        bound_app: handler.reads.fields(&subject).ok().and_then(|held| {
            let ways = jojobot_domain::memory::kinds::shipped(kind?.as_token())?.ways?;
            held.get(ways.bound_by?).cloned()
        }),
    };
    if let Err(answer) = call.permit(&operation) {
        return answer;
    }
    let day = handler.instance_today().await;
    let actor = call.actor();
    let said = Box::pin(handler.said_by(call.attribution(&actor), args, day)).await;
    match Halt::split(said) {
        Ok(Ok(said)) => Answer::Done(json!({
            "address": said[0].address().to_string(),
            "subject": said[0].subject.to_string(),
            "recorded_at": said[0].recorded_at.to_string(),
        })),
        Ok(Err(refused)) => refusal(&refused),
        Err(e) => mistaken(e),
    }
}

async fn add_entity(call: Call) -> Answer {
    let args_sent = call.args_sent();
    let args: crate::memory::add_entity::AddEntityArgs = match call.input() {
        Ok(args) => args,
        Err(answer) => return answer,
    };
    let kind = jojobot_domain::memory::EntityKind::from_token(args.kind.trim());
    let operation = Operation {
        name: "add_entity".into(),
        args_sent,
        kind,
        // **The keys a creation sets are judged as a capture's are**: the write
        // function runs no licence check for an app.
        keys: args.sets.iter().flatten().map(|(k, _)| k.clone()).collect(),
        to_operator: false,
        recipient: None,
        bound_app: None,
    };
    if let Err(answer) = call.permit(&operation) {
        return answer;
    }
    let day = call.handler.instance_today().await;
    let actor = call.actor();
    let made = call
        .handler
        .made_by(call.attribution(&actor), args, day, None)
        .await;
    match Halt::split(made) {
        Ok(Ok(made)) => Answer::Done(json!({
            "handle": made.entity.id.to_string(),
            "first_claim": made.fact.map(|fact| fact.address().to_string()),
        })),
        Ok(Err(refused)) => refusal(&refused),
        Err(e) => mistaken(e),
    }
}

async fn post_message(call: Call) -> Answer {
    let args_sent = call.args_sent();
    let args: crate::mailboxes::post_message::write::MessageWrite = match call.input() {
        Ok(args) => args,
        Err(answer) => return answer,
    };
    let handler = &call.handler;
    let recipient = match Halt::split(handler.message_recipient(&args)) {
        Ok(Ok(recipient)) => recipient,
        Ok(Err(refused)) => return refusal(&refused),
        Err(e) => return mistaken(e),
    };
    let operation = Operation {
        name: "post_message".into(),
        args_sent,
        kind: None,
        keys: Vec::new(),
        to_operator: recipient.is_the_operator(),
        recipient: Some(recipient.addressee.clone()),
        bound_app: None,
    };
    if let Err(answer) = call.permit(&operation) {
        return answer;
    }
    match Halt::split(
        handler
            .post_message_write(&call.actor(), args, &recipient, None)
            .await,
    ) {
        Ok(Ok(posting)) => Answer::Done(json!({
            "id": posting.posted.id.0,
            "mailbox": jojobot_domain::mailbox::box_name(&posting.posted.to),
            "sent_at": posting.posted.sent_at.to_string(),
        })),
        Ok(Err(refused)) => refusal(&refused),
        Err(e) => mistaken(e),
    }
}

/// **`mailbox_counts`: what is waiting in each bot's box, read and nothing moved.**
/// Counts and age read the State's envelope index without rendering messages.
/// A person's box is not listed. It reads current state (rule 724).
///
/// Each row says whose box it is, how many messages wait in `new`, when the
/// oldest of them was sent (null for an empty `new`) and how many cards could
/// not be read, the number `read_mailbox` with `counts_only` reports as
/// `quarantined`. No id, subject, sender or body (rules 91, 139).
async fn mailbox_counts(call: Call) -> Answer {
    let operation = Operation {
        name: "mailbox_counts".into(),
        args_sent: call.args_sent(),
        ..Operation::default()
    };
    if let Err(answer) = call.permit(&operation) {
        return answer;
    }
    let rows = call.handler.reads.mail(|post| {
        let row = |owner| {
            let held = post.count(owner);
            let row = json!({
                "bot": held.owner.to_string(),
                "new": held.counts.new,
                "quarantined": held.quarantined.len(),
                "oldest_new_sent_at": post.oldest_new(owner).map(|at| at.to_string()),
            });
            (held.owner.to_string(), row)
        };
        let mut rows: Vec<_> = post.owners().into_iter().map(row).collect();
        rows.retain(|(bot, _)| bot.starts_with("bot:"));
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows.into_iter().map(|(_, row)| row).collect::<Vec<_>>()
    });
    Answer::Done(json!({ "boxes": rows }))
}

/// **Record one deploy event under the thread the app's grant names.**
pub async fn record_deploy_event(
    handler: &Jojobot,
    app: &AppPrincipal,
    event: DeployEvent,
) -> Answer {
    let write = match authorize(app, &event) {
        Ok(write) => write,
        Err(refused) => return Answer::from(refused),
    };
    let received_at = handler.clock().now().to_string();
    // **The day is the instance's own**, read through the frame the operator's pages
    // read, so an event taken in late evening there is not dated the next UTC day.
    let today = handler.instance_today().await;
    let event = write.into_event(RECORD_DEPLOY_EVENT, received_at, today);
    let writes = handler.writes.clone();
    // The job is what holds the claim to the room one answer has (rule 684).
    let job = handler.capture_job(&Actor::App(app.id.clone()));
    let done = in_time(async move {
        jojobot_domain::log::claims::job::within(job, writes.record_app_event(event)).await
    })
    .await;
    let down = |words: &str| Answer::Unavailable(words.to_string());
    let store_down = || down("the store could not be reached; send the same call again");
    let blocked = |words: &str| Answer::Refused(json!({ "error": words }));
    match done.and_then(|done| done) {
        Ok(AppOutcome::Landed(landed)) => match *landed {
            Guarded::Written((entity, fact)) => {
                tracing::info!(app = %app.id, outcome = "recorded", "app write landed");
                Answer::Created(json!({
                    "handle": entity.id.to_string(),
                    "address": fact.address().to_string(),
                    "repeat": false,
                }))
            }
            Guarded::Blocked { .. } => {
                tracing::warn!(app = %app.id, outcome = "blocked", "app write blocked by the guard");
                blocked("the write was blocked and nothing was written")
            }
        },
        Ok(AppOutcome::Repeat(landed)) => match serde_json::from_str::<AppReceipt>(&landed) {
            Ok(receipt) => {
                tracing::info!(app = %app.id, outcome = "repeat", "app write repeated");
                Answer::Done(json!({
                    "handle": receipt.handle,
                    "address": receipt.address,
                    "repeat": true,
                }))
            }
            Err(_) => store_down(),
        },
        Ok(AppOutcome::Conflict) => {
            tracing::info!(app = %app.id, outcome = "conflict", "app attempt reused");
            blocked("this attempt_id already recorded an event with a different body")
        }
        Err(MemoryError::Conflict) => {
            down("another write landed at the same moment; send the same call again")
        }
        Err(MemoryError::Store(_)) => store_down(),
        // The event may be saved, so the text must not say that it is not. The
        // attempt id makes a second send safe.
        Err(MemoryError::Indeterminate) => {
            tracing::warn!(app = %app.id, outcome = "unknown", "app write outcome unknown");
            down("the outcome of the save is unknown; send the same call again")
        }
        Err(other) => {
            tracing::warn!(app = %app.id, error = %other, "app write refused by the store");
            Answer::Invalid(other.to_string())
        }
    }
}

impl Jojobot {
    /// **The day of the instance's own zone**, which the stored day of a claim is
    /// filed under, so a write taken late in the evening is not dated the next
    /// UTC day.
    async fn instance_today(&self) -> jiff::civil::Date {
        let frame = crate::orientation::instance_zone::unzoned_frame(&self.reads);
        self.clock().today_in(&frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::json_of;
    use crate::mailboxes::testing::{counts, mailbox_handler, owning, send};
    use rmcp::model::ErrorData;

    /// App and bot counts leave mail new; one metadata read supplies counts and age.
    /// The next delivery still carries the complete body as fresh mail.
    #[tokio::test]
    async fn counting_takes_no_delivery_and_leaves_nothing_owed() {
        let handler = mailbox_handler();
        let reader = owning(&handler, "gamma").await;
        let sent = send(&handler, "gamma", "epsilon", "the shipment landed").await;
        let spec = serde_json::from_value(serde_json::json!({
            "name": "alpha", "operations": [{"operation": "mailbox_counts"}]
        }))
        .unwrap();
        let app = AppPrincipal::from_spec(&spec, &"a".repeat(64)).unwrap();
        let answer = mailbox_counts(Call {
            handler: handler.clone(),
            app,
            stamp: AppStamp {
                app: "alpha".into(),
                grant: "mailbox_counts".into(),
                received_at: "2026-09-01T00:00:00Z".into(),
            },
            body: serde_json::json!({}),
        })
        .await;
        let Answer::Done(answer) = answer else {
            panic!("counts were not served: {answer:?}");
        };
        let rows = answer["boxes"].as_array().unwrap();
        let row = rows.iter().find(|row| row["bot"] == "bot:gamma").unwrap();
        assert_eq!(row["new"], 1);
        assert_eq!(row["oldest_new_sent_at"], sent["sent_at"]);
        let counted = counts(&handler, "gamma").await;
        assert_eq!(counted["mailbox"], "gamma");
        assert_eq!(counted["counts"]["new"], row["new"]);
        assert_eq!(counted["counts"]["read"], 0);
        assert_eq!(counted["counts"]["total"], 1);
        assert_eq!(counted["delivered"], false);
        assert!(counted["messages"].is_null() && counted["leftovers"].is_null());
        let delivery = json_of(
            &handler
                .call("read_mailbox", serde_json::json!({"sid": reader}))
                .await
                .unwrap(),
        );
        assert_eq!(delivery["count"], 1);
        assert_eq!(delivery["messages"][0]["seen_before"], false);
        assert_eq!(delivery["messages"][0]["body"], "the shipment landed");
    }

    /// **A verb's protocol error is the caller's only when it says invalid params.**
    /// Both halves in one read: invalid params is a 422 with the message, and any
    /// other error is the store's and can be sent again.
    #[test]
    fn a_protocol_error_is_the_callers_only_when_it_is_invalid_params() {
        match mistaken(ErrorData::invalid_params("date must be YYYY-MM-DD", None)) {
            Answer::Invalid(why) => assert!(why.contains("YYYY-MM-DD"), "{why}"),
            other => panic!("a caller's mistake was answered {other:?}"),
        }
        match mistaken(ErrorData::internal_error("the store is down", None)) {
            Answer::Unavailable(_) => {}
            other => panic!("a store failure was answered {other:?}"),
        }
    }

    /// The shipped world, and a handler over it.
    fn world() -> (crate::harness::Served, Jojobot) {
        let served = crate::harness::Served::of(crate::harness::served(&crate::provisions()));
        let handler = crate::harness::handler_on(&served);
        (served, handler)
    }

    async fn recalled(handler: &Jojobot, body: serde_json::Value) -> serde_json::Value {
        let spec = serde_json::from_value(serde_json::json!({
            "name": "alpha", "operations": [{"operation": "recall"}]
        }))
        .unwrap();
        let app = AppPrincipal::from_spec(&spec, &"a".repeat(64)).unwrap();
        let call = Call {
            handler: handler.clone(),
            app,
            stamp: AppStamp {
                app: "alpha".into(),
                grant: "recall".into(),
                received_at: "2026-09-01T00:00:00Z".into(),
            },
            body,
        };
        let Answer::Done(answer) = run(Op::Recall, call).await else {
            panic!("the recall was not served");
        };
        answer
    }

    async fn work(handler: &Jojobot, slug: &str, sets: serde_json::Value) {
        let added = handler
            .call(
                "add_entity",
                serde_json::json!({"kind": "work", "handle": slug, "name": slug,
                    "source": "test", "sets": sets,
                    "sid": crate::harness::writing_as(handler)}),
            )
            .await
            .expect("add_entity");
        assert_ne!(json_of(&added)["status"], "blocked", "{}", json_of(&added));
    }

    /// **An app's recall leaves out the keys jojobot keeps for itself**, unless the call names
    /// one.
    #[tokio::test]
    async fn an_apps_recall_leaves_out_the_keys_jojobot_keeps_for_itself() {
        let (world, handler) = world();
        work(&handler, "sigma", serde_json::json!({"status": "next"})).await;
        world.fields_past_the_guard(
            "work:sigma",
            &[
                ("defragged_at", "2026-09-01"),
                ("release_notes_told", "rho"),
            ],
        );
        let all = recalled(&handler, serde_json::json!({"subject": "work:sigma"})).await;
        let fields = &all["objects"][0]["fields"];
        assert_eq!(fields["status"], "next", "{all}");
        assert!(fields.get("defragged_at").is_none(), "{all}");
        assert!(fields.get("release_notes_told").is_none(), "{all}");
        let named = recalled(
            &handler,
            serde_json::json!({"subject": "work:sigma", "keys": ["defragged_at"]}),
        )
        .await;
        assert_eq!(
            named["objects"][0]["fields"]["defragged_at"], "2026-09-01",
            "{named}"
        );
    }

    /// **The blockers of a blocked card take only the room the rest of the card leaves.**
    #[tokio::test]
    async fn an_apps_blocked_card_stays_under_the_answer_ceiling() {
        let (world, handler) = world();
        let mut waits = Vec::new();
        for slug in ["milhouse-kite", "otto-bus", "nelson-laugh", "lenny-ladder"] {
            work(&handler, slug, serde_json::json!({"status": "next"})).await;
            waits.push(format!("work:{slug}"));
        }
        work(
            &handler,
            "phi",
            serde_json::json!({"status": "next", "depends_on": waits.join(", ")}),
        )
        .await;
        let room = jojobot_domain::text::ANSWER_CEILING - 900;
        world.fields_past_the_guard("work:phi", &[("notes", &"n".repeat(room))]);
        let answer = recalled(
            &handler,
            serde_json::json!({"view": "ready", "subject": "work:phi"}),
        )
        .await;
        let card = &answer["objects"][0];
        assert_eq!(card["ready"], false, "{card}");
        let shown = card["blocked_by"].as_array().expect("blockers").len();
        let left_out = card["blocked_by_left_out"]["count"].as_u64().unwrap_or(0) as usize;
        assert_eq!(shown + left_out, 4, "{card}");
        assert!(shown < 4, "{card}");
        assert!(
            crate::answer::served_len(&answer) <= jojobot_domain::text::ANSWER_CEILING,
            "{}",
            crate::answer::served_len(&answer)
        );
    }

    /// **An app's event is held to the room one answer has**, as every claim is (rule 684). The
    /// grant says how many keys an app may send, so short values alone can pass that room. A
    /// refused event writes nothing and leaves its attempt id free.
    #[tokio::test]
    async fn an_app_event_too_large_to_read_back_is_refused() {
        let (_world, handler) = world();
        let added = handler
            .call(
                "add_entity",
                serde_json::json!({"kind": "thread", "handle": "deploys-alpha",
                    "name": "deploys-alpha", "source": "test",
                    "sid": crate::harness::writing_as(&handler)}),
            )
            .await
            .expect("add_entity");
        assert_ne!(json_of(&added)["status"], "blocked", "{}", json_of(&added));
        let keys: Vec<String> = (0..300).map(|n| format!("unit_{n}")).collect();
        let spec = serde_json::from_value(serde_json::json!({
            "name": "alpha", "operation": "record_deploy_event",
            "thread": "thread:deploys-alpha", "kind": "event", "keys": keys
        }))
        .unwrap();
        let app = AppPrincipal::from_spec(&spec, &"a".repeat(64)).unwrap();
        let event = |keys: &[String]| DeployEvent {
            attempt_id: "run-1".into(),
            fields: keys
                .iter()
                .map(|key| (key.clone(), "a".repeat(64)))
                .collect(),
        };

        let large = record_deploy_event(&handler, &app, event(&keys)).await;
        assert!(
            matches!(large, Answer::Invalid(_) | Answer::Refused(_)),
            "the caller is not told to send less: {large:?}"
        );
        let small = record_deploy_event(&handler, &app, event(&keys[..2])).await;
        assert!(matches!(small, Answer::Created(_)), "{small:?}");
    }
}
