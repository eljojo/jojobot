//! `retract` — Take back a record: one way, never reversed, and nothing is removed.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

mod descriptions;

use super::written::scan;
use super::*;
use jojobot_domain::log::claims::{Reads, turn::Turn};
use serde_json::json;

/// Arguments to `retract`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct RetractArgs {
    /// The claim's global address, `kind:slug#local-id` — exactly as `recall`
    /// or a search hit returned it.
    pub(crate) address: String,
    /// Why it is being taken back, in one line. Optional — worth giving: a
    /// claim marked taken-back with no account of why is hard for a later
    /// reader to tell from damage. Left out, the retraction says plainly that
    /// no reason was given rather than inventing one. A mention in it is stored
    /// as the mark of what it names, and a name that resolves to nothing
    /// refuses the call.
    #[serde(default)]
    pub(crate) reason: Option<String>,
    /// **The day the claim was taken back**, `YYYY-MM-DD`. Defaults to the day
    /// your run is in.
    ///
    /// A retraction leaves a claim of its own, and this is the day THAT
    /// claim was made. **The day an operator changed their mind is the fact a
    /// later reader most wants about a retraction**, and it is not always the
    /// day the call is made — a session catching up on last week says so here.
    #[serde(default)]
    pub(crate) recorded_at: Option<String>,
    #[schemars(description = crate::arguments::clauses::sid_clause!())]
    #[serde(default)]
    pub(crate) sid: Option<String>,
    #[schemars(description = crate::arguments::clauses::request_id_clause!())]
    // Read by the dispatch from the raw arguments, before the verb runs; the field
    // is here so the verb publishes the argument.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) request_id: Option<String>,
}

impl Jojobot {
    /// **`Some` refusal when `given` is the id of a message jojobot holds.**
    /// A message is not a record at an address, so `retract` cannot take it
    /// back. The refusal names `post_message` with `supersedes`, the one way to
    /// replace or withdraw a message that was sent.
    async fn refuses_a_message_id(&self, given: &str) -> Option<Answer> {
        let id = jojobot_domain::mailbox::MessageId(given.trim().to_string());
        jojobot_domain::mailbox::validate_message_id(&id).ok()?;
        let held = self.mailboxes.message_by_id(&id).await.ok().flatten()?;
        Some(crate::mailboxes::mailbox_blocked_body(
            "RefusesAMessageId",
            held.id.as_str(),
            None,
            format!(
                "Nothing was written. '{}' is the id of a message, and retract takes back a \
                 record at an address like person:milhouse#3. A sent message is never deleted or \
                 edited. To replace or withdraw one you sent, call post_message again to the same \
                 box with supersedes set to this id: the new message replaces it, and a reader \
                 who has not yet read the original is not handed it.",
                held.id
            ),
        ))
    }
}

/// Take back one addressed record, and record why.
impl Jojobot {
    pub(crate) fn retract_router() -> ToolRouter<Self> {
        ToolRouter::new().with_route((Self::retract_tool_attr(), Self::retract))
    }

    #[tool]
    #[doc = descriptions::description!()]
    pub(crate) async fn retract(
        &self,
        Parameters(args): Parameters<RetractArgs>,
    ) -> Result<Answer, McpError> {
        Halt::settle(self.retract_call(args).await)
    }

