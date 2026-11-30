//! **The operator's code: asking for one, presenting it on a boot, and what a
//! boot is given for it.**
//!
//! A session the operator started by hand has no voucher. It asks for a code for
//! the bot it names; jojobot writes the code into the operator's own mailbox and
//! keeps a [`Challenge`] of it, written only here. The session is handed the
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

use hmac::{Hmac, Mac};
use jiff::civil::Date;
use jojobot_domain::challenge::{
    self, CODE_LEN, Challenge, ChallengeState, MAX_WRONG, Redemption, WINDOW, decide_redemption,
};
use jojobot_domain::mailbox::NewMessage;
#[cfg(test)]
use jojobot_domain::memory::NewFact;
use jojobot_domain::memory::{EntityId, EntityKind, FactAddress, FactPatch, MemoryError};
use jojobot_domain::voucher::{self, Voucher, VoucherState};
use rmcp::{ErrorData as McpError, model::CallToolResult};
use sha2::Sha256;

use crate::Jojobot;
use crate::answer::{WayForward, json_result};
use crate::caller::handle_declined;

/// The bot a boot is given the root for.
const ASSISTANT: &str = "bot:assistant";

/// **A challenge whose code was checked and matched**, ready to be spent once
/// the boot has a session to give the voucher to.
pub(crate) struct Verified {
    /// The challenge.
    pub(crate) handle: EntityId,
    /// The claim that holds its keys.
    address: FactAddress,
    /// The bot the code is for.
    pub(crate) bot: EntityId,
}

/// **An error as a log line may carry it.** A write that landed behind the fold
/// reports the fact it wrote, and that fact holds the code's hash, so the
/// error's own text is never logged.
pub(crate) fn loggable(e: &MemoryError) -> String {
    match e {
        MemoryError::FoldBehind { source, .. } => {
            format!("the write landed but the fold could not be refreshed afterward: {source}")
        }
        other => other.to_string(),
    }
}

/// Lower-case hex of the bytes.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// **Two hashes compared without stopping at the first difference**, so the
/// time a refusal takes says nothing about how much of a guess was right.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |different, (x, y)| different | (x ^ y))
            == 0
}

/// A code as it is compared: the operator may type it in either case.
fn normal(code: &str) -> String {
    code.trim().to_lowercase()
}

