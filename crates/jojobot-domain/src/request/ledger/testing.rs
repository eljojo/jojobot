//! What the cases read of the ledger's work, and the spend they make through the log.

use super::*;

/// What the ledger did last, for a case.
#[derive(Clone, Default)]
pub(super) struct Seen {
    last_fill: Arc<Mutex<Option<Receipt>>>,
    refusal: Arc<Mutex<Option<String>>>,
}

impl Seen {
    pub(super) fn filled(&self, request: &Receipt) {
        *self.last_fill.lock().expect("the ledger receipt") = Some(request.clone());
    }
}

impl Ledger {
    pub fn last_fill(&self) -> Option<Receipt> {
        self.seen
            .last_fill
            .lock()
            .expect("the ledger receipt")
            .clone()
    }

    pub async fn expire_for_test(&self, receipt: &Receipt) {
        let me = self.clone();
        let key = receipt
            .key
            .clone()
            .expect("a log receipt has its generation");
        self.run(async move {
            me.port.settle().await.map_err(failed)?;
            me.append(vec![LedgerEvent::RequestExpired { key }]).await
        })
        .await
        .expect("the request expires through the log");
    }
}

#[async_trait::async_trait]
impl crate::request::testing::SpendRequests for Ledger {
    async fn spend(
        &self,
        reservation: crate::request::Reservation,
        landed: String,
    ) -> Result<(), MemoryError> {
        let me = self.clone();
        // The fake mail and session rails use the same log submission as claims.
        let result = self
            .run(async move {
                if let Err(error) = me.port.settle().await {
                    reservation.failed();
                    return Err(error.into());
                }
                me.port
                    .submit(Some((reservation, landed)), Vec::new(), me.clock.now())
                    .await
                    .map_err(MemoryError::from)
            })
            .await;
        *self.seen.refusal.lock().expect("the ledger refusal") = match &result {
            Err(MemoryError::Refused(words)) => Some(words.clone()),
            _ => None,
        };
        result
    }

    fn take_refusal(&self) -> Option<String> {
        self.seen.refusal.lock().expect("the ledger refusal").take()
    }
}
