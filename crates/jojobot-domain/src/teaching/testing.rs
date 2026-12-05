//! An in-memory [`Teachings`], and the contract every backend must satisfy.

use std::sync::Mutex;

use jiff::Timestamp;

use super::events::{RunId, State};
use super::{TeachingError, Teachings};
use crate::session::Sid;

/// The teaching event interpreter, held in memory for contract cases.
#[derive(Debug, Default)]
pub struct InMemoryTeachings {
    contacted: Mutex<State>,
}

impl InMemoryTeachings {
    /// An empty ledger.
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait::async_trait]
impl Teachings for InMemoryTeachings {
    async fn first_contact(
        &self,
        sid: &Sid,
        domain: &str,
        at: Timestamp,
    ) -> Result<bool, TeachingError> {
        let mut contacted = self.contacted.lock().expect("the ledger is poisoned");
        let prepared = contacted
            .first_contact(&RunId(sid.as_str().to_string()), domain, at)
            .map_err(|refusal| TeachingError::Refused(refusal.to_string()))?;
        for event in prepared.events {
            contacted.apply(&event);
        }
        Ok(prepared.answer)
    }

    async fn select_contacts(
        &self,
        sid: &Sid,
        domains: &[String],
        select: super::ContactSelection,
        at: Timestamp,
    ) -> Result<std::collections::BTreeSet<String>, TeachingError> {
        let mut contacted = self.contacted.lock().expect("the ledger is poisoned");
        let prepared = contacted
            .select_contacts(&RunId(sid.as_str().to_string()), domains, select, at)
            .map_err(|refusal| TeachingError::Refused(refusal.to_string()))?;
        for event in prepared.events {
            contacted.apply(&event);
        }
        Ok(prepared.answer)
    }

    async fn has_contact(&self, sid: &Sid, domain: &str) -> Result<bool, TeachingError> {
        let contacted = self.contacted.lock().expect("the ledger is poisoned");
        Ok(contacted.has_contact(&RunId(sid.as_str().to_string()), domain))
    }

    async fn forget(&self, sid: &Sid) -> Result<(), TeachingError> {
        let mut contacted = self.contacted.lock().expect("the ledger is poisoned");
        let prepared = contacted.forget(&RunId(sid.as_str().to_string()));
        for event in prepared.events {
            contacted.apply(&event);
        }
        Ok(())
    }

    async fn taught(&self) -> Result<Option<Vec<(Sid, String)>>, TeachingError> {
        let contacted = self.contacted.lock().expect("the ledger is poisoned");
        let all: Vec<(Sid, String)> = contacted
            .taught()
            .map(|(sid, domain)| (Sid(sid.0.clone()), domain.clone()))
            .collect();
        Ok(Some(all))
    }
}

/// The contract — run against the fake here and against the real store in
/// `jojobot-adapters`, so the two answer alike.
pub mod contract {
    use super::*;

    fn sid(s: &str) -> Sid {
        Sid(s.to_string())
    }

    /// A fixed instant, so the contract never reads a clock.
    fn at() -> Timestamp {
        Timestamp::from_second(1_780_000_000).expect("a valid fixed instant")
    }

    /// The first call for a `(sid, domain)` pair is first contact.
    async fn first_touch_is_first_contact(store: &dyn Teachings) {
        assert!(
            store
                .first_contact(&sid("kwyj"), "claims", at())
                .await
                .expect("the store answers"),
            "nothing has touched this pair yet"
        );
    }

    /// The same session touching the same domain again is not first contact.
    async fn a_second_touch_is_not_first_contact(store: &dyn Teachings) {
        let who = sid("boba");
        assert!(
            store
                .first_contact(&who, "claims", at())
                .await
                .expect("the store answers"),
            "the first call records it"
        );
        assert!(
            !store
                .first_contact(&who, "claims", at())
                .await
                .expect("the store answers"),
            "the second call finds the row the first one left"
        );
    }

    /// A second domain does not inherit the first's contact — the mechanism
    /// carries no notion of which domains exist, only which pairs have been
    /// recorded.
    async fn a_second_domain_is_untouched_by_the_first(store: &dyn Teachings) {
        let who = sid("flnj");
        store
            .first_contact(&who, "claims", at())
            .await
            .expect("the store answers");
        assert!(
            store
                .first_contact(&who, "mailbox", at())
                .await
                .expect("the store answers"),
            "a different domain, same session, is still a first contact"
        );
    }

