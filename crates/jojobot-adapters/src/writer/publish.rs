//! What the writer publishes after a committed write: the changes the State
//! applied, once per write, to every subscriber (rule 676). A subscriber reads
//! current content from the State and never wraps a store port.

use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, Weak};

use async_trait::async_trait;
use futures_util::FutureExt;
use jojobot_domain::mailbox::{MailboxName, MessageId};
use jojobot_domain::memory::{EntityId, WriteSummary};

/// One change the State applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// The writer reached this range after applying its readable members. A family
    /// stopped by an unreadable member stays behind and refuses its reads.
    Appended(jojobot_domain::log::Range),
    /// A message was written into this box.
    Posted(MailboxName),
    /// These messages were written or changed. The position that follows in the
    /// same publication closes the write that changed them.
    Messages(Vec<MessageId>),
    /// The mail State's count of writes after one write finished. A write that
    /// changes no message publishes it alone.
    MailPosition(u64),
    /// The store's own change signal from before a write, published when the memory
    /// State held no image to count the write in.
    Began(WriteSummary),
    /// These things changed in the memory State, each to be read again from it.
    /// `names_changed` says a handle moved, so dependents re-read under the new
    /// names. `generation` is the State's change count after this change was
    /// applied, or `None` when the State held no image to count it in.
    Things {
        touched: Vec<EntityId>,
        names_changed: bool,
        generation: Option<u64>,
    },
}

/// A reader of the writer's publication. It runs in the writer task, after the
/// State holds the whole write, so it reads the State as the caller will.
#[async_trait]
pub trait Subscriber: Send + Sync {
    async fn changed(&self, changes: &[Change]);
}

/// The publication holds every subscriber weakly. A subscriber holds the writer
/// itself, so the publication must not be the owner that closes the cycle back
/// to the writer.
#[derive(Default)]
pub(super) struct Publication {
    subscribers: Mutex<Vec<Weak<dyn Subscriber>>>,
    pending: Mutex<Vec<Change>>,
}

impl Publication {
    /// Deliver to a subscriber some other owner keeps alive. The delivery ends
    /// with that owner: a subscriber that is gone is dropped from the list.
    pub(super) fn subscribe_borrowed(&self, subscriber: Weak<dyn Subscriber>) {
        self.subscribers
            .lock()
            .expect("subscriber lock")
            .push(subscriber);
    }

    pub(super) fn record(&self, change: Change) {
        self.pending.lock().expect("pending lock").push(change);
    }

    /// Hand the changes of the write that just finished to every subscriber, and
    /// say how many of them panicked. **The write has committed by now, so a
    /// panic is reported and never raised:** raising it would answer the caller
    /// with a crash for a write that is stored, and an obedient caller writes it
    /// twice.
    pub(super) async fn deliver(&self) -> u64 {
        let changes = std::mem::take(&mut *self.pending.lock().expect("pending lock"));
        if changes.is_empty() {
            return 0;
        }
        let subscribers: Vec<Arc<dyn Subscriber>> = {
            let mut held = self.subscribers.lock().expect("subscriber lock");
            held.retain(|weak| weak.strong_count() > 0);
            held.iter().filter_map(Weak::upgrade).collect()
        };
        // A subscriber that panics must not take the change from the ones after
        // it: each is told, and each panic is logged as an error.
        let mut panicked = 0;
        for subscriber in subscribers {
            if let Err(panic) = AssertUnwindSafe(subscriber.changed(&changes))
                .catch_unwind()
                .await
            {
                panicked += 1;
                let message = panic
                    .downcast_ref::<&str>()
                    .map(|text| text.to_string())
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "a panic without a message".to_string());
                tracing::error!(%message, "a subscriber panicked after the write committed");
            }
        }
        panicked
    }
}