    async fn retract_call(&self, args: RetractArgs) -> Result<Answer, Halt> {
        let call = self.writing("retract", args.sid.as_deref()).await?;
        let address = match FactAddress::parse(&args.address) {
            Ok(address) => address,
            Err(e) => {
                let refused = self.refuses_a_message_id(&args.address).await;
                return Err(refused.map_or_else(|| crate::answer::lane_error(e).into(), Halt::from));
            }
        };
        let date = call.day(args.recorded_at.as_deref()).await?;
        let (named, reason) = (address.clone(), args.reason.clone());
        let decide = move |turn: &mut Turn<'_>| {
            let home = Reads::served_address_in(&turn.now, &named)?.home;
            let before = scan(&turn.now, &home)?;
            let (retracted, record) = turn.retract(&named, reason.as_deref(), date)?;
            let after = scan(&turn.now, &home)?;
            let facts = [turn.fact(&retracted)?, turn.fact(&record)?];
            let built_on = Reads::built_on_from(&turn.now, &facts[0].address())?;
            let landed = json!({"address": named.to_string()}).to_string();
            Ok(((facts, before, after, built_on), landed))
        };
        let slot = super::declined::TokenSlot::default();
        let done = self.in_a_turn(&call, decide).await;
        let ([retracted, record], before, after, built_on) =
            done.map_err(|refused| refused.halt(call.verb, &slot))?;
        let address = retracted.address();
        call.beat(&address.to_string()).await;
        let body = json!({
            "retracted": fact_json(&retracted, date, None),
            "retraction": fact_json(&record, date, None),
            "built_on_this": built_on
                .iter()
                .map(|fact| json!({
                    "address": fact.address().to_string(),
                    "subject": fact.subject.as_str(),
                    "content": fact.content,
                    "status": fact.status.as_token(),
                }))
                .collect::<Vec<_>>(),
        });
        let mut layers =
            crate::changed::Changed::of_thing(before.as_ref(), after.as_ref()).layers();
        let has = after.map(|scan| scan.fields).unwrap_or_default();
        let had = before.into_iter().flat_map(|scan| scan.fields.into_keys());
        let gone = had.filter(|key| !has.contains_key(key)).collect();
        layers.extend(crate::answer::left_the_thing_layers(gone));
        let line = what_a_retraction_left_standing(&address, &built_on);
        layers.extend(crate::answer::postcondition_layers(line));
        layers.extend(call.claims_taught().await);
        Ok(call.receipt(body, layers))
    }
}

