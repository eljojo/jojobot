//! **The state of the work a list entry points at, read beside the entry.**
//!
//! Position is not readiness: a list never skips a blocked entry or promotes a
//! ready one, and ticking an entry says the list item is done and not that the
//! work is. So the entry shows the work's own state next to it, read from the
//! work each time and stored nowhere. The verdict is [`ready::verdict_of`], the
//! one question the ready view asks, so the two cannot part.

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::memory::ready;
use jojobot_domain::log::claims::{Moment, Thing};
use jojobot_domain::memory::{entries, readiness::Blocker};

/// **One piece of work as a linked entry shows it.**
pub(crate) struct Linked {
    handle: EntityId,
    status: Option<String>,
    owner: Option<String>,
    blockers: Vec<Blocker>,
    /// Whether its status means done, archived or not. The verdict never says
    /// finished for archived work, so this is read from the status itself.
    status_finished: bool,
}

impl Linked {
    /// **Whether the work is still to be done**: neither finished nor archived.
    pub(crate) fn is_open(&self) -> bool {
        !self
            .blockers
            .iter()
            .any(|blocker| matches!(blocker, Blocker::Finished | Blocker::Archived))
    }

    /// **Whether the work left the bundle**: archived and never finished. An
    /// archived piece of work whose status means done still counts as done; one
    /// that did not finish is no longer part of what the list is about, as a
    /// dropped entry is not.
    pub(crate) fn left_the_bundle(&self) -> bool {
        !self.status_finished
            && self
                .blockers
                .iter()
                .any(|blocker| matches!(blocker, Blocker::Archived))
    }

    /// **Whether the work is finished**: its status means done, by the shipped
    /// word or a word the instance maps to it, archived or not.
    pub(crate) fn is_finished(&self) -> bool {
        self.status_finished
    }

    /// **The block a list read carries on the entry**: the work, its status and
    /// owner, and the verdict as the ready view renders it.
    pub(crate) fn as_read(&self) -> serde_json::Value {
        let mut block = serde_json::json!({ "handle": self.handle.to_string() });
        if let Some(status) = &self.status {
            block["status"] = status.as_str().into();
        }
        if let Some(owner) = &self.owner {
            block["owner"] = owner.as_str().into();
        }
        ready::render(&mut block, &self.blockers, ready::BLOCKED_BY_ROOM);
        block
    }

    /// **The block a tick's receipt carries**: the work, its status, and whether
    /// it is still open. The tick changed none of it.
    pub(crate) fn as_receipt(&self) -> serde_json::Value {
        let mut block = serde_json::json!({
            "handle": self.handle.to_string(),
            "work_open": self.is_open(),
        });
        if let Some(status) = &self.status {
            block["status"] = status.as_str().into();
        }
        block
    }
}

/// **How far along a bundle is**, worked out at each read from the work its
/// entries link and stored nowhere. The one function that counts.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Progress {
    done: usize,
    of: usize,
}

impl Progress {
    /// **Done out of all**: of the links, those that are a piece of work or a
    /// project are the whole, and those among them that are finished are done. A
    /// link to anything else (a person, a place) counts for nothing, and neither
    /// does work that was archived unfinished. `None` when no link is left, so a
    /// list of plain entries says nothing about progress.
    pub(crate) fn of(
        links: &BTreeSet<EntityId>,
        linked: &BTreeMap<EntityId, Linked>,
    ) -> Option<Progress> {
        let work: Vec<&Linked> = links
            .iter()
            .filter_map(|link| linked.get(link))
            .filter(|work| !work.left_the_bundle())
            .collect();
        (!work.is_empty()).then(|| Progress {
            done: work.iter().filter(|work| work.is_finished()).count(),
            of: work.len(),
        })
    }

    /// **The block a list read carries**: the two numbers and the words that say
    /// them, `done` once every piece is.
    pub(crate) fn as_read(&self) -> serde_json::Value {
        serde_json::json!({
            "done": self.done,
            "of": self.of,
            "reads": if self.done == self.of {
                "done".to_string()
            } else {
                format!("{} of {} done", self.done, self.of)
            },
        })
    }

    /// **The row a bundle's read carries for one of its lists**: the list's own
    /// block, and the list it is the block of.
    pub(crate) fn as_row(&self, list: &EntityId) -> serde_json::Value {
        let mut row = self.as_read();
        row["list"] = list.to_string().into();
        row
    }
}

/// **One row for each list standing directly under a piece of work whose entries link
/// work**, by handle. A list that links no work has no row. **A read that fails is an error**
/// (rule 130): a bundle that dropped the list it could not read would read further along
/// than it is.
pub(crate) fn progress_under(bundle: &Thing<'_>) -> Result<Vec<serde_json::Value>, MemoryError> {
    let mut rows = Vec::new();
    for list in bundle.children(EntityKind::LIST) {
        if list.row.archived.is_some() {
            continue;
        }
        let setting = entries::Setting::of(&list.fields()?);
        let links = entries::counted_links(&list.claims()?, setting);
        let progress = Progress::of(&links, &linked_in(bundle.now, &links)?);
        rows.extend(progress.map(|progress| progress.as_row(&list.row.id)));
    }
    Ok(rows)
}

/// **The state of each piece of work among `handles`**, by handle. A handle that is not a
/// piece of work or a project has no state and is left out. **A read that fails is an
/// error**, never a handle left out: the rest would then count as the whole.
pub(crate) fn linked_in(
    now: &Moment,
    handles: &BTreeSet<EntityId>,
) -> Result<BTreeMap<EntityId, Linked>, MemoryError> {
    let mut linked = BTreeMap::new();
    let work =
        |handle: &&EntityId| matches!(handle.kind(), Some(EntityKind::WORK | EntityKind::PROJECT));
    for handle in handles.iter().filter(work) {
        let Some(thing) = now.found(handle)? else {
            continue;
        };
        let (kind, fields) = (thing.row.kind.as_token(), thing.fields()?);
        let state = Linked {
            handle: thing.row.id.clone(),
            status: fields.get("status").cloned(),
            owner: fields.get("owner").cloned(),
            blockers: thing.blockers(&fields)?,
            status_finished: jojobot_domain::memory::completion::is_met(
                kind,
                &fields,
                now.instance()?,
            ),
        };
        linked.insert(thing.row.id, state);
    }
    Ok(linked)
}
