//! Mail as a case reaches it past the verbs: over the same memory and the same writer.

use super::*;
use crate::actor::Actor;
use crate::log::claims::{Reads, Writes};
use crate::mailbox::{Delivered, Message, MessageId, NewMessage, StateCounts};
use crate::memory::EntityId;
use crate::memory::MemoryError;

#[derive(Clone)]
pub struct Mail {
    pub reads: Reads,
    pub writes: Writes,
}

impl Mail {
    pub fn ask<T>(&self, ask: impl FnOnce(Post<'_>) -> T) -> T {
        self.reads.mail(ask).expect("the mail is read")
    }

    pub async fn try_leave(&self, new: NewMessage) -> Result<Posting, MemoryError> {
        let run = new.posted_by_session.clone();
        self.writes
            .decide_mail(Actor::System("jojobot".into()), run, move |turn| {
                Ok((turn.post(&new, false)?, String::new()))
            })
            .await
    }

    pub async fn leave(&self, new: NewMessage) -> Message {
        self.try_leave(new)
            .await
            .expect("the message is left")
            .posted
    }

    pub fn by_id(&self, id: &MessageId) -> Option<Message> {
        self.ask(|post| post.message(post.mail.letter(id)?))
    }

    /// Every message a read can show, oldest first.
    pub fn all(&self) -> Vec<Message> {
        self.ask(|post| {
            post.mail
                .all()
                .into_iter()
                .filter_map(|letter| post.message(letter))
                .collect()
        })
    }

    pub fn of(&self, owner: &str) -> Vec<Message> {
        self.all()
            .into_iter()
            .filter(|message| message.to.as_str() == owner)
            .collect()
    }

    pub fn counts(&self, owner: &str) -> StateCounts {
        let owner = EntityId(owner.into());
        self.ask(|post| post.owner(&owner).map(|owner| post.count(owner).counts))
            .unwrap_or_default()
    }

    pub async fn read(&self, id: &MessageId) -> Delivered {
        let id = id.clone();
        let read = self
            .writes
            .mail(Actor::System("jojobot".into()), None, move |post, at| {
                post.read_one(&id, at)
            });
        read.await.expect("the message is taken")
    }

    pub async fn set_aside(&self, id: &MessageId, reason: &str) {
        let (id, reason) = (id.clone(), reason.to_string());
        let owner = self.by_id(&id).expect("the message is held").to;
        self.writes
            .mail(Actor::System("jojobot".into()), None, move |post, at| {
                post.set_aside(&id, &owner, &reason, at)
            })
            .await
            .expect("the message is set aside");
    }

    pub async fn finish(&self, id: &MessageId, notes: Option<&str>) {
        let (id, notes) = (id.clone(), notes.map(str::to_string));
        let owner = self.by_id(&id).expect("the message is held").to;
        self.writes
            .mail(Actor::System("jojobot".into()), None, move |post, at| {
                post.finish(std::slice::from_ref(&id), &owner, notes.as_deref(), at)
            })
            .await
            .expect("the message is finished");
    }
}
