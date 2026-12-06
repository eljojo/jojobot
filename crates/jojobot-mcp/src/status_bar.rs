//! **What the caller should know and did not ask about.**
//!
//! A uniform block on every answer this surface returns, carrying what is true
//! FOR the caller right now. It rides beside whatever the verb answered and
//! never replaces it.
//!
//! # It is attached at the dispatch, not by the verbs
//!
//! One place, for the reason the argument gate is in one place: a verb written
//! tomorrow carries this without doing anything, and no verb can forget it.
//! **A block each verb had to add is a block that would be missing from
//! whichever verb somebody wrote in a hurry** — which is the verb whose caller
//! most needs telling.
//!
//! # Three entrants, and the list is the failure mode
//!
//! It ships carrying waiting mail (`mail_waiting`), a charter another identity
//! rewrote (`charter_changed`, with the call that reads it) and a pile of read
//! mail not closed (`mail_pile`, once per session). All are absent when there
//! is nothing to say. **A run whose context was compacted is
//! not told here**: a line that rode every answer told every agent the same
//! sentence on every call, and the harness hook prompts the report at the
//! compaction itself.
//! "Information when relevant" is an open slot, and the way it goes wrong is a
//! registry of reportable facts that grows because growing is what registries
//! do. A third entrant earns its place on evidence that a caller acted wrongly
//! without it.
//!
//! # It says what is true for the caller, never how jojobot knows
//!
//! How much mail is waiting is the caller's business. That jojobot read the
//! board to find out, and whether that read went well, is machinery — so a
//! board this cannot read produces **no block at all** rather than a block
//! describing the trouble. Silence here is not a claim that the box is empty:
//! nothing here is the only honest thing an unsolicited block can say, and the
//! verbs that answer FOR mail — `read_mailbox`, `start_here` — report an
//! unreadable board where a caller actually asked.

use super::*;

/// The key the block rides under. One key, so a caller reads the answer it
/// asked for and finds this beside it rather than folded into it.
const STATUS_BAR: &str = "status_bar";

/// **How many read-and-not-closed messages make a pile worth saying.** Twenty
/// open at once is a number the operator chose: a bot with a real reason to hold
/// that many is a bot something is wrong for.
const MAIL_PILE_AT: usize = 20;

/// **The teaching domain of that pile**, told once per session and again after a
/// compaction, which forgets what a run was taught.
pub(crate) const MAIL_PILE_DOMAIN: &str = "mail-pile";

pub use jojobot_query_api::words::{OwnBox, owned_box};

/// The pile block of the status bar, for `owed` messages read and not closed.
fn mail_pile_block(owed: usize, tell: &str) -> serde_json::Value {
    serde_json::json!({
        "read_and_not_closed": owed,
        "say": format!(
            "You hold {owed} messages you have read and not closed. Close the ones you \
             acted on with one mark_processed call naming message_ids. If this many is real \
             work you cannot get through, {tell}."
        ),
    })
}

/// The charter notice of the status bar.
fn charter_changed_block(by: &str, at: &str, asking: &str) -> serde_json::Value {
    serde_json::json!({
        "by": by,
        "at": at,
        "read_with": {
            "verb": "recall",
            "arguments": { "subject": asking, "charter": true },
        },
    })
}

/// A handle may be this long (`memory::validation`), and a bar names up to two.
const WIDEST_HANDLE: usize = 128;

/// **What a new post can add to a bar between its measure and its answer**: the
/// waiting-mail count appearing, with its comma.
const LATE_RACE_ROOM: usize = 24;

/// **The room the whole status bar takes when it is added after a verb measured
/// its answer**, at its widest: a waiting count, a pile naming a manager and a
/// charter notice naming two handles, each from the builder that writes it. A
/// bound, for the guarantee that a message can be handed whole whatever bar
/// its reader holds that day.
pub(crate) fn widest_late_bar_room() -> usize {
    let handle = "x".repeat(WIDEST_HANDLE);
    let tell = format!("tell {handle} with post_message");
    let mut bar = serde_json::Map::new();
    bar.insert("mail_waiting".into(), usize::MAX.into());
    bar.insert("mail_pile".into(), mail_pile_block(usize::MAX, &tell));
    bar.insert(
        "charter_changed".into(),
        charter_changed_block(&handle, "2026-10-08T15:30:12.123456789Z", &handle),
    );
    StatusBar(bar).late_room()
}

