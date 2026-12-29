//! **Short forms the cases use on the types of the domain.** No served code calls one.

use std::collections::BTreeMap;

use crate::app::AppOutcome;
use crate::memory::graph::{GraphQuery, Selection};
use crate::memory::kinds::{KindSet, SHIPPED};
use crate::memory::search::{Found, Hit};
use crate::memory::types::{DeclaredType, Origin};
use crate::memory::{
    ClaimWrite, Entity, EntityId, Fact, Guarded, MemoryError, Override, guard_fit_resolved,
};

impl ClaimWrite {
    /// **This write, read off a claim as it stands.** The whole claim is what a
    /// write carries, so a store appending one has nothing to choose.
    ///
    /// **The moment is handed in rather than read here**, because this stays a
    /// function of its arguments: a store stamps the write it is appending, and
    /// a store reading one back hands over what it kept.
    pub fn of(fact: &Fact, ordinal: usize, written_at: Option<jiff::Timestamp>) -> Self {
        ClaimWrite {
            ordinal,
            written_at,
            session: None,
            bot: None,
            content: fact.content.clone(),
            details: fact.details.clone(),
            provenance: fact.provenance,
            standing: fact.standing,
            status: fact.status,
            recorded_at: fact.recorded_at,
            attributes: fact.attributes.clone(),
            edge: fact.edge.clone(),
            derived_from: fact.derived_from.clone(),
            receipt: fact.receipt.clone(),
            app_stamp: fact.app_stamp.clone(),
            refs: Some(fact.refs.clone()),
            stands_for: Some(fact.stands_for.clone()),
        }
    }
}

impl<T> Guarded<T> {
    /// The written record, or `None` if the guard blocked the write.
    pub fn written(self) -> Option<T> {
        match self {
            Guarded::Written(v) => Some(v),
            Guarded::Blocked { .. } => None,
        }
    }
}

impl AppOutcome {
    /// The event and its first claim, when this call wrote them.
    pub fn landed(self) -> Option<(Entity, Fact)> {
        match self {
            AppOutcome::Landed(landed) => landed.written(),
            AppOutcome::Repeat(_) | AppOutcome::Conflict => None,
        }
    }
}

impl GraphQuery {
    /// The query for one entity's facts — what this verb answered before it
    /// could walk, and still the commonest thing asked of it.
    pub fn subject(subject: EntityId) -> Self {
        GraphQuery {
            select: Selection {
                subject: Some(subject),
                ..Selection::default()
            },
            ..GraphQuery::default()
        }
    }
}

impl KindSet {
    /// **The kinds this build ships and nothing else**, for a case that judges a
    /// handle against a store that was seeded and declared no kind of its own.
    pub fn shipped() -> Self {
        let shipped = |token: &&str| (token.to_string(), Origin::Shipped);
        KindSet::new(SHIPPED.iter().map(shipped).collect())
    }
}

impl Hit {
    /// The thing this hit is, when it is one.
    pub fn thing(&self) -> Option<&Entity> {
        match &self.found {
            Found::Thing(thing) => Some(thing),
            _ => None,
        }
    }
}

impl Override<'_> {
    /// No override: the call is the first one, or a call that expects no refusal.
    pub fn none() -> Self {
        Self::default()
    }
}

/// [`guard_fit_resolved`] with no key that names a thing.
pub fn guard_fit(
    kind: &str,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    declared: &[DeclaredType],
) -> Result<(), MemoryError> {
    guard_fit_resolved(kind, before, after, declared, &BTreeMap::new(), &[])
}
