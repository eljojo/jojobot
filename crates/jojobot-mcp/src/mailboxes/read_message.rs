//! `read_message` — Take delivery of one message by id, leaving the rest of its box alone.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

use super::read_mailbox::nobody_asks;
use super::*;
use crate::answer::compose::Answer;
use jojobot_domain::mailbox::visibility::MessageVisibility;

/// Arguments to `read_message`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct ReadMessageArgs {
    /// The message's id, exactly as a search hit, a delivery or `post_message`
    /// returned it.
    pub(crate) message_id: String,
    #[schemars(description = crate::arguments::clauses::sid_clause!(read))]
    #[serde(default)]
    pub(crate) sid: Option<String>,
    /// **Read the message's history of state changes instead of taking it.**
    /// With `true` the call takes NO delivery and moves nothing: the message is
    /// left in the state it is in, and the answer is its changes in the order
    /// they happened, each naming the run, when, the state it left, and the
    /// notes or reason it was given. Allowed exactly where reading the message
    /// is. The author of a message in a box above or beside its own reads it
    /// without the recipient's notes and reasons, and `notes_withheld` says so. Without it a
    /// read of your own box takes delivery.
    #[serde(default)]
    pub(crate) history: Option<bool>,
}

/// Take delivery of one message by id, leaving the rest of its box alone.
impl Jojobot {
    pub(crate) fn read_message_router() -> crate::answer::routes::Router<Self> {
        crate::answer::routes::Router::new()
            .with_route((Self::read_message_tool_attr(), Self::read_message))
    }

    #[tool(
        description = "Take delivery of ONE message by id — the selective half of \
                       read_mailbox, for when you want a single message (the one a search hit \
                       named) and have no business owning the rest of the box. That one moves \
                       `new` to `read` in YOUR OWN BOX; nothing else in the box is touched. \
                       DOWN THE CHART, you may also read any message in every bot's box below \
                       you on the reports_to chain, or a message you sent above or beside you. \
                       That read shows its current state, new \
                       included, with taken: false: it moves nothing and obliges nobody. \
                       The message remains its owner's to handle. Other mail above or beside you \
                       is refused in every state, processed included; post_message can ask \
                       its owner for what you need. THE OPERATOR'S BOX IS NOT A BOT'S: no bot opens a \
                       message in it, in any state, whoever wrote it. Same envelope a \
                       delivery hands over, seen_before and all: true means somebody had \
                       already taken this message, so it is a leftover rather than fresh \
                       mail. A message its sender replaced before anyone read it is \
                       superseded, a final state: reading it by id takes nothing, and its \
                       envelope says state superseded and names what replaced it. Taking delivery is NOT handling: \
                       after completing work, close your mail with mark_processed or post_message with in_reply_to naming that mail. \
                       Progress reports must leave the original open. Reading your own mail renews \
                       your role claim. WITH `history: true` THIS VERB TAKES NO \
                       DELIVERY: it answers the message's changes of state in order, with the \
                       run that made each, and leaves the message where it is. A refusal is an answer with status: blocked \
                       and nothing taken, in three kinds: an id that names nothing at all; an \
                       id naming an item jojobot cannot read (which comes back saying why, \
                       and needs a person rather than a retry); and a message that is not \
                       yours to take. A message a DIFFERENT run posted than the one reading \
                       it carries `written_by_other_run`, naming that run and whether it has \
                       since ended."
    )]
    pub(crate) async fn read_message(
        &self,
        Parameters(args): Parameters<ReadMessageArgs>,
    ) -> Result<Answer, McpError> {
        let id = MessageId(args.message_id.trim().to_string());
        if self.reads.mail(|post| post.is_private(&id)) {
            return memory_declined("read_message", mailbox::private_mail(&id));
        }
        let caller = match self.caller(args.sid.as_deref()) {
            Ok(Some(caller)) => caller,
            Ok(None) => return Ok(nobody_asks()),
            Err(refused) => return Ok(refused),
        };
        let found = self.reads.mail(|post| {
            let reader = self.mail_reader(post.claims, Some(&caller.bot));
            let letter = post.mail.letter(&id)?;
            let (to, seen) = (post.box_of(letter), post.seen_by(&reader, letter));
            let whole = reader.reads_all_of(&to);
            let above = reader.answers_to(&to);
            let message = post.asked_for(letter, whole);
            Some((to, seen, whole, above, message, post.history(letter)))
        });
        // An id no message answers to goes on, and the read words its refusal.
        if let Some((to, seen, whole, above, message, events)) = found {
            if seen != MessageVisibility::Readable {
                return Ok(not_yours(&id, &to, above));
            }
            let message = match message {
                Ok(message) => message,
                Err(refused) => return memory_declined("read_message", refused),
            };
            if args.history.unwrap_or(false) {
                return Ok(Answer::new(
                    history_json(&message, &events, !whole),
                    Vec::new(),
                ));
            }
            // **A look at another's mail takes nothing**: the message stays its owner's to handle.
            if to != caller.bot {
                let mut rendered = message_json(&message);
                if !whole {
                    withhold_notes(&mut rendered);
                }
                rendered["seen_before"] = (message.state != mailbox::MessageState::New).into();
                rendered["taken"] = false.into();
                self.mark_other_run(&mut rendered, &message, caller.card.as_ref());
                return Ok(Answer::new(rendered, Vec::new()));
            }
            self.renew_role_claims_after_answer(Some(&caller));
        }
        match self
            .on_mail(&caller, move |post, at| {
                if post.is_private(&id) {
                    return Err(mailbox::private_mail(&id));
                }
                post.read_one(&id, at)
            })
            .await
        {
            Ok(delivered) => {
                let mut rendered = delivered_json(&delivered);
                self.mark_other_run(&mut rendered, &delivered.message, caller.card.as_ref());
                Ok(Answer::new(rendered, Vec::new()))
            }
            Err(e) => memory_declined("read_message", e),
        }
    }
}

