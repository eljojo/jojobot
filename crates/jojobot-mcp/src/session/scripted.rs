//! **A call that waits on cue**, for the cases that need two callers to meet where the case
//! decides. Test only.

use std::sync::Arc;

/// **A call that waits until a case lets it go**, so a case decides where two
/// callers meet instead of hoping a scheduler puts them there.
///
/// The first caller to arrive parks until [`Hold::release`]; every later caller
/// goes straight through. A case waits on [`Hold::parked`] to know the first one
/// is in the gap, starts the second, and releases the first when the second has
/// either got past or is stuck behind a lock.
pub(crate) struct Hold {
    taken: std::sync::atomic::AtomicBool,
    arrived: tokio::sync::Semaphore,
    freed: tokio::sync::Semaphore,
}

impl Hold {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Hold {
            taken: std::sync::atomic::AtomicBool::new(false),
            arrived: tokio::sync::Semaphore::new(0),
            freed: tokio::sync::Semaphore::new(0),
        })
    }

    /// Returns once the first caller is parked.
    pub(crate) async fn parked(&self) {
        self.arrived
            .acquire()
            .await
            .expect("the hold is never closed")
            .forget();
    }

    /// Lets the parked caller go.
    pub(crate) fn release(&self) {
        self.freed.add_permits(1);
    }

    pub(crate) async fn pass(&self) {
        if !self.taken.swap(true, std::sync::atomic::Ordering::SeqCst) {
            self.arrived.add_permits(1);
            self.freed
                .acquire()
                .await
                .expect("the hold is never closed")
                .forget();
        }
    }
}
