//! **The mail rail as the operator's window reads it, and the operator's two
//! actions**, built from the ports so a page holds neither.
//!
//! The read moves nothing. The commands check, inside themselves, that the
//! operator is one person with one box and that the message is in it, which is
//! the same reading the verbs make of the record (rule 598).

use jojobot_domain::log::mail::Mail;
use std::sync::Arc;

use jojobot_domain::actor::Actor;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Reads;
use jojobot_domain::mailbox::visibility::{MessageVisibility, VisibleBoxes, visible_boxes};
use jojobot_domain::mailbox::{Acting, Mailbox, MailboxError, MailboxName, MessageId};
use jojobot_domain::memory::{EntityId, MemoryError};
use jojobot_query_api::{
    MailHandle, MailRail, OperatorIs, OperatorMail, OperatorMailCommands, RailMessages, Refused,
};

use crate::orientation::instance_zone::operator_of;

struct Rail {
    reads: Reads,
    mailboxes: Arc<Mail>,
}

#[async_trait::async_trait]
impl MailRail for Rail {
    async fn operator(&self) -> Result<OperatorIs, MemoryError> {
        operator_of(&self.reads).await
    }

    async fn boxes(&self, asker: &Actor) -> Result<Vec<Mailbox>, MailboxError> {
        let board = self.mailboxes.list_mailboxes().await?;
        if matches!(asker, Actor::Operator) {
            return Ok(board);
        }
        let visible = self.visible_to(asker, &board).await?;
        Ok(board
            .into_iter()
            .filter(|held| visible.message(&held.name, None) == MessageVisibility::Readable)
            .collect())
    }

    async fn messages(
        &self,
        asker: &Actor,
        in_box: Option<&MailboxName>,
    ) -> Result<RailMessages, MailboxError> {
        let visible = match asker {
            Actor::Operator => None, // The operator reads the whole rail.
            _ => {
                let board = self.mailboxes.list_mailboxes().await?;
                Some(self.visible_to(asker, &board).await?)
            }
        };
        let caller = asker.bot().map(EntityId::as_str);
        let readable = |held: &MailboxName, authored: bool| {
            visible.as_ref().is_none_or(|visible| {
                visible.message(held, caller.filter(|_| authored)) == MessageVisibility::Readable
            })
        };
        let (mut messages, left_out) = self
            .mailboxes
            .select_messages(in_box, caller, readable)
            .await?;
        let mut notes_withheld = Vec::new();
        if let Some(visible) = &visible {
            for message in &mut messages {
                // **The author of mail into a box it does not read inside never
                // reads the recipient's notes** (rule 139): the decision search
                // and read_message make.
                if !visible.reads_inside(&message.mailbox) && message.notes.take().is_some() {
                    notes_withheld.push(message.id.clone());
                }
            }
        }
        Ok(RailMessages {
            messages,
            notes_withheld,
            left_out,
        })
    }
}

impl Rail {
    /// **What this asker may read**, by the one rule search and read-by-id use.
    /// The operator reads the whole rail and does not come here; an actor that
    /// is no bot has no place on the chart and reads nothing.
    async fn visible_to(
        &self,
        asker: &Actor,
        board: &[Mailbox],
    ) -> Result<VisibleBoxes, MailboxError> {
        let chart = super::visibility::reports_to_chart(&self.reads)
            .await
            .map_err(|err| MailboxError::Store(err.to_string()))?;
        Ok(visible_boxes(asker.bot(), &chart, board))
    }
}

/// The read handle for the mail rail.
pub fn rail(reads: Reads, mailboxes: Arc<Mail>) -> MailHandle {
    MailHandle::from(Arc::new(Rail { reads, mailboxes }) as Arc<dyn MailRail>)
}

struct Commands {
    reads: Reads,
    mailboxes: Arc<Mail>,
    clock: Clock,
}

impl Commands {
    /// **Everything both actions need to be true before they touch a message**:
    /// the instance names an operator who is a person and has one box, and the
    /// message is in it. Returns the operator and the box.
    async fn guard(&self, id: &MessageId) -> Result<(EntityId, Mailbox), Refused> {
        let operator = match operator_of(&self.reads).await {
            Ok(OperatorIs::Person(operator)) => operator,
            Ok(OperatorIs::Nobody) => return Err(Refused::NoOperator),
            Ok(OperatorIs::NotAPerson(held)) => return Err(Refused::NotAPerson(held)),
            Err(err) => return Err(Refused::RecordUnreadable(err.to_string())),
        };
        let boxes = self
            .mailboxes
            .list_mailboxes()
            .await
            .map_err(|err| Refused::BoardUnreadable(err.to_string()))?;
        let own_box = match crate::owned_box(&boxes, &operator) {
            crate::OwnBox::The(name) => boxes
                .into_iter()
                .find(|held| held.name == name)
                .ok_or_else(|| {
                    Refused::BoardUnreadable("the box the board named is not on it".into())
                })?,
            crate::OwnBox::None => return Err(Refused::NoBox),
            crate::OwnBox::Several(names) => {
                return Err(Refused::SeveralBoxes(
                    names.iter().map(|name| name.as_str().to_string()).collect(),
                ));
            }
            crate::OwnBox::Unreadable => {
                return Err(Refused::BoardUnreadable(
                    "the board could not be read for the operator's box".into(),
                ));
            }
        };
        match self.mailboxes.message_by_id(id).await {
            Ok(Some(message)) if message.mailbox == own_box.name => Ok((operator, own_box)),
            Ok(_) => Err(Refused::NotTheirs),
            Err(err) => Err(Refused::BoardUnreadable(err.to_string())),
        }
    }
}

fn operator_job() -> jojobot_domain::log::claims::job::CaptureJob {
    jojobot_domain::log::claims::job::CaptureJob {
        actor: jojobot_domain::actor::Actor::Operator,
        size: Arc::new(|_, _, _| None),
        boot: None,
    }
}

#[async_trait::async_trait]
impl OperatorMail for Commands {
    async fn open(&self, id: &MessageId) -> Result<EntityId, Refused> {
        let (operator, _) = self.guard(id).await?;
        jojobot_domain::log::claims::job::within(
            operator_job(),
            self.mailboxes
                .read_message(id, Acting::unnamed(self.clock.now())),
        )
        .await
        .map_err(|err| Refused::Failed(err.to_string()))?;
        Ok(operator)
    }

    async fn mark_processed(
        &self,
        id: &MessageId,
        note: Option<&str>,
    ) -> Result<EntityId, Refused> {
        let (operator, own_box) = self.guard(id).await?;
        jojobot_domain::log::claims::job::within(
            operator_job(),
            self.mailboxes.mark_processed(
                id,
                &own_box.name,
                note,
                Acting::unnamed(self.clock.now()),
            ),
        )
        .await
        .map_err(|err| Refused::Failed(err.to_string()))?;
        Ok(operator)
    }
}

/// The handle for the operator's two actions.
pub fn commands(reads: Reads, mailboxes: Arc<Mail>, clock: Clock) -> OperatorMailCommands {
    OperatorMailCommands::from(Arc::new(Commands {
        reads,
        mailboxes,
        clock,
    }) as Arc<dyn OperatorMail>)
}
