//! **A role's lease as its renewals keep it**, beside the State and off the log
//! (rule 743). A renewal is a heartbeat: the holder is alive and only the moment
//! changes, so no event records it. The writer sets the overlay when a run renews
//! and the start loads it from the heartbeat home. A read of a role's `claimed_at`
//! takes the overlay's moment when it is the newer write of the two: a claim or a
//! release writes `claimed_at` as an event, and then the event is the newer.
//! It is runtime data: replay, snapshots and the shape fingerprint never hold it.

use std::collections::BTreeMap;
use std::sync::RwLock;

use jiff::Timestamp;

use super::State;
use crate::log::ObjectId;
use crate::memory::EntityKind;
use crate::session::{ROLE_CLAIMED_AT, ROLE_HOLDER, renewal_is_due};

/// The last renewal of each role: the moment it moved the lease to, and when it was made.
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
    /// **Keep a role's renewal that the writer has just made.**
    pub fn note_lease(&self, role: ObjectId, moment: &str, kept_at: Timestamp) {
        self.leases
            .0
            .write()
            .expect("lease overlay lock")
            .insert(role, (moment.to_string(), kept_at));
    }

    /// **The roles `run` holds whose last renewal is old enough to renew at `at`.**
    pub(super) fn leases_due(&self, run: &str, at: Timestamp) -> Vec<ObjectId> {
        let holds = |role: &ObjectId| {
            self.served_value(role, ROLE_HOLDER).as_deref() == Some(run)
                && self
                    .served_value(role, ROLE_CLAIMED_AT)
                    .is_some_and(|moment| renewal_is_due(moment.parse().ok(), at))
        };
        self.browse(Some(EntityKind::ROLE))
            .map(|(role, _)| role)
            .filter(|role| holds(role))
            .cloned()
            .collect()
    }

    /// **Drop every renewal held** and keep `rows` instead, for the boot's load of the
    /// heartbeat home. A row is `(key, moment, kept_at)`: the key it is filed
    /// under, which names its object
    /// ([`object_filed_under`](object_filed_under)). A row naming no
    /// object is skipped. **A row filed under the key of a folded thing is skipped too**:
    /// after a merge the survivor answers for the folded role, and the row would serve the
    /// survivor as renewed at the folded role's moment.
    pub fn load_leases<'a>(&self, rows: impl IntoIterator<Item = (&'a str, &'a str, Timestamp)>) {
        self.leases.0.write().expect("lease overlay lock").clear();
        for (key, moment, kept_at) in rows {
            let Some(object) = object_filed_under(self, key) else {
                continue;
            };
            if self.survivor(&object) == &object {
                self.note_lease(object, moment, kept_at);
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
            .filter(|(_, kept_at)| written.is_none_or(|written| *kept_at > written))
            .cloned()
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