#[derive(Clone, Default)]
pub(crate) struct StatusBar(serde_json::Map<String, serde_json::Value>);

impl StatusBar {
    /// **What this bar adds to an answer that was measured without it**, with
    /// its key and the comma that joins it, and nothing for an empty bar. The
    /// pile is counted whole: it is dropped only after the verb has answered.
    pub(crate) fn late_room(&self) -> usize {
        if self.0.is_empty() {
            return 0;
        }
        1 + crate::answer::under_key(STATUS_BAR, &serde_json::Value::Object(self.0.clone()))
            + LATE_RACE_ROOM
    }

    pub(crate) fn has_pile(&self) -> bool {
        self.0.contains_key("mail_pile")
    }

    pub(crate) fn attach(
        &self,
        body: &mut serde_json::Value,
        untaught: &std::collections::BTreeSet<String>,
    ) -> bool {
        let Some(body) = body.as_object_mut() else {
            return false;
        };
        let mut bar = self.0.clone();
        if !untaught.contains(MAIL_PILE_DOMAIN) {
            bar.remove("mail_pile");
        }
        let kept = bar.contains_key("mail_pile");
        if !bar.is_empty() {
            body.insert(STATUS_BAR.into(), serde_json::Value::Object(bar));
        }
        kept
    }
}

impl Jojobot {
    pub(crate) async fn status_bar_candidate(&self, sid: Option<&str>) -> StatusBar {
        let mut bar = serde_json::Map::new();
        // One board read supplies both waiting and owed counts.
        let counts = self.own_mail_counts(sid).await;
        if let Some((waiting, _)) = counts.filter(|(waiting, _)| *waiting > 0) {
            bar.insert("mail_waiting".into(), waiting.into());
        }
        if let Some((_, owed)) = counts.filter(|(_, owed)| *owed >= MAIL_PILE_AT)
            && let Some(pile) = self.mail_pile_candidate(sid, owed).await
        {
            bar.insert("mail_pile".into(), pile);
        }
        if let Some(changed) = self.charter_changed(sid).await {
            bar.insert("charter_changed".into(), changed);
        }
        StatusBar(bar)
    }

    /// Adapt direct handler tests to the native status candidate.
    #[cfg(test)]
    pub(crate) async fn add_status_bar(&self, answered: &mut CallToolResponse, sid: Option<&str>) {
        let bar = self.status_bar_candidate(sid).await;
        let mut untaught = std::collections::BTreeSet::new();
        if bar.has_pile()
            && self
                .first_contact(MAIL_PILE_DOMAIN, self.caller(sid).ok().flatten().as_ref())
                .await
        {
            untaught.insert(MAIL_PILE_DOMAIN.into());
        }
        let CallToolResponse::Complete(result) = answered else {
            return;
        };
        for block in &mut result.content {
            let Some(text) = block.as_text() else {
                continue;
            };
            let Ok(mut body) = serde_json::from_str::<serde_json::Value>(&text.text) else {
                continue;
            };
            bar.attach(&mut body, &untaught);
            *block = ContentBlock::text(body.to_string());
            return;
        }
    }

