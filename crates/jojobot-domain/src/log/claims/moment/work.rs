//! **What has to be done**: what a thing owes on a day, and what stops a piece of work.

use super::*;
use crate::attention::{Carrier, Due, Owes, Unreadable, owes_as, shipped, unreadable_because};
use crate::memory::done_gate::NeedsRead;
use crate::memory::filter::Subject;
use crate::memory::readiness::{Ask, Blocker, DEPENDS_ON, blocked_by};
use crate::memory::review;
use crate::memory::types::list_items;

/// Why a thing owes nothing on the day asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LeftOut {
    NotDueYet,
    NotYetOpened,
    /// Done, or ended by the word its keys take.
    Finished,
    /// It holds none of the keys a day is worked out from.
    NoSchedule,
}

impl LeftOut {
    pub const ALL: [LeftOut; 4] = [
        LeftOut::NotDueYet,
        LeftOut::NotYetOpened,
        LeftOut::Finished,
        LeftOut::NoSchedule,
    ];

    pub fn token(self) -> &'static str {
        match self {
            LeftOut::NotDueYet => "not_due_yet",
            LeftOut::NotYetOpened => "not_yet_opened",
            LeftOut::Finished => "finished",
            LeftOut::NoSchedule => "no_schedule",
        }
    }
}

/// **The questions that need more of a thing than its values**, asked of the things a
/// selection matched. Each drops things, counts them, and may set the order.
#[derive(Clone, Copy, Default)]
pub struct Passes {
    pub owed_on: Option<Date>,
    pub ready: Option<Ask>,
    pub unreviewed: bool,
}

/// How many things each question dropped.
#[derive(Default)]
pub struct Dropped {
    pub owes_nothing: BTreeMap<LeftOut, BTreeMap<String, usize>>,
    pub not_ready: usize,
}

impl Thing<'_> {
    /// What the thing owes, by the keys it holds and the operator's own words for done.
    pub fn owes(&self, holds: &BTreeMap<String, String>) -> Result<Owes, MemoryError> {
        let carriers = shipped();
        let carriers: Vec<&dyn Carrier> = carriers.iter().map(AsRef::as_ref).collect();
        Ok(owes_as(
            self.row.kind.as_token(),
            &carriers,
            holds,
            self.now.instance()?,
        ))
    }

    /// Which keys of its schedule the thing lacks or holds unreadably, when it cannot say when
    /// it falls due.
    pub fn lacks(&self, holds: &BTreeMap<String, String>) -> Option<Unreadable> {
        let carriers = shipped();
        let carriers: Vec<&dyn Carrier> = carriers.iter().map(AsRef::as_ref).collect();
        unreadable_because(&carriers, holds)
    }

    /// **What stops this piece of work from being started**, nothing when it can be.
    pub fn blockers(&self, holds: &BTreeMap<String, String>) -> Result<Vec<Blocker>, MemoryError> {
        let mut named = BTreeMap::new();
        for item in holds
            .get(DEPENDS_ON)
            .into_iter()
            .flat_map(|held| list_items(held))
        {
            if let Some(needed) = self.now.found(&EntityId(item.to_string()))? {
                let (kind, archived) = (needed.row.kind.as_token(), needed.row.archived.is_some());
                named.insert(
                    item.to_string(),
                    (kind.to_string(), needed.fields()?, archived),
                );
            }
        }
        let archived = self.row.archived.is_some();
        let subject = Subject {
            kind: self.row.kind.as_token(),
            fields: holds,
            archived,
        };
        Ok(blocked_by(
            &subject,
            &NeedsRead {
                named,
                instance: self.now.instance()?.clone(),
            },
        ))
    }
}

impl Moment {
    /// **Keeps the things these questions keep.** What waits for a review comes oldest change
    /// first, and what is owed oldest due first. The thing the call named stays, so a caller can
    /// read why it is not ready.
    pub fn pass(
        &self,
        picked: &mut Picked,
        passes: &Passes,
        named: Option<&ObjectId>,
    ) -> Result<Dropped, MemoryError> {
        let mut dropped = Dropped::default();
        if passes.owed_on.is_none() && passes.ready.is_none() && !passes.unreviewed {
            return Ok(dropped);
        }
        // Without the operator's words nobody can say what is finished, and that is said once
        // and not of every thing asked about.
        if passes.owed_on.is_some() || passes.ready.is_some() {
            self.instance()?;
        }
        let mut kept = Vec::with_capacity(picked.things.len());
        for object in picked.things.drain(..) {
            let Some(thing) = self.standing(&object) else {
                continue;
            };
            let holds = match thing.fields() {
                Ok(holds) => holds,
                Err(damage) => {
                    picked.unreadable.insert(thing.row.id, damage);
                    continue;
                }
            };
            let mut place = ((false, Timestamp::MIN), (0, Date::MIN));
            if let Some(day) = passes.owed_on {
                let nothing = match thing.owes(&holds)? {
                    Owes::Finished => Some(LeftOut::Finished),
                    Owes::Due(Due::Never) => Some(LeftOut::NoSchedule),
                    Owes::Due(Due::NotYetOpened) => Some(LeftOut::NotYetOpened),
                    Owes::Due(due) if due.owed_on(day) => {
                        place.1 = due.staleness();
                        None
                    }
                    Owes::Due(_) => Some(LeftOut::NotDueYet),
                };
                if let Some(why) = nothing {
                    let kinds = dropped.owes_nothing.entry(why).or_default();
                    *kinds.entry(thing.row.kind.as_token().into()).or_default() += 1;
                    continue;
                }
            }
            if let Some(ask) = passes.ready {
                // What waits on a thing nobody can read is not known to be ready.
                let blockers = match thing.blockers(&holds) {
                    Ok(blockers) => blockers,
                    Err(damage) => {
                        picked.unreadable.insert(thing.row.id, damage);
                        continue;
                    }
                };
                if !ask.keeps(blockers.is_empty(), &blockers) && named != Some(&object) {
                    dropped.not_ready += 1;
                    continue;
                }
            }
            if passes.unreviewed {
                let ages = thing.ages();
                if !review::is_unreviewed(&ages) {
                    continue;
                }
                place.0 = review::oldest_change_first(Some(&ages));
            }
            kept.push((place, object));
        }
        kept.sort_by_key(|(place, _)| *place);
        picked.things = kept.into_iter().map(|(_, object)| object).collect();
        Ok(dropped)
    }
}
