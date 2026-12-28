//! **The unstable tier's registry: the operations an app can call, as itself.**
//!
//! An app does not speak the tool protocol bots use (rule 732). It calls an
//! operation by name with JSON, and the route serves whatever the registry
//! holds: one [`Entry`] for each operation, with no handler written per
//! operation on the route. An entry decodes its typed input, asks
//! [`jojobot_domain::app::operations::permit`] whether the app's grant covers
//! the call, runs the write function the tool handler also runs, with
//! [`Actor::App`] as the actor, and answers a typed view of what the function
//! returned. A refusal comes back as the verb gave it, with its status.
//!
//! An operation not extracted yet is absent from the registry and is never
//! written by hand (rule 676).

use crate::memory::Halt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use jojobot_domain::actor::{Actor, Attribution};
use jojobot_domain::app::operations::{Operation, permit};
use jojobot_domain::app::{AppError, AppPrincipal, AppStamp};
use jojobot_domain::memory::{EntityId, MemoryError};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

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

/// **How an operation answered**, which the route maps to a status.
#[derive(Debug)]
pub enum Answer {
    /// The call ran and this is the typed view of its result.
    Done(Value),
    /// The grant does not cover the call. Nothing was written.
    Outside(String),
    /// The input is not the shape the operation takes.
    Invalid(String),
    /// The verb refused the call, in its own words. Nothing was written.
    Refused(Value),
    /// The store could not take the call. The same call can be sent again.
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
    Answer::Refused(for_an_app(result.core()))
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

fn done(view: &impl Serialize) -> Answer {
    match serde_json::to_value(view) {
        Ok(view) => Answer::Done(view),
        Err(e) => unavailable(e),
    }
}

/// What an operation's function answers.
pub type Running = Pin<Box<dyn Future<Output = Answer> + Send>>;

/// **One operation: its name and the function that runs it.**
#[derive(Clone)]
pub struct Entry {
    name: String,
    run: Arc<dyn Fn(Call) -> Running + Send + Sync>,
}

impl Entry {
    /// An operation of this name, run by `run`.
    pub fn new<F, Fut>(name: &str, run: F) -> Self
    where
        F: Fn(Call) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Answer> + Send + 'static,
    {
        Entry {
            name: name.to_string(),
            run: Arc::new(move |call| Box::pin(run(call))),
        }
    }

    /// The operation's name, which is its path under `/app/unstable/`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Run the operation.
    pub fn run(&self, call: Call) -> Running {
        (self.run)(call)
    }
}

/// **Every operation the route serves.**
#[derive(Clone, Default)]
pub struct Registry {
    entries: Vec<Entry>,
}

impl Registry {
    /// The operations extracted so far: the four writes and the one read.
    pub fn shipped() -> Self {
        Registry::default()
            .with(Entry::new("recall", recall))
            .with(Entry::new("capture", capture))
            .with(Entry::new("add_entity", add_entity))
            .with(Entry::new("post_message", post_message))
            .with(Entry::new("mailbox_counts", mailbox_counts))
            .with(Entry::new("set_charter", set_charter))
    }

    /// This registry and one more entry. An entry of the same name replaces the
    /// one held.
    pub fn with(mut self, entry: Entry) -> Self {
        self.entries.retain(|held| held.name != entry.name);
        self.entries.push(entry);
        self
    }

    /// The entry of this name.
    pub fn get(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.name == name)
    }

    /// The names the registry serves.
    pub fn names(&self) -> Vec<&str> {
        self.entries.iter().map(|e| e.name.as_str()).collect()
    }
}

/// **What `capture` served.**
#[derive(Debug, Serialize)]
pub struct CapturedView {
    /// The claim's address.
    pub address: String,
    /// The handle the claim is on.
    pub subject: String,
    /// The day the claim is filed under.
    pub recorded_at: String,
}

/// **What `add_entity` served.**
#[derive(Debug, Serialize)]
pub struct AddedView {
    /// The handle of the new thing.
    pub handle: String,
    /// The address of the claim made with it, when one was.
    pub first_claim: Option<String>,
}

/// **What `post_message` served.**
#[derive(Debug, Serialize)]
pub struct PostedView {
    /// The message's id.
    pub id: String,
    /// The box it is in.
    pub mailbox: String,
    /// When it was sent.
    pub sent_at: String,
}

/// **What `recall` takes from an app**: a subject, a kind, a `where`, key filters,
/// the keys to keep, a page size, `backing` (which claim holds each value, and
/// when it was written) and the view `ready` on work. Another view, a walk, a
/// window of days, a charter or a run is not one of them, and a call that sends
/// one is refused naming it.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RecallInput {
    #[serde(default, rename = "subject")]
    _subject: Option<String>,
    #[serde(default, rename = "kind")]
    _kind: Option<String>,
    #[serde(default, rename = "where")]
    _expression: Option<String>,
    #[serde(default, rename = "fields")]
    _fields: Option<Value>,
    #[serde(default, rename = "keys")]
    _keys: Option<Vec<String>>,
    #[serde(default, rename = "limit")]
    _limit: Option<u32>,
    #[serde(default, rename = "view")]
    _view: Option<String>,
    #[serde(default, rename = "backing")]
    _backing: Option<bool>,
}

/// The most objects one app read returns when the call names no limit, and the most it may name.
const RECALL_DEFAULT_LIMIT: usize = 50;
const RECALL_MOST: usize = 200;