    /// **That the caller's charter was rewritten by another identity since the
    /// session was last handed it**, with who, when and the call that reads it.
    /// `None` is every case with nothing to report, and a caller cannot act
    /// differently on them: no session, no change, a change the session has
    /// read, and a store this could not read.
    ///
    /// Reading the charter is what ends it and nothing else does.
    async fn charter_changed(&self, sid: Option<&str>) -> Option<serde_json::Value> {
        let asking = self.caller(sid).ok()??;
        let (by, at) = self.session_log.read(|view| {
            let own = view.claims.resolve(asking.bot.as_str())?;
            let notice = jojobot_domain::log::sessions::charter_change(view.sessions, own)?;
            let by = view
                .claims
                .handle(&notice.by)
                .unwrap_or_else(|| EntityId(notice.by.0.clone()));
            Some((by, notice.at))
        })??;
        if by == asking.bot {
            return None;
        }
        let told = match self.registry.charter_told_at(asking.sid.as_str()) {
            Some(told) => told,
            // A session this process did not mint is compared from the moment
            // its card says it was last handed the charter, else from the
            // moment its run began. **A run with no card and no stamp was never
            // handed the charter** (it began by answering `new` with no offer
            // code), so any rewrite by another identity is news to it.
            None => match asking.card.as_ref() {
                Some(card) => {
                    let card = self.session_log.read(|view| {
                        jojobot_domain::log::sessions::session_by_card(
                            view.sessions,
                            &jojobot_domain::log::SessionCardId(card.as_str().to_string()),
                        )
                        .ok()
                    })??;
                    card.charter_told_at.unwrap_or(card.started_at)
                }
                None => jojobot_domain::session::NEVER_TOLD,
            },
        };
        (at > told)
            .then(|| charter_changed_block(by.as_str(), &at.to_string(), asking.bot.as_str()))
    }

    /// **The box a bot owns**, found by its owner rather than by its name.
    ///
    /// A bot's box is named for its handle, and nothing enforces that: the box
    /// states who owns it, so ownership is the fact to read and the name is a
    /// convention a caller should never have to know.
    ///
    /// **One box per bot is settled, so anything else is damage.** Not a case
    /// to choose from and not a shape to leave room for: picking one of two
    /// would deliver half somebody's mail and report it as all of it.
    pub(crate) async fn own_box(&self, bot: &EntityId) -> OwnBox {
        let Ok(boxes) = self.mailboxes.list_mailboxes().await else {
            return OwnBox::Unreadable;
        };
        owned_box(&boxes, bot)
    }

    /// How many messages are waiting for whoever is asking, when that is worth
    /// saying.
    ///
    /// `None` covers every case where there is nothing to report, and they are
    /// deliberately one answer: no session handle, a handle that addresses no
    /// session, a caller whose box holds nothing new, and a board that could
    /// not be read. **A caller cannot act differently on any of them**, and
    /// spelling them apart here would be this block explaining jojobot to
    /// somebody who asked about something else.
    #[cfg(test)]
    async fn mail_waiting(&self, sid: Option<&str>) -> Option<usize> {
        let (waiting, _) = self.own_mail_counts(sid).await?;
        (waiting > 0).then_some(waiting)
    }

    /// **How many messages in the caller's own box are new, and how many are read
    /// and not closed.** `None` is every case [`Jojobot::mail_waiting`] names.
    async fn own_mail_counts(&self, sid: Option<&str>) -> Option<(usize, usize)> {
        let asking = self.caller(sid).ok()??;
        // **Which box is theirs and what is in it are one question of the
        // board.** The listing carries both, and this block runs on every
        // answer the surface gives — so a second read here is a second read of
        // the whole message table on every call jojobot serves.
        let boxes = self.mailboxes.list_mailboxes().await.ok()?;
        let OwnBox::The(own) = owned_box(&boxes, &asking.bot) else {
            return None;
        };
        // A person's box is counted for nobody: it is not a bot's own.
        boxes
            .iter()
            .find(|held| held.name == own && !held.is_private())
            .map(|held| (held.counts.new, held.counts.read))
    }

    /// **A pile of mail read and not closed, said once per session.** A bot that
    /// holds this many read messages either has not closed what it acted on, which
    /// one call fixes, or has more work than it can get through, which its manager
    /// should know. Said on the first answer past the threshold and again after a
    /// compaction, which forgets what a run was taught.
    async fn mail_pile_candidate(
        &self,
        sid: Option<&str>,
        owed: usize,
    ) -> Option<serde_json::Value> {
        let asking = self.caller(sid).ok()??;
        let manager = self
            .reads
            .fields(&asking.bot)
            .await
            .ok()
            .and_then(|fields| fields.get(jojobot_domain::memory::REPORTS_TO).cloned());
        let tell = match &manager {
            Some(manager) => format!("tell {manager} with post_message"),
            None => "tell the person who runs you".to_string(),
        };
        Some(mail_pile_block(owed, &tell))
    }