/// **A message's changes of state on the wire**, oldest first.
///
/// The envelope is the message's identity and the state it holds now, never its
/// body: a history is a question about what happened to it. **An empty history
/// says what that means**, because a message changed before jojobot kept events
/// reads the same as one nobody has touched, and an empty list would pass for
/// *nothing happened*.
fn history_json(
    message: &mailbox::Message,
    events: &[mailbox::MessageEvent],
    upward: bool,
) -> serde_json::Value {
    let mut withheld = false;
    let rendered: Vec<serde_json::Value> = events
        .iter()
        .map(|event| {
            let mut one = serde_json::json!({
                "nth": event.ordinal,
                "kind": event.kind.as_token(),
                "at": event.at.to_string(),
                "prior_state": event.prior_state.as_token(),
            });
            if let Some(fields) = one.as_object_mut() {
                if let Some(run) = &event.by_session {
                    fields.insert("run".into(), run.as_str().into());
                }
                fields.insert("box".into(), event.by_box.as_str().into());
                if upward {
                    withheld |= event.notes.is_some() || event.reason.is_some();
                } else {
                    if let Some(notes) = &event.notes {
                        fields.insert("notes".into(), notes.as_str().into());
                    }
                    if let Some(reason) = &event.reason {
                        fields.insert("reason".into(), reason.as_str().into());
                    }
                }
            }
            one
        })
        .collect();
    let mut history = serde_json::json!({
        "count": events.len(),
        "events": rendered,
    });
    if withheld && let Some(fields) = history.as_object_mut() {
        fields.insert("notes_withheld".into(), true.into());
    }
    if let Some(fields) = history.as_object_mut()
        && events.is_empty()
    {
        fields.insert(
            "note".into(),
            "no change of state is recorded for this message. It may have changed before \
             jojobot kept them, so this does not say nothing happened to it"
                .into(),
        );
    }
    serde_json::json!({
        "id": message.id.as_str(),
        "mailbox": box_name(&message.to),
        "state": message.state.as_token(),
        "taken": false,
        "history": history,
    })
}

#[cfg(test)]
mod tests {
    use crate::harness::*;
    use crate::mailboxes::testing::*;
    use serde_json::json;

