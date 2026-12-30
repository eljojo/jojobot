//! `read_mailbox` — Take delivery of everything unprocessed in the caller's own box.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

mod descriptions;

use super::*;
use crate::answer::compose::Answer;

/// Arguments to `read_mailbox`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct ReadMailboxArgs {
    /// **Count what is waiting and take delivery of none of it.** Off by
    /// default: this verb delivers, and a caller that reaches for a delivery
    /// verb wants the delivery.
    ///
    /// Pass `true` to poll. You get the per-state counts of your own box and
    /// its unreadable report, nothing moves out of `new`, and nothing becomes
    /// yours to finish — so a poll that finds an empty box costs nothing and
    /// owes nothing. `new_only` has nothing to say here: no bodies are shipped
    /// either way.
    ///
    /// Draining a whole box makes every message in it yours to finish; use
    /// read_message when you want only one.
    #[serde(default)]
    pub(crate) counts_only: Option<bool>,
    /// Ship bodies only for messages nobody has taken yet — **the default**.
    /// Leftovers, the ones a previous read already handed you, are still owed
    /// but are not shipped again: they are counted under `leftovers`, with the
    /// five oldest ids and `ids_left_out` for the rest, and `read_message` returns
    /// one whole.
    ///
    /// Pass `false` to get those bodies back — the read a consumer makes when
    /// it is recovering from a crash and no longer holds what it was given.
    ///
    /// A message somebody else finished while this delivery was in flight is left
    /// out, so a delivery can be smaller than counts you saw a moment ago. Two
    /// sessions of one bot share its one box, so a delivery taken by one is not
    /// waiting for the other; two workers that must not share a queue are two bots.
    /// Each message may carry `sender_mail_waiting_at_send`, stamped once when it
    /// was posted (see post_message's `sid`; `null` is unknown, never zero), and
    /// `written_by_other_run` when a DIFFERENT run posted it than the one reading,
    /// naming that run and whether it has since ended (`null` when that could not
    /// be read).
    #[serde(default)]
    pub(crate) new_only: Option<bool>,
    #[schemars(description = crate::arguments::clauses::sid_clause!(read))]
    #[serde(default)]
    pub(crate) sid: Option<String>,
}

/// **A call on somebody's own mail that says nobody.**
pub(super) fn nobody_asks() -> Answer {
    let told = format!(
        "Nothing was done. This call carried no `sid`, and a call on a mailbox acts on the box of \
         whoever is asking — so jojobot has nobody to open one for. {ROUTE_TO_A_SID} Then pass the \
         handle on every call. To leave mail in somebody else's box you do not need one of your \
         own: post_message leaves mail in a box without reading that box."
    );
    crate::answer::refuse("NoBoxFor", told, Some("".into()), serde_json::json!({}))
}

/// **Why a caller that is not a bot has no box here**, or nothing for a bot. A run's key can come
/// to name a person, when the bot it booted as is renamed to one, and a person's mail is read on
/// their own page and nowhere else.
pub(super) fn not_a_bot(caller: &Caller) -> Option<Answer> {
    if caller.bot.kind() == Some(EntityKind::BOT) {
        return None;
    }
    let told = format!(
        "Nothing was done, and nothing moved. '{}' is not a bot, and no bot reads a person's \
         mail: a bot reads the box it owns. Mail written to a person is read by that person alone, \
         on a surface that is not this one.",
        caller.bot
    );
    Some(crate::answer::refuse(
        "NoBoxFor",
        told,
        Some("".into()),
        serde_json::json!({}),
    ))
}

/// Take delivery of everything unprocessed in the caller's own box.
/// Take delivery of everything unprocessed in a box.
impl Jojobot {
    pub(crate) fn read_mailbox_router() -> crate::answer::routes::Router<Self> {
        crate::answer::routes::Router::new()
            .with_route((Self::read_mailbox_tool_attr(), Self::read_mailbox))
    }

