//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl Seam {
    /// **Commit a write as one append through the log port** (the way the teaching
    /// family commits): the ledger and claims events are sealed as one batch at the head
    /// the seam holds and appended. A committed append applies to the State; an append
    /// whose outcome is not known leaves the seam behind, so the next write settles from
    /// the log before it builds on the State; a head that has moved (a second writer
    /// appended) is read up to, and the caller decides the write again.
    ///
    /// **The caller serializes writes on one seam.** `submit` is called inside the
    /// writer's job, so no second write is decided or committed between this write's
    /// decision and its append. The conflict check below sees a head that a catch-up
    /// moved; a batch this seam committed itself (`applied_commit`) does not count as
    /// one, because under that serialization it cannot happen between decide and append.
    pub(crate) async fn submit(
        &self,
        events: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        at: Timestamp,
    ) -> Result<(), LedgerError> {
        self.submit_members(None, Self::members(events, claims), at)
            .await
    }

    /// The ledger events of a batch and its claims, in the order a batch holds them.
    pub(crate) fn members(events: Vec<LedgerEvent>, claims: Vec<Event<ClaimEvent>>) -> Vec<Member> {
        let claims = claims.into_iter().map(Member::Claims);
        events
            .into_iter()
            .map(Member::Ledger)
            .chain(claims)
            .collect()
    }

    /// **The seam over a log that is only a [`LogStore`]**: no rows, no transaction. It
    /// boots from the snapshot and the tail as the rows' seam does, and a write commits
    /// through [`Seam::submit`].
    pub(crate) async fn over(store: Arc<dyn LogStore>) -> Result<Arc<Self>, LedgerError> {
        let seam = Box::pin(Self::assembled(store, None, None)).await?;
        seam.catch_up().await?;
        Ok(seam)
    }

    pub(crate) fn set_behind(&self, behind: bool) {
        self.lock_mut("set_behind").0.behind = behind;
    }
}
