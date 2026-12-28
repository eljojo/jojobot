//! **What the log holds of spent request ids and of app attempts.**

use jiff::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::log::shared_map::SharedMap;
use crate::log::{ObjectId, RequestId};

/// An id is free again once it is no longer kept, so the moment it was spent tells one use of it
/// from the next, and a late answer cannot reach the wrong one.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub struct RequestKey {
    pub actor: ObjectId,
    pub id: RequestId,
    pub generation: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Request {
    pub key: RequestKey,
    pub verb: String,
    pub digest: String,
}

/// A write under an id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Commit {
    pub request: Request,
    /// What the write returned to the verb, as JSON text. A repeat gives it when there is no
    /// receipt.
    pub landed: String,
    /// The verb's answer, as JSON text, once the verb gave it.
    pub receipt: Option<String>,
    pub written_at: Timestamp,
    pub expires_at: Timestamp,
}

#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub struct AppKey {
    pub app_id: String,
    pub event_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppAttempt {
    pub key: AppKey,
    pub digest: String,
    pub landed: String,
    pub written_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedgerEvent {
    RequestCommitted(Commit),
    RequestReceiptRecorded { key: RequestKey, receipt: String },
    RequestExpired { key: RequestKey },
    AppAttemptCommitted(AppAttempt),
}

/// The spent ids that are still kept, and every app attempt. **What is dropped is decided by the
/// moment an event carries**, never by the clock, so a replay holds what the live run held.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct State {
    #[serde(with = "crate::log::shared_map::entries")]
    #[schemars(with = "Vec<((ObjectId, RequestId), Commit)>")]
    requests: SharedMap<(ObjectId, RequestId), Commit>,
    /// Each held id under the moment it is kept to, the first to go first.
    #[serde(with = "crate::log::shared_map::keys")]
    #[schemars(with = "BTreeSet<(Timestamp, ObjectId, RequestId)>")]
    kept_to: SharedMap<(Timestamp, ObjectId, RequestId), ()>,
    #[serde(with = "crate::log::shared_map::entries")]
    #[schemars(with = "Vec<(AppKey, AppAttempt)>")]
    apps: SharedMap<AppKey, AppAttempt>,
}

impl State {
    pub fn apply(&mut self, event: &LedgerEvent) {
        match event {
            LedgerEvent::RequestCommitted(commit) => {
                let RequestKey { actor, id, .. } = commit.request.key.clone();
                // The build before this one stored one event for each part of a write.
                let mut held = commit.clone();
                if let Some(parts) = self
                    .requests
                    .get(&(actor.clone(), id.clone()))
                    .filter(|old| old.expires_at >= commit.written_at)
                    .and_then(|old| super::joined_parts(&old.landed, &commit.landed))
                {
                    held.landed = parts;
                }
                if let Some(old) = self.requests.insert((actor.clone(), id.clone()), held) {
                    self.kept_to
                        .remove(&(old.expires_at, actor.clone(), id.clone()));
                }
                self.kept_to.insert((commit.expires_at, actor, id), ());
                self.drop_until(commit.written_at);
            }
            LedgerEvent::RequestReceiptRecorded { key, receipt } => {
                let held = self.requests.get_mut(&(key.actor.clone(), key.id.clone()));
                if let Some(held) = held.filter(|held| held.request.key == *key) {
                    held.receipt = Some(receipt.clone());
                }
            }
            LedgerEvent::RequestExpired { key } => {
                let id = (key.actor.clone(), key.id.clone());
                if let Some(held) = self.requests.get(&id)
                    && held.request.key.generation <= key.generation
                {
                    self.kept_to
                        .remove(&(held.expires_at, id.0.clone(), id.1.clone()));
                    self.requests.remove(&id);
                }
            }
            LedgerEvent::AppAttemptCommitted(attempt) => {
                self.apps.insert(attempt.key.clone(), attempt.clone());
                self.drop_until(attempt.written_at);
            }
        }
    }

    fn drop_until(&mut self, now: Timestamp) {
        while let Some((first, ())) = self
            .kept_to
            .get_min()
            .cloned()
            .filter(|(first, _)| first.0 < now)
        {
            self.kept_to.remove(&first);
            self.requests.remove(&(first.1, first.2));
        }
    }

    /// The write an id was spent on, while it is kept.
    pub fn lookup(&self, actor: &ObjectId, id: &RequestId, at: Timestamp) -> Option<&Commit> {
        let held = self.requests.get(&(actor.clone(), id.clone()))?;
        (held.expires_at >= at).then_some(held)
    }

    pub fn app(&self, key: &AppKey) -> Option<&AppAttempt> {
        self.apps.get(key)
    }
}

impl Commit {
    /// `request` spent by a write of the bot `actor` at `at`.
    pub fn of(request: &super::Request, actor: ObjectId, landed: String, at: Timestamp) -> Self {
        // The bias keeps the order of time for the seconds before the epoch too, and an id
        // spent before there was a log was numbered 1, below them all.
        let generation = (at.as_second() as u64) ^ (1_u64 << 63);
        let key = RequestKey {
            actor,
            id: request.id.clone(),
            generation,
        };
        let request = Request {
            key,
            verb: request.verb.clone(),
            digest: request.digest.clone(),
        };
        Commit {
            request,
            landed,
            receipt: None,
            written_at: at,
            expires_at: at + super::KEPT_FOR,
        }
    }
}

#[cfg(test)]
mod tests;
