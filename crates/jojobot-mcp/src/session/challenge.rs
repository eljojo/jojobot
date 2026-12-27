//! **The operator's code: asking for one, presenting it on a boot, and what a
//! boot is given for it.**
//!
//! A session the operator started by hand has no voucher. It asks for a code for
//! the bot it names; jojobot writes the code into the operator's own mailbox and
//! keeps a challenge of it, written only by its own decision. The session is handed the
//! challenge's handle and never the code. The operator types the code into the
//! session, and the session presents it on its boot: a right code for the
//! assistant is given the root, and a right code for any other bot is given that
//! bot's ordinary voucher.
//!
//! **The hash is keyed** with a key the process draws at startup and never
//! stores, because any bot can read a challenge and a plain hash of eight
//! characters would fall to a guessing run inside the ten-minute window. **The
//! third wrong code voids the challenge.**
//!
//! Nothing here refuses an act for want of a voucher. The gate word the boot
//! answers is read from the vouchers that exist; a later release enforces it.

use crate::Answer;
use hmac::{Hmac, Mac};
use jiff::civil::Date;
use jojobot_domain::challenge::{CODE_LEN, WINDOW};
use jojobot_domain::log::claims::turn::{Asked, Turn};
use jojobot_domain::mailbox::{MailboxName, NewMessage};
use jojobot_domain::memory::filter::Test;
use jojobot_domain::memory::{EntityId, EntityKind, MemoryError};
use jojobot_domain::voucher;
use rmcp::ErrorData as McpError;
use sha2::Sha256;

use crate::Jojobot;
use crate::answer::WayForward;
use crate::caller::handle_declined;
use crate::orientation::instance_zone::{self, OperatorIs};

/// Lower-case hex of the bytes.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A code as it is compared: the operator may type it in either case.
fn normal(code: &str) -> String {
    code.trim().to_lowercase()
}