    /// **What is genuinely waiting for a bot in its own box, right now** — the
    /// same figure [`Jojobot::mail_waiting`] reports, but for a bot named
    /// directly rather than for whoever is asking, and with zero kept as a real
    /// answer rather than folded into "nothing to report".
    ///
    /// **Zero has to survive here.** This is what travels with a message so a
    /// later reader can check a claim about the sender's own mail against what
    /// was actually true when they sent it — and a sender who truly had
    /// nothing waiting is a fact worth keeping, not silence.
    ///
    /// `None` only when jojobot could not tell: no box, or a board it could not
    /// read.
    pub(crate) async fn own_new_count(&self, bot: &EntityId) -> Option<usize> {
        let boxes = self.mailboxes.list_mailboxes().await.ok()?;
        let OwnBox::The(own) = owned_box(&boxes, bot) else {
            return None;
        };
        boxes
            .iter()
            .find(|held| held.name == own && !held.is_private())
            .map(|held| held.counts.new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mailboxes::testing::{counting_handler, owning, send};

    /// **One read of the board per answer.** The block rides on every call this
    /// surface serves, so a second read here is a second read on every call —
    /// and the two questions it asks, which box is the caller's and what is
    /// waiting in it, are both answered by the one table.
    ///
    /// Paired with the count the block reports, because a bar that read the
    /// board no times at all would satisfy a bound on reads by itself.
    #[tokio::test]
    async fn the_block_reads_the_board_once() {
        let (jojobot, board) = counting_handler();
        let asking = owning(&jojobot, "otto").await;
        owning(&jojobot, "gamma").await;
        send(&jojobot, "otto", "gamma", "your turn on the damper").await;

        let before = board.reads();
        let mut answered: CallToolResponse = CallToolResult::success(vec![ContentBlock::text(
            serde_json::json!({ "status": "ok" }).to_string(),
        )])
        .into();
        jojobot.add_status_bar(&mut answered, Some(&asking)).await;

        let CallToolResponse::Complete(result) = &answered else {
            panic!("a completed call is what the block attaches to");
        };
        let text = result
            .content
            .first()
            .and_then(|block| block.as_text())
            .expect("the answer is one text block")
            .text
            .clone();
        let body: serde_json::Value = serde_json::from_str(&text).expect("the answer is JSON");
        assert_eq!(
            body["status_bar"]["mail_waiting"], 1,
            "the block reports the one message waiting: {body}"
        );
        assert_eq!(
            board.reads() - before,
            1,
            "the block asks the board for the whole table once and derives both facts from it"
        );
    }

    /// **A person's box is counted for nobody.** The block says how much mail
    /// waits in the caller's own box. A handle bound to a person owns a person's
    /// box, which is not a bot's own, and the count of mail waiting for the
    /// operator is not the business of whoever holds such a handle. The bot
    /// beside it, with mail waiting, is the positive: the block does count a
    /// bot's own box.
    #[tokio::test]
    async fn a_persons_box_is_counted_for_nobody() {
        use crate::mailboxes::testing::{a_persons_box, store_counts};
        let jojobot = crate::mailboxes::testing::mailbox_handler();
        owning(&jojobot, "epsilon").await;
        let held = a_persons_box(&jojobot, "milhouse").await;
        let bot = owning(&jojobot, "gamma").await;
        send(&jojobot, "person:milhouse", "epsilon", "for the operator").await;
        send(&jojobot, "gamma", "epsilon", "for gamma").await;
        assert_eq!(store_counts(&jojobot, &held).await, (1, 0, 0));
        let person = jojobot
            .registry
            .mint(&EntityId("person:milhouse".into()))
            .expect("a free handle")
            .as_str()
            .to_string();

        assert_eq!(jojobot.mail_waiting(Some(&bot)).await, Some(1));
        assert_eq!(jojobot.mail_waiting(Some(&person)).await, None);
        assert_eq!(
            jojobot
                .own_new_count(&EntityId("person:milhouse".into()))
                .await,
            None
        );
        assert_eq!(
            jojobot.own_new_count(&EntityId("bot:gamma".into())).await,
            Some(1)
        );
    }
}