impl Jojobot {
    /// **The keyed hash of a code**, in hex.
    fn hash_of_code(&self, code: &str) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.registry.challenge_key())
            .expect("a keyed hash takes a key of any length");
        mac.update(normal(code).as_bytes());
        hex(&mac.finalize().into_bytes())
    }

    /// **A challenge and the claim that holds it**, or `None` when the handle is
    /// no challenge. A handle of another kind is none: a caller cannot point the
    /// check at a record that is not one.
    async fn read_challenge(
        &self,
        handle: &EntityId,
    ) -> Result<Option<(FactAddress, Challenge)>, MemoryError> {
        let named = handle.as_str().split_once(':').map(|(kind, _)| kind);
        if named != Some(EntityKind::CHALLENGE.as_token()) {
            return Ok(None);
        }
        let facts = match self.reads.recall(handle).await {
            Ok(facts) => facts,
            Err(MemoryError::UnknownEntity { .. }) => return Ok(None),
            Err(e) => return Err(e),
        };
        let Some(claim) = facts
            .iter()
            .find(|fact| fact.fields.contains_key(challenge::CODE_HASH))
        else {
            return Ok(None);
        };
        // **Read off the claim itself, never off the fold.** The fold is a
        // projection that can lag a write that landed, and a challenge that
        // reads `issued` after its third wrong code is a code that works twice.
        Ok(Challenge::from_fields(&claim.fields).map(|read| (claim.address(), read)))
    }

    /// **Set keys on a challenge's claim**, as the bot it is for.
    async fn write_challenge(
        &self,
        address: &FactAddress,
        bot: &EntityId,
        fields: impl IntoIterator<Item = (&'static str, String)>,
    ) -> Result<(), MemoryError> {
        // **Every key of a challenge is its own state**, so each one is a setting
        // that reaches the thing, as the keys it was created with are.
        let fields: std::collections::BTreeMap<String, String> = fields
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect();
        let written = Box::pin(jojobot_domain::log::claims::job::within(
            crate::memory::capture_job::engine_capture_job(self.clock()),
            self.writes.update_fact(
                address,
                FactPatch {
                    sets: fields.keys().cloned().collect(),
                    fields,
                    ..FactPatch::default()
                },
                bot,
            ),
        ))
        .await;
        match written {
            Ok(_) => Ok(()),
            // **A write that landed is a write**, whatever the fold says: the
            // claim is read back from the claim, so the next read sees it.
            Err(MemoryError::FoldBehind { .. }) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// **Ask for a code for `bot`.** The code goes into the operator's box and
    /// nowhere else; the answer names the challenge and carries no code. The
    /// call starts no session.
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, start_here.
    pub(crate) async fn ask_for_code(
        &self,
        bot: &EntityId,
        today: Date,
    ) -> Result<CallToolResult, McpError> {
        let declined = |text: String| Ok(handle_declined(bot.as_str(), text));
        let operator = match self.instance_operator().await {
            Ok(operator) => operator,
            Err(e) => return Ok(self.ask_failed(bot, &e)),
        };
        let Some(operator) = operator else {
            return declined(format!(
                "Nothing was made. No person is the operator yet, so there is nobody to send a \
                 code to. The operator is named on the instance's record, topic:instance: {}.",
                crate::orientation::instance_zone::no_operator_yet(),
            ));
        };
        match self.reads.fields(bot).await {
            Ok(_) if bot.kind() == Some(EntityKind::BOT) => {}
            Ok(_) | Err(MemoryError::UnknownEntity { .. }) => {
                return declined(format!(
                    "Nothing was made. '{bot}' is not a bot jojobot knows, so no code is for it. \
                     Name a bot from the snapshot start_here returns."
                ));
            }
            Err(e) => return Ok(self.ask_failed(bot, &e)),
        }
        let mailbox = match self.operators_box(&operator).await {
            Ok(mailbox) => mailbox,
            Err(refused) => return Ok(refused),
        };
        let now = self.clock().now();

        // **One challenge stands per bot**: a new request replaces the old one.
        let standing = match self.reads.list_entities(Some(EntityKind::CHALLENGE)).await {
            Ok(standing) => standing,
            Err(e) => return Ok(self.ask_failed(bot, &e)),
        };
        let mut expired: Vec<FactAddress> = Vec::new();
        for entity in standing.into_iter().filter(|e| e.archived.is_none()) {
            // **A challenge that cannot be read fails the ask.** Making a new one
            // beside it would leave two standing, and both codes would work.
            let (address, held) = match self.read_challenge(&entity.id).await {
                Ok(Some(read)) => read,
                Ok(None) => continue,
                Err(e) => return Ok(self.ask_failed(bot, &e)),
            };
            if &held.bot == bot && held.state == ChallengeState::Issued {
                // **A pending challenge is not replaced.** While the window is
                // open the request is refused and names when it ends, so a
                // misfiring session cannot burn the operator's codes. The
                // refusal comes before any write, so it leaves nothing behind.
                let expires_at = held.issued_at + WINDOW;
                if now <= expires_at {
                    return Ok(crate::answer::refuse(
                        "AskForCode",
                        WayForward::retry(format!(
                            "A challenge for {bot} is already issued and is good until {expires_at}. \
                             If the operator received its code, use that code. Otherwise, ask again \
                             after that moment. Three wrong codes void it sooner."
                        )),
                        Some(serde_json::json!(bot.as_str())),
                        serde_json::json!({
                            "pending": {
                                "challenge": entity.id.as_str(),
                                "expires_at": expires_at.to_string(),
                            },
                        }),
                    ));
                }
                expired.push(address);
            }
        }
        // Only now, with no pending challenge in the way, do the expired ones end.
        for address in expired {
            let state = ChallengeState::Replaced.as_token().to_string();
            if let Err(e) = self
                .write_challenge(&address, bot, [(challenge::STATE, state)])
                .await
            {
                return Ok(self.ask_failed(bot, &e));
            }
        }

        let code = jojobot_domain::handle::draw(CODE_LEN);
        let made = Challenge {
            bot: bot.clone(),
            code_hash: self.hash_of_code(&code),
            state: ChallengeState::Issued,
            issued_at: now,
            wrong_tries: 0,
        };
        let handle = match self
            .issue_engine_record(
                EntityKind::CHALLENGE,
                made.fields(),
                format!("a code for {bot}"),
                today,
            )
            .await
        {
            Ok(handle) => handle,
            Err(e) => return Ok(self.ask_failed(bot, &e)),
        };
        let minutes = WINDOW.as_secs() / 60;
        let sent = self
            .mailboxes
            .post_message(NewMessage {
                mailbox,
                body: format!(
                    "Code: {code}\nFor: {bot}\nGood for {minutes} minutes. Type it into the \
                     session that asked for it. That session presents it with the challenge \
                     {handle}.\nIf you did not start a session as {bot}, ignore this message."
                ),
                subject: Some(format!("A code to start a session as {bot}")),
                sender: bot.as_str().to_string(),
                sent_at: now,
                in_reply_to: None,
                supersedes: None,
                sender_mail_waiting_at_send: None,
                posted_by_session: None,
            })
            .await;
        if !matches!(sent, Ok(jojobot_domain::mailbox::Guarded::Written(_))) {
            // The code reached nobody, so the challenge is of no use to anybody:
            // it is voided rather than left standing for a code nobody holds.
            let (cleanup, may_still_stand) = match self.read_challenge(&handle).await {
                Ok(Some((address, _))) => {
                    let state = ChallengeState::Void.as_token().to_string();
                    match self
                        .write_challenge(&address, bot, [(challenge::STATE, state)])
                        .await
                    {
                        Ok(()) => ("Nothing was sent, so the challenge was voided.", false),
                        Err(error) => {
                            tracing::warn!(error = %loggable(&error), %handle, "the undelivered challenge could not be voided");
                            (
                                "Nothing was sent. The challenge could not be voided and may still be issued.",
                                true,
                            )
                        }
                    }
                }
                Ok(None) => (
                    "Nothing was sent. The challenge was not found, so no challenge was voided.",
                    false,
                ),
                Err(error) => {
                    tracing::warn!(error = %loggable(&error), %handle, "the undelivered challenge could not be read");
                    (
                        "Nothing was sent. The challenge could not be read, so its state is unknown.",
                        true,
                    )
                }
            };
            let retry = if may_still_stand {
                format!(
                    "Ask again after {}, when this challenge's window ends.",
                    now + WINDOW
                )
            } else {
                "Ask again in a moment.".to_string()
            };
            return Ok(handle_declined(
                bot.as_str(),
                WayForward::mailbox_store_failure(format!(
                    "{cleanup} The code could not be put in the operator's box. {retry}"
                )),
            ));
        }
        json_result(&serde_json::json!({
            "challenge": {
                "handle": handle,
                "bot": bot,
                "valid_for_minutes": minutes,
                "next": format!(
                    "A code is in the operator's box. It is not shown here. When the operator \
                     gives it to you, call start_here with bot {bot}, challenge {handle} and \
                     code set to what they typed. It works once, and the third wrong code voids \
                     the challenge."
                ),
            },
        }))
    }

    /// The refusal for a store that could not be read while a code was asked for.
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, start_here.
    fn ask_failed(&self, bot: &EntityId, e: &MemoryError) -> CallToolResult {
        tracing::warn!(error = %loggable(e), %bot, "a code could not be asked for");
        handle_declined(
            bot.as_str(),
            WayForward::memory_store_failure(
                "Nothing was made: the store could not be read or written just now. Ask again \
                 in a moment.",
            ),
        )
    }

    /// **Check a presented code, before the boot begins anything.** A right code
    /// comes back [`Verified`]. Every other outcome is a refusal that started no
    /// session, and a wrong code is counted: the third voids the challenge.
    ///
    /// The caller holds [`Jojobot::redeem_lock`] across this and the spending, so
    /// two boots presenting one code cannot both pass.
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, start_here.
    pub(crate) async fn verify_code(
        &self,
        bot: &EntityId,
        reference: &str,
        code: &str,
    ) -> Result<Verified, CallToolResult> {
        let handle = EntityId(reference.trim().to_string());
        let anew = "To go on, ask for a new code with start_here and ask_for_code.";
        let read = match self.read_challenge(&handle).await {
            Ok(Some(read)) => read,
            Ok(None) => {
                return Err(handle_declined(
                    handle.as_str(),
                    format!("'{handle}' is no challenge jojobot holds. {anew}"),
                ));
            }
            Err(e) => return Err(self.ask_failed(bot, &e)),
        };
        let (address, held) = read;
        if &held.bot != bot {
            return Err(handle_declined(
                handle.as_str(),
                format!(
                    "That challenge is for {}, not for {bot}. A code boots only the bot it was \
                     asked for.",
                    held.bot
                ),
            ));
        }
        let matches = same(&self.hash_of_code(code), &held.code_hash);
        match decide_redemption(&held, self.clock().now(), matches) {
            Redemption::Granted => Ok(Verified {
                handle,
                address,
                bot: held.bot,
            }),
            Redemption::WrongCode { void } => {
                let tries = held.wrong_tries + 1;
                let mut fields = vec![(challenge::WRONG_TRIES, tries.to_string())];
                if void {
                    fields.push((
                        challenge::STATE,
                        ChallengeState::Void.as_token().to_string(),
                    ));
                }
                if let Err(e) = self.write_challenge(&address, bot, fields).await {
                    return Err(self.ask_failed(bot, &e));
                }
                // **The boot is refused, and a write was made**: the wrong code
                // was counted, and the third voided the challenge. The answer
                // says both rather than "nothing was written".

                Err(crate::answer::refuse(
                    "VerifyCode",
                    WayForward::from(if void {
                        format!(
                            "That code is not right, and {MAX_WRONG} wrong codes void the \
                         challenge. {anew}"
                        )
                    } else {
                        format!(
                            "That code is not right. Check it against the operator's message. {} \
                         more wrong codes void the challenge, and then you must ask for a new \
                         code.",
                            MAX_WRONG - tries
                        )
                    }),
                    Some(serde_json::json!(handle.as_str())),
                    serde_json::json!({
                        "wrote": true,
                        "recorded": {
                            "wrong_tries": tries,
                            "challenge_state": if void {
                                ChallengeState::Void.as_token()
                            } else {
                                ChallengeState::Issued.as_token()
                            },
                        },
                    }),
                ))
            }
            Redemption::Spent => Err(handle_declined(
                handle.as_str(),
                format!("That code was already used, and a code works once. {anew}"),
            )),
            Redemption::Replaced => Err(handle_declined(
                handle.as_str(),
                format!("A newer request for {bot} replaced this challenge. {anew}"),
            )),
            Redemption::Expired => Err(handle_declined(
                handle.as_str(),
                format!(
                    "That code expired: it is good for {} minutes. {anew}",
                    WINDOW.as_secs() / 60
                ),
            )),
            Redemption::Void => Err(handle_declined(
                handle.as_str(),
                format!("Too many wrong codes voided this challenge. {anew}"),
            )),
        }
    }

    /// **Spend a verified code and give the session its voucher.** The challenge
    /// is spent first, so a failure after it costs a new request and never lets
    /// one code be used twice. The bot the code is for decides the voucher: the
    /// assistant is given the root, every other bot its own `boot-as`. The
    /// operator issues it, and the session that booted holds it, by its public
    /// name: `run` is never the key.
    pub(crate) async fn redeem_code(
        &self,
        verified: &Verified,
        run: &str,
        today: Date,
    ) -> Result<serde_json::Value, MemoryError> {
        let operator = self
            .instance_operator()
            .await?
            .ok_or_else(|| MemoryError::InvalidFact("no person is the operator".into()))?;
        // **The challenge is read again at the spend.** Between the check and
        // here a newer request may have replaced it, or a wrong code may have
        // voided it; only a challenge still standing is spent.
        let standing = matches!(
            self.read_challenge(&verified.handle).await?,
            Some((_, held)) if held.state == ChallengeState::Issued
        );
        if !standing {
            return Err(MemoryError::InvalidFact(
                "the challenge is no longer standing".into(),
            ));
        }
        let state = ChallengeState::Redeemed.as_token().to_string();
        self.write_challenge(
            &verified.address,
            &verified.bot,
            [(challenge::STATE, state)],
        )
        .await?;
        let right = if verified.bot.as_str() == ASSISTANT {
            voucher::ROOT
        } else {
            "boot-as"
        };
        let granted = Voucher {
            right: right.to_string(),
            target: verified.bot.to_string(),
            holder: run.to_string(),
            issuer: operator.to_string(),
            parent: None,
            state: VoucherState::Held,
        };
        let id = self.issue_voucher(&granted, today).await?;
        Ok(serde_json::json!({
            "voucher": id,
            "right": granted.right,
            "target": granted.target,
            "state": granted.state.as_token(),
            "challenge": verified.handle,
        }))
    }

    /// **Whether the gate is on**: some voucher with the root right exists, in
    /// any state. A root that has been spent or voided still counts, so the gate
    /// does not open again when the assistant's session ends. A store holding no
    /// voucher, as every store does before the first root, is open.
    pub(crate) async fn gate_is_on(&self) -> Result<bool, MemoryError> {
        for entity in self.reads.list_entities(Some(EntityKind::VOUCHER)).await? {
            let claim = self.voucher_claim(&entity.id).await?;
            if let Some((_, fields)) = claim
                && fields.get(voucher::RIGHT).map(String::as_str) == Some(voucher::ROOT)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// **What a named boot says about trust**: the gate word, and the voucher it
    /// was given when it presented a code. A store that could not be read says
    /// so rather than naming a gate it did not read.
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, start_here.
    pub(crate) async fn trust_of_a_boot(
        &self,
        redeemed: Option<serde_json::Value>,
    ) -> serde_json::Value {
        let mut trust = match self.gate_is_on().await {
            Ok(true) => serde_json::json!({
                "gate": "gated",
                "note": "A root voucher exists, so the gate is on. Enforcement is a later release.",
            }),
            Ok(false) => serde_json::json!({
                "gate": "ungated",
                "note": "No root has been granted, so every boot is ungated. The first code \
                         redeemed for the assistant turns the gate on.",
            }),
            Err(e) => {
                tracing::warn!(error = %loggable(&e), "the gate could not be read at a boot");
                serde_json::json!({
                    "gate": "unreadable",
                    "note": "The vouchers could not be read just now.",
                })
            }
        };
        if let (Some(redeemed), Some(obj)) = (redeemed, trust.as_object_mut()) {
            obj.insert("redeemed".into(), redeemed);
        }
        trust
    }

    /// **A voucher's claim**, with the keys it was written with. Read off the
    /// claim, for the reason [`Jojobot::read_challenge`] is: the fold can lag.
    async fn voucher_claim(
        &self,
        id: &EntityId,
    ) -> Result<Option<(FactAddress, std::collections::BTreeMap<String, String>)>, MemoryError>
    {
        let facts = self.reads.recall(id).await?;
        Ok(facts
            .iter()
            .find(|fact| fact.fields.contains_key(voucher::RIGHT))
            .map(|claim| (claim.address(), claim.fields.clone())))
    }

    /// **A wrap ends every voucher its run holds.** Until escrow exists a voucher
    /// is not carried to a successor, so a run that is over holds nothing: a root
    /// and an ordinary voucher alike end with it, and a voucher another run holds
    /// is left alone.
    ///
    /// **It fails closed.** Called BEFORE the run closes: a listing, a read or a
    /// write that fails stops the wrap, with the step named, so a run is never
    /// closed over a voucher it may still hold. Nothing here is best-effort.
    pub(crate) async fn void_vouchers_held_by(
        &self,
        sid: &str,
        bot: &EntityId,
    ) -> Result<usize, RevocationFailed> {
        let failed = |step: &'static str, voided: usize, e: &MemoryError| {
            tracing::warn!(
                error = %loggable(e), sid, step, "a run's vouchers could not be revoked"
            );
            RevocationFailed { step, voided }
        };
        let listed = self
            .reads
            .list_entities(Some(EntityKind::VOUCHER))
            .await
            .map_err(|e| failed("list", 0, &e))?;
        let mut voided = 0;
        for entity in listed {
            let Some((address, fields)) = self
                .voucher_claim(&entity.id)
                .await
                .map_err(|e| failed("read", voided, &e))?
            else {
                continue;
            };
            let state = fields.get(voucher::STATE).map(String::as_str);
            let held = fields.get(voucher::HOLDER).map(String::as_str) == Some(sid)
                && [VoucherState::Held, VoucherState::Issued]
                    .iter()
                    .any(|live| state == Some(live.as_token()));
            if !held {
                continue;
            }
            let written = Box::pin(jojobot_domain::log::claims::job::within(
                crate::memory::capture_job::engine_capture_job(self.clock()),
                self.writes.update_fact(
                    &address,
                    FactPatch {
                        fields: [(
                            voucher::STATE.to_string(),
                            VoucherState::Void.as_token().to_string(),
                        )]
                        .into(),
                        // The state is the voucher's own, so it reaches the thing.
                        sets: [voucher::STATE.to_string()].into(),
                        ..FactPatch::default()
                    },
                    bot,
                ),
            ))
            .await;
            match written {
                Ok(_) | Err(MemoryError::FoldBehind { .. }) => voided += 1,
                Err(e) => return Err(failed("write", voided, &e)),
            }
        }
        Ok(voided)
    }
}

/// **Why a wrap could not end the vouchers its run holds**: the step that
/// failed, and how many it had ended before it did.
#[derive(Debug)]
pub(crate) struct RevocationFailed {
    /// `list`, `read` or `write`.
    pub(crate) step: &'static str,
    /// How many vouchers ended before the failure.
    pub(crate) voided: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use crate::orientation::start_here::OrientArgs;
    use rmcp::handler::server::wrapper::Parameters;
    use std::sync::Arc;
    use std::time::Duration;

    fn boot_with_code(bot: &str, challenge: &str, code: &str) -> OrientArgs {
        OrientArgs {
            agent: None,
            request_id: None,
            compacted: None,
            claim: None,
            timezone: None,
            bot: Some(bot.into()),
            brief: None,
            skill: None,
            section: None,
            resume: None,
            sid: None,
            today: None,
            ask_for_code: None,
            challenge: Some(challenge.into()),
            code: Some(code.into()),
            offer_code: None,
        }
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

    /// **The comparison finds every difference.** Equal strings match; a string
    /// that differs in its first, middle or last byte, or in its length, does
    /// not.
    #[test]
    fn two_hashes_match_only_when_every_byte_does() {
        let base = "0123456789abcdef";
        assert!(same(base, base));
        for differing in [
            "x123456789abcdef",
            "01234567x9abcdef",
            "0123456789abcdex",
            "0123456789abcde",
            "0123456789abcdef0",
        ] {
            assert!(!same(base, differing), "{differing}");
        }
    }

    /// **A coded boot waits for the redeem lock, and an ordinary boot does
    /// not.** The lock is held from the check of a code to the spending of it,
    /// so a second boot presenting the same code cannot pass the check before the
    /// first has spent it. The case holds the lock itself: the coded boot does
    /// not finish while it is held and does once it is released, and a boot
    /// that presents no code goes straight through.
    #[tokio::test]
    async fn a_coded_boot_waits_for_the_redeem_lock_and_an_ordinary_boot_does_not() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let held = jojobot.registry.redeem_lock().lock().await;

        let ordinary = tokio::time::timeout(
            Duration::from_secs(5),
            jojobot.start_here(Parameters(OrientArgs {
                compacted: None,
                bot: Some("gamma".into()),
                resume: Some("new".into()),
                ..boot_with_code("gamma", "", "")
            })),
        )
        .await;
        assert!(
            ordinary.is_ok(),
            "a boot with no code never waits on the lock"
        );

        let coded = tokio::time::timeout(
            Duration::from_millis(300),
            jojobot.start_here(Parameters(boot_with_code(
                "gamma",
                "challenge:nothing",
                "abcd2345",
            ))),
        )
        .await;
        assert!(coded.is_err(), "a coded boot went through a held lock");

        drop(held);
        let released = tokio::time::timeout(
            Duration::from_secs(5),
            jojobot.start_here(Parameters(boot_with_code(
                "gamma",
                "challenge:nothing",
                "abcd2345",
            ))),
        )
        .await
        .expect("the lock is free, so the boot answers")
        .expect("start_here answers");
        let body = json_of(&released);
        assert_eq!(
            body["status"], "blocked",
            "no such challenge is refused: {body}"
        );
    }

    // ── the Codex read of 22a8c631: nine findings, each with its case ────────

    use crate::orientation::start_here::OrientArgs as Args;
    use crate::session::WrapSessionArgs;
    use crate::session::scripted::UnreachableRuns;
    use jojobot_domain::session::SessionState;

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
            crate::harness::Served::plain().ports(),
            Arc::new(crate::memory::testing::SpySearch::default()),
            served.mail.clone(),
            Arc::new(jojobot_domain::session::testing::InMemorySessions::new()),
            Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
            seeded_registry(),
        )
        .with_reads(served.reads)
        .with_writes(served.writes)
        .on_clock(jojobot_domain::clock::Clock::stating(day()));
        crate::mailboxes::testing::name_the_operator(&jojobot, "milhouse").await;
        make_bot(&jojobot, "gamma").await;
        jojobot
    }

    struct UndeliveredCode {
        inner: Arc<dyn jojobot_domain::log::projection::FamilyPort>,
        posted: Arc<std::sync::atomic::AtomicBool>,
        fault: Arc<crate::session::testing::FaultsAppendsNaming>,
        fail_write: bool,
    }

    impl jojobot_domain::log::projection::FamilyLender for UndeliveredCode {
        fn lend(
            &self,
            read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>),
        ) -> bool {
            self.inner.lend(read)
        }
    }
    #[async_trait::async_trait]
    impl jojobot_domain::log::projection::FamilyPort for UndeliveredCode {
        async fn settle(&self) -> Result<(), jojobot_domain::log::LogError> {
            self.inner.settle().await
        }
        fn needs_the_writer(&self) -> bool {
            self.inner.needs_the_writer()
        }
        async fn submit(
            &self,
            receipt: Option<(jojobot_domain::request::Reservation, String)>,
            members: Vec<jojobot_domain::log::projection::Member>,
            at: jiff::Timestamp,
        ) -> Result<(), jojobot_domain::log::LogError> {
            for member in &members {
                if let jojobot_domain::log::projection::Member::Mail(event) = member
                    && let jojobot_domain::log::mail::MailEvent::MessagePosted(message) =
                        &event.payload
                {
                    self.posted.store(true, std::sync::atomic::Ordering::SeqCst);
                    if self.fail_write {
                        let handle = message
                            .body
                            .split("challenge ")
                            .nth(1)
                            .unwrap()
                            .split('.')
                            .next()
                            .unwrap();
                        self.fault
                            .arm(handle, crate::session::testing::Fault::Refuse);
                    }
                    if let Some((held, _)) = receipt {
                        held.failed();
                    }
                    return Err(jojobot_domain::log::LogError::Store(
                        "delivery failed".into(),
                    ));
                }
            }
            self.inner.submit(receipt, members, at).await
        }
    }

    #[tokio::test]
    async fn failed_code_delivery_reports_whether_cleanup_was_read_and_written() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        for fail_write in [false, true] {
            let fault = crate::session::testing::FaultsAppendsNaming::new();
            let served = crate::session::testing::served_over_store(fault.clone());
            let port = served.writer().family_port();
            let serial = served.writer().serial();
            let mut jojobot = instance_over(served).await;
            let posted = Arc::new(AtomicBool::new(false));
            let failures = Arc::new(AtomicUsize::new(0));
            let delivered = jojobot.mailboxes.clone();
            jojobot.mailboxes = Arc::new(
                jojobot_domain::log::mail::Mail::over_log(
                    Arc::new(UndeliveredCode {
                        inner: port,
                        posted: posted.clone(),
                        fault: fault.clone(),
                        fail_write,
                    }),
                    *jojobot.clock(),
                )
                .serialised_by(serial),
            );
            let healthy = jojobot.reads.clone();
            let count = failures.clone();
            jojobot = jojobot
                .clone()
                .with_reads(healthy.clone().with_subject_fault(move |read, subject| {
                    if !fail_write
                        && posted.load(Ordering::SeqCst)
                        && read == "recall"
                        && subject.starts_with("challenge:")
                    {
                        count.fetch_add(1, Ordering::SeqCst);
                        return Err(MemoryError::Store("challenge read failed".into()));
                    }
                    Ok(())
                }));
            let answer = json_of(&jojobot.ask_for_code(&gamma(), day()).await.unwrap());
            let text = answer.to_string();
            assert!(
                text.contains(if fail_write {
                    "challenge could not be voided"
                } else {
                    "challenge could not be read"
                }),
                "{answer}"
            );
            assert!(!text.contains("challenge was voided"), "{answer}");
            assert_eq!(
                failures.load(Ordering::SeqCst),
                if fail_write { 0 } else { 1 }
            );
            fault.lift();
            let challenges = healthy
                .list_entities(Some(EntityKind::CHALLENGE))
                .await
                .unwrap();
            assert_eq!(challenges.len(), 1);
            assert_eq!(
                healthy.fields(&challenges[0].id).await.unwrap()["state"],
                "issued"
            );
            jojobot = jojobot.with_reads(healthy.clone());
            jojobot.mailboxes = delivered;
            let retry = json_of(&jojobot.ask_for_code(&gamma(), day()).await.unwrap());
            assert_eq!(retry["status"], "blocked", "{retry}");
            assert_eq!(retry["pending"]["challenge"], challenges[0].id.as_str());
            let issued_at: jiff::Timestamp =
                healthy.fields(&challenges[0].id).await.unwrap()["issued_at"]
                    .parse()
                    .unwrap();
            let expires_at = (issued_at + WINDOW).to_string();
            assert_eq!(retry["pending"]["expires_at"], expires_at);
            assert!(!retry.to_string().contains("waiting"), "{retry}");
            assert!(text.contains(&expires_at), "{answer}");
            assert_eq!(
                healthy
                    .list_entities(Some(EntityKind::CHALLENGE))
                    .await
                    .unwrap()
                    .len(),
                1
            );
            let later_day = day() + jiff::Span::new().days(2);
            let later = jojobot.on_clock(jojobot_domain::clock::Clock::stating(later_day));
            let renewed = json_of(&later.ask_for_code(&gamma(), later_day).await.unwrap());
            assert!(renewed["challenge"]["handle"].is_string(), "{renewed}");
            assert_ne!(renewed["challenge"]["handle"], challenges[0].id.as_str());
            assert_eq!(
                healthy.fields(&challenges[0].id).await.unwrap()["state"],
                "replaced"
            );
        }
    }

    #[tokio::test]
    async fn bookkeeping_challenge_edits_carry_the_engine_prepare_job() {
        let jojobot = instance().await;
        let (id, _) = asked(&jojobot).await;
        let (address, _) = jojobot
            .read_challenge(&id)
            .await
            .expect("read")
            .expect("issued");
        jojobot
            .write_challenge(&address, &gamma(), [(challenge::STATE, "void".into())])
            .await
            .expect("voided");
        assert_eq!(
            jojobot.reads.recall(&id).await.expect("claims")[0].fields[challenge::STATE],
            "void"
        );
    }

    #[tokio::test]
    async fn an_operator_code_takes_a_requires_agent_role_without_an_agent() {
        let jojobot = instance().await;
        jojobot
            .writes
            .capture(NewFact {
                fields: [("requires_agent".into(), "true".into())].into(),
                sets: ["requires_agent".into()].into(),
                ..NewFact::about(gamma(), "Boot with an agent", day())
            })
            .await
            .expect("the manager marks the bot");
        let (challenge, code) = asked(&jojobot).await;
        let mut args = boot_with_code("gamma", challenge.as_str(), &code);
        args.claim = Some("dev-dispatch".into());
        args.resume = Some("new".into());
        let answer = json_of(
            &jojobot
                .start_here(Parameters(args))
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
            .capture(NewFact {
                fields: [("requires_agent".into(), "true".into())].into(),
                sets: ["requires_agent".into()].into(),
                ..NewFact::about(gamma(), "Boot with an agent", day())
            })
            .await
            .expect("the manager marks the bot");
        let (challenge, code) = asked(&jojobot).await;
        let mut args = boot_with_code("gamma", challenge.as_str(), &code);
        args.claim = Some("dev-dispatch".into());
        args.resume = Some("new".into());
        let opened = json_of(&jojobot.start_here(Parameters(args)).await.unwrap());
        assert_eq!(opened["session"]["claim"]["status"], "taken", "{opened}");
        let sid = opened["session"]["sid"].as_str().unwrap();
        let run = jojobot.registry.lookup_key(sid).unwrap();
        assert!(
            jojobot
                .sessions
                .read_session(&run.card.unwrap())
                .await
                .unwrap()
                .agent
                .is_none()
        );
        let wrapped = wrap(&jojobot, sid).await;
        let code = wrapped["wrap_code"]
            .as_str()
            .expect("the first wrap opens a window");
        let mut args = boot_with_code("gamma", "", "");
        args.challenge = None;
        args.code = None;
        args.resume = Some(code.into());
        let resumed = json_of(&jojobot.start_here(Parameters(args)).await.unwrap());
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

    /// **P1: asking for a code holds the redeem lock.** Two asks for one bot
    /// that ran side by side would each scan, each create, and leave two codes
    /// redeemable. The case holds the lock itself: the ask does not finish while
    /// it is held, and does once it is released.
    #[tokio::test]
    async fn asking_for_a_code_waits_for_the_redeem_lock() {
        let jojobot = instance().await;
        let ask = || Args {
            ask_for_code: Some(true),
            bot: Some("gamma".into()),
            ..boot_with_code("gamma", "", "")
        };
        let ask = ask();
        let held = jojobot.registry.redeem_lock().lock().await;
        let waiting = tokio::time::timeout(
            Duration::from_millis(300),
            jojobot.start_here(Parameters(ask)),
        )
        .await;
        assert!(waiting.is_err(), "an ask went through a held lock");
        drop(held);
        let again = Args {
            ask_for_code: Some(true),
            bot: Some("gamma".into()),
            ..boot_with_code("gamma", "", "")
        };
        let answered = tokio::time::timeout(
            Duration::from_secs(5),
            jojobot.start_here(Parameters(again)),
        )
        .await
        .expect("the lock is free")
        .expect("start_here answers");
        assert!(json_of(&answered)["challenge"]["handle"].is_string());
    }

    /// **P1: the spend re-reads the challenge.** A code was verified, then a
    /// newer request replaced its challenge. Spending the verified code is
    /// refused, no voucher is written and the challenge stays replaced.
    #[tokio::test]
    async fn a_verified_code_is_not_spent_once_a_newer_request_replaced_its_challenge() {
        let jojobot = instance().await;
        let (handle, code) = asked(&jojobot).await;
        let verified = jojobot
            .verify_code(&gamma(), handle.as_str(), &code)
            .await
            .unwrap_or_else(|_| panic!("the right code verifies"));
        // The first challenge expires, then a newer request replaces it.
        let later_day = day() + jiff::Span::new().days(2);
        let later = jojobot
            .clone()
            .on_clock(jojobot_domain::clock::Clock::stating(later_day));
        later
            .ask_for_code(&gamma(), later_day)
            .await
            .expect("ask answers");
        let spent = jojobot.redeem_code(&verified, "abcd", day()).await;
        assert!(spent.is_err(), "a replaced challenge was spent: {spent:?}");
        let vouchers = jojobot
            .reads
            .list_entities(Some(EntityKind::VOUCHER))
            .await
            .expect("list ok");
        assert!(vouchers.is_empty(), "{vouchers:?}");
        let fields = jojobot.reads.fields(&handle).await.expect("fields ok");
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
            instance_over(crate::session::testing::served_over_store(fault.clone())).await;
        let mut plain = boot_with_code("gamma", "none", "none");
        plain.challenge = None;
        plain.code = None;
        plain.claim = Some("dev-dispatch".into());
        plain.resume = Some("new".into());
        let holder = json_of(
            &jojobot
                .start_here(Parameters(plain))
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
        coded.claim = Some("dev-dispatch".into());
        coded.resume = Some("new".into());
        let second = json_of(
            &jojobot
                .start_here(Parameters(coded))
                .await
                .expect("start_here ok"),
        );
        fault.lift();

        let holder_run = holder["session"]["run"].as_str().expect("a run name");
        assert_eq!(second["session"]["claim"]["status"], "refused", "{second}");
        assert_eq!(second["session"]["claim"]["holder"], holder_run, "{second}");
        let runs = jojobot
            .sessions
            .all_sessions()
            .await
            .expect("the runs read");
        assert!(
            runs.iter().any(|run| run.state == SessionState::Active
                && run
                    .sid
                    .as_ref()
                    .is_some_and(|sid| sid.as_str() == holder_run)),
            "the holder was displaced by a code that was not spent: {runs:?}"
        );
        let fields = jojobot.reads.fields(&handle).await.expect("fields ok");
        assert_eq!(fields["state"], "issued", "{fields:?}");
    }

    /// **P2: an ask that cannot read the standing challenge makes no second
    /// one.** The read fails, and creating a new challenge would leave two issued.
    #[tokio::test]
    async fn an_ask_that_cannot_read_the_standing_challenge_makes_no_second_one() {
        let jojobot = instance().await;
        let (first, _) = asked(&jojobot).await;
        // **Only the read of the challenge's own record fails**: the operator, the bot, the
        // operator's box and the listing of challenges all answer, so the refusal is the
        // standing challenge's and no earlier read's.
        // Sabotage: carry on past a challenge that cannot be read.
        let blind = jojobot
            .clone()
            .with_reads(jojobot.reads.clone().with_subject_fault(|read, subject| {
                if subject.starts_with("challenge:") && matches!(read, "recall" | "fields") {
                    Err(MemoryError::Store("the record cannot be read".into()))
                } else {
                    Ok(())
                }
            }));
        let refused = blind
            .ask_for_code(&gamma(), day())
            .await
            .expect("ask answers");
        assert_eq!(
            json_of(&refused)["status"],
            "blocked",
            "{}",
            json_of(&refused)
        );
        let standing = jojobot
            .reads
            .list_entities(Some(EntityKind::CHALLENGE))
            .await
            .expect("list ok");
        assert_eq!(
            standing.len(),
            1,
            "a second challenge was made: {standing:?}"
        );
        let fields = jojobot.reads.fields(&first).await.expect("fields ok");
        assert_eq!(fields["state"], "issued", "{fields:?}");
    }

    /// **P3: no log line carries the hash.** An error that reports a landed fact
    /// would print its fields, the code's hash among them.
    #[test]
    fn the_logged_form_of_an_error_leaves_the_hash_out() {
        let fact = crate::orientation::floor::prospective_fact(
            &NewFact {
                fields: [("code_hash".to_string(), "deadbeef".repeat(8))].into(),
                ..NewFact::about(EntityId("challenge:abcd".into()), "a code", day())
            },
            1,
            None,
        );
        let behind = MemoryError::FoldBehind {
            landed: jojobot_domain::memory::Landed::Fact(Box::new(fact)),
            behind: jojobot_domain::memory::search::Behind::Stale,
            source: Box::new(MemoryError::Store("the fold's re-read failed".into())),
        };
        assert!(behind.to_string().contains("deadbeef"), "the premise holds");
        assert!(
            !loggable(&behind).contains("deadbeef"),
            "{}",
            loggable(&behind)
        );
        let plain = MemoryError::Store("the store is down".into());
        assert_eq!(loggable(&plain), plain.to_string());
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
            ids.push(jojobot.issue_voucher(&held, day()).await.expect("issued"));
        }
        let wrapped = wrap(&jojobot, &sid).await;
        let mut states = Vec::new();
        for id in &ids {
            states.push(jojobot.reads.fields(id).await.expect("fields")["state"].clone());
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
            ids.push(jojobot.issue_voucher(&held, day()).await.expect("issued"));
        }
        let wrapped = wrap(&jojobot, &sid).await;
        let mut states = Vec::new();
        for id in &ids {
            states.push(jojobot.reads.fields(id).await.expect("fields")["state"].clone());
        }
        assert_eq!(states, ["escrow", "void"], "{states:?}");
        assert_eq!(wrapped["trust"]["vouchers_voided"], 1, "{wrapped}");
    }

    /// **A wrap that cannot revoke stops, and says which step failed.** The listing, a read
    /// and a write each fail in turn. The wrap is refused, the run stays active, nothing it
    /// held is claimed to have ended, and once the State answers again the same wrap goes
    /// through.
    /// Judge PORT: a_wrap_that_cannot_revoke_stops_and_says_which_step_failed.
    /// Sabotage: `void_vouchers_held_by` takes a failed listing as an empty list, a failed read
    /// as a voucher held by no one, or a failed write as one that landed.
    #[tokio::test]
    async fn a_wrap_that_cannot_revoke_stops_and_says_which_step_failed() {
        for step in ["list", "read", "write"] {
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
            let id = jojobot.issue_voucher(&held, day()).await.expect("issued");
            let blind = match step {
                "list" => jojobot
                    .clone()
                    .with_reads(jojobot.reads.clone().with_read_fault(|read| match read {
                        "list_entities" => Err(MemoryError::Store("the listing fails".into())),
                        _ => Ok(()),
                    })),
                "read" => {
                    let unreadable = id.clone();
                    jojobot
                        .clone()
                        .with_reads(jojobot.reads.clone().with_subject_fault(
                            move |read, subject| match (read, subject == unreadable.as_str()) {
                                ("recall", true) => {
                                    Err(MemoryError::Store("the read fails".into()))
                                }
                                _ => Ok(()),
                            },
                        ))
                }
                _ => jojobot
                    .clone()
                    .with_writes(world.over(FailsFromCommit::wrapping(1)).writes),
            };
            let refused = wrap(&blind, &sid).await;
            assert_eq!(refused["status"], "blocked", "{step}: {refused}");
            assert_eq!(refused["revocation"]["failed"], step, "{step}: {refused}");
            let state = jojobot.reads.fields(&id).await.expect("fields")["state"].clone();
            assert_eq!(state, "held", "{step}: the voucher cannot have ended");
            let runs = jojobot
                .sessions
                .all_sessions()
                .await
                .expect("the runs read");
            assert!(
                runs.iter().all(|run| run.state == SessionState::Active),
                "{step}: a refused wrap closed the run: {runs:?}"
            );
            let wrapped = wrap(&jojobot, &sid).await;
            assert_eq!(wrapped["trust"]["vouchers_voided"], 1, "{step}: {wrapped}");
            let state = jojobot.reads.fields(&id).await.expect("fields")["state"].clone();
            assert_eq!(state, "void", "{step}");
        }
    }

    async fn booted_sid(jojobot: &Jojobot) -> String {
        let booted = json_of(
            &jojobot
                .start_here(Parameters(Args {
                    resume: Some("new".into()),
                    ..boot_with_code("gamma", "", "")
                }))
                .await
                .expect("boot answers"),
        );
        sid_of(&booted).expect("a handle")
    }

    async fn wrap(jojobot: &Jojobot, sid: &str) -> serde_json::Value {
        json_of(
            &jojobot
                .wrap_session(Parameters(WrapSessionArgs {
                    story: "done".into(),
                    sid: sid.into(),
                }))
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
        let issued_at = jojobot.reads.fields(&first).await.expect("fields")["issued_at"].clone();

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
            .await
            .expect("list ok");
        assert_eq!(
            standing.len(),
            1,
            "a second challenge was made: {standing:?}"
        );
        assert!(
            jojobot
                .verify_code(&gamma(), first.as_str(), &code)
                .await
                .is_ok(),
            "the pending code still works"
        );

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
        let fields = jojobot.reads.fields(&first).await.expect("fields ok");
        assert_eq!(fields["state"], "replaced", "{fields:?}");
    }

    /// **P3: a boot whose session store is down says that, not that it was
    /// handed a choice.** The code is not spent either way.
    #[tokio::test]
    async fn a_coded_boot_names_an_unavailable_session_store() {
        let served = crate::harness::Served::bare();
        let jojobot = Jojobot::new(
            crate::harness::Served::plain().ports(),
            Arc::new(crate::memory::testing::SpySearch::default()),
            served.mail.clone(),
            Arc::new(UnreachableRuns(
                jojobot_domain::session::testing::InMemorySessions::new(),
            )),
            Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
            seeded_registry(),
        )
        .with_reads(served.reads)
        .with_writes(served.writes);
        crate::mailboxes::testing::name_the_operator(&jojobot, "milhouse").await;
        make_bot(&jojobot, "gamma").await;
        let (handle, code) = asked(&jojobot).await;
        let booted = json_of(
            &jojobot
                .start_here(Parameters(boot_with_code("gamma", handle.as_str(), &code)))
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
        let fields = jojobot.reads.fields(&handle).await.expect("fields ok");
        assert_eq!(fields["state"], "issued", "nothing was spent: {fields:?}");
    }
}
