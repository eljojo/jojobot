//! Request ids at the dispatch. See [`jojobot_domain::request`].
//!
//! **One lookup, ahead of everything a verb does.** A call that carries a
//! `request_id` is authenticated, and the id is looked up before the verb runs,
//! before its beat, its teaching and its served accounting. A spent id returns
//! the stored receipt and runs none of them.
//!
//! **A call that wrote nothing spends no id.** The id is spent by the commit that
//! stores the write, in that commit's own transaction. A refusal, a block or a
//! no-op stores nothing, so sending it again runs it again.

use std::collections::HashMap;
use std::sync::Arc;

use jojobot_domain::memory::EntityId;
use jojobot_domain::request::events::Commit;
use jojobot_domain::request::{Request, RequestId, Scope, digest_of};
use rmcp::model::{CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock};
use serde_json::{Map, Value};

use crate::Jojobot;
use crate::answer::WayForward;
use crate::caller::handle_declined;

/// The argument that carries the id.
pub(crate) const ARGUMENT: &str = "request_id";

/// What the dispatch does with a call, once it has looked at its id.
pub(crate) enum Begun {
    /// The call carries no id, and runs as it always did.
    Absent,
    /// The call is refused before it runs, and the answer says why.
    Refused(crate::Answer),
    /// The id is spent: this is the stored receipt, marked as a repeat.
    Repeat(CallToolResult),
    /// The id is new: the verb runs inside this scope. **The flight is held
    /// until the call has left the verb**, so a resend waits for it.
    Fresh(Arc<Scope>, Flight),
}

/// **The calls that carry one request id, one inside the verb at a time.**
///
/// The store spends an id in the commit that stores the write, and the image
/// the reads answer from takes the write in after the commit. A resend that
/// looked the id up between the two was answered from the ledger with an
/// address no read could find yet. Every call that carries an id now takes the
/// flight of that id first and keeps it until it has left the verb, so a resend
/// looks the id up only after the first call has installed its change, and
/// answers with the receipt the first call stored. A call that wrote nothing
/// spends no id, and the resend then runs the write itself.
///
/// This is the one place a request id is looked up (`begin_request`), so it holds
/// for every verb that takes an id, and for a verb added later.
#[derive(Default, Debug)]
pub(crate) struct Flights {
    held: std::sync::Mutex<HashMap<FlightKey, Arc<tokio::sync::Mutex<()>>>>,
}

/// The bot and the id a call carries.
type FlightKey = (EntityId, String);

/// **How long a call waits for the turn of its id.** A call that holds a turn
/// while it waits on a stuck store would otherwise hold every resend of its id
/// for the life of the process. A resend that waits this long is refused with
/// `retry` and writes nothing.
///
/// Short in this crate's own unit cases, so the case that holds it need not wait.
pub(crate) const FLIGHT_WAIT: std::time::Duration = if cfg!(test) {
    std::time::Duration::from_millis(500)
} else {
    PRODUCTION_FLIGHT_WAIT
};

/// **The wait a running server uses**, a named value so a case can pin it: the
/// unit cases run on the short one above and prove only that a bound exists.
pub(crate) const PRODUCTION_FLIGHT_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// The turn of an id was still held when [`FLIGHT_WAIT`] ran out.
#[derive(Debug)]
pub(crate) struct FlightBusy;

