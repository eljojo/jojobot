//! **A Memory whose writes land and whose fold never confirms**, forwarding every
//! other port method to a real in-memory store, generated from the port
//! (`jojobot-forward`).

use super::*;

/// **Every write lands and the fold behind it never confirms — the surface's
/// own view of what `Folded` returns when its refresh fails after a
/// successful inner write.** `jojobot-adapters`' own tests prove `Folded`
/// converts that shape into [`MemoryError::FoldBehind`]; this fake produces
/// the same error directly, so a verb's handling of it is tested without
/// standing up a real fold and a store that fails on cue underneath it.
pub(crate) struct FoldBehindMemory(pub(crate) Arc<InMemoryMemory>);

#[jojobot_domain::forward(jojobot_domain::forward_memory, via = 0)]
impl Memory for FoldBehindMemory {
    async fn capture_many(
        &self,
        facts: Vec<NewFact>,
        continuation_of: std::collections::BTreeMap<usize, usize>,
    ) -> Result<Guarded<Vec<Fact>>, MemoryError> {
        match self.0.capture_many(facts, continuation_of).await? {
            Guarded::Written(facts) => Err(fold_behind(Landed::Facts(facts))),
            blocked => Ok(blocked),
        }
    }

    async fn capture(&self, fact: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        match self.0.capture(fact).await? {
            Guarded::Written(fact) => Err(fold_behind(Landed::Fact(Box::new(fact)))),
            blocked => Ok(blocked),
        }
    }
    async fn update_fact(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
    ) -> Result<Guarded<Fact>, MemoryError> {
        match self.0.update_fact(address, patch, caller).await? {
            Guarded::Written(fact) => Err(fold_behind(Landed::Fact(Box::new(fact)))),
            blocked => Ok(blocked),
        }
    }
    async fn retract(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: jiff::civil::Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<jojobot_domain::memory::Retraction, MemoryError> {
        let taken_back = self
            .0
            .retract(address, reason, date, caller, session)
            .await?;
        Err(fold_behind(Landed::Retraction(Box::new(taken_back))))
    }
    // **An edit and its claim in one act land, and the fold behind them never
    // confirms**, the shape `update_fact` has here.
    async fn update_fact_with_claim(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
        claim: NewFact,
    ) -> Result<Guarded<(Fact, Fact)>, MemoryError> {
        match self
            .0
            .update_fact_with_claim(address, patch, caller, claim)
            .await?
        {
            Guarded::Written((edited, _)) => Err(fold_behind(Landed::Fact(Box::new(edited)))),
            blocked => Ok(blocked),
        }
    }
    // **A retraction and its claim in one act land, and the fold behind them never
    // confirms**, the shape `retract` has here.
    async fn retract_with_claim(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: jiff::civil::Date,
        caller: &EntityId,
        session: Option<&str>,
        claim: NewFact,
    ) -> Result<Guarded<(jojobot_domain::memory::Retraction, Fact)>, MemoryError> {
        match self
            .0
            .retract_with_claim(address, reason, date, caller, session, claim)
            .await?
        {
            Guarded::Written((taken_back, _)) => {
                Err(fold_behind(Landed::Retraction(Box::new(taken_back))))
            }
            blocked => Ok(blocked),
        }
    }
    async fn merge(
        &self,
        folded: &EntityId,
        survivor: &EntityId,
        reason: Option<&str>,
        date: jiff::civil::Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<jojobot_domain::memory::Merge, MemoryError> {
        let done = self
            .0
            .merge(folded, survivor, reason, date, caller, session)
            .await?;
        Err(fold_behind(Landed::Merge(Box::new(done))))
    }
    // **A merge and its claim in one act land, and the fold behind them never
    // confirms**, the shape `merge` has here.
    async fn merge_with_claim(
        &self,
        folded: &EntityId,
        survivor: &EntityId,
        reason: Option<&str>,
        date: jiff::civil::Date,
        caller: &EntityId,
        claim: NewFact,
    ) -> Result<Guarded<(jojobot_domain::memory::Merge, Fact)>, MemoryError> {
        match self
            .0
            .merge_with_claim(folded, survivor, reason, date, caller, claim)
            .await?
        {
            Guarded::Written((done, _)) => Err(fold_behind(Landed::Merge(Box::new(done)))),
            blocked => Ok(blocked),
        }
    }
    // **A thing and its claim in one act land, and the fold behind them never
    // confirms**, the shape `capture` has here: the trait's default would refuse the
    // act, which no store does.
    async fn add_entity_with_first_claim(
        &self,
        new: NewEntity,
        first: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        match self.0.add_entity_with_first_claim(new, first).await? {
            Guarded::Written(created) => Err(fold_behind(Landed::Creation(Box::new(created)))),
            blocked => Ok(blocked),
        }
    }
    async fn update_entity_with_claim(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
        claim: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        match self
            .0
            .update_entity_with_claim(handle, patch, claim)
            .await?
        {
            Guarded::Written(edited) => Err(fold_behind(Landed::Creation(Box::new(edited)))),
            blocked => Ok(blocked),
        }
    }
}

/// **A [`FoldBehindMemory`] that turns degraded on cue**: until it is told, every
/// write lands and answers as a store does; after it, every write lands and the fold
/// never confirms it, and the instance record the receipt reads cannot be read.
pub(crate) struct FoldBehindWithoutInstance(
    pub(crate) Arc<InMemoryMemory>,
    pub(crate) std::sync::atomic::AtomicBool,
);

impl FoldBehindWithoutInstance {
    /// From now on the fold is behind and the instance record cannot be read.
    pub(crate) fn degrades(&self) {
        self.1.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn degraded(&self) -> bool {
        self.1.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[jojobot_domain::forward(jojobot_domain::forward_memory, via = 0)]
impl Memory for FoldBehindWithoutInstance {
    async fn capture(&self, fact: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        match self.0.capture(fact).await? {
            Guarded::Written(fact) if self.degraded() => {
                Err(fold_behind(Landed::Fact(Box::new(fact))))
            }
            other => Ok(other),
        }
    }
    async fn fields(
        &self,
        entity: &EntityId,
    ) -> Result<std::collections::BTreeMap<String, String>, MemoryError> {
        if self.degraded() && entity.as_str() == "topic:instance" {
            return Err(MemoryError::Store(
                "the instance settings cannot be read".into(),
            ));
        }
        self.0.fields(entity).await
    }
}

fn fold_behind(landed: Landed) -> MemoryError {
    MemoryError::FoldBehind {
        landed,
        behind: Behind::Stale,
        source: Box::new(MemoryError::Store("the fold's re-read failed".into())),
    }
}