    #[tool]
    #[doc = descriptions::description!()]
    pub(crate) async fn read_mailbox(
        &self,
        Parameters(args): Parameters<ReadMailboxArgs>,
    ) -> Result<Answer, McpError> {
        let caller = match self.caller(args.sid.as_deref()) {
            Ok(Some(caller)) => caller,
            Ok(None) => return Ok(nobody_asks()),
            Err(refused) => return Ok(refused),
        };
        if let Some(refused) = not_a_bot(&caller) {
            return Ok(refused);
        }
        self.renew_role_claims_after_answer(Some(&caller));
        let own = self
            .reads
            .mail(|post| post.owner(&caller.bot).map(|owner| post.count(owner)));
        let own =
            own.ok_or_else(|| McpError::internal_error("the bot of this run is not held", None))?;
        if args.counts_only.unwrap_or(false) {
            return Ok(Answer::new(counted_json(&own), Vec::new()));
        }
        let new_only = args.new_only.unwrap_or(true);
        let bot = caller.bot.clone();
        let taking = self.on_mail(&caller, move |post, at| {
            post.read_all(&bot, mailbox::TakenBy::Reading, at)
        });
        let delivery = taking.await.map_err(crate::answer::lane_error)?;
        let (delivery, leftovers) = split_leftovers(delivery, new_only);
        let mut rendered = delivery_json(&delivery, new_only);
        // Said beside the mail too: what cannot be read is in no delivery.
        if !own.quarantined.is_empty() {
            rendered["quarantined"] = quarantined_json(&own);
        }
        if delivery.messages.is_empty() && leftovers.is_empty() {
            let (counts, unreadable) = (own.counts, own.quarantined.len());
            let mut left_out = vec![format!("processed mail ({})", counts.processed)];
            left_out.extend(
                (counts.superseded > 0).then(|| format!("superseded mail ({})", counts.superseded)),
            );
            left_out.extend((unreadable > 0).then(|| format!("{unreadable} unreadable messages")));
            let searched = crate::answer::population_line(
                &format!("the unprocessed mail in box {}", box_name(&own.owner)),
                &left_out,
                "read_message takes one message by id, processed ones included; search with \
                 include_mail finds it by its words",
            );
            rendered["searched"] = searched.into();
        }
        self.mark_other_runs(&mut rendered, &delivery, caller.card.as_ref())
            .await;
        self.mark_replaces_seen(&mut rendered, &delivery).await;
        let page = delivery_layer(&mut rendered);
        Ok(Answer::new(rendered, leftovers_layers(&leftovers)).with_rows(page))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use crate::mailboxes::testing::*;
    use serde_json::json;

    /// **A delivery that fits comes with every body whole.** Three long
    /// messages under the ceiling together: each body is the one posted, none is
    /// left out or named, and the answer is under the ceiling.
    #[tokio::test]
    async fn a_delivery_that_fits_carries_every_body_whole() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "theta").await;
        let bodies: Vec<String> = ["a", "b", "c"]
            .iter()
            .map(|letter| letter.repeat(8_500))
            .collect();
        for body in &bodies {
            send(&jojobot, "theta", "epsilon", body).await;
        }
        let delivery = json_of(
            &jojobot
                .call("read_mailbox", json!({"sid": reader}))
                .await
                .expect("read ok"),
        );
        let carried: Vec<&str> = delivery["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .map(|message| message["body"].as_str().expect("a whole body"))
            .collect();
        assert_eq!(carried, bodies);
        assert!(delivery.get("not_shown").is_none());
        assert!(delivery.get("how_to_read").is_none());
        assert!(
            crate::answer::served_len(&delivery) <= jojobot_domain::text::ANSWER_CEILING,
            "the answer is under the ceiling"
        );
    }

