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

/// The last renewal of each role, with its heartbeat and row-write timestamps.
#[derive(Debug, Default)]
pub(super) struct LeaseOverlay(RwLock<BTreeMap<ObjectId, KeptLease>>);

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
    /// **Keep a role's renewal that the writer has just made.** `false` when no
    /// thing answers to `role`.
    pub fn note_lease(
        &self,
        role: &str,
        moment: &str,
        kept_at: Timestamp,
        changed_at: Option<Timestamp>,
    ) -> bool {
        self.keep_lease(role, moment, kept_at, changed_at).is_some()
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

    /// **Drop every renewal held** and keep `rows` instead, for the boot's load of the
    /// heartbeat home. A row is `(key, moment, kept_at, changed_at)`: the key it is filed
    /// under, which names its object
    /// ([`object_filed_under`](object_filed_under)). A row naming no
    /// object is skipped. **A row filed under the key of a folded thing is skipped too**:
    /// after a merge the survivor answers for the folded role, and a merge whose clear of
    /// the home was lost leaves the row there, which would serve the survivor as renewed at
    /// the folded role's moment.
    pub fn load_leases<'a>(
        &self,
        rows: impl IntoIterator<Item = (&'a str, &'a str, Timestamp, Option<Timestamp>)>,
    ) {
        self.leases.0.write().expect("lease overlay lock").clear();
        for (key, moment, kept_at, changed_at) in rows {
            let Some(object) = object_filed_under(self, key) else {
                continue;
            };
            if self.survivor(&object) != &object {
                continue;
            }
            self.leases
                .0
                .write()
                .expect("lease overlay lock")
                .insert(object, (moment.to_string(), kept_at, changed_at));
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

/// **The object a row is filed under**, the inverse of [`storage_key_in`](super::lease_home::storage_key_in). A key with no
/// supply prefix is the object's own id when the State holds that object. Any other key is
/// read as a spelling: a supplied record's handle, and a row a handle once filed. **A merge
/// is not followed**, so the caller sees the object the key named and can tell a folded
/// object from its survivor.
pub fn object_filed_under(state: &super::State, key: &str) -> Option<crate::log::ObjectId> {
    let own = crate::log::ObjectId(key.to_string());
    if !key.starts_with(super::import::SUPPLY_PREFIX) && state.holds_object(&own) {
        return Some(own);
    }
    state.address_object(key).cloned()
}