    /// A second session is untouched by the first's contact — the row is
    /// keyed on both, not on the domain alone.
    async fn a_second_session_is_untouched_by_the_first(store: &dyn Teachings) {
        store
            .first_contact(&sid("gzod"), "claims", at())
            .await
            .expect("the store answers");
        assert!(
            store
                .first_contact(&sid("vhrm"), "claims", at())
                .await
                .expect("the store answers"),
            "a different session, same domain, is still a first contact"
        );
    }

    /// Forgetting a session makes its next touch of every domain a first
    /// contact, and leaves every other session's contacts where they were.
    async fn forgetting_a_session_teaches_it_again_and_touches_no_other(store: &dyn Teachings) {
        let (gone, kept) = (sid("hpwq"), sid("zxcv"));
        for who in [&gone, &kept] {
            for domain in ["claims", "mailbox"] {
                store
                    .first_contact(who, domain, at())
                    .await
                    .expect("the store answers");
            }
        }
        store.forget(&gone).await.expect("the store forgets");
        for domain in ["claims", "mailbox"] {
            assert!(
                store
                    .first_contact(&gone, domain, at())
                    .await
                    .expect("the store answers"),
                "a forgotten session meets {domain} as a first contact"
            );
            assert!(
                !store
                    .first_contact(&kept, domain, at())
                    .await
                    .expect("the store answers"),
                "another session's {domain} contact stays recorded"
            );
        }
        store
            .forget(&sid("none"))
            .await
            .expect("forgetting a session with no rows is not an error");
    }

    /// **Asking whether a pair is held records nothing.** The pair is absent
    /// before and after the ask, so the first contact that follows is still the
    /// first; once recorded, only that pair answers present.
    async fn asking_whether_a_pair_is_held_records_nothing(store: &dyn Teachings) {
        let who = sid("rtyu");
        assert!(
            !store
                .has_contact(&who, "skill-read:rhythms")
                .await
                .expect("the store answers"),
            "nothing has touched this pair yet"
        );
        assert!(
            store
                .first_contact(&who, "skill-read:rhythms", at())
                .await
                .expect("the store answers"),
            "the ask above wrote no row, so this is still the first contact"
        );
        assert!(
            store
                .has_contact(&who, "skill-read:rhythms")
                .await
                .expect("the store answers"),
            "the first contact left the pair held"
        );
        assert!(
            !store
                .has_contact(&who, "skill-read:projects")
                .await
                .expect("the store answers"),
            "another domain of the same session is not held"
        );
        assert!(
            !store
                .has_contact(&sid("uiop"), "skill-read:rhythms")
                .await
                .expect("the store answers"),
            "another session's same domain is not held"
        );
    }

    /// **A domain wider than the store's column is refused, never stored**, and
    /// one exactly as wide lands. The real store enforces the column; a double
    /// that took any width would pass a key the store drops.
    async fn a_domain_wider_than_the_column_is_refused(store: &dyn Teachings) {
        let who = sid("mnbv");
        let fits = "d".repeat(crate::teaching::DOMAIN_WIDTH);
        assert!(
            store
                .first_contact(&who, &fits, at())
                .await
                .expect("a domain as wide as the column lands"),
            "a domain exactly as wide as the column is a first contact"
        );
        let wide = "d".repeat(crate::teaching::DOMAIN_WIDTH + 1);
        assert!(
            store.first_contact(&who, &wide, at()).await.is_err(),
            "a domain one character wider than the column is refused"
        );
    }

    /// Run every case, each against a store of its own.
    pub async fn run_all<S, F, Fut>(fresh: F)
    where
        S: Teachings,
        F: Fn() -> Fut,
        Fut: std::future::Future<Output = S>,
    {
        first_touch_is_first_contact(&fresh().await).await;
        a_second_touch_is_not_first_contact(&fresh().await).await;
        a_second_domain_is_untouched_by_the_first(&fresh().await).await;
        a_second_session_is_untouched_by_the_first(&fresh().await).await;
        forgetting_a_session_teaches_it_again_and_touches_no_other(&fresh().await).await;
        asking_whether_a_pair_is_held_records_nothing(&fresh().await).await;
        a_domain_wider_than_the_column_is_refused(&fresh().await).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_fake_satisfies_the_contract() {
        contract::run_all(|| async { InMemoryTeachings::new() }).await;
    }
}