    /// **The largest body a post accepts comes whole under the ceiling in an
    /// answer that carries a full status bar.** The reader holds nineteen
    /// messages it has not closed, so the read that takes the long one tells the
    /// pile, and another bot has rewritten its charter. Both blocks are added
    /// after the verb has fitted the delivery, and the served answer, with them,
    /// is under the ceiling with the body whole.
    #[tokio::test]
    async fn the_largest_body_comes_whole_under_the_ceiling_with_a_full_status_bar() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "otto").await;
        for n in 0..19 {
            send(&jojobot, "otto", "epsilon", &format!("earlier {n}")).await;
        }
        let read = || json!({"sid": reader.clone()});
        jojobot.call("read_mailbox", read()).await.expect("read ok");
        let over = json_of(
            &jojobot
                .call("post_message", json!({"to": "otto","sid": crate::harness::as_bot(&jojobot, "epsilon"),"body": "x".repeat(40_000)}))
                .await
                .expect("post_message call ok"),
        );
        let room: usize = over["how_to_proceed"]
            .as_str()
            .and_then(|said| said.split("about ").nth(1))
            .and_then(|rest| {
                rest.chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .ok()
            })
            .expect("the refusal names its room");
        send(&jojobot, "otto", "epsilon", &"x".repeat(room)).await;
        jojobot
            .call(
                "set_charter",
                serde_json::json!({
                    "bot": "bot:otto",
                    "prose": "Holds the plan.",
                    "sid": crate::harness::as_bot(&jojobot, "epsilon"),
                }),
            )
            .await
            .expect("charter ok");

        let native = jojobot.call("read_mailbox", read()).await.expect("read ok");
        let result = jojobot
            .finish_answer(
                native,
                &jojobot.call_context(Some(&reader), "read_mailbox", false),
            )
            .await;
        let served = &result.content[0].as_text().expect("text").text;
        let body: serde_json::Value = serde_json::from_str(served).expect("json");
        assert!(body["status_bar"]["mail_pile"].is_object());
        assert!(body["status_bar"]["charter_changed"].is_object());
        assert_eq!(
            body["messages"][0]["body"].as_str().map(str::len),
            Some(room)
        );
        let size = served.chars().count();
        assert!(
            size <= jojobot_domain::text::ANSWER_CEILING,
            "the served answer with its bar is {size} characters"
        );
    }

    /// **A poll names the mail an earlier read handed over and nobody finished.**
    /// A read message is still owed until it is marked processed, so a poll that
    /// counts it under `read` must also say it is owed, in the same `leftovers`
    /// block a post uses, rather than tell the caller nothing is owed.
    #[tokio::test]
    async fn counting_names_read_mail_still_owed() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "theta").await;
        send(&jojobot, "theta", "epsilon", "the shipment landed").await;
        jojobot
            .call("read_mailbox", json!({"sid": reader.clone()}))
            .await
            .expect("read ok");

        let counted = json_of(
            &jojobot
                .call("read_mailbox", json!({"counts_only": true,"sid": reader}))
                .await
                .expect("counting ok"),
        );
        assert_eq!(counted["counts"]["read"], 1, "got {counted}");
        assert_eq!(
            counted["leftovers"]["count"], 1,
            "the read message is named as still owed: {counted}"
        );
        assert!(
            counted["leftovers"]["how_to_read"].is_string(),
            "the block names the call that returns the owed mail: {counted}"
        );
    }

    /// **Counting is a read, and a read still has to know whose box.** The
    /// refusals are `my_box`'s, unchanged — the point here is that the counting
    /// branch goes through the same gate rather than around it, since a branch
    /// that resolved the box its own way is how the two answers drift apart.
    #[tokio::test]
    async fn counting_with_no_box_to_open_is_refused_exactly_as_a_read_is() {
        let jojobot = mailbox_handler();
        let counted = blocked(
            &jojobot
                .call("read_mailbox", json!({"counts_only": true}))
                .await
                .expect("an answer, not a protocol failure"),
        );
        let how = counted["how_to_proceed"].as_str().expect("advice");
        assert!(
            how.contains("start_here"),
            "an anonymous caller is sent to the door that gives it an identity: {how}"
        );
    }

    /// **A crashed consumer's leftovers are visible as such.** A second read
    /// hands the same message back flagged, rather than as fresh mail.
    #[tokio::test]
    async fn a_redelivered_message_says_it_was_seen_before() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "kappa").await;
        send(&jojobot, "kappa", "epsilon", "the shipment landed").await;
        jojobot
            .call("read_mailbox", json!({"sid": reader.clone()}))
            .await
            .expect("read ok");

        let again = json_of(
            &jojobot
                .call("read_mailbox", json!({"sid": reader.clone()}))
                .await
                .expect("read ok"),
        );
        assert_eq!(again["count"], 0, "nothing is fresh: {again}");
        assert_eq!(again["leftovers"]["count"], 1, "…but it is named: {again}");
        assert!(
            again.get("searched").is_none(),
            "a read with mail owed has not looked through nothing: {again}"
        );

        // The recovery read hands it back whole and flagged.
        let recovery = json_of(
            &jojobot
                .call(
                    "read_mailbox",
                    json!({"new_only": false,"sid": reader.clone()}),
                )
                .await
                .expect("read ok"),
        );
        assert_eq!(recovery["count"], 1);
        assert_eq!(recovery["messages"][0]["seen_before"], true);
    }

    /// **The box is not an argument on the read side: the `sid` says whose it
    /// is.** Reading IS delivery, so a name in the caller's hand is a way to
    /// take somebody else's mail out of `new` and make it theirs-no-longer. The
    /// own-box norm was written in the essay in the strongest words available
    /// and was still only advice, because the parameter was right there. It is
    /// structural now.
    #[tokio::test]
    async fn a_read_opens_the_callers_own_box_and_needs_no_name() {
        let jojobot = mailbox_handler();
        let sid = owning(&jojobot, "gamma").await;
        let theirs_sid = owning(&jojobot, "delta").await;
        send(&jojobot, "gamma", "delta", "for gamma").await;
        send(&jojobot, "delta", "sigma", "not for gamma").await;

        let delivery = json_of(
            &jojobot
                .call("read_mailbox", json!({"sid": sid}))
                .await
                .expect("read ok"),
        );
        assert_eq!(delivery["mailbox"], "gamma");
        assert_eq!(delivery["count"], 1);
        assert_eq!(delivery["messages"][0]["body"], "for gamma");

        // …and the other box was not touched, which is the whole point: a
        // delivery it never took is still waiting in `new` for its own drainer.
        // Counted by ITS OWN drainer, which is the only caller that can see
        // those counts at all — and the right one to ask, since the question is
        // whether delta's mail is still waiting for delta.
        let theirs = json_of(
            &jojobot
                .call(
                    "read_mailbox",
                    json!({"counts_only": true,"sid": theirs_sid}),
                )
                .await
                .expect("counting ok"),
        );
        assert_eq!(theirs["mailbox"], "delta");
        assert_eq!(
            theirs["counts"]["new"], 1,
            "gamma's read must not have taken delivery of delta's mail: {theirs}"
        );
    }

    /// **The safe branch is the DEFAULT, not the documented preference.** A
    /// caller that passes nothing gets the cheap, common read — news whole,
    /// leftovers named but not re-shipped — and pays for the expensive one only
    /// by asking. Prose recommending the cheap option does not help a client
    /// that follows defaults, which is most of them.
    ///
    /// **What makes that safe is that nothing goes silent**, so it is pinned
    /// here rather than left to the description: under the default, a leftover
    /// is still delivered, still counted, still flagged `seen_before`, and
    /// still owed. Only its body is withheld, and it says so.
    #[tokio::test]
    async fn a_read_that_asks_for_nothing_still_hands_over_every_leftover() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "theta").await;
        crate::mailboxes::testing::ensure_bot(&jojobot, "delta").await;
        let held_body = "a long hand-off that stays open until the round closes. ".repeat(40);
        let held = json_of(
            &jojobot
                .call(
                    "post_message",
                    json!({"to": "theta","sid": as_bot(&jojobot, "delta"),"body": held_body.clone()}),
                )
                .await
                .expect("post ok"),
        );
        let held_id = held["id"].as_str().expect("an id").to_string();

        // Delivered once and deliberately not processed.
        json_of(
            &jojobot
                .call("read_mailbox", json!({"sid": reader.clone()}))
                .await
                .expect("read ok"),
        );
        send(&jojobot, "theta", "delta", "and here is the next batch").await;

        // The plain read — no argument, no opinion.
        let plain = json_of(
            &jojobot
                .call("read_mailbox", json!({"sid": reader.clone()}))
                .await
                .expect("read ok"),
        );
        assert_eq!(plain["new_only"], true, "the safe branch is the default");
        assert_eq!(plain["count"], 1, "only the news is shipped: {plain}");
        assert_eq!(
            plain["leftovers"]["count"], 1,
            "the leftover is still counted: {plain}"
        );
        assert_eq!(
            plain["leftovers"]["ids"][0],
            held_id.as_str(),
            "…and named, so it is still owed and still findable: {plain}"
        );
        assert!(
            !plain.to_string().contains("a long hand-off"),
            "…and none of it is shipped again: {plain}"
        );

        let fresh = plain["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .find(|m| m["id"] != held_id.as_str())
            .expect("the fresh message");
        assert_eq!(
            fresh["body"], "and here is the next batch",
            "news is what a plain read is for, so news arrives whole: {fresh}"
        );

        // And the expensive read is still there for the caller who asks.
        let whole = json_of(
            &jojobot
                .call(
                    "read_mailbox",
                    json!({"new_only": false,"sid": reader.clone()}),
                )
                .await
                .expect("read ok"),
        );
        let recovered = whole["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .find(|m| m["id"] == held_id.as_str())
            .expect("still there");
        assert_eq!(
            recovered["body"],
            held_body.trim(),
            "new_only: false is how a crashed consumer gets the body back: {recovered}"
        );
    }

    /// `new_only` changes what is SHIPPED, never what is owed: the leftover is
    /// still in the delivery, still counted, still flagged, still to be marked
    /// processed. Only its body is left out, and it says so.
    ///
    /// What holds the invariant here is the `.find(...).expect(...)` below, not
    /// the count: `count` is `delivery.messages.len()`, so an implementation
    /// that dropped leftovers from the RENDERED list alone would still report
    /// two. The lookup is what fails.
    #[tokio::test]
    async fn new_only_elides_a_leftover_s_body_and_never_its_existence() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "theta").await;
        crate::mailboxes::testing::ensure_bot(&jojobot, "delta").await;
        let held_body = "a long hand-off that stays open until the round closes. ".repeat(40);
        let held = json_of(
            &jojobot
                .call(
                    "post_message",
                    json!({"to": "theta","sid": as_bot(&jojobot, "delta"),"body": held_body.clone()}),
                )
                .await
                .expect("post ok"),
        );
        let held_id = held["id"].as_str().expect("an id").to_string();

        // Take delivery once, and deliberately do NOT process it.
        let first = json_of(
            &jojobot
                .call("read_mailbox", json!({"sid": reader.clone()}))
                .await
                .expect("read ok"),
        );
        assert_eq!(
            first["messages"][0]["body"],
            held_body.trim(),
            "the first read is whole"
        );

        // Fresh mail arrives, and the poll asks for news only.
        send(&jojobot, "theta", "delta", "and here is the next batch").await;
        let poll = json_of(
            &jojobot
                .call(
                    "read_mailbox",
                    json!({"new_only": true,"sid": reader.clone()}),
                )
                .await
                .expect("read ok"),
        );
        assert_eq!(poll["count"], 1, "only the news is shipped: {poll}");
        assert_eq!(poll["new_only"], true);

        assert_eq!(
            poll["leftovers"]["count"], 1,
            "the leftover is STILL counted: {poll}"
        );
        assert_eq!(
            poll["leftovers"]["ids"][0],
            held_id.as_str(),
            "…and named, because what is owed is never silent: {poll}"
        );
        assert!(
            !poll.to_string().contains("a long hand-off"),
            "…and none of its text is shipped again: {poll}"
        );

        let fresh = poll["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .find(|m| m["id"] != held_id.as_str())
            .expect("the fresh message");
        assert_eq!(
            fresh["body"], "and here is the next batch",
            "news is the point of the poll, so news arrives whole: {fresh}"
        );

        // And it is still owed: processing it is still the caller's job.
        let processed = json_of(
            &jojobot
                .call(
                    "mark_processed",
                    json!({"message_id": held_id,"sid": reader.clone()}),
                )
                .await
                .expect("mark ok"),
        );
        assert_eq!(processed["state"], "processed");
    }

    /// **The delivery verbs still ship bodies.** The elision is for the caller
    /// who wrote or already read the text; a consumer taking delivery is being
    /// handed something they have never seen, and that is the whole verb.
    #[tokio::test]
    async fn taking_delivery_still_hands_over_the_whole_body() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "kappa").await;
        send(&jojobot, "kappa", "epsilon", "the shipment landed at dawn").await;

        let delivery = json_of(
            &jojobot
                .call("read_mailbox", json!({"sid": reader.clone()}))
                .await
                .expect("read ok"),
        );
        assert_eq!(
            delivery["messages"][0]["body"],
            "the shipment landed at dawn"
        );
        assert!(
            delivery["messages"][0]["body_elided"].is_null(),
            "nothing was withheld"
        );
    }

    /// A sender's run that has wrapped is named as ended on the message it posted.
    #[tokio::test]
    async fn a_message_from_a_run_that_has_wrapped_says_the_run_ended() {
        let jojobot = mailbox_handler();
        make_bot(&jojobot, "theta").await;
        let run_a = as_bot(&jojobot, "theta");
        jojobot
            .call(
                "journal",
                json!({"entry": "starting work","sid": run_a.clone()}),
            )
            .await
            .expect("journal ok");
        jojobot
            .call(
                "post_message",
                json!({"to": "theta","sid": run_a.clone(),"body": "leaving myself a note"}),
            )
            .await
            .expect("post ok");
        let wrapped = json_of(
            &jojobot
                .call(
                    "wrap_session",
                    json!({"story": "the work is done","sid": run_a}),
                )
                .await
                .expect("wrap ok"),
        );
        assert_ne!(wrapped["status"], "blocked", "{wrapped}");

        let read = json_of(
            &jojobot
                .call("read_mailbox", json!({"sid": as_bot(&jojobot, "theta")}))
                .await
                .expect("read ok"),
        );
        let marked = &read["messages"][0]["written_by_other_run"];
        assert_eq!(marked["ended"], true, "{read}");
    }

    /// 🚨 **An empty delivery names what it looked through.** "Nothing waiting"
    /// and "nothing here at all" are the same empty list without it. The line
    /// names the box, says the processed archive was left out, and names the
    /// call that reads it. Added only to a delivery that came back empty.
    #[tokio::test]
    async fn an_empty_delivery_names_the_box_and_the_archive_it_left_out() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "theta").await;
        let sent = send(&jojobot, "theta", "epsilon", "the shipment landed").await;
        jojobot
            .call("mark_processed", json!({"message_id": sent["id"].as_str().expect("a message id").to_string(),"sid": reader.clone()}))
            .await
            .expect("mark_processed ok");
        let deliver = || json!({"sid": reader.clone()});

        let empty = json_of(
            &jojobot
                .call("read_mailbox", deliver())
                .await
                .expect("read ok"),
        );
        assert_eq!(empty["count"], 0, "{empty}");
        let line = empty["searched"]
            .as_str()
            .expect("an empty delivery names its population");
        assert!(!line.contains('\n'), "one line: {line}");
        assert!(line.contains("theta"), "names the box: {line}");
        assert!(
            line.contains("processed"),
            "names the archive it left out: {line}"
        );
        assert!(
            line.contains("read_message"),
            "names the call that reads it: {line}"
        );

        // The positive: fresh mail is delivered and the answer carries no line.
        send(&jojobot, "theta", "epsilon", "a second shipment").await;
        let full = json_of(
            &jojobot
                .call("read_mailbox", deliver())
                .await
                .expect("read ok"),
        );
        assert_eq!(full["count"], 1, "{full}");
        assert!(
            full["searched"].is_null(),
            "a delivery needs no line: {full}"
        );
    }

    /// **An empty delivery that left out unreadable mail counts it in the
    /// caller's words**, never the retired store's: the box holds messages,
    /// and a line that calls them cards teaches a vocabulary an agent has no
    /// use for (the same retired words the quarantine advice is held to).
    #[tokio::test]
    async fn an_empty_delivery_counts_unreadable_mail_as_messages() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "theta").await;
        let sent = send(&jojobot, "theta", "epsilon", "a count nobody can trust").await;
        jojobot
            .call("mark_processed", json!({"message_id": sent["id"].as_str().expect("a message id").to_string(),"sid": reader.clone(),"quarantine": "the count on this one cannot be trusted"}))
            .await
            .expect("quarantining is an answer");

        let empty = json_of(
            &jojobot
                .call("read_mailbox", json!({"sid": reader}))
                .await
                .expect("read ok"),
        );
        assert_eq!(empty["count"], 0, "{empty}");
        let line = empty["searched"]
            .as_str()
            .expect("an empty delivery names its population");
        assert!(
            line.contains("1 unreadable message"),
            "counts the unreadable mail it left out: {line}"
        );
        for retired in ["card", "board", "column", "label"] {
            assert!(
                !line.to_lowercase().contains(retired),
                "the line teaches the retired store ({retired:?}): {line}"
            );
        }
    }

    /// 🚨 **A default read names what it already handed over, and does not hand
    /// it over again.** Mail read but not finished stays owed, and every poll
    /// used to ship an envelope for each such message again. Now the delivery
    /// carries the fresh mail and a `leftovers` block: how many, which ids, and
    /// the call that returns them. The read a consumer makes to recover after a
    /// crash, `new_only: false`, still returns every message whole and flagged.
    #[tokio::test]
    async fn a_default_read_names_leftovers_by_id_and_ships_only_the_fresh_envelope() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "kappa").await;
        let first = send(&jojobot, "kappa", "epsilon", "the first shipment").await;
        let second = send(&jojobot, "kappa", "epsilon", "the second shipment").await;
        let read = |new_only: Option<bool>| {
            let reader = reader.clone();
            let jojobot = &jojobot;
            async move {
                json_of(
                    &jojobot
                        .call("read_mailbox", json!({"new_only": new_only,"sid": reader}))
                        .await
                        .expect("read ok"),
                )
            }
        };
        let taken = read(None).await;
        assert_eq!(taken["count"], 2, "both were fresh the first time: {taken}");
        assert!(
            taken.get("leftovers").is_none(),
            "nothing was left over yet: {taken}"
        );

        let third = send(&jojobot, "kappa", "epsilon", "the third shipment").await;
        let again = read(None).await;
        assert_eq!(
            again["count"], 1,
            "only the fresh message is shipped: {again}"
        );
        assert_eq!(again["messages"][0]["id"], third["id"], "{again}");
        assert_eq!(again["leftovers"]["count"], 2, "{again}");
        let ids: Vec<&str> = again["leftovers"]["ids"]
            .as_array()
            .expect("the leftovers are named by id")
            .iter()
            .filter_map(|id| id.as_str())
            .collect();
        for owed in [&first, &second] {
            assert!(
                ids.contains(&owed["id"].as_str().expect("an id")),
                "{owed} is named: {again}"
            );
        }
        assert!(
            !again.to_string().contains("the first shipment"),
            "no envelope or opening of a leftover is shipped again: {again}"
        );

        // The recovery read still returns every message whole and flagged.
        let recovery = read(Some(false)).await;
        assert_eq!(recovery["count"], 3, "{recovery}");
        assert!(recovery.get("leftovers").is_none(), "{recovery}");
        assert!(
            recovery.to_string().contains("the first shipment"),
            "new_only false hands the bodies back: {recovery}"
        );
    }

    async fn served_delivery(jojobot: &Jojobot, sid: &str) -> serde_json::Value {
        use rmcp::model::{ClientCapabilities, ClientInfo, Implementation, ProtocolVersion};
        let request = serde_json::from_value(serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "read_mailbox", "arguments": {"sid": sid}},
        }))
        .unwrap();
        let (transport, mut replies) =
            rmcp::transport::OneshotTransport::<rmcp::RoleServer>::new(request);
        let mut info = ClientInfo::new(
            ClientCapabilities::default(),
            Implementation::new("delivery-ceiling-case", "0.0.1"),
        );
        info.protocol_version = ProtocolVersion::V_2024_11_05;
        let server = rmcp::service::serve_directly(jojobot.clone(), transport, Some(info));
        let reply = replies.recv().await.expect("the served delivery answers");
        server.waiting().await.expect("the read request ends");
        let reply = serde_json::to_value(reply).unwrap();
        let body: serde_json::Value = serde_json::from_str(
            reply["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_else(|| panic!("a delivery body: {reply}")),
        )
        .unwrap();
        assert_ne!(body["status"], "blocked", "{body}");
        body
    }

    /// **A delivery counts every key it adds when it cuts, at every size of
    /// box.** Cutting adds `not_shown` and `how_to_read` to the answer after
    /// the messages are chosen. A fill that leaves room for the first and not
    /// the second passes the ceiling by the second, but only when the bodies add
    /// up inside that window, so the size of the body is swept in steps finer
    /// than the window.
    #[tokio::test]
    async fn a_delivery_counts_the_keys_it_adds_when_it_cuts_at_every_size_of_box() {
        for body_len in (800..=1_300).step_by(20) {
            let jojobot = mailbox_handler();
            let sid = owning(&jojobot, "theta").await;
            for _ in 0..25 {
                send(&jojobot, "theta", "epsilon", &"x".repeat(body_len)).await;
            }
            let delivery = served_delivery(&jojobot, &sid).await;
            assert_eq!(
                delivery["status_bar"]["mail_pile"]["read_and_not_closed"],
                25
            );
            let size = crate::answer::served_len(&delivery);
            assert!(
                size <= jojobot_domain::text::ANSWER_CEILING,
                "bodies of {body_len}: the delivery is {size} characters"
            );
            let carried = delivery["messages"].as_array().expect("messages").len();
            let named = delivery["not_shown"]["count"].as_u64().unwrap_or(0) as usize;
            assert_eq!(carried + named, 25, "bodies of {body_len}: {delivery}");
        }
    }

    /// **The characters a delivery may differ from the sum of its parts by**:
    /// the digits of `count` and the brackets of the list the fill did not
    /// render.
    const DELIVERY_EDGE_SLACK: usize = 4;

    /// **A delivery carries as many whole bodies as fit under the ceiling as the
    /// answer is served.** The surface drops null keys from what it ships, so a
    /// delivery filled against each message with its nulls in stops carrying
    /// whole bodies early, by the length of those keys on every message it
    /// carries. The room left over when the cut falls is less than one whole
    /// message, once the room the fill reserves for naming every message at its
    /// widest is given back. The size of the body is swept, because the edge of
    /// the cut has to land at several places.
    #[tokio::test]
    async fn a_delivery_carries_every_whole_body_that_fits_as_the_answer_is_served() {
        let mut cut_at = 0;
        for body_len in (800..=1_300).step_by(10) {
            let jojobot = mailbox_handler();
            let sid = owning(&jojobot, "theta").await;
            for _ in 0..25 {
                send(&jojobot, "theta", "epsilon", &"x".repeat(body_len)).await;
            }
            let mut delivery = served_delivery(&jojobot, &sid).await;
            assert_eq!(
                delivery["status_bar"]["mail_pile"]["read_and_not_closed"],
                25
            );
            crate::answer::strip_nulls(&mut delivery);
            let named = delivery["not_shown"]["count"].as_u64().unwrap_or(0) as usize;
            if named == 0 {
                continue;
            }
            cut_at += 1;
            let served = delivery.to_string().chars().count();
            let carried = delivery["messages"].as_array().expect("messages");
            let whole = carried[0].to_string().chars().count() + 1;
            // The envelope the cut left in place of the first body that did not
            // fit, which took some of the room the whole body could not use.
            let Some(elided) = carried.iter().find(|m| m["body_elided"] == true) else {
                continue;
            };
            let elided = elided.to_string().chars().count() + 1;
            // What the fill reserved for naming every message, less the ids this
            // delivery really names.
            let per_id = delivery["not_shown"]["ids"][0]
                .as_str()
                .expect("a named id")
                .len()
                + 3;
            let unnamed = (25 - named) * per_id;
            let unused = jojobot_domain::text::ANSWER_CEILING as i64 - served as i64;
            assert!(
                unused >= 0,
                "bodies of {body_len}: the delivery is {served} characters"
            );
            assert!(
                unused < (whole + unnamed + DELIVERY_EDGE_SLACK) as i64 - elided as i64,
                "bodies of {body_len}: another whole body of {whole} would have fit: {unused} \
                 characters of the ceiling are unused"
            );
        }
        assert!(cut_at > 5, "the sweep never made the fill cut: {cut_at}");
    }

    /// **A read of a very full box names the oldest left-out ids that fit, and
    /// counts every one.** Closing what it listed, the next read starts at the
    /// oldest message still owed.
    #[tokio::test]
    async fn a_very_full_box_names_the_oldest_ids_that_fit_and_counts_the_rest() {
        let jojobot = mailbox_handler();
        let sid = owning(&jojobot, "theta").await;
        let mut sent = Vec::new();
        for n in 0..2000 {
            let posted = send(&jojobot, "theta", "epsilon", &format!("note {n}")).await;
            sent.push(posted["id"].as_str().expect("an id").to_string());
        }
        let id_of = |value: &serde_json::Value| value.as_str().expect("an id").to_string();
        let first = served_delivery(&jojobot, &sid).await;
        let size = crate::answer::served_len(&first);
        assert!(size <= jojobot_domain::text::ANSWER_CEILING, "{size}");
        assert!(first.get("over_budget").is_none(), "{size}");
        let carried = first["messages"].as_array().expect("messages").len();
        let listed = first["not_shown"]["ids"].as_array().expect("ids");
        assert!(carried > 0, "the oldest message is carried");
        assert_eq!(first["not_shown"]["count"], 2000 - carried);
        let listed: Vec<String> = listed.iter().map(id_of).collect();
        let done = carried + listed.len();
        assert!(done < 2000, "not every id fits");
        assert!(
            size > jojobot_domain::text::ANSWER_CEILING - 100,
            "and no more of them would: {size}"
        );
        assert_eq!(listed, sent[carried..done]);
        // The mail not carried is taken too, so the advice names the two calls that return it.
        let advice = first["not_shown"]["how_to_proceed"]
            .as_str()
            .expect("advice");
        assert!(advice.contains("read_message"), "{advice}");
        assert!(advice.contains("new_only false"), "{advice}");

        for some in sent[..done].chunks(200) {
            jojobot
                .call("mark_processed", json!({"sid": sid, "message_ids": some}))
                .await
                .expect("closed");
        }
        let next = json_of(
            &jojobot
                .call("read_mailbox", json!({"sid": sid, "new_only": false}))
                .await
                .expect("read ok"),
        );
        assert_eq!(next["messages"][0]["id"], sent[done].as_str(), "{next}");
    }

    /// **A delivery counts its own envelope against the ceiling.** The messages
    /// are sized so that twenty whole bodies come to just under the ceiling and
    /// nineteen leave room for everything else the answer carries; a delivery
    /// that spent the whole ceiling on messages would pass it by the envelope.
    /// Every message is still taken, and the ones left out are named.
    #[tokio::test]
    async fn a_delivery_counts_its_own_envelope_against_the_ceiling() {
        let probe = mailbox_handler();
        let sid = owning(&probe, "theta").await;
        send(&probe, "theta", "epsilon", &"x".repeat(500)).await;
        let delivery = served_delivery(&probe, &sid).await;
        let probed = delivery["messages"][0].to_string().chars().count() + 1;

        let one = 1_376usize;
        let body = "x".repeat(500 + one - probed);
        let jojobot = mailbox_handler();
        let sid = owning(&jojobot, "theta").await;
        for _ in 0..25 {
            send(&jojobot, "theta", "epsilon", &body).await;
        }
        let delivery = served_delivery(&jojobot, &sid).await;
        let size = crate::answer::served_len(&delivery);
        // The pile warning is measured with the delivery's own envelope.
        assert_eq!(
            delivery["status_bar"]["mail_pile"]["read_and_not_closed"],
            25
        );
        assert!(
            size <= jojobot_domain::text::ANSWER_CEILING,
            "the delivery is {size} characters"
        );
        let carried = delivery["messages"].as_array().expect("messages").len();
        let named = delivery["not_shown"]["count"].as_u64().unwrap_or(0) as usize;
        assert_eq!(carried + named, 25, "every message is carried or named");
        let counts = counts(&jojobot, "theta").await;
        assert_eq!(counts["counts"]["read"], 25, "all taken: {counts}");
        assert_eq!(counts["counts"]["new"], 0, "{counts}");
    }

    /// **A message that no run stamped is never marked as of another run**, and never as
    /// the reader's own. A message posted by a run carries the mark, beside it.
    #[tokio::test]
    async fn a_message_with_no_run_stamp_carries_no_mark_of_a_run() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "marge").await;
        ensure_bot(&jojobot, "epsilon").await;
        mail_of(&jojobot)
            .leave(jojobot_domain::testing::build_new_message(
                jojobot_domain::memory::EntityId("bot:marge".into()),
                "a message with no run recorded",
                "bot:epsilon",
                jiff::Timestamp::now(),
            ))
            .await;
        send(&jojobot, "marge", "epsilon", "a message a run posted").await;

        let delivery = json_of(
            &jojobot
                .call("read_mailbox", json!({"sid": reader}))
                .await
                .expect("read ok"),
        );
        let marked = |body: &str| {
            delivery["messages"]
                .as_array()
                .expect("the messages")
                .iter()
                .find(|message| message["body"] == body)
                .unwrap_or_else(|| panic!("the message is delivered: {delivery}"))
                .get("written_by_other_run")
                .is_some()
        };
        assert!(marked("a message a run posted"), "{delivery}");
        assert!(!marked("a message with no run recorded"), "{delivery}");
    }

    /// **A delivery says what on the box cannot be read**, beside the mail it hands over.
    #[tokio::test]
    async fn a_delivery_with_mail_names_what_cannot_be_read() {
        let jojobot = mailbox_handler();
        let reader = owning(&jojobot, "theta").await;
        let bad = send(&jojobot, "theta", "epsilon", "a bad count").await;
        jojobot
            .call(
                "mark_processed",
                json!({"message_id": bad["id"], "sid": reader, "quarantine": "not to be trusted"}),
            )
            .await
            .expect("set aside");
        send(&jojobot, "theta", "epsilon", "the kiln is warm").await;

        let delivery = json_of(
            &jojobot
                .call("read_mailbox", json!({"sid": reader}))
                .await
                .expect("read ok"),
        );
        assert_eq!(delivery["count"], 1, "{delivery}");
        assert_eq!(delivery["quarantined"]["count"], 1, "{delivery}");
        assert_eq!(delivery["quarantined"]["ids"][0], bad["id"], "{delivery}");
    }
}

#[cfg(test)]
mod surface_tests;