impl Jojobot {
    /// **The keyed hash of a code**, in hex.
    pub(crate) fn hash_of_code(&self, code: &str) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.registry.challenge_key())
            .expect("a keyed hash takes a key of any length");
        mac.update(normal(code).as_bytes());
        hex(&mac.finalize().into_bytes())
    }

    /// **Ask for a code for `bot`.** The code goes into the operator's box and
    /// nowhere else; the answer names the challenge and carries no code. The
    /// call starts no session.
    pub(crate) async fn ask_for_code(
        &self,
        bot: &EntityId,
        today: Date,
    ) -> Result<Answer, McpError> {
        let declined = |text: String| Ok(handle_declined(bot.as_str(), text));
        let operator = match instance_zone::operator_of(&self.reads).await {
            Ok(OperatorIs::Person(operator)) => operator,
            Ok(OperatorIs::NotAPerson(held)) => {
                return declined(format!(
                    "Nothing was made: {}.",
                    instance_zone::operator_is_not_a_person(&held)
                ));
            }
            Ok(OperatorIs::Nobody) => {
                return declined(format!(
                    "Nothing was made. No person is the operator yet, so there is nobody to send \
                     a code to. The operator is named on the instance's record, topic:instance: {}.",
                    instance_zone::no_operator_yet(),
                ));
            }
            Err(e) => return Ok(self.ask_failed(bot, &e)),
        };
        match self.reads.fields(bot) {
            Ok(_) if bot.kind() == Some(EntityKind::BOT) => {}
            Ok(_) | Err(MemoryError::UnknownEntity { .. }) => {
                return declined(format!(
                    "Nothing was made. '{bot}' is not a bot jojobot knows, so no code is for it. \
                     Name a bot from the snapshot start_here returns."
                ));
            }
            Err(e) => return Ok(self.ask_failed(bot, &e)),
        }
        // A code goes only where a post to the operator would go.
        let mailbox = match self.operator_box_destination(&operator).await {
            Ok((mailbox, _)) => mailbox,
            Err(refused) => return Ok(refused),
        };
        let code = jojobot_domain::handle::draw(CODE_LEN);
        let minutes = WINDOW.as_secs() / 60;
        let message = NewMessage {
            mailbox,
            body: String::new(),
            subject: Some(format!("A code to start a session as {bot}")),
            sender: bot.to_string(),
            sent_at: self.clock().now(),
            in_reply_to: None,
            supersedes: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
        };
        let letter = self.mailboxes.letter(message, Some(operator));
        let (asking, hash) = (bot.clone(), self.hash_of_code(&code));
        let ask = move |turn: &mut Turn<'_>| {
            let body = |challenge: &EntityId| {
                format!(
                    "Code: {code}\nFor: {asking}\nGood for {minutes} minutes. Type it into the \
                     session that asked for it. That session presents it with the challenge \
                     {challenge}.\nIf you did not start a session as {asking}, ignore this message."
                )
            };
            Ok((
                turn.ask_for_code(&asking, hash, today, letter, body)?,
                String::new(),
            ))
        };
        let job = crate::memory::capture_job::engine_capture_job(self.clock());
        match self.decided_without_id(job, None, ask).await {
            Ok(Asked::Sent(challenge)) => Ok(crate::answer::compose::Answer::new(
                serde_json::json!({}),
                Self::challenge_layers(&challenge, bot, minutes),
            )),
            Ok(Asked::Standing { challenge, until }) => Ok(crate::answer::refuse(
                "AskForCode",
                WayForward::retry(format!(
                    "A challenge for {bot} is already issued and is good until {until}. If the \
                     operator received its code, use that code. Otherwise, ask again after that \
                     moment. Three wrong codes void it sooner."
                )),
                Some(serde_json::json!(bot.as_str())),
                serde_json::json!({
                    "pending": {
                        "challenge": challenge.as_str(),
                        "expires_at": until.to_string(),
                    },
                }),
            )),
            Err(error) => Ok(self.ask_failed(bot, &error)),
        }
    }

    /// **Whether a boot needs a voucher yet**, and the one this boot was given.
    pub(crate) fn trust(&self, redeemed: Option<serde_json::Value>) -> serde_json::Value {
        let root = Test::Equals(voucher::ROOT.into());
        let gate = self
            .reads
            .keys_holding(voucher::RIGHT, &root, Some(EntityKind::VOUCHER));
        let (gate, note) = match gate.as_deref() {
            Ok([]) => (
                "ungated",
                "No root has been granted, so every boot is ungated. The first code redeemed for \
                 the assistant turns the gate on.",
            ),
            Ok(_) => (
                "gated",
                "A root voucher exists, so the gate is on. Enforcement is a later release.",
            ),
            Err(error) => {
                tracing::warn!(%error, "the gate could not be read at a boot");
                ("unreadable", "The vouchers could not be read just now.")
            }
        };
        let mut trust = serde_json::json!({ "gate": gate, "note": note });
        if let Some(redeemed) = redeemed {
            trust["redeemed"] = redeemed;
        }
        trust
    }

    /// The answer to a code asked for: one core layer under `challenge`.
    fn challenge_layers(
        handle: &EntityId,
        bot: &EntityId,
        minutes: i64,
    ) -> Vec<crate::answer::compose::Layer> {
        vec![crate::answer::compose::Layer::new(
            "challenge",
            crate::answer::compose::Kind::Core,
            crate::answer::compose::Tier::High,
            "start_here",
            serde_json::json!({
                "handle": handle,
                "bot": bot,
                "valid_for_minutes": minutes,
                "next": format!(
                    "A code is in the operator's box. It is not shown here. When the operator \
                     gives it to you, call start_here with bot {bot}, challenge {handle} and \
                     code set to what they typed. It works once, and the third wrong code voids \
                     the challenge."
                ),
            }),
        )]
    }

    /// The refusal for a store that could not be read while a code was asked for.
    fn ask_failed(&self, bot: &EntityId, e: &MemoryError) -> Answer {
        tracing::warn!(error = %e, %bot, "a code could not be asked for");
        handle_declined(
            bot.as_str(),
            WayForward::memory_store_failure(
                "Nothing was made: the store could not be read or written just now. Ask again \
                 in a moment.",
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use crate::harness::*;
    use jojobot_adapters::testing::log_harness::LogHarness;
    use jojobot_domain::testing::*;

    use serde_json::json;
    use std::sync::Arc;

    fn boot_with_code(bot: &str, challenge: &str, code: &str) -> serde_json::Value {
        json!({"bot": bot,"challenge": challenge,"code": code})
    }

    /// **The hash is keyed, and the key belongs to the process.** The same code
    /// hashes the same for the same registry and differently for another, which
    /// is what makes a restart void every outstanding challenge. A code is
    /// compared as typed in either case and with stray spaces, and two codes that
    /// differ do not hash alike.
    #[test]
    fn the_hash_is_keyed_by_the_registry_and_ignores_case_and_spaces() {
        let one = handler();
        let again = one.clone();
        let other = handler();
        let hash = one.hash_of_code("abcd2345");
        assert_eq!(hash.len(), 64, "a sha256 in hex: {hash}");
        assert!(
            hash.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        assert_eq!(hash, again.hash_of_code(" ABCD2345 "));
        assert_ne!(hash, one.hash_of_code("abcd2346"));
        assert_ne!(
            hash,
            other.hash_of_code("abcd2345"),
            "another registry has another key"
        );
    }

    /// **A code starts one run.** Two boots that present the right code at the same time are
    /// decided one after the other: the first is given the voucher and the second is refused.
    #[tokio::test]
    async fn a_code_presented_twice_at_once_starts_one_run() {
        let jojobot = instance().await;
        let (handle, code) = asked(&jojobot).await;
        let mut args = boot_with_code("gamma", handle.as_str(), &code);
        args["resume"] = json!("new");
        let (one, two) = tokio::join!(
            jojobot.call("start_here", args.clone()),
            jojobot.call("start_here", args.clone()),
        );
        let answers = [one, two].map(|boot| json_of(&boot.expect("an answer")));
        let begun = answers
            .iter()
            .filter(|answer| answer["session"]["sid"].is_string())
            .count();
        assert_eq!(begun, 1, "{answers:?}");
        assert!(
            answers.iter().any(|answer| answer["status"] == "blocked"),
            "{answers:?}"
        );
        let vouchers = jojobot
            .reads
            .list_entities(Some(EntityKind::VOUCHER))
            .expect("list ok");
        assert_eq!(vouchers.len(), 1, "{vouchers:?}");
    }

    // ── the Codex read of 22a8c631: nine findings, each with its case ────────

    use jojobot_domain::session::SessionState;
    use jojobot_domain::voucher::{Voucher, VoucherState};

    fn day() -> Date {
        jiff::civil::date(2026, 10, 9)
    }

    /// A handler over a world the harness holds, an operator and a bot called `gamma`.
    /// **It states its clock on [`day`]**, as [`scripted_instance`] does.
    async fn instance() -> Jojobot {
        instance_over(crate::harness::Served::bare()).await
    }

    /// [`instance`] over a world the case holds.
    async fn instance_over(served: crate::harness::Served) -> Jojobot {
        let jojobot = Jojobot::new(
            served.ports(),
            Arc::new(crate::memory::testing::SpySearch::default()),
            served.mail.clone(),
            served.teachings(),
            seeded_registry(),
        )
        .with_reads(served.reads)
        .with_writes(served.writes)
        .on_clock(jojobot_domain::clock::Clock::stating(day()));
        crate::mailboxes::testing::name_the_operator(&jojobot, "milhouse").await;
        make_bot(&jojobot, "gamma").await;
        jojobot
    }

    #[tokio::test]
    async fn an_operator_code_takes_a_requires_agent_role_without_an_agent() {
        let jojobot = instance().await;
        jojobot
            .writes
            .capture(
                build_new_fact(gamma(), "Boot with an agent", day())
                    .with_fields([("requires_agent".into(), "true".into())].into())
                    .with_sets(["requires_agent".into()].into()),
            )
            .await
            .expect("the manager marks the bot");
        let (challenge, code) = asked(&jojobot).await;
        let mut args = boot_with_code("gamma", challenge.as_str(), &code);
        args["claim"] = json!("dev-dispatch");
        args["resume"] = json!("new");
        let answer = json_of(
            &jojobot
                .call("start_here", args)
                .await
                .expect("boot answered"),
        );
        assert_eq!(answer["session"]["claim"]["status"], "taken", "{answer}");
        assert!(answer["session"]["sid"].is_string(), "{answer}");
    }

    #[tokio::test]
    async fn a_requires_agent_bot_opened_by_operator_code_reopens_with_its_wrap_code() {
        let jojobot = instance().await;
        jojobot
            .writes
            .capture(
                build_new_fact(gamma(), "Boot with an agent", day())
                    .with_fields([("requires_agent".into(), "true".into())].into())
                    .with_sets(["requires_agent".into()].into()),
            )
            .await
            .expect("the manager marks the bot");
        let (challenge, code) = asked(&jojobot).await;
        let mut args = boot_with_code("gamma", challenge.as_str(), &code);
        args["claim"] = json!("dev-dispatch");
        args["resume"] = json!("new");
        let opened = json_of(&jojobot.call("start_here", args).await.unwrap());
        assert_eq!(opened["session"]["claim"]["status"], "taken", "{opened}");
        let sid = opened["session"]["sid"].as_str().unwrap();
        let run = jojobot.run_opened(sid).unwrap();
        assert!(
            jojobot
                .run_of_card(&run.card.unwrap())
                .unwrap()
                .agent
                .is_none()
        );
        let wrapped = wrap(&jojobot, sid).await;
        let code = wrapped["wrap_code"]
            .as_str()
            .expect("the first wrap opens a window");
        let mut args = boot_with_code("gamma", "", "");
        args["challenge"] = json!(null);
        args["code"] = json!(null);
        args["resume"] = json!(code);
        let resumed = json_of(&jojobot.call("start_here", args).await.unwrap());
        assert_eq!(resumed["session"]["resumed"], true, "{resumed}");
        assert_eq!(
            resumed["session"]["run"], opened["session"]["run"],
            "{resumed}"
        );
        assert!(
            resumed["session"]["claim"].is_null(),
            "a wrap code takes no role: {resumed}"
        );
        assert!(
            jojobot
                .caller(resumed["session"]["sid"].as_str())
                .unwrap()
                .is_some()
        );
    }

    /// **A code goes to a person.** The record of the instance names a bot as its operator, as a
    /// store of an older build can, and a code asked for is refused with no mail sent.
    #[tokio::test]
    async fn a_code_is_not_sent_to_an_operator_that_is_a_bot() {
        let world = Served::bare();
        let jojobot = instance_over(world.clone()).await;
        make_bot(&jojobot, "otto").await;
        let (instance, otto) = (
            EntityId("topic:instance".into()),
            EntityId("bot:otto".into()),
        );
        world
            .beneath()
            .plant_a_claim_past_the_kind(
                &instance,
                "who the operator is",
                "operator",
                otto.as_str(),
                Some(&otto),
            )
            .await;
        let answer = jojobot
            .ask_for_code(&EntityId("bot:gamma".into()), day())
            .await;
        let refused = json_of(&answer.expect("an answer"));
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert!(refused.to_string().contains("not a person"), "{refused}");
        let mail = jojobot
            .mailboxes
            .scan_messages()
            .await
            .expect("the mail reads");
        assert!(
            mail.iter().all(|message| !message.body.contains("Code:")),
            "{mail:?}"
        );
    }

    /// Ask for a code for `gamma` as the engine does, and read it out of the
    /// operator's box. Returns the challenge's handle and the code.
    async fn asked(jojobot: &Jojobot) -> (EntityId, String) {
        let answer = jojobot
            .ask_for_code(&EntityId("bot:gamma".into()), day())
            .await
            .expect("ask answers");
        let body = json_of(&answer);
        let handle = EntityId(
            body["challenge"]["handle"]
                .as_str()
                .unwrap_or_else(|| panic!("a challenge was made: {body}"))
                .to_string(),
        );
        let mut mail = jojobot.mailboxes.scan_messages().await.expect("scan ok");
        mail.sort_by_key(|message| message.sent_at);
        let code = mail
            .iter()
            .rev()
            .find_map(|message| message.body.split("Code: ").nth(1))
            .and_then(|rest| rest.split_whitespace().next())
            .expect("the code is in the mail")
            .to_string();
        (handle, code)
    }

    fn gamma() -> EntityId {
        EntityId("bot:gamma".into())
    }

    /// **A report by name has the run and no key**: it reaches a run that has written
    /// nothing, claims no role, records no agent and spends no code, so the same code still
    /// boots afterwards.
    #[tokio::test]
    async fn a_report_by_name_takes_no_role_records_no_agent_and_spends_no_code() {
        let jojobot = instance().await;
        let minted = json_of(
            &jojobot
                .call("start_here", json!({"bot": "gamma","resume": "new"}))
                .await
                .expect("boot answered"),
        );
        let name = run_of(&minted).expect("a run");
        let (challenge, code) = asked(&jojobot).await;
        let mut args = boot_with_code("gamma", challenge.as_str(), &code);
        args["compacted"] = json!(true);
        args["claim"] = json!("dev-dispatch");
        args["agent"] = json!("gamma-agent");

        let reported = json_of(
            &jojobot
                .call("start_here", args)
                .await
                .expect("the report answers"),
        );
        assert_eq!(reported["session"]["run"], name.as_str(), "{reported}");
        assert!(reported["session"]["sid"].is_null(), "{reported}");
        assert!(reported["session"]["claim"].is_null(), "{reported}");
        assert_eq!(
            reported["session"]["trust"]["code"]["spent"], false,
            "{reported}"
        );
        assert!(
            crate::session::testing::run_named(&jojobot, &name)
                .agent
                .is_none()
        );
        let fields = jojobot.reads.fields(&challenge).expect("fields ok");
        assert_eq!(fields["state"], "issued", "{fields:?}");
    }

    /// **A damaged bot request stops a coded start after the code is checked and before it
    /// is spent.**
    #[tokio::test]
    async fn a_damaged_request_leaves_a_presented_code_unspent() {
        let served = crate::harness::Served::bare();
        let jojobot = instance_over(served.clone()).await;
        let (challenge, code) = asked(&jojobot).await;
        crate::memory::testing::ensure(&jojobot, "bot-request:theta").await;
        served.damage_the_merge_chain_of("bot-request:theta");

        let mut args = boot_with_code("gamma", challenge.as_str(), &code);
        args["resume"] = json!("new");
        let stopped = json_of(
            &jojobot
                .call("start_here", args)
                .await
                .expect("start_here answers"),
        );
        assert_eq!(stopped["status"], "blocked", "{stopped}");
        assert!(
            stopped.to_string().contains("bot-request:theta"),
            "{stopped}"
        );
        let fields = jojobot.reads.fields(&challenge).expect("fields ok");
        assert_eq!(fields["state"], "issued", "{fields:?}");
    }

    /// **P1: two asks for one bot make one challenge.** They are decided one after the other, so
    /// the second meets the first's challenge and leaves no second code to redeem.
    #[tokio::test]
    async fn two_asks_at_once_make_one_challenge() {
        let jojobot = instance().await;
        let bot = gamma();
        let (one, two) = tokio::join!(
            jojobot.ask_for_code(&bot, day()),
            jojobot.ask_for_code(&bot, day())
        );
        let answers = [one, two].map(|ask| json_of(&ask.expect("an answer")));
        let made = answers
            .iter()
            .filter(|answer| answer["challenge"]["handle"].is_string());
        assert_eq!(made.count(), 1, "{answers:?}");
        let standing = jojobot
            .reads
            .list_entities(Some(EntityKind::CHALLENGE))
            .expect("list ok");
        assert_eq!(standing.len(), 1, "{standing:?}");
    }

    /// **A code that reaches nobody leaves no challenge**, because the letter that carries it and
    /// the challenge are one save.
    #[tokio::test]
    async fn a_code_that_is_not_delivered_leaves_no_challenge() {
        let world = Served::bare();
        let jojobot = instance_over(world.clone()).await;
        let failing = jojobot
            .clone()
            .with_writes(world.over(FailsFromCommit::wrapping(1)).writes);
        let answer = json_of(
            &failing
                .ask_for_code(&gamma(), day())
                .await
                .expect("an answer"),
        );
        assert_eq!(answer["status"], "blocked", "{answer}");
        let made = jojobot
            .reads
            .list_entities(Some(EntityKind::CHALLENGE))
            .expect("list ok");
        assert!(made.is_empty(), "{made:?}");
        // The pair: the same ask, once the store answers.
        asked(&jojobot).await;
    }

    /// **P1: a code whose challenge a newer request replaced is not spent**: the boot that presents
    /// it is refused, no voucher is written and the challenge stays replaced.
    #[tokio::test]
    async fn a_code_is_not_spent_once_a_newer_request_replaced_its_challenge() {
        let jojobot = instance().await;
        let (handle, code) = asked(&jojobot).await;
        // The first challenge expires, then a newer request replaces it.
        let later_day = day() + jiff::Span::new().days(2);
        let later = jojobot
            .clone()
            .on_clock(jojobot_domain::clock::Clock::stating(later_day));
        later
            .ask_for_code(&gamma(), later_day)
            .await
            .expect("ask answers");
        let presented = boot_with_code("gamma", handle.as_str(), &code);
        let refused = json_of(
            &later
                .call("start_here", presented)
                .await
                .expect("an answer"),
        );
        assert_eq!(refused["status"], "blocked", "{refused}");
        let vouchers = jojobot
            .reads
            .list_entities(Some(EntityKind::VOUCHER))
            .expect("list ok");
        assert!(vouchers.is_empty(), "{vouchers:?}");
        let fields = jojobot.reads.fields(&handle).expect("fields ok");
        assert_eq!(fields["state"], "replaced", "{fields:?}");
    }

    /// **A code that cannot be spent takes no role.** The holder claims a role and
    /// writes. A new run presents a right code with the same claim, but the write
    /// that spends the challenge fails: the claim is not taken, the holder is still
    /// active and the challenge is still issued, so the code has displaced nobody.
    #[tokio::test]
    async fn a_code_that_cannot_be_spent_displaces_nobody() {
        let fault = crate::session::testing::FaultsAppendsNaming::new();
        let jojobot =
            instance_over(Served::of(LogHarness::bare_over_store(fault.clone()).await)).await;
        let mut plain = boot_with_code("gamma", "none", "none");
        plain["challenge"] = json!(null);
        plain["code"] = json!(null);
        plain["claim"] = json!("dev-dispatch");
        plain["resume"] = json!("new");
        let holder = json_of(
            &jojobot
                .call("start_here", plain)
                .await
                .expect("start_here ok"),
        );
        assert_eq!(holder["session"]["claim"]["status"], "taken", "{holder}");
        let (handle, code) = asked(&jojobot).await;

        // **Only the challenge's own write fails**: the role claim and the releases
        // are writes too, and a global failure would stop the claim before any run
        // could be displaced.
        fault.arm(handle.as_str(), crate::session::testing::Fault::Refuse);
        let mut coded = boot_with_code("gamma", handle.as_str(), &code);
        coded["claim"] = json!("dev-dispatch");
        coded["resume"] = json!("new");
        let second = json_of(
            &jojobot
                .call("start_here", coded)
                .await
                .expect("start_here ok"),
        );
        fault.lift();

        let holder_run = holder["session"]["run"].as_str().expect("a run name");
        assert_eq!(second["session"]["available"], false, "{second}");
        let runs = crate::session::probes::all_runs(&jojobot);
        assert!(
            runs.iter()
                .any(|run| run.state == SessionState::Active
                    && run.sid.as_deref() == Some(holder_run)),
            "the holder was displaced by a code that was not spent: {runs:?}"
        );
        let fields = jojobot.reads.fields(&handle).expect("fields ok");
        assert_eq!(fields["state"], "issued", "{fields:?}");
    }

    /// **P2: an ask that cannot read the standing challenge makes no second
    /// one.** The read fails, and creating a new challenge would leave two issued.
    #[tokio::test]
    async fn an_ask_that_cannot_read_the_standing_challenge_makes_no_second_one() {
        let world = crate::harness::Served::bare();
        let jojobot = instance_over(world.clone()).await;
        let (first, _) = asked(&jojobot).await;
        let object = jojobot
            .reads
            .at(|state| {
                state
                    .resolve(first.as_str())
                    .expect("the challenge exists")
                    .clone()
            })
            .unwrap();
        world.damage_the_merge_chain_of(first.as_str());
        assert!(jojobot.reads.recall(&first).is_err());
        let refused = jojobot
            .ask_for_code(&gamma(), day())
            .await
            .expect("ask answers");
        assert_eq!(
            json_of(&refused)["status"],
            "blocked",
            "{}",
            json_of(&refused)
        );
        assert!(json_of(&refused).get("pending").is_none());
        let standing = jojobot
            .reads
            .list_entities(Some(EntityKind::CHALLENGE))
            .expect("list ok");
        assert_eq!(
            standing.len(),
            1,
            "a second challenge was made: {standing:?}"
        );
        let fields = jojobot
            .reads
            .at(|state| state.fields(&object, &state.declared_types()))
            .expect("the stored fields can be inspected");
        assert_eq!(fields["state"], "issued", "{fields:?}");
    }

    /// **A wrap voids every voucher its run holds, and only those.** A root and
    /// an ordinary `boot-as` voucher held by the run end with it, a voucher
    /// another run holds stays held, and the receipt says how many ended. Until
    /// escrow exists, a voucher is not carried to a successor.
    #[tokio::test]
    async fn a_wrap_voids_every_voucher_its_run_holds_and_no_other() {
        let jojobot = instance().await;
        let sid = booted_sid(&jojobot).await;
        // A voucher names its holder by the run's public name, never the key.
        let name = run_name(&jojobot, &sid);
        let mut ids = Vec::new();
        for (right, holder, state) in [
            (voucher::ROOT, name.as_str(), VoucherState::Held),
            ("boot-as", name.as_str(), VoucherState::Held),
            ("claim-role", name.as_str(), VoucherState::Issued),
            ("boot-as", name.as_str(), VoucherState::Spent),
            ("boot-as", "someone-else", VoucherState::Held),
        ] {
            let held = Voucher {
                right: right.into(),
                target: "bot:gamma".into(),
                holder: holder.into(),
                issuer: "person:milhouse".into(),
                parent: None,
                state,
            };
            ids.push(issue_voucher(&jojobot, held, day()).await);
        }
        let wrapped = wrap(&jojobot, &sid).await;
        let mut states = Vec::new();
        for id in &ids {
            states.push(jojobot.reads.fields(id).expect("fields")["state"].clone());
        }
        assert_eq!(
            states,
            ["void", "void", "void", "spent", "held"],
            "{states:?}"
        );
        assert_eq!(wrapped["trust"]["vouchers_voided"], 3, "{wrapped}");
        assert_eq!(wrapped["session"]["state"], "wrapped", "{wrapped}");
    }

    /// **Nothing writes `VoucherState::Escrow` yet, so the void leaves it be.**
    /// Escrow is a voucher surrendered to a successor, which a void must not
    /// take back; the state exists in the domain and no verb moves a voucher
    /// into it. This pins what the void does with one anyway, so the day
    /// something does write it this case is the one that has to be read: the
    /// card wants a voucher a run holds to end with the run, and an escrowed one
    /// is by definition not held by it.
    #[tokio::test]
    async fn a_voucher_in_escrow_is_left_alone_because_nothing_writes_escrow_yet() {
        let jojobot = instance().await;
        let sid = booted_sid(&jojobot).await;
        let name = run_name(&jojobot, &sid);
        let mut ids = Vec::new();
        for state in [VoucherState::Escrow, VoucherState::Held] {
            let held = Voucher {
                right: "boot-as".into(),
                target: "bot:gamma".into(),
                holder: name.clone(),
                issuer: "person:milhouse".into(),
                parent: None,
                state,
            };
            ids.push(issue_voucher(&jojobot, held, day()).await);
        }
        let wrapped = wrap(&jojobot, &sid).await;
        let mut states = Vec::new();
        for id in &ids {
            states.push(jojobot.reads.fields(id).expect("fields")["state"].clone());
        }
        assert_eq!(states, ["escrow", "void"], "{states:?}");
        assert_eq!(wrapped["trust"]["vouchers_voided"], 1, "{wrapped}");
    }

    /// A failed revocation write keeps the run active and the voucher held.
    /// Retrying the wrap after writes recover voids the voucher.
    #[tokio::test]
    async fn a_wrap_with_a_failed_revocation_write_stays_active_and_retries() {
        let step = "write";
        let world = crate::harness::Served::bare();
        let jojobot = instance_over(world.clone()).await;
        let sid = booted_sid(&jojobot).await;
        let held = Voucher {
            right: "boot-as".into(),
            target: "bot:gamma".into(),
            holder: run_name(&jojobot, &sid),
            issuer: "person:milhouse".into(),
            parent: None,
            state: VoucherState::Held,
        };
        let id = issue_voucher(&jojobot, held, day()).await;
        let blind = jojobot
            .clone()
            .with_writes(world.over(FailsFromCommit::wrapping(1)).writes);
        let refused = blind
            .call("wrap_session", json!({"story": "done","sid": sid}))
            .await;
        assert!(refused.is_err(), "{step}: {refused:?}");
        let state = jojobot.reads.fields(&id).expect("fields")["state"].clone();
        assert_eq!(state, "held", "{step}: the voucher cannot have ended");
        let runs = crate::session::probes::all_runs(&jojobot);
        assert!(
            runs.iter().all(|run| run.state == SessionState::Active),
            "{step}: a refused wrap closed the run: {runs:?}"
        );
        let wrapped = wrap(&jojobot, &sid).await;
        assert_eq!(wrapped["trust"]["vouchers_voided"], 1, "{step}: {wrapped}");
        let state = jojobot.reads.fields(&id).expect("fields")["state"].clone();
        assert_eq!(state, "void", "{step}");
    }

    async fn booted_sid(jojobot: &Jojobot) -> String {
        let booted = json_of(
            &jojobot
                .call(
                    "start_here",
                    with_args(boot_with_code("gamma", "", ""), json!({"resume": "new"})),
                )
                .await
                .expect("boot answers"),
        );
        sid_of(&booted).expect("a handle")
    }

    async fn wrap(jojobot: &Jojobot, sid: &str) -> serde_json::Value {
        json_of(
            &jojobot
                .call("wrap_session", json!({"story": "done","sid": sid}))
                .await
                .expect("wrap answers"),
        )
    }

    /// **A pending challenge is not replaced.** A second request for the same
    /// bot while the first is good is refused and names when the first expires,
    /// so a misfiring session cannot burn the operator's codes. The first code
    /// still works. Once the window is over a new request stands, and the old
    /// challenge is replaced. A request for another bot is never in the way.
    #[tokio::test]
    async fn a_pending_challenge_is_not_replaced_and_the_refusal_names_its_expiry() {
        let jojobot = instance().await;
        make_bot(&jojobot, "delta").await;
        let (first, code) = asked(&jojobot).await;
        let issued_at = jojobot.reads.fields(&first).expect("fields")["issued_at"].clone();

        let refused = jojobot
            .ask_for_code(&gamma(), day())
            .await
            .expect("ask answers");
        let body = json_of(&refused);
        assert_eq!(body["status"], "blocked", "{body}");
        let until: jiff::Timestamp = body["pending"]["expires_at"]
            .as_str()
            .unwrap_or_else(|| panic!("the refusal names the expiry: {body}"))
            .parse()
            .expect("a moment");
        let began: jiff::Timestamp = issued_at.parse().expect("a moment");
        assert_eq!(until, began + WINDOW, "{body}");
        let standing = jojobot
            .reads
            .list_entities(Some(EntityKind::CHALLENGE))
            .expect("list ok");
        assert_eq!(
            standing.len(),
            1,
            "a second challenge was made: {standing:?}"
        );
        let still = jojobot.reads.fields(&first).expect("fields");
        assert_eq!(
            still["code_hash"],
            jojobot.hash_of_code(&code),
            "the pending code still works"
        );
        assert_eq!(still["state"], "issued", "{still:?}");

        let other = jojobot
            .ask_for_code(&EntityId("bot:delta".into()), day())
            .await
            .expect("ask answers");
        assert!(json_of(&other)["challenge"]["handle"].is_string());

        let later_day = day() + jiff::Span::new().days(2);
        let later = jojobot
            .clone()
            .on_clock(jojobot_domain::clock::Clock::stating(later_day));
        let renewed = later
            .ask_for_code(&gamma(), later_day)
            .await
            .expect("ask answers");
        assert!(json_of(&renewed)["challenge"]["handle"].is_string());
        let fields = jojobot.reads.fields(&first).expect("fields ok");
        assert_eq!(fields["state"], "replaced", "{fields:?}");
    }

    /// **P3: a boot whose session store is down says that, not that it was
    /// handed a choice.** The code is not spent either way.
    #[tokio::test]
    async fn a_coded_boot_names_an_unavailable_session_store() {
        let served = crate::harness::Served::bare();
        let jojobot = Jojobot::new(
            served.ports(),
            Arc::new(crate::memory::testing::SpySearch::default()),
            served.mail.clone(),
            served.teachings(),
            seeded_registry(),
        )
        .with_reads(served.reads.clone())
        .with_writes(served.writes.clone());
        let (jojobot, faults) = crate::session::faults::SessionFaults::over(&served, jojobot);
        crate::mailboxes::testing::name_the_operator(&jojobot, "milhouse").await;
        make_bot(&jojobot, "gamma").await;
        let (handle, code) = asked(&jojobot).await;
        faults.read_down(true);
        let booted = json_of(
            &jojobot
                .call(
                    "start_here",
                    boot_with_code("gamma", handle.as_str(), &code),
                )
                .await
                .expect("boot answers"),
        );
        assert_eq!(booted["session"]["available"], false, "{booted}");
        assert_eq!(
            booted["session"]["trust"]["code"]["spent"], false,
            "{booted}"
        );
        assert_eq!(
            booted["session"]["trust"]["code"]["because"], "session_store_unavailable",
            "{booted}"
        );
        let fields = jojobot.reads.fields(&handle).expect("fields ok");
        assert_eq!(fields["state"], "issued", "nothing was spent: {fields:?}");
    }

    /// **A code asked for answers as a `challenge` layer**, and a boot's trust carries what a code
    /// came to.
    #[tokio::test]
    async fn a_code_asked_for_answers_as_a_core_layer() {
        use crate::answer::compose::Kind;
        let bot = EntityId("bot:gamma".into());
        let handle = EntityId("challenge:abcd".into());
        let layers = Jojobot::challenge_layers(&handle, &bot, 10);
        assert_eq!(layers.len(), 1, "{layers:?}");
        assert_eq!((layers[0].name, layers[0].kind), ("challenge", Kind::Core));
        assert_eq!(layers[0].body["handle"], "challenge:abcd");
        assert_eq!(layers[0].body["bot"], "bot:gamma");
        assert_eq!(layers[0].body["valid_for_minutes"], 10);
        assert!(
            layers[0].body["next"]
                .as_str()
                .unwrap()
                .contains("challenge:abcd")
        );

        let jojobot = handler();
        assert_eq!(jojobot.trust(None)["gate"], "ungated");
        let redeemed = serde_json::json!({"spent": false});
        assert_eq!(jojobot.trust(Some(redeemed.clone()))["redeemed"], redeemed);
    }
}