    /// **A subject travels the whole surface.** It goes in on the post and comes
    /// back on the post, the delivery and the archive — a title only the poster
    /// ever sees is not a title.
    #[tokio::test]
    async fn a_subject_is_carried_by_every_verb_that_renders_a_message() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "kappa").await;
        let posted = send_titled(
            &jojobot,
            "kappa",
            "alpha",
            Some("the shipment"),
            "it landed at dawn; the crates are by the north door",
        )
        .await;
        assert_eq!(posted["subject"], "the shipment");
        assert_eq!(
            posted["body_head"], "it landed at dawn; the crates are by the north door",
            "the subject sits beside the body, never carved out of it"
        );
        let id = posted["id"].as_str().expect("an id").to_string();

        let delivery = json_of(
            &jojobot
                .call("read_mailbox", json!({"sid": reader.clone()}))
                .await
                .expect("read ok"),
        );
        assert_eq!(delivery["messages"][0]["subject"], "the shipment");

        let processed = json_of(
            &jojobot
                .call(
                    "mark_processed",
                    json!({"message_id": id,"sid": reader.clone()}),
                )
                .await
                .expect("mark_processed ok"),
        );
        // The receipt does not restate the title the caller just read; the
        // archive still holds it, and any read of the message returns it.
        assert!(processed.get("subject").is_none(), "{processed}");
        let archived = json_of(
            &jojobot
                .call("read_message", json!({"message_id": processed["id"].as_str().expect("an id").to_string(),"sid": reader}))
                .await
                .expect("read_message ok"),
        );
        assert_eq!(
            archived["subject"], "the shipment",
            "the archive keeps the title"
        );
    }

    /// **One message, taken by id.** The named message is delivered and the rest
    /// of the box is left where it was — the point of the verb: a session that
    /// wants one filed finding must not have to own everything beside it.
    #[tokio::test]
    async fn read_message_delivers_one_and_leaves_the_box_alone() {
        let jojobot = mailbox_handler();
        // The box's own drainer, because taking delivery is something only it
        // can do — see `a_message_in_somebody_elses_box_is_not_delivered_by_id`.
        let reader = owning(&jojobot, "kappa").await;
        let wanted = send(&jojobot, "kappa", "epsilon", "the one worth reading").await;
        send(&jojobot, "kappa", "sigma", "the rest of the box").await;
        let id = wanted["id"].as_str().expect("an id").to_string();

        let delivered = json_of(
            &jojobot
                .call(
                    "read_message",
                    json!({"message_id": id.clone(),"sid": reader.clone()}),
                )
                .await
                .expect("read_message ok"),
        );
        assert_eq!(delivered["id"], id.as_str());
        assert_eq!(delivered["body"], "the one worth reading");
        assert_eq!(
            delivered["state"], "read",
            "taking one message moves its column"
        );
        assert_eq!(delivered["seen_before"], false);

        let counted = counts(&jojobot, "kappa").await;
        assert_eq!(counted["counts"]["read"], 1);
        assert_eq!(
            counted["counts"]["new"], 1,
            "the rest of the box was not delivered with it"
        );

        // Taken again: a leftover, not a second delivery.
        let again = json_of(
            &jojobot
                .call("read_message", json!({"message_id": id,"sid": reader}))
                .await
                .expect("read_message ok"),
        );
        assert_eq!(again["seen_before"], true);
    }

    /// **The door was locked and the window was open.**
    ///
    /// `read_mailbox` takes no box name precisely so a caller cannot open
    /// somebody else's — reading IS delivery, and a message taken by the wrong
    /// bot is one its real consumer never sees as fresh again. `read_message`
    /// reached exactly the same mail through a bare id, from anyone holding it,
    /// and ids are a decimal counter: the one beside yours is somebody else's.
    /// The norm the read side made structural, this verb left as advice.
    #[tokio::test]
    async fn a_message_in_somebody_elses_box_is_not_delivered_by_id() {
        let jojobot = mailbox_handler();
        let gamma = owning(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;
        let theirs = send(&jojobot, "delta", "epsilon", "for delta's eyes").await;
        let id = theirs["id"].as_str().expect("an id").to_string();

        let refused = blocked(
            &jojobot
                .call(
                    "read_message",
                    json!({"message_id": id.clone(),"sid": gamma}),
                )
                .await
                .expect("a refusal is a successful call"),
        );
        assert_eq!(refused["attempted"], id.as_str());
        // **A way forward, not a wall.** There IS a legitimate move on somebody
        // else's box and the refusal has to name it, or a session that needs
        // something from that box invents a worse way to get it.
        let how = refused["how_to_proceed"].as_str().expect("advice");
        assert!(
            how.contains("post_message"),
            "the sanctioned way to reach another box is to write into it: {how}"
        );

        // **And the message is untouched**, which is the whole point: it is
        // still fresh mail for the bot it was sent to.
        let counted = counts(&jojobot, "delta").await;
        assert_eq!(
            counted["counts"]["new"], 1,
            "delta's mail is still waiting for delta: {counted}"
        );
        assert_eq!(counted["counts"]["read"], 0, "{counted}");
    }

    /// **An anonymous caller takes delivery of nothing**, for the same reason
    /// `read_mailbox` refuses one: delivery moves somebody's mail, and jojobot
    /// will not move it on behalf of nobody. The advice is the door's, because
    /// what this caller lacks is an identity rather than permission.
    #[tokio::test]
    async fn an_anonymous_caller_takes_delivery_of_nothing_by_id() {
        let jojobot = mailbox_handler();
        make_bot(&jojobot, "gamma").await;
        let theirs = send(&jojobot, "gamma", "epsilon", "for gamma").await;
        let id = theirs["id"].as_str().expect("an id").to_string();

        let refused = blocked(
            &jojobot
                .call("read_message", json!({"message_id": id}))
                .await
                .expect("a refusal is a successful call"),
        );
        let how = refused["how_to_proceed"].as_str().expect("advice");
        assert!(
            how.contains("start_here"),
            "an anonymous caller is sent to the door that gives it an identity: {how}"
        );
        let counted = counts(&jojobot, "gamma").await;
        assert_eq!(counted["counts"]["new"], 1, "nothing moved: {counted}");
    }

    /// An owner still reads its processed archive without moving it.
    #[tokio::test]
    async fn a_processed_message_is_history_and_reading_one_takes_nothing() {
        let jojobot = mailbox_handler();
        let delta = owning(&jojobot, "delta").await;
        let theirs = send(&jojobot, "delta", "epsilon", "a finding worth filing").await;
        let id = theirs["id"].as_str().expect("an id").to_string();
        jojobot
            .call(
                "mark_processed",
                json!({"message_id": id.clone(),"notes": "acted on","sid": delta.clone()}),
            )
            .await
            .expect("mark_processed ok");

        let read = json_of(
            &jojobot
                .call(
                    "read_message",
                    json!({"message_id": id.clone(),"sid": delta}),
                )
                .await
                .expect("read_message ok"),
        );
        assert_ne!(read["status"], "blocked", "the archive is readable: {read}");
        assert_eq!(read["body"], "a finding worth filing");
        assert_eq!(
            read["state"], "processed",
            "…and reading it did not move it: {read}"
        );
    }

    /// An invalid session key cannot read an owner's archived history.
    /// The owner's valid key reads the same history.
    #[tokio::test]
    async fn the_history_of_an_archived_message_is_refused_to_a_key_that_opens_nothing() {
        let jojobot = mailbox_handler();
        let delta = owning(&jojobot, "delta").await;
        let theirs = send(&jojobot, "delta", "epsilon", "a finding worth filing").await;
        let id = theirs["id"].as_str().expect("an id").to_string();
        jojobot
            .call(
                "mark_processed",
                json!({"message_id": id.clone(),"notes": "acted on","sid": delta.clone()}),
            )
            .await
            .expect("mark_processed ok");
        let ask = |sid: &str, history: bool| {
            let jojobot = &jojobot;
            let id = id.clone();
            let sid = sid.to_string();
            async move {
                json_of(
                    &jojobot
                        .call(
                            "read_message",
                            json!({"history": history,"message_id": id,"sid": sid}),
                        )
                        .await
                        .expect("read_message answers"),
                )
            }
        };

        let opened = ask(&delta, true).await;
        assert_eq!(
            opened["history"]["count"], 1,
            "a key that opens a session reads the history: {opened}"
        );
        let plain = ask("not-a-key-at-all", false).await;
        assert_eq!(
            plain["status"], "blocked",
            "the plain read refuses a key that opens nothing: {plain}"
        );
        let refused = ask("not-a-key-at-all", true).await;
        assert_eq!(
            refused["status"], "blocked",
            "the history of the same message is refused to the same key: {refused}"
        );
        assert!(refused.get("history").is_none(), "{refused}");
    }

    /// **An id that names nothing is blocked, not an error** — the same answer
    /// `mark_processed` gives, so one client branch handles both.
    ///
    /// A call with no `sid` is refused because nobody calls, and the answer does
    /// not say whether the id exists: who calls is asked first.
    #[tokio::test]
    async fn reading_an_unknown_message_is_blocked_not_an_error() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "kappa").await;

        let result = jojobot
            .call(
                "read_message",
                json!({"message_id": "999999","sid": reader}),
            )
            .await
            .expect("a blocked read is a successful call");
        let body = blocked(&result);
        assert_eq!(body["attempted"], "999999");
        assert!(
            body["candidates"]
                .as_array()
                .expect("candidates key")
                .is_empty(),
            "nothing resembles a message id: {body}"
        );

        let sent = send(&jojobot, "kappa", "epsilon", "the parcel").await;
        let nobody = |id: serde_json::Value| {
            let jojobot = &jojobot;
            async move {
                let answer = jojobot
                    .call("read_message", json!({"message_id": id}))
                    .await;
                blocked(&answer.expect("a blocked read is a successful call"))
            }
        };
        let unknown = nobody("999999".into()).await;
        assert_eq!(unknown["refusal_code"], "NoBoxFor", "{unknown}");
        assert_eq!(
            unknown,
            nobody(sent["id"].clone()).await,
            "an id that names a message is answered the same"
        );
    }
}