/// One call's turn inside the verb for its request id.
pub(crate) struct Flight {
    flights: Arc<Flights>,
    key: FlightKey,
    turn: Arc<tokio::sync::Mutex<()>>,
    guard: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl Flights {
    /// Wait for the turn of `id` for `bot`, and take it. **The wait is bounded**
    /// by [`FLIGHT_WAIT`]: past it the call gets [`FlightBusy`] and holds nothing.
    pub(crate) async fn enter(
        self: &Arc<Self>,
        bot: &EntityId,
        id: &RequestId,
    ) -> Result<Flight, FlightBusy> {
        let key = (bot.clone(), id.as_str().to_string());
        let turn = self
            .held
            .lock()
            .expect("the flights are not poisoned")
            .entry(key.clone())
            .or_default()
            .clone();
        // **The flight exists while the call waits**, so a call cut off before it
        // has the turn still runs the flight's drop, which clears the entry the
        // call that held the turn left for it.
        let mut flight = Flight {
            flights: self.clone(),
            key,
            turn: turn.clone(),
            guard: None,
        };
        match tokio::time::timeout(FLIGHT_WAIT, turn.lock_owned()).await {
            Ok(guard) => {
                flight.guard = Some(guard);
                Ok(flight)
            }
            // Dropping the flight clears the entry the holder left for it.
            Err(_) => Err(FlightBusy),
        }
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        // The turn goes first, so the count below is the map's and ours and
        // whoever waits.
        self.guard.take();
        let mut held = self
            .flights
            .held
            .lock()
            .expect("the flights are not poisoned");
        if Arc::strong_count(&self.turn) == 2 {
            held.remove(&self.key);
        }
    }
}

impl Jojobot {
    /// **Look at the id of a call, and decide what the dispatch does.**
    pub(crate) async fn begin_request(
        &self,
        call: &CallToolRequestParams,
        context: &crate::caller::CallContext,
    ) -> Begun {
        let Some(arguments) = call.arguments.as_ref() else {
            return Begun::Absent;
        };
        let Some(raw) = arguments.get(ARGUMENT).and_then(Value::as_str) else {
            return Begun::Absent;
        };
        let verb = call.name.as_ref();
        let id = match RequestId::parse(raw) {
            Ok(id) => id,
            Err(refused) => {
                return Begun::Refused(handle_declined(
                    verb,
                    format!(
                        "{refused}. Send a request_id of one to {} bytes with no control \
                         character and no space at either end, or leave it off. Nothing was \
                         written.",
                        jojobot_domain::request::MAX_ID_BYTES
                    ),
                ));
            }
        };
        let caller = match context.resolved.clone() {
            Ok(Some(caller)) => caller,
            Ok(None) => {
                return Begun::Refused(handle_declined(
                    verb,
                    "A request_id needs a session: boot with start_here and send the sid it \
                     returns, or send the call without request_id. Nothing was written.",
                ));
            }
            Err(refused) => return Begun::Refused(refused),
        };
        let digest = digest_of(&canonical_arguments(arguments));
        let unreadable = || {
            Begun::Refused(handle_declined(
                verb,
                WayForward::retry(
                    "The ledger of request ids could not be read, so nothing was written. Send \
                     the same call again.",
                ),
            ))
        };
        // **Taken before the ledger is read**, so a resend waits for the first call
        // to leave the verb and then finds its receipt.
        let Ok(flight) = self.registry.flights().enter(&caller.bot, &id).await else {
            return Begun::Refused(handle_declined(
                verb,
                WayForward::retry(
                    "Another call with this request_id is still running, so nothing was \
                     written by this one. Send the same call again.",
                ),
            ));
        };
        match self.writes.spent(&caller.bot, &id).await {
            Ok(Some(spent)) => return Begun::Repeat(replay(&spent, verb, &digest)),
            Ok(None) => {}
            Err(_) => return unreadable(),
        }
<<<<<<< aaac18b7bf
        // Only a compaction report keeps its answer at the boot door: a start's answer holds a
        // session key, and nothing stores that.
        if verb == "start_here" && arguments.get("compacted") != Some(&Value::Bool(true)) {
            return Begun::Absent;
||||||| edb7deb7bf
        // **A write that commits in parts may have written some of them under
        // this id.** The call that finishes it must be the call that began it: a
        // different verb or different arguments would finish a plan it does not
        // hold, so it is refused and the parts that stand are named.
        let written = match ledger.parts(&caller.bot, &id).await {
            Ok(written) => written,
            Err(_) => return unreadable(),
        };
        if let Some(first) = written.first()
            && (first.verb != verb || first.digest != digest)
        {
            return Begun::Refused(handle_declined(
                verb,
                format!(
                    "This request_id began a {} that wrote {} and did not finish, and this call \
                     is not the same call, so nothing was written. Send the first call again \
                     unchanged to finish it, or send this one under a new request_id.",
                    first.verb,
                    crate::answer::counted(written.len(), "part", "parts"),
                ),
            ));
        }
        if !written.is_empty() && !finishes_parts(verb, &written) {
            return Begun::Refused(unfinished_by_former_writer(verb));
        }
=======
        // **A write that commits in parts may have written some of them under
        // this id.** The call that finishes it must be the call that began it: a
        // different verb or different arguments would finish a plan it does not
        // hold, so it is refused and the parts that stand are named.
        let written = match ledger.parts(&caller.bot, &id).await {
            Ok(written) => written,
            Err(_) => return unreadable(),
        };
        // Asked first: parts nothing can finish are not finished by the first call either.
        if let Some(first) = written.first()
            && !finishes_parts(&first.verb, &written)
        {
            return Begun::Refused(unfinished_by_former_writer(verb));
        }
        if let Some(first) = written.first()
            && (first.verb != verb || first.digest != digest)
        {
            return Begun::Refused(handle_declined(
                verb,
                format!(
                    "This request_id began a {} that wrote {} and did not finish, and this call \
                     is not the same call, so nothing was written. Send the first call again \
                     unchanged to finish it, or send this one under a new request_id.",
                    first.verb,
                    crate::answer::counted(written.len(), "part", "parts"),
                ),
            ));
>>>>>>> 7fc296b069
        }
        let request = Request {
            bot: caller.bot,
            id,
            verb: verb.to_string(),
            digest,
        };
        Begun::Fresh(Scope::new(request), flight)
    }

    /// **After the verb has answered.** If the write spent the id, the answer is
    /// stored as the receipt of that id. If it did not, another call may have
    /// spent the id while this one ran, and then this one's answer is replaced by
    /// that call's receipt. Returns the replacement, when there is one.
    ///
    /// **This runs only when the verb answered.** A verb that ends in a protocol
    /// error returns from the dispatch before it, so a loser of a race between two
    /// calls under one id is not given the winner's receipt on that call. That is
    /// accepted and left alone on purpose: the loser is told to retry, and its
    /// resend under the same id finds the winner's row and answers as a repeat with
    /// the winner's receipt, so the caller ends with the truth one call later.
    /// Running this on the error path as well would need a dispatch test hook to
    /// prove, and the PM ruled against building one.
    pub(crate) async fn end_request(
        &self,
        scope: &Scope,
        answered: &CallToolResponse,
    ) -> Option<CallToolResult> {
        let request = scope.request();
        let Some(key) = scope.spent() else {
            let spent = self
                .writes
                .spent(&request.bot, &request.id)
                .await
                .ok()
                .flatten();
            return spent.map(|spent| replay(&spent, &request.verb, &request.digest));
        };
        let CallToolResponse::Complete(result) = answered else {
            return None;
        };
        // **The receipt holds no notice of what changed**: it is the answer to the write, replayed
        // to a caller whose held things did not move at that moment.
        let mut kept = result.clone();
        crate::held::without_notice(&mut kept);
        without_key(&mut kept);
        if let Ok(receipt) = serde_json::to_string(&kept)
            && let Err(error) = self.writes.keep_answer(key.clone(), receipt).await
        {
            tracing::error!(%error, "the receipt of a spent request id was not stored");
        }
        None
    }
}

/// **A stored receipt holds no session key.** The answer to a compaction report
/// hands the caller a key, and the receipt goes into the log and the snapshot.
fn without_key(result: &mut CallToolResult) {
    let Some(block) = result.content.first_mut() else {
        return;
    };
    let Some(text) = block.as_text() else {
        return;
    };
    let Ok(mut body) = serde_json::from_str::<Value>(&text.text) else {
        return;
    };
    if drop_key(&mut body) {
        *block = ContentBlock::text(body.to_string());
    }
}

/// Take the session key out of an answer's body. Says whether it held one.
fn drop_key(body: &mut Value) -> bool {
    body.get_mut("session")
        .and_then(Value::as_object_mut)
        .and_then(|session| session.remove("sid"))
        .is_some()
}

<<<<<<< aaac18b7bf
||||||| edb7deb7bf
/// The verbs that still write in parts, which the same call sent again finishes. A capture of many
/// claims is one of them by the name of its part.
const IN_PARTS: [&str; 4] = [
    "archive_entity",
    "post_message",
    "put_document",
    "set_charter",
];

fn finishes_parts(verb: &str, written: &[jojobot_domain::request::PartRow]) -> bool {
    IN_PARTS.contains(&verb) || written.iter().all(|row| row.part.starts_with("chunk-"))
}

/// **The answer to a call whose id holds parts a former build left.** What was written in parts is
/// one save now, so no later call finishes them.
fn unfinished_by_former_writer(verb: &str) -> crate::Answer {
    handle_declined(
        verb,
        WayForward::person(
            "This request_id holds a write the former writer began in parts and did not finish. \
             Read the thing back to see which parts landed, then send only what is missing under \
             a new request_id.",
        ),
    )
}

/// **The marks of an answer built by a call that skipped parts an earlier call
/// wrote.** The answer is marked as a repeat and names the parts that were
/// already written, so a caller reads that this call finished the write rather
/// than made it. No layer when no part was skipped.
pub(crate) fn resumed_layers() -> Vec<crate::answer::compose::Layer> {
    use crate::answer::compose::{Kind, Layer, Tier};
    let skipped = jojobot_domain::request::skipped();
    if skipped.is_empty() {
        return Vec::new();
    }
    vec![
        Layer::new("repeat", Kind::Core, Tier::High, "recall", true.into()),
        Layer::new(
            "parts_already_written",
            Kind::Core,
            Tier::High,
            "recall",
            skipped.into(),
        ),
        Layer::new(
            "repeat_note",
            Kind::Core,
            Tier::High,
            "recall",
            "This request id began a write that commits in parts and did not \
        finish. The parts named in `parts_already_written` were written by an earlier call and \
        were not written again; this call wrote the rest."
                .into(),
        ),
    ]
}

=======
/// The verbs that still write in parts, which the same call sent again finishes. A capture of many
/// claims is one of them by the name of its part. A put names its parts the same way and is one
/// save, so its parts are never finished.
const IN_PARTS: [&str; 2] = ["post_message", "set_charter"];

fn finishes_parts(verb: &str, written: &[jojobot_domain::request::PartRow]) -> bool {
    let chunks = written.iter().all(|row| row.part.starts_with("chunk-"));
    IN_PARTS.contains(&verb) || (verb != "put_document" && chunks)
}

/// **The answer to a call whose id holds parts a former build left.** What was written in parts is
/// one save now, so no later call finishes them.
fn unfinished_by_former_writer(verb: &str) -> crate::Answer {
    handle_declined(
        verb,
        WayForward::person(
            "This request_id holds a write the former writer began in parts and did not finish. \
             Read the thing back to see which parts landed, then send only what is missing under \
             a new request_id.",
        ),
    )
}

/// **The marks of an answer built by a call that skipped parts an earlier call
/// wrote.** The answer is marked as a repeat and names the parts that were
/// already written, so a caller reads that this call finished the write rather
/// than made it. No layer when no part was skipped.
pub(crate) fn resumed_layers() -> Vec<crate::answer::compose::Layer> {
    use crate::answer::compose::{Kind, Layer, Tier};
    let skipped = jojobot_domain::request::skipped();
    if skipped.is_empty() {
        return Vec::new();
    }
    vec![
        Layer::new("repeat", Kind::Core, Tier::High, "recall", true.into()),
        Layer::new(
            "parts_already_written",
            Kind::Core,
            Tier::High,
            "recall",
            skipped.into(),
        ),
        Layer::new(
            "repeat_note",
            Kind::Core,
            Tier::High,
            "recall",
            "This request id began a write that commits in parts and did not \
        finish. The parts named in `parts_already_written` were written by an earlier call and \
        were not written again; this call wrote the rest."
                .into(),
        ),
    ]
}

>>>>>>> 7fc296b069
/// **The arguments of a call as one text, the same for the same arguments**: keys
/// in order at every depth, and without `sid` and `request_id`, which differ
/// between two sends of one call.
fn canonical_arguments(arguments: &Map<String, Value>) -> String {
    let mut kept = Map::new();
    for (key, value) in arguments {
        if key != ARGUMENT && key != "sid" {
            kept.insert(key.clone(), value.clone());
        }
    }
    let mut out = String::new();
    write_canonical(&Value::Object(kept), &mut out);
    out
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (place, key) in keys.into_iter().enumerate() {
                if place > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                write_canonical(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (place, item) in items.iter().enumerate() {
                if place > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// **The stored receipt, marked as a repeat.** It writes nothing and says so.
///
/// When the receipt was not kept (the process stopped between the commit and the
/// store of the receipt), the answer says that the write landed and gives what
/// the write returned.
fn replay(stored: &Commit, verb: &str, digest: &str) -> CallToolResult {
    let kept = stored
        .receipt
        .as_deref()
        .and_then(|text| serde_json::from_str::<CallToolResult>(text).ok())
        .and_then(|result| {
            let body = result
                .content
                .first()
                .and_then(|block| block.as_text())
                .and_then(|text| serde_json::from_str::<Value>(&text.text).ok())?;
            body.is_object().then_some((result, body))
        });
    let (mut result, mut body) = match kept {
        Some(kept) => kept,
        None => {
            let landed = serde_json::from_str::<Value>(&stored.landed)
                .unwrap_or_else(|_| Value::String(stored.landed.clone()));
            let body = serde_json::json!({
                "status": "landed",
                "receipt_kept": false,
                "landed": landed,
            });
            (CallToolResult::success(Vec::new()), body)
        }
    };
    // **A repeat hands out no key**, whoever sends it: another run of the bot may
    // send the id, and an answer stored by an earlier build can still hold one.
    drop_key(&mut body);
    // The saved receipt is the core, and the marks are layers beside it.
    let mut body =
        crate::answer::compose::beside_saved(body, replay_marker_layers(stored, verb, digest));
    // Repeat marks can displace mail that fit beside the first receipt.
    if crate::answer::served_len(&body) > jojobot_domain::text::ANSWER_CEILING
        && let Some(mail) = body.get_mut("your_mail")
        && mail["messages"].is_array()
    {
        let mail = crate::mailboxes::wire::delivery_layer(mail).under_object("your_mail");
        body = crate::answer::compose::compose(
            &crate::Answer::from_selected(body).with_layers(&[mail]),
            crate::settings::budget(),
            &Default::default(),
        )
        .served;
    }
    result.content = vec![ContentBlock::text(body.to_string())];
    result
}

pub(crate) fn replay_marker_layers(
    stored: &Commit,
    verb: &str,
    digest: &str,
) -> Vec<crate::answer::compose::Layer> {
    use crate::answer::compose::{Kind, Layer, Tier};
    let mut layers = vec![Layer::new(
        "repeat",
        Kind::Core,
        Tier::High,
        "recall",
        true.into(),
    )];
    let mut note = String::from(
        "This request id was spent by a write that landed. This is the receipt that call \
         returned, and nothing was written now.",
    );
    if stored.receipt.is_none() {
        note.push_str(
            " The receipt was not kept. The write landed, and the answer was lost because the \
             caller cancelled the call or the process stopped after the write landed; the \
             first call's answer was not stored either way. `landed` says what the write \
             returned.",
        );
    }
    if stored.request.verb != verb {
        layers.push(Layer::new(
            "first_verb",
            Kind::Core,
            Tier::High,
            "recall",
            stored.request.verb.as_str().into(),
        ));
        note.push_str(&format!(
            " The first call was a {}, not a {verb}.",
            stored.request.verb
        ));
    }
    if stored.request.digest != digest {
        layers.push(Layer::new(
            "arguments_differed",
            Kind::Core,
            Tier::High,
            "recall",
            true.into(),
        ));
        note.push_str(
            " The arguments sent now differ from the arguments of the first call, and the first \
             call's write stands.",
        );
    }
    layers.push(Layer::new(
        "repeat_note",
        Kind::Core,
        Tier::High,
        "recall",
        note.into(),
    ));
    layers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a7c_replay_keeps_the_selected_receipt_including_teaching_and_floor() {
        use crate::answer::compose::{Answer, Budget, Kind, Layer, Tier, compose};
        use std::collections::BTreeSet;
        for oversized in [false, true] {
            let core = serde_json::json!({"address":"person:milhouse#f1", "payload":"x".repeat(if oversized { 28001 } else { 16 })});
            let layers = if oversized {
                Vec::new()
            } else {
                vec![
                    Layer::new(
                        "alpha_note",
                        Kind::Note,
                        Tier::High,
                        "recall",
                        "alpha".into(),
                    )
                    .in_slot("teaching"),
                    Layer::new(
                        "beta_note",
                        Kind::Note,
                        Tier::Low,
                        "recall",
                        "y".repeat(3000).into(),
                    ),
                ]
            };
            let selected = compose(
                &Answer::new(core, layers),
                Budget::of_setting(false),
                &BTreeSet::new(),
            )
            .served;
            if oversized {
                assert!(selected["over_budget"].is_number());
            } else {
                assert_eq!(selected["teaching"], serde_json::json!(["alpha"]));
                assert!(selected.get("left_out").is_some());
            }
            let first = CallToolResult::success(vec![ContentBlock::text(selected.to_string())]);
            let kept = serde_json::to_string(&first).unwrap();
            let mut replayed = body(&replay(&stored(Some(&kept)), "capture", &digest_of("{}")));
            assert_eq!(replayed["repeat"], true);
            assert!(replayed["repeat_note"].is_string());
            replayed.as_object_mut().unwrap().remove("repeat");
            replayed.as_object_mut().unwrap().remove("repeat_note");
            assert_eq!(replayed, selected);
        }
    }

    fn stored(receipt: Option<&str>) -> Commit {
        Commit {
            request: jojobot_domain::request::events::Request {
                key: jojobot_domain::request::events::RequestKey {
                    actor: jojobot_domain::log::ObjectId("alpha".into()),
                    id: RequestId::parse("alpha").expect("an id"),
                    generation: 1,
                },
                verb: "capture".into(),
                digest: digest_of("{}"),
            },
            landed: "{\"address\":\"person:milhouse#f1\"}".into(),
            receipt: receipt.map(str::to_string),
            written_at: jiff::Timestamp::UNIX_EPOCH,
            expires_at: jiff::Timestamp::UNIX_EPOCH,
        }
    }

    fn body(result: &CallToolResult) -> Value {
        serde_json::from_str(&result.content[0].as_text().expect("text").text).expect("json")
    }

    #[test]
    fn a_repeat_whose_receipt_was_not_kept_says_the_write_landed_and_gives_its_ids() {
        let replayed = replay(&stored(None), "capture", &digest_of("{}"));
        let body = body(&replayed);
        assert_eq!(body["repeat"], true);
        assert_eq!(body["receipt_kept"], false);
        assert_eq!(body["status"], "landed");
        assert_eq!(body["landed"]["address"], "person:milhouse#f1");
    }

    /// **An answer stored with a key is repeated without it**, as text and as
    /// structured content.
    #[test]
    fn a_repeat_of_an_answer_stored_with_a_key_hands_out_none() {
        let kept = serde_json::to_string(&CallToolResult::success(vec![ContentBlock::text(
            r#"{"session":{"run":"jm7z","sid":"sk-held"}}"#,
        )]))
        .expect("a receipt");
        for structured in [false, true] {
            let CallToolResponse::Complete(served) = crate::answer::finish_replay(
                replay(&stored(Some(&kept)), "capture", &digest_of("{}")),
                structured,
            ) else {
                panic!("a repeat is a completed call");
            };
            let served = serde_json::to_string(&served).expect("an answer");
            assert!(served.contains("jm7z"), "{served}");
            assert!(!served.contains("sk-held"), "{served}");
        }
    }

    /// **A missing receipt has two causes and the note names both.** A client that
    /// cancels a call after the write committed leaves no receipt with the process
    /// still running, so a note that says the process stopped is false for it. The
    /// needles are one word each: `cancelled` for the caller, `stopped` for the
    /// process. **The negative is paired**: a kept receipt's repeat names neither.
    #[test]
    fn a_repeat_whose_receipt_was_not_kept_names_a_cancelled_call_and_a_stopped_process() {
        let kept = serde_json::to_string(&CallToolResult::success(vec![ContentBlock::text(
            serde_json::json!({"wrote": true}).to_string(),
        )]))
        .expect("serializes");
        let note_of = |receipt: Option<&str>| {
            body(&replay(&stored(receipt), "capture", &digest_of("{}")))["repeat_note"]
                .as_str()
                .expect("a repeat carries a note")
                .to_string()
        };
        let missing = note_of(None);
        assert!(missing.contains("cancelled"), "{missing}");
        assert!(missing.contains("stopped"), "{missing}");
        let present = note_of(Some(&kept));
        assert!(!present.contains("cancelled"), "{present}");
        assert!(!present.contains("stopped"), "{present}");
    }

    #[test]
    fn a_repeat_with_a_kept_receipt_gives_it_back_with_the_marks_and_nothing_else_changed() {
        let first = CallToolResult::success(vec![ContentBlock::text(
            serde_json::json!({"address": "person:milhouse#f1", "wrote": true}).to_string(),
        )]);
        let kept = serde_json::to_string(&first).expect("serializes");
        let replayed = replay(&stored(Some(&kept)), "capture", &digest_of("{}"));
        let body = body(&replayed);
        assert_eq!(body["address"], "person:milhouse#f1");
        assert_eq!(body["wrote"], true);
        assert_eq!(body["repeat"], true);
        assert!(body.get("receipt_kept").is_none());
        assert!(body.get("arguments_differed").is_none());
        assert!(body.get("first_verb").is_none());
    }

    #[test]
    fn a_repeat_on_another_verb_or_with_other_arguments_says_which() {
        let replayed = replay(&stored(None), "update_fact", &digest_of("{\"a\":1}"));
        let body = body(&replayed);
        assert_eq!(body["first_verb"], "capture");
        assert_eq!(body["arguments_differed"], true);
    }

    #[test]
    fn the_arguments_of_a_call_read_the_same_whatever_order_they_arrive_in() {
        let one: Map<String, Value> = serde_json::from_str(
            r#"{"b":{"y":2,"x":1},"a":[3,{"q":1,"p":2}],"sid":"k","request_id":"r1"}"#,
        )
        .expect("json");
        let other: Map<String, Value> = serde_json::from_str(
            r#"{"request_id":"r2","a":[3,{"p":2,"q":1}],"sid":"j","b":{"x":1,"y":2}}"#,
        )
        .expect("json");
        assert_eq!(canonical_arguments(&one), canonical_arguments(&other));
        assert!(!canonical_arguments(&one).contains("request_id"));
        assert!(!canonical_arguments(&one).contains("\"sid\""));
        // The positive the equality rests on: a different value is a different text.
        let differing: Map<String, Value> =
            serde_json::from_str(r#"{"b":{"x":1,"y":3},"a":[3,{"p":2,"q":1}]}"#).expect("json");
        assert_ne!(canonical_arguments(&one), canonical_arguments(&differing));
    }
}

#[cfg(test)]
mod flight_tests {
    use std::time::Duration;

    use super::*;

    fn bot() -> EntityId {
        EntityId("bot:otto".into())
    }

    /// **A second call under one id waits for the first, and a call under
    /// another id does not.**
    #[tokio::test]
    async fn a_call_waits_for_the_call_under_the_same_id_and_for_no_other() {
        let flights = Arc::new(Flights::default());
        let first = flights
            .enter(&bot(), &RequestId::parse("one").expect("an id"))
            .await
            .expect("the first call takes the turn");
        let other = tokio::time::timeout(
            Duration::from_millis(200),
            flights.enter(&bot(), &RequestId::parse("two").expect("an id")),
        )
        .await;
        assert!(other.is_ok(), "a call under another id waited");
        drop(other);
        let same = tokio::time::timeout(
            Duration::from_millis(200),
            flights.enter(&bot(), &RequestId::parse("one").expect("an id")),
        )
        .await;
        assert!(same.is_err(), "a call under the same id did not wait");
        drop(first);
        let again = tokio::time::timeout(
            Duration::from_millis(200),
            flights.enter(&bot(), &RequestId::parse("one").expect("an id")),
        )
        .await;
        assert!(again.is_ok(), "the id was still held after the call left");
    }

    /// **A call cut off while it waits for the turn leaves nothing behind.** The
    /// call that held the turn leaves while another waits, so the entry stays for
    /// the waiter; the waiter is then cut off before it takes the turn.
    #[tokio::test]
    async fn a_waiter_cut_off_after_the_holder_left_clears_the_entry() {
        let flights = Arc::new(Flights::default());
        let id = RequestId::parse("one").expect("an id");
        let holder = flights.enter(&bot(), &id).await.expect("the turn is free");
        let waiter = bot();
        let mut waiting = Box::pin(flights.enter(&waiter, &id));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(
            waiting.as_mut().poll(&mut context).is_pending(),
            "the waiter waits for the holder"
        );
        drop(holder);
        drop(waiting);
        let held = flights.held.lock().expect("not poisoned").len();
        assert_eq!(held, 0, "the table kept {held} ids nobody holds");
    }

    /// **A flight leaves nothing behind**, so the table does not grow with the
    /// ids a server has seen.
    #[tokio::test]
    async fn the_table_holds_only_the_ids_that_are_in_flight() {
        let flights = Arc::new(Flights::default());
        for n in 0..5 {
            let id = RequestId::parse(&format!("id-{n}")).expect("an id");
            let flight = flights.enter(&bot(), &id).await.expect("the turn is free");
            drop(flight);
        }
        let held = flights.held.lock().expect("not poisoned").len();
        assert_eq!(held, 0, "the table kept {held} finished ids");
    }

    /// **A call that waits past the bound is refused with a named outcome and
    /// holds nothing.** The first call keeps its turn for ever, as a call stuck
    /// in a hung store would. The second gives up when the bound passes, and the
    /// table still holds the id for the first call alone. Paired with the first
    /// leaving: the same id is then taken at once.
    #[tokio::test]
    async fn a_call_that_waits_past_the_bound_is_refused_and_holds_nothing() {
        let flights = Arc::new(Flights::default());
        let id = RequestId::parse("one").expect("an id");
        let first = flights.enter(&bot(), &id).await.expect("the turn is free");
        let began = std::time::Instant::now();
        let second = flights.enter(&bot(), &id).await;
        assert!(
            second.is_err(),
            "a call waited past the bound and took the turn"
        );
        assert!(
            began.elapsed() < Duration::from_secs(5),
            "the bound did not cut the wait"
        );
        drop(first);
        let held = flights.held.lock().expect("not poisoned").len();
        assert_eq!(held, 0, "the table kept {held} ids nobody holds");
        assert!(
            flights.enter(&bot(), &id).await.is_ok(),
            "the id stayed held after both calls left"
        );
    }
}

#[cfg(test)]
mod dispatch_tests {
    use super::*;
    use crate::harness::*;

    /// **A resend that waits past the bound is refused with `retry`, and
    /// nothing is written.** The first call holds its turn as a call stuck in the
    /// store would; the resend travels `begin_request`, the path a caller's
    /// resend takes, and the answer says to send it again.
    #[tokio::test]
    async fn a_resend_behind_a_stuck_call_is_refused_with_retry() {
        let (jojobot, _) = crate::harness::handler_staged();
        make_bot(&jojobot, "defrag").await;
        let sid = as_bot(&jojobot, "defrag");
        let params = rmcp::model::CallToolRequestParams::new("update_fact").with_arguments(
            serde_json::json!({ "request_id": "stuck-1" })
                .as_object()
                .expect("an object")
                .clone(),
        );
        let first = jojobot
            .begin_request(
                &params,
                &jojobot.call_context(Some(&sid), &params.name, false),
            )
            .await;
        assert!(
            matches!(first, Begun::Fresh(..)),
            "the first call takes its turn"
        );
        let resend = jojobot
            .begin_request(
                &params,
                &jojobot.call_context(Some(&sid), &params.name, false),
            )
            .await;
        let Begun::Refused(refused) = resend else {
            panic!("a resend behind a stuck call must be refused");
        };
        let body = json_of(&refused);
        assert_eq!(body["fix_by"], "retry", "{body}");
        drop(first);
        assert!(
            matches!(
                jojobot
                    .begin_request(
                        &params,
                        &jojobot.call_context(Some(&sid), &params.name, false)
                    )
                    .await,
                Begun::Fresh(..)
            ),
            "once the first call left, the same id runs"
        );
    }
}

#[cfg(test)]
mod production_wait_tests {
    use super::*;

    /// **The wait a running server holds a resend for is thirty seconds.** The
    /// cases above run on a short wait and prove that a bound exists; this pins
    /// the value a deployed server uses, which nothing outside this process
    /// declares, so a change to it is a change a reader sees here.
    #[test]
    fn the_wait_a_running_server_uses_is_thirty_seconds() {
        assert_eq!(PRODUCTION_FLIGHT_WAIT, std::time::Duration::from_secs(30));
        assert!(FLIGHT_WAIT <= PRODUCTION_FLIGHT_WAIT);
    }
}

#[cfg(test)]
mod old_build_tests {
    use super::*;
    use crate::harness::{Served, TEST_SID, json_of};
    use crate::session::testing::connection;
    use jojobot_adapters::testing::log_harness::LogHarness;
    use jojobot_domain::log::testing::InMemoryLog;
    use jojobot_domain::log::{Append, BatchId, LogStore, Position, SealedBatch};

    const CONTENT: &str = "the flue is cold";

    fn capture_arguments() -> Value {
        serde_json::json!({
            "subject": "bot:otto", "content": CONTENT, "provenance": "inference",
            "request_id": "alpha", "sid": TEST_SID,
        })
    }

    /// The log with one more batch of one event, as the build before this one appended it.
    async fn append_stored(log: &InMemoryLog, id: &str, event: Value) {
        let batches = log
            .read_from(Position(0), usize::MAX)
            .await
            .expect("the log reads");
        let last = batches.last().expect("the world wrote batches");
        let batch = SealedBatch::seal(
            BatchId(id.into()),
            last.range().last,
            jiff::Timestamp::now(),
            last.header().representation_version,
            vec![event.to_string().into_bytes()],
        )
        .expect("a batch of one");
        let appended = log
            .append(last.range().last, &batch)
            .await
            .expect("the log takes it");
        assert!(matches!(appended, Append::Committed(_)), "{appended:?}");
    }

    async fn booted_over(log: &InMemoryLog) -> LogHarness {
        let shipped: Vec<_> = jojobot_domain::memory::kinds::shipped_declarations()
            .into_iter()
            .chain(crate::seed::shipped_types())
            .collect();
        LogHarness::boot_over(log.clone(), &crate::provisions(), &shipped).await
    }

    /// The envelope the build before this one stored a ledger event in.
    fn stored_by_the_old_build(kind: &str, part: Option<&str>, payload: Value) -> Value {
        serde_json::json!({
            "event_kind": kind, "meaning_version": 1, "actor": null, "run": null,
            "session_card": null, "request": "beta", "part": part, "occurred_at": null,
            "written_at": null, "imported_source_time": null, "payload": payload,
        })
    }

    /// **A log the build before this one wrote**: a bot with one claim, and the events of a
    /// write that build saved in parts under the id `alpha`. `answer` is the kept answer of the
    /// event that closed the write; with none, the log has no such event.
    async fn old_log(answer: Option<&Value>) -> InMemoryLog {
        let log = InMemoryLog::default();
        let first = booted_over(&log).await;
        let otto = EntityId("bot:otto".into());
        first
            .writes
            .add_entity(jojobot_domain::memory::NewEntity::new(
                otto.clone(),
                "Otto".to_string(),
                "the case",
            ))
            .await
            .expect("the log takes the bot")
            .written()
            .expect("the bot is not blocked");

        // The claim is written under another id, which gives the request of this call as this
        // build reads it.
        let arguments = capture_arguments();
        let seed = Request {
            bot: otto.clone(),
            id: RequestId::parse("seed").expect("an id"),
            verb: "capture".to_string(),
            digest: digest_of(&canonical_arguments(
                arguments.as_object().expect("an object"),
            )),
        };
        let claim = jojobot_domain::testing::build_new_fact(
            otto.clone(),
            CONTENT,
            jiff::civil::date(2026, 10, 1),
        );
        let job = crate::memory::capture_job::engine_capture_job(
            &jojobot_domain::clock::Clock::default(),
        );
        let writing =
            jojobot_domain::request::within(Scope::new(seed), first.writes.capture(claim));
        jojobot_domain::log::claims::job::within(job, writing)
            .await
            .expect("the claim is written")
            .written()
            .expect("the claim is not blocked");
        let seed = first
            .writes
            .spent(&otto, &RequestId::parse("seed").expect("an id"))
            .await
            .expect("the ledger reads")
            .expect("the seed spent its id");
        let mut request = seed.request.clone();
        request.key.id = RequestId::parse("alpha").expect("an id");

        append_stored(
            &log,
            "old:part",
            stored_by_the_old_build(
                "LedgerRequestPartCommitted",
                Some("entity"),
                serde_json::json!({
                    "request": request, "name": "entity", "landed": "entity", "note": "",
                    "written_at": seed.written_at, "expires_at": seed.expires_at,
                }),
            ),
        )
        .await;
        if let Some(answer) = answer {
            let kept = CallToolResult::success(vec![ContentBlock::text(answer.to_string())]);
            let closed = Commit {
                request,
                receipt: Some(serde_json::to_string(&kept).expect("a receipt")),
                ..seed
            };
            append_stored(
                &log,
                "old:completed",
                stored_by_the_old_build(
                    "LedgerRequestCompleted",
                    None,
                    serde_json::json!({"commit": closed, "required_parts": ["entity", "claim"]}),
                ),
            )
            .await;
        }
        log
    }

    /// The call of id `alpha`, sent to a start over `log`: its answer, and how many claims the
    /// bot holds with that content afterwards.
    async fn sent_again(log: &InMemoryLog) -> (Value, usize) {
        let jojobot = connection(Served::of(booted_over(log).await));
        let arguments = capture_arguments();
        let params = CallToolRequestParams::new("capture")
            .with_arguments(arguments.as_object().expect("an object").clone());
        let context = jojobot.call_context(Some(TEST_SID), "capture", false);
        let Begun::Repeat(answer) = jojobot.begin_request(&params, &context).await else {
            panic!("a spent id answers as a repeat");
        };
        let answer =
            serde_json::from_str(&answer.content[0].as_text().expect("text").text).expect("json");
        let recalled = json_of(
            &jojobot
                .call(
                    "recall",
                    serde_json::json!({"subject": "bot:otto", "facts": true, "sid": TEST_SID}),
                )
                .await
                .expect("recall answers"),
        );
        (answer, recalled.to_string().matches(CONTENT).count())
    }

    /// **A write the build before this one left half made is not made again.** That build saved a
    /// write in parts, each under the request id, and one last event closed it. With no closing
    /// event, the same call sent again writes nothing and says that the write may not be whole.
    /// With it, the kept answer comes back as a repeat.
    #[tokio::test]
    async fn a_request_the_old_build_left_in_parts_is_answered_and_not_made_again() {
        let (half, claims) = sent_again(&old_log(None).await).await;
        assert_eq!(half["repeat"], true, "{half}");
        assert_eq!(half["landed"]["part"], "entity", "{half}");
        let told = half["landed"]["unfinished"]
            .as_str()
            .unwrap_or_else(|| panic!("it says the write may not be whole: {half}"));
        assert!(!told.contains('\n') && !told.contains("  "), "{told}");
        assert!(half.get("arguments_differed").is_none(), "{half}");
        assert_eq!(claims, 1, "only the claim the log held");

        let kept = serde_json::json!({"address": "bot:otto#f1", "wrote": true});
        let (whole, claims) = sent_again(&old_log(Some(&kept)).await).await;
        assert_eq!(whole["repeat"], true, "{whole}");
        assert_eq!(whole["address"], kept["address"], "{whole}");
        assert!(whole.get("landed").is_none(), "{whole}");
        assert_eq!(claims, 1, "only the claim the log held");
    }
}