/// **What a caller's own retraction did, and what it did not do.**
///
/// ⚠️ **It does not remove the record.** The claim stays in the store, comes
/// back from a plain read marked as taken back, and keeps the edge it drew —
/// so a caller answering from a walk still arrives at it. Nothing else on this
/// surface says that, and an agent that assumes otherwise reads a withdrawn
/// claim as a standing one.
///
/// The claims resting on it are named because nothing here changes them: what
/// to do about a claim built on a withdrawn one is a judgement, and jojobot
/// makes none.
fn what_a_retraction_left_standing(address: &FactAddress, built_on: &[Fact]) -> String {
    let resting = if built_on.is_empty() {
        String::new()
    } else {
        format!(
            " {} claims were worked out from it and are unchanged; deciding what they are worth \
             now is yours.",
            built_on.len()
        )
    };
    format!(
        "{address} is marked as taken back. It is still stored, a read still returns it, and it \
         still carries the edge it drew, so a walk arriving along that edge still reaches it.\
         {resting}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use crate::harness::*;
    use crate::memory::testing::{ensure, recall_args};
    use serde_json::json;

    /// **Taking a claim back says what still stands, and the same case proves
    /// the sentence true.**
    ///
    /// ⚠️ **The model an agent arrives with is that a retraction removes the
    /// claim. It does not.** The record stays in the store, comes back from a
    /// plain `recall` marked `archived`, and an edge on it still reaches
    /// whatever it pointed at — now saying so, which
    /// [`a_walk_says_the_claim_behind_a_link_was_taken_back`] is about.
    ///
    /// **The line and the behaviour are asserted together on purpose.** A
    /// postcondition is prose the caller cannot check, so a case that pinned
    /// only the wording would keep passing on the day the behaviour changed
    /// underneath it — which is the one failure that makes this line worse
    /// than none.
    /// 🚨 **A walk says when the claim behind a link was taken back, through
    /// the surface a caller actually holds.**
    ///
    /// The resolver computes the marker and the shared contract proves it
    /// survives the store. **Neither says a caller can see it.** A walk is
    /// where an agent meets a retracted claim without ever reading the record,
    /// so the rendering is the half that decides whether the capability
    /// exists — and a build that computed the marker and dropped it on the
    /// wire would pass both of the others.
    ///
    /// **Marked, never filtered**, and both halves in one read: the standing
    /// claim's link carries nothing, the withdrawn one's says so. The negative
    /// alone would pass on a build where no link is ever marked.
    #[tokio::test]
    async fn a_walk_says_the_claim_behind_a_link_was_taken_back() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        ensure(&jojobot, "event:birthday-party").await;
        ensure(&jojobot, "person:beta").await;
        let attending = |who: &str, said: &str| {
            with_args(
                capture_args(who, said),
                json!({"sid": sid.clone(),"shape": "attendance","object": "event:birthday-party"}),
            )
        };
        capture_ok(&jojobot, attending("person:alpha", "was at the party")).await;
        let withdrawn = capture_ok(&jojobot, attending("person:beta", "was at the party")).await;
        jojobot
            .call("retract", json!({"address": address_of(&withdrawn),"reason": "was somewhere else that day","sid": sid.clone()}))
            .await
            .expect("the retraction lands");

        let walked = json_of(
            &jojobot
                .call("recall", with_args(recall_args("event:birthday-party"), json!({"follow": {"shape": "attendance","direction": "in"},"sid": sid.clone()})))
                .await
                .expect("a walk from the party"),
        );
        let via = |handle: &str| {
            walked["objects"][0]["connected"]
                .as_array()
                .unwrap_or_else(|| panic!("the walk reached its guests: {walked}"))
                .iter()
                .find(|o| o["id"] == handle)
                .unwrap_or_else(|| panic!("{handle} was not reached at all: {walked}"))["via"]
                .clone()
        };
        assert!(
            via("person:alpha").get("retracted").is_none(),
            "the claim that stands draws a link nothing marks: {walked}",
        );
        assert!(
            via("person:beta").get("retracted").is_some(),
            "the withdrawn claim is still reached, and its link says so on the wire: {walked}",
        );
    }

    #[tokio::test]
    async fn a_retraction_says_what_still_stands_and_the_store_agrees() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        ensure(&jojobot, "place:shelbyville").await;
        let claim = capture_ok(
            &jojobot,
            with_args(
                capture_args("person:alpha", "was living in Shelbyville that spring"),
                json!({"sid": sid.clone(),"shape": "location","object": "place:shelbyville"}),
            ),
        )
        .await;
        let address = address_of(&claim);

        let body = json_of(
            &jojobot
                .call("retract", json!({"address": address.clone(),"reason": "he was never there","sid": sid.clone()}))
                .await
                .expect("the retraction lands"),
        );
        let line = body["postcondition"]
            .as_str()
            .unwrap_or_else(|| panic!("a write states what now stands: {body}"))
            .to_string();
        assert!(
            line.contains(&address),
            "the line has to name the record this took back: {body}",
        );

        // ⭐ **The half a constant cannot produce.** Nothing was worked out
        // from that claim, so the line says nothing about derived claims —
        // while a retraction that DOES have claims resting on it names how
        // many, because nothing here changes them and the caller has to decide
        // what they are worth. One sentence for both would tell the first
        // caller about work that does not exist.
        let source = capture_ok(
            &jojobot,
            with_args(
                capture_args("person:alpha", "the ferry moved to the north pier"),
                json!({"sid": sid.clone()}),
            ),
        )
        .await;
        capture_ok(
            &jojobot,
            with_args(
                capture_args("person:alpha", "so the crossing is longer"),
                json!({"sid": sid.clone(),"derived_from": address_of(&source)}),
            ),
        )
        .await;
        let rested_on = json_of(
            &jojobot
                .call("retract", json!({"address": address_of(&source),"reason": "the ferry moved back","sid": sid.clone()}))
                .await
                .expect("the retraction lands"),
        );
        let with_dependants = rested_on["postcondition"]
            .as_str()
            .expect("a write states what now stands")
            .to_string();
        assert!(
            with_dependants.contains('1'),
            "a claim was worked out from this one and the line does not say so: {rested_on}",
        );
        assert_ne!(
            line, with_dependants,
            "one sentence for both, so the first retraction was told about derived claims that \
             do not exist: {rested_on}",
        );

        // ⭐ **What the line claims, checked against the store in the same
        // case.** The record is still there, still readable, and marked.
        let read_back = json_of(
            &jojobot
                .call("recall", recall_args("person:alpha"))
                .await
                .expect("recall ok"),
        );
        let kept = read_back["objects"][0]["facts"]
            .as_array()
            .expect("the records on the thing")
            .iter()
            .find(|f| f["address"] == address.as_str())
            .unwrap_or_else(|| panic!("a plain recall still returns it: {read_back}"));
        assert_eq!(
            kept["status"], "archived",
            "it comes back marked rather than gone: {read_back}",
        );
        assert!(
            kept["edge"].is_object(),
            "and it still carries the edge a walk follows, which is the half the line exists to \
             say: {read_back}",
        );
    }

    /// **Taking a claim back says what was built on it.**
    ///
    /// That question is asked at exactly this moment and had no answer at all:
    /// the pointer runs from a claim to its source and nothing could follow it
    /// the other way. **Nothing here changes those claims** — what to do about
    /// a claim resting on a withdrawn one is a judgement, and jojobot makes
    /// none — but a caller cannot make it without being told they exist.
    ///
    /// **Paired with a retraction that rests under nothing**, which must come
    /// back with an empty list rather than with the other claim: without that
    /// half this passes against a build that names every claim in the store.
    #[tokio::test]
    async fn taking_a_claim_back_names_what_was_built_on_it() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        let source = capture_ok(
            &jojobot,
            with_args(
                capture_args("person:alpha", "the ferry moved to the north pier"),
                json!({"sid": sid.clone()}),
            ),
        )
        .await;
        let unrelated = capture_ok(
            &jojobot,
            with_args(
                capture_args("person:alpha", "the bridge is closed on Sundays"),
                json!({"sid": sid.clone()}),
            ),
        )
        .await;
        let built = capture_ok(
            &jojobot,
            with_args(
                capture_args("person:alpha", "so the crossing is longer"),
                json!({"sid": sid.clone(),"derived_from": address_of(&source)}),
            ),
        )
        .await;

        let taken_back = jojobot
            .call("retract", json!({"address": address_of(&source),"reason": "the ferry moved back","sid": sid.clone()}))
            .await
            .expect("the retraction lands");
        let body = json_of(&taken_back);
        assert_eq!(
            body["built_on_this"]
                .as_array()
                .expect("the claims standing on it")
                .iter()
                .map(|claim| claim["address"].as_str().expect("an address"))
                .collect::<Vec<_>>(),
            vec![address_of(&built)],
            "taking a claim back does not say what was built on it: {body}",
        );

        // The other retraction: nothing rests on it, and the answer says so
        // rather than leaving the caller to infer it from a missing key.
        let alone = jojobot
            .call(
                "retract",
                json!({"address": address_of(&unrelated),"reason": "it reopened","sid": sid}),
            )
            .await
            .expect("the retraction lands");
        let body = json_of(&alone);
        assert_eq!(
            body["built_on_this"].as_array().map(Vec::len),
            Some(0),
            "a claim nothing rests on names claims anyway: {body}",
        );
    }

    use crate::memory::testing::*;

    /// **A retraction that landed is answered as one when a read after the write
    /// fails** (rule 130). The record is taken back, so the answer is the receipt with
    /// the read named in `reads_left`; a refusal that says to retry would send the
    /// caller to a resend that meets an already-retracted claim. A State that cannot
    /// answer fails a call at its first read, so the gate fails every read from the
    /// Nth on, and the first N that lets the retraction land is the one the case
    /// reads.
    #[tokio::test]
    async fn a_retraction_whose_later_read_fails_is_still_answered_as_landed() {
        let mut said = false;
        for from in 0..30 {
            let (healthy, blind, _) =
                crate::memory::testing::healthy_and_failing_reads(move |read| read >= from);
            let sid = crate::harness::writing_as(&healthy);
            ensure(&healthy, "person:alpha").await;
            let address = a_record(&healthy, "the ferry moved to the north pier").await;
            let Ok(answered) = blind
                .call(
                    "retract",
                    with_args(
                        retract_args(&address, "the ferry moved back"),
                        json!({"sid": sid}),
                    ),
                )
                .await
            else {
                continue;
            };
            let body = json_of(&answered);
            if body["status"] == "blocked" || body.get("retracted").is_none() {
                continue;
            }
            let kept = healthy
                .reads
                .recall(&EntityId("person:alpha".into()))
                .expect("reads");
            assert!(
                kept.iter().any(|fact| fact.is_retraction()),
                "the retraction is stored: {kept:?}"
            );
            let left = left_unworked(&body).contains(&"built_on_this".to_string());
            assert!(
                left || body.get("built_on_this").is_some(),
                "reads from {from} failed and the receipt neither lists what rests on the claim nor says it did not: {body}"
            );
            said |= left;
        }
        assert!(
            said,
            "no read count let the retraction land and failed the read after it"
        );
    }

    /// Capture a record and hand back its address.
    async fn a_record(jojobot: &Jojobot, content: &str) -> String {
        address_of(&capture_ok(jojobot, capture_args("person:alpha", content)).await)
    }

    fn retract_args(address: &str, reason: &str) -> serde_json::Value {
        json!({"address": address.to_string(),"reason": reason.to_string(),"sid": crate::harness::TEST_SID})
    }

    /// 🚨 **A retraction happens on a day, and the caller says which.**
    ///
    /// A retraction leaves a dated record of its own, and this verb used to
    /// stamp it with the day the CALL happened — the one write on this surface
    /// whose day was not the caller's to give. A date says when a thing is
    /// TRUE OF, not when somebody typed it, and the day an operator changed
    /// their mind is the fact a later reader most wants about a retraction.
    ///
    /// **Both halves.** A day given is the day carried, and no day given is
    /// still today — without the second, a build that ignored the argument
    /// entirely would satisfy the first.
    #[tokio::test]
    async fn a_retraction_carries_the_day_it_is_given_and_today_when_it_is_not() {
        let jojobot = handler();

        let address = a_record(&jojobot, "the club meets on Tuesdays").await;
        let said = json_of(
            &jojobot
                .call(
                    "retract",
                    with_args(
                        retract_args(&address, "it never met on Tuesdays"),
                        json!({"recorded_at": "2026-07-05"}),
                    ),
                )
                .await
                .expect("the retraction lands"),
        );
        assert_eq!(
            said["retraction"]["recorded_at"], "2026-07-05",
            "the retraction carries the day the call happened rather than the day it is \
             about: {said}"
        );

        let other = a_record(&jojobot, "the club meets on Wednesdays").await;
        let undated = json_of(
            &jojobot
                .call("retract", retract_args(&other, "it never met then either"))
                .await
                .expect("the retraction lands"),
        );
        let today = jiff::Timestamp::now()
            .to_zoned(jiff::tz::TimeZone::UTC)
            .date()
            .to_string();
        assert_eq!(
            undated["retraction"]["recorded_at"], today,
            "a retraction given no day stopped being stamped with today: {undated}"
        );
    }

    /// **The whole verb in one pass**: the record stays and is marked, the
    /// reason lands beside it as a record of its own, and both come back.
    #[tokio::test]
    async fn retracting_a_record_marks_it_and_answers_with_both_rows() {
        let jojobot = handler();
        let address = a_record(&jojobot, "moved to the 14th").await;

        let body = json_of(
            &jojobot
                .call("retract", retract_args(&address, "it was rebooked twice"))
                .await
                .expect("retract ok"),
        );
        assert_eq!(body["retracted"]["address"], address.as_str());
        assert_eq!(body["retracted"]["status"], "archived");
        assert_eq!(
            body["retracted"]["content"], "moved to the 14th",
            "marked, not edited"
        );
        assert_eq!(body["retraction"]["content"], "it was rebooked twice");
        assert_eq!(
            body["retraction"]["fields"]["retracts"],
            address.as_str(),
            "the account names what it takes back"
        );

        // **The "out of a default search" half is NOT asserted here**, and the
        // first draft of this test asserted it anyway. This handler has no
        // search index, so `search` returns nothing whatever the state of the
        // record — a `!contains` over it passes for the wrong reason and would
        // go on passing if retraction stopped hiding anything at all. It lives
        // in the search contract instead, where the index is real:
        // `search_excludes_a_retracted_record_by_default`.
    }

    /// **A reason too long to be read back takes nothing back**: the account it would make is held
    /// to the size every claim is.
    #[tokio::test]
    async fn a_reason_past_one_answer_takes_nothing_back() {
        let jojobot = handler();
        let address = a_record(&jojobot, "moved to the 14th").await;
        let long = "it was rebooked ".repeat(4_000);
        let refused = jojobot.call("retract", retract_args(&address, &long)).await;
        let refused = json_of(&refused.expect("a refusal is an answer"));
        assert_eq!(refused["refusal_code"], "ClaimTooLarge", "{refused}");
        let again = jojobot
            .call("retract", retract_args(&address, "rebooked"))
            .await;
        assert_eq!(
            json_of(&again.expect("retract ok"))["retracted"]["status"],
            "archived"
        );
    }

    /// **Any record can be taken back**, because there is one class of record.
    ///
    /// The refusal that stood here read the class off a label the writer
    /// chose, so whether a claim could be taken back depended on a word rather
    /// than on the claim. Editing in place is still the usual move for
    /// something that turned out false, and it is a choice the caller makes.
    #[tokio::test]
    async fn retracting_a_plain_record_is_accepted() {
        let jojobot = handler();
        let captured =
            capture_ok(&jojobot, capture_args("person:alpha", "plays the theremin")).await;
        let address = address_of(&captured);

        let body = json_of(
            &jojobot
                .call("retract", retract_args(&address, "turns out not"))
                .await
                .expect("retract ok"),
        );
        assert_ne!(body["status"], "blocked", "{body}");
        assert_eq!(body["retracted"]["address"], address.as_str());
        assert_eq!(body["retracted"]["status"], "archived");

        // …and the mark is on the record a later reader takes.
        let recalled = json_of(
            &jojobot
                .call(
                    "recall",
                    with_args(
                        recall_args("person:alpha"),
                        json!({"sid": crate::harness::TEST_SID}),
                    ),
                )
                .await
                .expect("recall ok"),
        );
        assert_eq!(
            recalled["objects"][0]["facts"][0]["status"], "archived",
            "{recalled}"
        );
    }

    /// **A retraction is the last word on what it takes back.** Retracting one
    /// would be the reversal the one-way rule exists to forbid, so it is
    /// refused — and the refusal survives the class going, because the marker
    /// is a reserved key on the record rather than a label somebody typed.
    #[tokio::test]
    async fn retracting_a_retraction_is_blocked() {
        let jojobot = handler();
        let address = a_record(&jojobot, "it happened").await;
        let taken_back = json_of(
            &jojobot
                .call("retract", retract_args(&address, "it did not"))
                .await
                .expect("the first retraction lands"),
        );
        let account = taken_back["retraction"]["address"]
            .as_str()
            .expect("the account has an address of its own")
            .to_string();

        let refused = blocked(
            &jojobot
                .call("retract", retract_args(&account, "and neither did that"))
                .await
                .expect("a refusal is an answer, not a protocol failure"),
        );
        assert_eq!(refused["wrote"], false, "{refused}");
        assert!(
            refused["how_to_proceed"]
                .as_str()
                .expect("advice")
                .contains("retraction"),
            "the refusal must say which record it is refusing: {refused}"
        );
    }

    /// **One way, on the surface too.** A second retraction and an edit back to
    /// active are the same wish wearing two faces, and both are refused.
    #[tokio::test]
    async fn a_retracted_record_cannot_be_retracted_again_or_edited_back() {
        let jojobot = handler();
        let address = a_record(&jojobot, "it happened").await;
        jojobot
            .call("retract", retract_args(&address, "it did not"))
            .await
            .expect("the first retraction lands");

        let again = blocked(
            &jojobot
                .call("retract", retract_args(&address, "again"))
                .await
                .expect("an answer"),
        );
        assert!(
            again["how_to_proceed"]
                .as_str()
                .expect("advice")
                .contains("one-way"),
            "{again}"
        );

        let edited = blocked(
            &jojobot
                .call(
                    "update_fact",
                    with_args(update_args(&address), json!({"status": "active"})),
                )
                .await
                .expect("an answer"),
        );
        assert_eq!(edited["wrote"], false);

        let recalled = json_of(
            &jojobot
                .call(
                    "recall",
                    with_args(
                        recall_args("person:alpha"),
                        json!({"sid": crate::harness::TEST_SID}),
                    ),
                )
                .await
                .expect("recall ok"),
        );
        assert_eq!(
            recalled["objects"][0]["facts"][0]["status"], "archived",
            "neither one moved it: {recalled}"
        );
    }

    /// A malformed address is a protocol error; one that names nothing is a
    /// blocked answer carrying the addresses that do exist — the same split
    /// every addressed verb makes.
    #[tokio::test]
    async fn a_malformed_address_errors_and_a_missed_one_is_blocked() {
        let jojobot = handler();
        a_record(&jojobot, "the only record here").await;

        let err = jojobot
            .call("retract", retract_args("not-an-address", "nope"))
            .await
            .expect_err("a string that is no address is a malformed call");
        assert_eq!(err.code, ErrorCode::INVALID_PARAMS);

        let missed = blocked(
            &jojobot
                .call("retract", retract_args("person:alpha#f99", "nope"))
                .await
                .expect("an address that names nothing is an answer"),
        );
        assert_eq!(missed["attempted"], "person:alpha#f99");
        assert!(
            missed["how_to_proceed"]
                .as_str()
                .expect("advice")
                .contains("person:alpha#f1"),
            "the addresses that DO exist are what makes this repairable: {missed}"
        );
    }

    /// **Retracting is archiving by another name**, so it faces the same
    /// role-field guard `update_fact`'s own archive path does: taking back
    /// the record that carries a role's holder or claimed_at would remove
    /// both from the fold without this call ever naming either key. Paired
    /// with the claim path itself: a renewal through the boot door still
    /// moves the claim after the refusal.
    #[tokio::test]
    async fn retract_refuses_to_archive_a_roles_own_fields() {
        let memory = crate::harness::Served::bare();
        let jojobot = handler_on(&memory);
        make_bot(&jojobot, "gamma").await;
        let booted = json_of(
            &jojobot
                .call(
                    "start_here",
                    json!({"claim": "dev-dispatch","bot": "gamma"}),
                )
                .await
                .expect("start_here ok"),
        );
        let sid = sid_of(&booted).expect("a handle");
        assert_eq!(booted["session"]["claim"]["status"], "taken", "{booted}");

        let claim_address = jojobot
            .reads
            .recall(&EntityId("role:dev-dispatch".into()))
            .expect("recall ok")
            .into_iter()
            .find(|fact| fact.fields.contains_key("holder"))
            .expect("the claim left a fact carrying its own fields")
            .address()
            .to_string();

        let refused = blocked(
            &jojobot
                .call(
                    "retract",
                    retract_args(&claim_address, "trying to clear the way"),
                )
                .await
                .expect("a refusal is an answer, not a protocol failure"),
        );
        assert_eq!(refused["wrote"], false, "{refused}");

        let after = jojobot
            .reads
            .fields(&EntityId("role:dev-dispatch".into()))
            .expect("fields ok");
        assert_eq!(
            after.get("holder"),
            Some(&run_name(&jojobot, &sid)),
            "the claim's own holder must survive the refused retraction: {after:?}"
        );

        crate::session::testing::age_role_lease(&memory, "dev-dispatch", 10);
        let claimed_at_before = jojobot
            .reads
            .fields(&EntityId("role:dev-dispatch".into()))
            .expect("fields ok")
            .get("claimed_at")
            .cloned()
            .expect("the aged moment is there");
        crate::session::testing::journal_entry(&jojobot, &sid, "kept working past the refusal")
            .await;
        let renewed = jojobot
            .reads
            .fields(&EntityId("role:dev-dispatch".into()))
            .expect("fields ok");
        assert_ne!(
            renewed.get("claimed_at"),
            Some(&claimed_at_before),
            "the claim path must still renew once the side door is closed: {renewed:?}"
        );
    }

    /// An unknown home reaches the unknown-entity answer rather than a role-field refusal.
    #[tokio::test]
    async fn retract_of_an_unknown_home_gets_the_unknown_entity_answer() {
        let jojobot = handler();
        let refused = blocked(
            &jojobot
                .call(
                    "retract",
                    retract_args("person:contract-ghost#f1", "no such thing"),
                )
                .await
                .expect("a refusal is an answer, not a protocol failure"),
        );
        assert_eq!(refused["wrote"], false, "{refused}");
        assert_eq!(refused["attempted"], "person:contract-ghost", "{refused}");
    }

    /// **A role's own record cannot be taken back through the handle its bot
    /// wore before a rename.** The guard looks the record up by the address
    /// the caller typed, and a facts read serves the current handle, so a
    /// former-handle address matched nothing and the guard passed. Paired with
    /// the same act on an ordinary claim through the former handle, which lands.
    #[tokio::test]
    async fn retract_refuses_a_role_record_addressed_by_a_former_handle() {
        let jojobot = handler();
        let (claim, ordinary) =
            crate::memory::testing::a_role_and_an_ordinary_claim_under_a_former_handle(&jojobot)
                .await;
        assert!(claim.starts_with("role:dev-dispatch#"), "{claim}");

        let refused = blocked(
            &jojobot
                .call("retract", retract_args(&claim, "trying to clear the way"))
                .await
                .expect("a refusal is an answer, not a protocol failure"),
        );
        assert_eq!(refused["wrote"], false, "{refused}");
        let after = jojobot
            .reads
            .fields(&EntityId("role:dev-desk".into()))
            .expect("fields ok");
        assert!(
            after.contains_key("holder"),
            "the claim's holder left the fold through a former handle: {after:?}"
        );

        let landed = json_of(
            &jojobot
                .call("retract", retract_args(&ordinary, "it did not happen"))
                .await
                .expect("retract ok"),
        );
        assert_eq!(landed["retracted"]["status"], "archived", "{landed}");
    }

    /// **A retraction resolves the one handle it is about, and never lists
    /// every entity to do it.** The role-field guard needs the record's own
    /// claims, which one targeted read answers; listing the whole store for
    /// that read made every retraction cost the size of the store. Paired with
    /// the retraction landing, so a count of zero cannot be a call that never
    /// ran.
    #[tokio::test]
    async fn a_retraction_does_not_list_every_entity_to_resolve_one_handle() {
        let jojobot = handler();
        let listings = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = listings.clone();
        let jojobot = jojobot
            .clone()
            .with_reads(jojobot.reads.clone().with_read_fault(move |read| {
                if read == "list_entities" {
                    counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                Ok(())
            }));
        for handle in ["person:alpha", "person:beta", "person:delta"] {
            ensure(&jojobot, handle).await;
        }
        let held = capture_ok(&jojobot, capture_args("person:alpha", "was at the party")).await;

        let before = listings.load(std::sync::atomic::Ordering::SeqCst);
        let landed = json_of(
            &jojobot
                .call(
                    "retract",
                    retract_args(&address_of(&held), "it did not happen"),
                )
                .await
                .expect("retract ok"),
        );
        assert_eq!(landed["retracted"]["status"], "archived", "{landed}");
        assert_eq!(
            listings.load(std::sync::atomic::Ordering::SeqCst),
            before,
            "the retraction listed every entity in the store"
        );
    }

    /// **A retraction names the claim's status and the record it left**, the
    /// two writes it made, and nothing else on the thing.
    #[tokio::test]
    async fn a_retraction_lists_the_claim_status_and_the_retraction_record() {
        use crate::memory::testing::{capture_args, capture_ok};
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        let captured = capture_ok(&jojobot, capture_args("person:bart", "was at the party")).await;
        let address = captured["address"]
            .as_str()
            .expect("an address")
            .to_string();

        let taken_back = json_of(
            &jojobot
                .call(
                    "retract",
                    json!({"address": address.clone(),"reason": "never happened","sid": sid}),
                )
                .await
                .expect("retract ok"),
        );
        let record = taken_back["retraction"]["address"]
            .as_str()
            .unwrap_or_else(|| panic!("the retraction has an address: {taken_back}"));
        let changed = taken_back["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {taken_back}"));
        assert_eq!(changed.len(), 2, "{taken_back}");
        let status = changed
            .iter()
            .find(|c| c["what"] == "status")
            .unwrap_or_else(|| panic!("the status is named: {taken_back}"));
        assert_eq!(status["on"], address.as_str(), "{taken_back}");
        assert_eq!(status["from"], "active", "{taken_back}");
        assert_eq!(status["to"], "archived", "{taken_back}");
        assert!(
            changed
                .iter()
                .any(|c| c["what"] == "created" && c["on"] == record),
            "the retraction record is named by its address: {taken_back}"
        );
    }
}
