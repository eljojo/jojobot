//! **Wakes the push after a post lands in a person's box, whichever caller
//! posted.** The writer publishes every post once, so the wake is made where the
//! State changes and not beside each caller that happens to post to the
//! operator. A path added later cannot miss it.
//!
//! A post into a bot's box is published and is not a person's, so it nudges
//! nothing. A post the store blocked and a post that failed publish the position
//! and no post, so they nudge nothing either. When the box's owner cannot be read
//! the push is nudged anyway: a wake with nothing to send costs a look at the
//! outbox, and a missed wake leaves a code to expire unannounced.

use std::sync::Arc;

use crate::writer::Writer;
use crate::writer::publish::{Change, Subscriber};
use async_trait::async_trait;
use jojobot_domain::push::Nudge;

pub struct NudgeOnPost {
    writer: Writer,
    push: Arc<dyn Nudge>,
}

impl NudgeOnPost {
    #[must_use = "the nudge reads posts only while its owner is kept"]
    pub fn subscribe(writer: &Writer, push: Arc<dyn Nudge>) -> Arc<Self> {
        let nudge = Arc::new(Self {
            writer: writer.clone(),
            push,
        });
        writer.subscribe_borrowed(Arc::downgrade(&nudge) as _);
        nudge
    }
}

#[async_trait]
impl Subscriber for NudgeOnPost {
    async fn changed(&self, changes: &[Change]) {
        for change in changes {
            let Change::Appended(range) = change else {
                continue;
            };
            let queued = match self.writer.appended(*range).await {
                Ok(batch) => {
                    let mut queued = false;
                    for bytes in batch.members() {
                        match crate::family_codec::decode_own::<jojobot_domain::log::mail::MailEvent>(
                            bytes,
                        ) {
                            Ok(Some(event))
                                if matches!(
                                    event.payload,
                                    jojobot_domain::log::mail::MailEvent::PushQueued { .. }
                                ) =>
                            {
                                queued = true
                            }
                            Ok(_) => {}
                            Err(error) => {
                                tracing::warn!(%error, "the push wake could not decode a published batch");
                                queued = true;
                            }
                        }
                    }
                    queued
                }
                Err(error) => {
                    tracing::warn!(%error, "the push wake could not read a published batch");
                    true
                }
            };
            if queued {
                self.push.nudge();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use jiff::Timestamp;
    use jojobot_domain::mailbox::{Guarded, MailboxName, NewMessage};
    use jojobot_domain::memory::EntityId;
    use jojobot_domain::memory::NewEntity;

    use super::*;
    use crate::testing::log_harness::LogHarness;

    #[derive(Default)]
    struct Counted(AtomicUsize);

    impl Nudge for Counted {
        fn nudge(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn new(to: &str) -> NewMessage {
        NewMessage {
            mailbox: MailboxName(to.into()),
            body: "a body".into(),
            subject: None,
            sender: "jojobot".into(),
            sent_at: Timestamp::UNIX_EPOCH,
            in_reply_to: None,
            supersedes: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
        }
    }

    /// **A post wakes the push when it lands in a person's box, and only then.**
    /// Each negative sits beside the positive it depends on: the post into the
    /// person's box is counted first, so a subscriber that never nudges and one
    /// that always nudges are each told apart.
    #[tokio::test]
    async fn only_a_post_that_lands_in_a_persons_box_nudges_the_push() {
        let world = LogHarness::boot(&Default::default(), &[]).await;
        let boxes = Arc::new((*world.mail).clone().pushing());
        for (name, owner) in [
            ("person-ned-flanders", "person:ned-flanders"),
            ("epsilon", "bot:epsilon"),
        ] {
            world
                .writes
                .add_entity(NewEntity::new(EntityId(owner.into()), name, "fixture"))
                .await
                .unwrap()
                .written()
                .unwrap();
            boxes
                .create_mailbox(&MailboxName(name.into()), &EntityId(owner.into()), None)
                .await
                .expect("a box");
        }
        let writer = world.writer();
        let nudges = Arc::new(Counted::default());
        let _nudge = NudgeOnPost::subscribe(&writer, nudges.clone());

        let landed = boxes
            .post_message(new("person-ned-flanders"))
            .await
            .expect("the post is accepted");
        assert!(matches!(landed, Guarded::Written(_)), "{landed:?}");
        assert_eq!(
            nudges.0.load(Ordering::SeqCst),
            1,
            "a person's box nudges once"
        );

        let to_a_bot = boxes
            .post_message(new("epsilon"))
            .await
            .expect("the post is accepted");
        assert!(matches!(to_a_bot, Guarded::Written(_)), "{to_a_bot:?}");
        assert_eq!(
            nudges.0.load(Ordering::SeqCst),
            1,
            "a bot's box nudges nothing"
        );

        let to_nobody = boxes.post_message(new("nobody-here")).await;
        assert!(
            !matches!(to_nobody, Ok(Guarded::Written(_))),
            "{to_nobody:?}"
        );
        assert_eq!(
            nudges.0.load(Ordering::SeqCst),
            1,
            "a post that did not land nudges nothing"
        );
    }
}
