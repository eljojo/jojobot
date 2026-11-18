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

/// The last renewal of each role: its moment and when the heartbeat was kept.
#[derive(Debug, Default)]
pub(super) struct LeaseOverlay(RwLock<BTreeMap<ObjectId, (String, Timestamp)>>);

impl Clone for LeaseOverlay {
    fn clone(&self) -> Self {
        Self(RwLock::new(
            self.0.read().expect("lease overlay lock").clone(),
        ))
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
    /// **Keep a role's renewal.** `false` when no thing answers to `role`.
    pub fn note_lease(&self, role: &str, moment: &str, kept_at: Timestamp) -> bool {
        let Some(object) = self.resolve(role) else {
            return false;
        };
        self.leases
            .0
            .write()
            .expect("lease overlay lock")
            .insert(object.clone(), (moment.to_string(), kept_at));
        true
    }

    /// **Drop every renewal held** and keep `rows` instead, for the fold's fill. A
    /// row naming no thing is skipped.
    pub fn load_leases<'a>(&self, rows: impl IntoIterator<Item = (&'a str, &'a str, Timestamp)>) {
        self.leases.0.write().expect("lease overlay lock").clear();
        for (role, moment, kept_at) in rows {
            self.note_lease(role, moment, kept_at);
        }
    }

    /// **The thing's renewal**, when it or a thing folded into it holds one. A role
    /// merged into another is served as the survivor, so the renewal it kept under
    /// its own object answers for the survivor, the newest when two were kept.
    pub(super) fn lease_of(&self, subject: &ObjectId) -> Option<(String, Timestamp)> {
        let target = self.survivor(subject);
        // **A renewal is a write of the moment, and the newest write wins.** The
        // survivor's own `claimed_at` write may be newer than a renewal a folded
        // role kept, and then the renewal is the older of the two and is not served.
        let written = self
            .held_fields
            .things
            .get(target)
            .and_then(|held| held.keys.get(ROLE_CLAIMED_AT))
            .and_then(|held| held.age);
        let kept = self.leases.0.read().expect("lease overlay lock");
        // **On a tie the survivor's own renewal is served**, as the store and the
        // fake keep it, and not whichever the order the objects are held in puts
        // last. Among folded things with the same moment the one first in that order.
        kept.iter()
            .filter(|(object, _)| self.survivor(object) == target)
            .filter(|(_, (_, kept_at))| written.is_none_or(|written| *kept_at > written))
            .max_by(|(a, (_, kept_a)), (b, (_, kept_b))| {
                kept_a
                    .cmp(kept_b)
                    .then((*a == target).cmp(&(*b == target)))
                    .then(b.cmp(a))
            })
            .map(|(_, renewal)| renewal.clone())
    }

    /// A write of `claimed_at` is a claim, a release or a renewal that carries
    /// more than the lease, and it supersedes every renewal held for the thing,
    /// the renewals of the things folded into it included.
    pub(super) fn drop_lease_on(&self, subject: &ObjectId, key: &str) {
        if key == ROLE_CLAIMED_AT {
            let target = self.survivor(subject);
            self.leases
                .0
                .write()
                .expect("lease overlay lock")
                .retain(|object, _| self.survivor(object) != target);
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
