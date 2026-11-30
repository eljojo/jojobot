//! A notifier that records deliveries and can fail them.

use super::{Notification, Notifier, Undelivered};
use async_trait::async_trait;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// **A notifier that records what it was given and can be taken down.** While it
/// is down every delivery fails; while it is up every delivery lands once.
pub struct FakeNotifier {
    down: AtomicBool,
    delivered: Mutex<Vec<Notification>>,
}

impl FakeNotifier {
    /// A notifier that is up.
    pub fn new() -> Self {
        FakeNotifier {
            down: AtomicBool::new(false),
            delivered: Mutex::new(Vec::new()),
        }
    }

    /// Fail every delivery from here.
    pub fn go_down(&self) {
        self.down.store(true, Ordering::SeqCst);
    }

    /// Deliver again.
    pub fn come_up(&self) {
        self.down.store(false, Ordering::SeqCst);
    }

    /// Everything delivered so far, in order.
    pub fn delivered(&self) -> Vec<Notification> {
        self.delivered.lock().expect("notifier lock").clone()
    }
}

impl Default for FakeNotifier {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Notifier for FakeNotifier {
    async fn deliver(&self, notification: &Notification) -> Result<(), Undelivered> {
        match self.down.load(Ordering::SeqCst) {
            true => Err(Undelivered("the fake notifier is down".into())),
            false => {
                self.delivered
                    .lock()
                    .expect("notifier lock")
                    .push(notification.clone());
                Ok(())
            }
        }
    }
}
