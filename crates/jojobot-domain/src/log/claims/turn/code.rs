//! **The operator's word, as a code**: asked for by a session, sent to the operator's own box, and
//! heard at the door of the run it starts.

use super::*;
use crate::challenge::{self, Challenge, ChallengeState, Redemption, WINDOW, decide_redemption};
use crate::log::mail::Letter;
use crate::mailbox;
use crate::memory::EntityKind;
use crate::voucher::{ROOT, Voucher, VoucherState};

const ASSISTANT: &str = "bot:assistant";

/// The code an operator typed, and the challenge it answers.
#[derive(Debug, Clone)]
pub struct Word {
    pub challenge: EntityId,
    pub hash: String,
}

/// What asking for a code came to.
#[derive(Debug)]
pub enum Asked {
    /// The code is in the operator's box, and this challenge waits for it.
    Sent(EntityId),
    /// A code that was asked for before is still good, until then.
    Standing {
        challenge: EntityId,
        until: Timestamp,
    },
}

impl Turn<'_> {
    /// **Ask for a code to start a run of `bot`.** One challenge stands for a bot: a good one is
    /// not replaced, so that a session gone wrong cannot burn the operator's codes, and one whose
    /// time is over is. `letter` carries the code into the operator's box, in the words `body`
    /// finds for the challenge, and the challenge stands only if it does.
    pub fn ask_for_code(
        &mut self,
        bot: &EntityId,
        code_hash: String,
        today: Date,
        mut letter: Letter,
        body: impl FnOnce(&EntityId) -> String,
    ) -> Result<Asked, MemoryError> {
        for held in self.holding(EntityKind::CHALLENGE, challenge::BOT, bot.as_str())? {
            let standing = challenge_of(&self.now, &held)?;
            let Some(issued) = standing.filter(|held| held.state == ChallengeState::Issued) else {
                continue;
            };
            let until = issued.issued_at + WINDOW;
            if self.at <= until {
                return Ok(Asked::Standing {
                    challenge: held,
                    until,
                });
            }
            let over = (
                challenge::STATE,
                ChallengeState::Replaced.as_token().to_string(),
            );
            self.rewrite(&held, challenge::CODE_HASH, [over])?;
        }
        let made = Challenge {
            bot: bot.clone(),
            code_hash,
            state: ChallengeState::Issued,
            issued_at: self.at,
            wrong_tries: 0,
        };
        let words = format!("a code for {bot}");
        let made = self.keep(EntityKind::CHALLENGE, made.fields(), words, today)?;
        letter.message.body = body(&made);
        self.send(letter)?;
        Ok(Asked::Sent(made))
    }

    /// **A message jojobot sends with this change.** Its sender is handed none of its own mail.
    fn send(&mut self, letter: Letter) -> Result<(), MemoryError> {
        let view = FamilyView {
            claims: &self.now,
            ..self.before
        };
        let unsent = |why: String| MemoryError::Store(format!("a message was not sent: {why}"));
        let sent = letter
            .decide(view, self.at, false)
            .map_err(|error| unsent(error.to_string()))?;
        if !matches!(sent.answer, mailbox::Guarded::Written(_)) {
            return Err(unsent("its box is not to be had".into()));
        }
        let sent: Vec<_> = sent
            .events
            .into_iter()
            .map(|event| Member::Mail(self.said(event)))
            .collect();
        self.change.beside.extend(sent);
        Ok(())
    }

    /// **Hear the operator's code.** The right one is spent by the run it starts, and a wrong one
    /// is counted and starts none.
    pub(super) fn hear(&mut self, start: &Start) -> Result<(), Refused> {
        let Some(Word {
            challenge: handle,
            hash,
        }) = &start.word
        else {
            return Ok(());
        };
        let held =
            challenge_of(&self.now, handle)?.ok_or_else(|| Refused::NoChallenge(handle.clone()))?;
        if held.bot != start.bot {
            return Err(Refused::AnotherBotsChallenge(handle.clone(), held.bot));
        }
        match decide_redemption(&held, self.at, challenge::same(hash, &held.code_hash)) {
            Redemption::Granted => Ok(()),
            Redemption::WrongCode { void } => {
                let tries = held.wrong_tries + 1;
                let over = void.then(|| ChallengeState::Void.as_token().to_string());
                let said = [(challenge::WRONG_TRIES, tries.to_string())];
                let said = said
                    .into_iter()
                    .chain(over.map(|over| (challenge::STATE, over)));
                self.rewrite(handle, challenge::CODE_HASH, said)?;
                Err(Refused::WrongCode {
                    challenge: handle.clone(),
                    tries,
                    void,
                })
            }
            over => Err(Refused::ChallengeOver(handle.clone(), over)),
        }
    }

    /// **The right code is spent and `run` holds a voucher for it**: the root when the bot is the
    /// assistant, and the bot's ordinary one otherwise.
    pub(super) fn redeem(
        &mut self,
        word: &Word,
        start: &Start,
        run: &RunId,
    ) -> Result<(EntityId, Voucher), MemoryError> {
        let instance = Reads::fields_from(&self.now, &EntityId(memory::INSTANCE_RECORD.into()));
        let operator = instance
            .ok()
            .and_then(|mut held| held.remove(memory::OPERATOR));
        let nobody = || MemoryError::InvalidFact("no person is the operator".into());
        let spent = (
            challenge::STATE,
            ChallengeState::Redeemed.as_token().to_string(),
        );
        self.rewrite(&word.challenge, challenge::CODE_HASH, [spent])?;
        let bot = start.bot.to_string();
        let right = if bot == ASSISTANT { ROOT } else { "boot-as" }.to_string();
        let words = format!("a voucher for {right} on {bot}");
        let granted = Voucher {
            right,
            target: bot,
            holder: run.0.clone(),
            issuer: operator.ok_or_else(nobody)?.trim().to_string(),
            parent: None,
            state: VoucherState::Held,
        };
        let id = self.keep(EntityKind::VOUCHER, granted.fields(), words, start.today)?;
        Ok((id, granted))
    }
}

/// The challenge jojobot keeps under `handle`, or none.
pub fn challenge_of(state: &State, handle: &EntityId) -> Result<Option<Challenge>, MemoryError> {
    if handle.kind() != Some(EntityKind::CHALLENGE) {
        return Ok(None);
    }
    match Reads::fields_from(state, handle) {
        Err(MemoryError::UnknownEntity { .. }) => Ok(None),
        fields => Ok(Challenge::from_fields(&fields?)),
    }
}