/// **`recall` for an app**: the verb's own question, prepared with no asker, so the
/// app reads what nobody owns and never a run, a usage record or a bot's own
/// thing. The grant is yes or no.
async fn recall(call: Call) -> Answer {
    let operation = Operation {
        name: "recall".into(),
        args_sent: call.args_sent(),
        ..Operation::default()
    };
    if let Err(answer) = call.permit(&operation) {
        return answer;
    }
    if let Err(answer) = call.input::<RecallInput>() {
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
    let now = match handler.moment(None) {
        Ok(now) => now,
        Err(error) => return unavailable(error),
    };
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
            return Answer::Refused(serde_json::json!({ "unknown_entity": attempted }));
        }
        Err(declined @ MemoryError::Declined(_)) => return refused(declined),
        Err(other) => return unavailable(other),
    };
    // **A card that is blocked says so and what stops it**, by the words the verb uses.
    for (served, blockers) in view.objects.iter_mut().zip(view.blockers) {
        if let Some(blockers) = blockers {
            crate::memory::ready::render(served, &blockers, crate::memory::ready::BLOCKED_BY_ROOM);
        }
    }
    let mut body = serde_json::json!({ "objects": view.objects, "left_out": view.left_out });
    if let Some(marker) = crate::memory::left_out::ready_left_out(view.ready_left_out, None) {
        body["ready_left_out"] = marker;
    }
    if !view.unreadable.is_empty() {
        body["unreadable"] = crate::memory::recall::unreadable_things_json(&view.unreadable);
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
    let kind = match handler.kind_now(&subject).await {
        Ok(kind) => kind,
        Err(e) => return unavailable(e),
    };
    let operation = Operation {
        name: "capture".into(),
        args_sent,
        kind,
        keys: args.sets.iter().flatten().map(|(k, _)| k.clone()).collect(),
        to_operator: false,
        recipient: None,
        // **Read for a request only**: the status keys are the bound app's.
        // A read that fails binds nobody, so a status write is refused.
        bound_app: handler.reads.fields(&subject).ok().and_then(|held| {
            held.get(jojobot_domain::memory::bot_request::BOUND_APP)
                .cloned()
        }),
    };
    if let Err(answer) = call.permit(&operation) {
        return answer;
    }
    let day = handler.instance_today().await;
    let actor = call.actor();
    let said = Box::pin(handler.said_by(call.attribution(&actor), args, day)).await;
    match Halt::split(said) {
        Ok(Ok(said)) => done(&CapturedView {
            address: said[0].address().to_string(),
            subject: said[0].subject.to_string(),
            recorded_at: said[0].recorded_at.to_string(),
        }),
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
        Ok(Ok(made)) => done(&AddedView {
            handle: made.entity.id.to_string(),
            first_claim: made.fact.map(|fact| fact.address().to_string()),
        }),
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
    let recipient = match Halt::split(handler.message_recipient(&args).await) {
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
        Ok(Ok(posting)) => done(&PostedView {
            id: posting.posted.id.0.clone(),
            mailbox: jojobot_domain::mailbox::box_name(&posting.posted.to),
            sent_at: posting.posted.sent_at.to_string(),
        }),
        Ok(Err(refused)) => refusal(&refused),
        Err(e) => mistaken(e),
    }
}

/// **One bot's box as `mailbox_counts` serves it**: whose box, how many messages
/// wait in `new`, and when the oldest of them was sent. No id, subject, sender or
/// body, so counts and an age are the whole exposure (rules 91, 139).
#[derive(Debug, Serialize)]
pub struct BoxWaiting {
    /// The bot the box belongs to.
    pub bot: String,
    /// How many messages wait in `new`.
    pub new: usize,
    /// How many cards of the box could not be read as messages, the number
    /// `read_mailbox` with `counts_only` reports beside the counts.
    pub quarantined: usize,
    /// When the oldest of them was sent, or null for an empty `new`.
    pub oldest_new_sent_at: Option<String>,
}

/// **What `mailbox_counts` served**: the rows under a named key, so the answer can
/// gain a key without breaking a caller.
#[derive(Debug, Serialize)]
pub struct BoxesWaiting {
    /// One row for each bot's box, by bot.
    pub boxes: Vec<BoxWaiting>,
}

/// **`mailbox_counts`: what is waiting in each bot's box, read and nothing moved.**
/// Counts and age read the State's envelope index without rendering messages.
/// A person's box is not listed. It reads current state (rule 724).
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
            BoxWaiting {
                bot: held.owner.to_string(),
                new: held.counts.new,
                quarantined: held.quarantined.len(),
                oldest_new_sent_at: post.oldest_new(owner).map(|at| at.to_string()),
            }
        };
        let theirs = post.owners().into_iter().map(row);
        theirs
            .filter(|row| row.bot.starts_with("bot:"))
            .collect::<Vec<_>>()
    });
    let mut rows = match rows {
        Ok(rows) => rows,
        Err(e) => return unavailable(e),
    };
    rows.sort_by(|a, b| a.bot.cmp(&b.bot));
    done(&BoxesWaiting { boxes: rows })
}

/// **`set_charter` is in the registry and no app can be granted it**: a charter
/// belongs to a bot. The check refuses every call, and the write function would
/// refuse an app after it.
async fn set_charter(call: Call) -> Answer {
    let operation = Operation {
        name: "set_charter".into(),
        args_sent: call.args_sent(),
        ..Operation::default()
    };
    match call.permit(&operation) {
        Err(answer) => answer,
        Ok(()) => Answer::Outside("an app may not write a charter".into()),
    }
}

impl Jojobot {
    /// **The day of the instance's own zone**, which the stored day of a claim is
    /// filed under, so a write taken late in the evening is not dated the next
    /// UTC day.
    async fn instance_today(&self) -> jiff::civil::Date {
        let frame = crate::orientation::instance_zone::unzoned_frame(&self.reads).await;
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
}
