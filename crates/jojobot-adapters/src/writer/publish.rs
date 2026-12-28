//! What the writer publishes after a committed write: the batches the State
//! applied, once per write, to every subscriber (rule 676). A subscriber reads
//! current content from the State and never wraps a store port.

use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, Weak};

use async_trait::async_trait;
use futures_util::FutureExt;

use crate::replica::StoredBatch;

/// A reader of the writer's publication. It runs in the writer task, after the
/// State holds the whole write, so it reads the State as the caller will.
#[async_trait]
pub trait Subscriber: Send + Sync {
    /// **The batches of one write, each after the State applied its readable members.** A batch
    /// carries them, so a subscriber never reads the store. A family stopped by an unreadable
    /// member stays behind and refuses its reads.
    async fn applied(&self, batches: &[Arc<StoredBatch>]);
}

/// The publication holds every subscriber weakly. A subscriber holds the writer
/// itself, so the publication must not be the owner that closes the cycle back
/// to the writer.
#[derive(Default)]
pub(super) struct Publication {
    subscribers: Mutex<Vec<Weak<dyn Subscriber>>>,
    pub(super) pending: Mutex<Vec<Arc<StoredBatch>>>,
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

    pub(super) fn record(&self, batch: Arc<StoredBatch>) {
        self.pending.lock().expect("pending lock").push(batch);
    }

    /// Hand the batches of the write that just finished to every subscriber, and
    /// say how many of them panicked. **The write has committed by now, so a
    /// panic is reported and never raised:** raising it would answer the caller
    /// with a crash for a write that is stored, and an obedient caller writes it
    /// twice.
    pub(super) async fn deliver(&self) -> u64 {
        let batches = std::mem::take(&mut *self.pending.lock().expect("pending lock"));
        if batches.is_empty() {
            return 0;
        }
        let subscribers: Vec<Arc<dyn Subscriber>> = {
            let mut held = self.subscribers.lock().expect("subscriber lock");
            held.retain(|weak| weak.strong_count() > 0);
            held.iter().filter_map(Weak::upgrade).collect()
        };
        // A subscriber that panics must not take the batches from the ones after
        // it: each is told, and each panic is logged as an error.
        let mut panicked = 0;
        for subscriber in subscribers {
            if let Err(panic) = AssertUnwindSafe(subscriber.applied(&batches))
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
