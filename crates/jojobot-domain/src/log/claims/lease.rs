//! **A role's lease as its renewals keep it**, beside the State and off the log
//! (rule 743). A renewal is a heartbeat: the holder is alive and only the moment
//! changes, so no event records it. The writer sets the overlay when a renewal
//! lands and loads it from the heartbeat home when the fold fills. A read of a
//! role's `claimed_at` takes the overlay's moment when there is one. A claim or a
//! release writes `claimed_at` as an event and drops it, as it clears the home.
//! It is runtime data: replay, snapshots and the shape fingerprint never hold it.

use std::collections::BTreeMap;
use std::sync::RwLock;

use jiff::Timestamp;

use super::State;
use crate::log::ObjectId;
use crate::session::ROLE_CLAIMED_AT;

type KeptLease = (String, Timestamp, Option<Timestamp>);

/// The last renewal of each role, with its heartbeat and row-write timestamps, and
/// how many renewals the writer has told this State of. **The count never falls**:
/// a claim drops the renewal and the count stays, so the version a thing reports
/// does not go back.
#[derive(Debug, Default)]
pub(super) struct LeaseOverlay(
    RwLock<BTreeMap<ObjectId, KeptLease>>,
    RwLock<BTreeMap<ObjectId, u64>>,
);

impl Clone for LeaseOverlay {
    fn clone(&self) -> Self {
        Self(
            RwLock::new(self.0.read().expect("lease overlay lock").clone()),
            RwLock::new(self.1.read().expect("lease overlay lock").clone()),
        )
    }
}

/// The overlay is no part of what a State is, so two States are equal without it.
impl PartialEq for LeaseOverlay {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for LeaseOverlay {}

impl State {
    /// **Keep a role's renewal that the writer has just made.** `false` when no
    /// thing answers to `role`. A renewal appends no event, so it is counted here for
    /// [`write_marker`](State::write_marker): the version of the thing moves with it.
    pub fn note_lease(
        &self,
        role: &str,
        moment: &str,
        kept_at: Timestamp,
        changed_at: Option<Timestamp>,
    ) -> bool {
        let Some(object) = self.keep_lease(role, moment, kept_at, changed_at) else {
            return false;
        };
        *self
            .leases
            .1
            .write()
            .expect("lease overlay lock")
            .entry(object)
            .or_insert(0) += 1;
        true
    }

    fn keep_lease(
        &self,
        role: &str,
        moment: &str,
        kept_at: Timestamp,
        changed_at: Option<Timestamp>,
    ) -> Option<ObjectId> {
        let object = self.resolve(role)?.clone();
        self.leases
            .0
            .write()
            .expect("lease overlay lock")
            .insert(object.clone(), (moment.to_string(), kept_at, changed_at));
        Some(object)
    }

    /// **The renewals the writer has told this State of for a thing**, which its
    /// version counts beside the writes it holds. A merge carries what the folded
    /// thing's marker held onto the survivor ([`State::write_marker`]), renewals
    /// included, so the count here is the thing's own.
    pub(super) fn renewals_noted(&self, subject: &ObjectId) -> u64 {
        self.leases
            .1
            .read()
            .expect("lease overlay lock")
            .get(self.survivor(subject))
            .copied()
            .unwrap_or(0)
    }

    /// **Drop every renewal held** and keep `rows` instead, for the fold's fill. A
    /// row naming no thing is skipped. **A thing whose served lease the fill changes
    /// moves its version**, as a renewal the writer told the State of does: the fill
    /// may be what brings a renewal whose read failed, and a cache keyed on the
    /// version would otherwise keep the older lease. A fill that finds the renewals as
    /// they were moves nothing.
    pub fn load_leases<'a>(
        &self,
        rows: impl IntoIterator<Item = (&'a str, &'a str, Timestamp, Option<Timestamp>)>,
    ) {
        let before: BTreeMap<ObjectId, (String, Timestamp)> =
            std::mem::take(&mut *self.leases.0.write().expect("lease overlay lock"))
                .into_iter()
                .map(|(object, (moment, kept_at, _))| (object, (moment, kept_at)))
                .collect();
        for (role, moment, kept_at, changed_at) in rows {
            self.keep_lease(role, moment, kept_at, changed_at);
        }
        let after: BTreeMap<ObjectId, (String, Timestamp)> = self
            .leases
            .0
            .read()
            .expect("lease overlay lock")
            .iter()
            .map(|(object, (moment, kept_at, _))| (object.clone(), (moment.clone(), *kept_at)))
            .collect();
        let mut counts = self.leases.1.write().expect("lease overlay lock");
        for object in before.keys().chain(after.keys()) {
            if before.get(object) != after.get(object) {
                *counts.entry(object.clone()).or_insert(0) += 1;
            }
        }
    }

    /// **The thing's own renewal**, when it holds one. **A merge keeps the
    /// survivor's renewal and drops the folded thing's**: a role merged into another
    /// is served as the survivor, and the renewal it kept under its own object
    /// answers for nobody, so nothing is compared between the two.
    pub(super) fn lease_of(&self, subject: &ObjectId) -> Option<(String, Timestamp)> {
        let target = self.survivor(subject);
        // **A renewal is a write of the moment, and the newest write wins.** A
        // `claimed_at` write the thing holds may be newer than its renewal, a claim
        // it inherited through a merge included, and then the renewal is the older
        // of the two and is not served.
        let written = self
            .held_fields
            .things
            .get(target)
            .and_then(|held| held.keys.get(ROLE_CLAIMED_AT))
            .and_then(|held| held.age);
        self.leases
            .0
            .read()
            .expect("lease overlay lock")
            .get(target)
            .filter(|(_, kept_at, _)| written.is_none_or(|written| *kept_at > written))
            .map(|(moment, kept_at, _)| (moment.clone(), *kept_at))
    }

    pub(super) fn lease_change(&self, subject: &ObjectId) -> Option<Timestamp> {
        self.leases
            .0
            .read()
            .expect("lease overlay lock")
            .get(self.survivor(subject))
            .and_then(|(_, _, changed_at)| *changed_at)
    }

    /// A write of `claimed_at` is a claim, a release or a renewal that carries
    /// more than the lease, and it supersedes the renewal held for the thing.
    pub(super) fn drop_lease_on(&self, subject: &ObjectId, key: &str) {
        if key == ROLE_CLAIMED_AT {
            self.leases
                .0
                .write()
                .expect("lease overlay lock")
                .remove(self.survivor(subject));
        }
    }

    /// **The fields a thing holds, with its renewal laid over `claimed_at`.**
    pub(super) fn with_lease(
        &self,
        subject: &ObjectId,
        mut fields: BTreeMap<String, String>,
    ) -> BTreeMap<String, String> {
        if fields.contains_key(ROLE_CLAIMED_AT)
            && let Some((moment, _)) = self.lease_of(subject)
        {
            fields.insert(ROLE_CLAIMED_AT.to_string(), moment);
        }
        fields
    }
}
