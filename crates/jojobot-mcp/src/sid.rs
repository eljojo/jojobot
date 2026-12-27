//! What this process keeps beside the log about the runs it serves: what each was shown, the locks
//! its calls wait on, and the offers a boot made. A restart empties it and nothing is lost.
//!
//! **A run has two values and they are not interchangeable.** Its public NAME is six characters,
//! and it is the only thing records, mail and answers ever carry about the run. Its KEY is the
//! secret the boot hands the run, sent in `sid` on every call, and the only credential. Which run
//! a key opens is the log's to say ([`jojobot_domain::log::sessions::opened_by`]), so nothing here
//! holds a run.
//!
//! **It is process-wide, never per connection.** The transport builds one handler per MCP session
//! and most clients open a fresh one per tool call, so a map living on the handler would forget
//! every run it ever served.

use std::collections::HashMap;
use std::sync::Arc;

use jojobot_domain::memory::EntityId;

// The name type, its alphabet and its shape rule are the domain's — a session
// answers to it, and the store persists it. Re-exported so callers reach one
// vocabulary rather than two names for one thing.
pub use jojobot_domain::session::is_readable_sid as is_readable;

/// The answer that chooses a fresh session over any of the resumable ones.
/// Deliberately a word rather than a name: it is not a session, and giving it
/// a name would mean minting one for a session that may never be written.
pub const NEW: &str = "new";

/// How many characters an offer's code has.
const OFFER_CODE_LEN: usize = 8;

/// See the module's words.
#[derive(Debug, Default)]
pub struct SessionRegistry {
    /// **What each session was shown by the read verbs**, kept here because this
    /// is the one thing the process already shares across connections, keyed by
    /// the run's public name. Nothing in it is stored: a restart empties it. See
    /// [`crate::seen`].
    seen: std::sync::Mutex<crate::seen::Ledger>,
    /// **How many starred rules each session has unstarred, per bot**, kept here
    /// beside the runs it is keyed by: both are process-local and both are
    /// gone when the process is. Nothing in it is stored. See
    /// [`SessionRegistry::note_unstar`].
    unstars: std::sync::Mutex<HashMap<(String, String), usize>>,
    /// **One mutex per thing whose sections' order keys are being minted**, keyed
    /// by the thing's handle. A key is minted from a read of the neighbours and
    /// written after it, so two callers placing sections at one spot mint the
    /// same key unless one waits for the other. Held here because the transport
    /// builds a handler per connection and this is what the process shares.
    /// Nothing in it is stored. See [`SessionRegistry::hold_placing`].
    placing: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// **A stop a case puts in front of the first caller to take a placement lock**, after it
    /// has resolved the key and before it waits for the lock.
    #[cfg(test)]
    placing_pause: std::sync::Mutex<Option<Arc<crate::memory::testing::ListingPause>>>,
    /// **The key a challenge's code is hashed with**, drawn when this registry is
    /// made and never stored, so a restart voids every outstanding challenge.
    /// Here because the server builds a handler per connection and this is the
    /// one thing they share. See [`jojobot_domain::challenge`].
    challenge_key: ChallengeKey,
    /// **The offers a boot has made and nobody has answered with their code**,
    /// by code: the bot each was made for and the moment it was made. An answer
    /// to the resume-or-new offer that sends its code is shorter than a full
    /// boot, and this is how the server knows the offering call happened. Only
    /// the newest [`OFFERS_KEPT`] are held, and a restart empties them: a code
    /// nobody holds gives a full boot, which is the safe answer. Nothing in it
    /// is stored.
    offers: std::sync::Mutex<HashMap<String, (EntityId, jiff::Timestamp)>>,
    /// **The calls inside a verb, by request id.** Here because a resend often
    /// arrives on a connection of its own, and a table the handler owned would
    /// not see the call it repeats. See [`crate::request::Flights`].
    flights: Arc<crate::request::Flights>,
    /// **The role renewals running after the read that started them**, here for
    /// the same reason: a poll on another connection must find the renewal
    /// running. See [`crate::session::renewals`].
    role_renewals: Arc<crate::session::renewals::RoleRenewals>,
}

/// How many unanswered offers the registry holds. Past it the oldest goes, so a
/// bot that boots and never answers cannot grow the map.
const OFFERS_KEPT: usize = 256;

/// The key a code is hashed with. Drawn from OS entropy when made, and its
/// `Debug` says nothing of it, so a log line holding a registry holds no key.
struct ChallengeKey(Vec<u8>);

impl Default for ChallengeKey {
    fn default() -> Self {
        ChallengeKey(jojobot_domain::handle::draw(32).into_bytes())
    }
}

impl std::fmt::Debug for ChallengeKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ChallengeKey(..)")
    }
}

impl SessionRegistry {
    /// The key a code is hashed with — see [`SessionRegistry::challenge_key`]'s field.
    pub(crate) fn challenge_key(&self) -> &[u8] {
        &self.challenge_key.0
    }

    /// **Make an offer's code**, bound to `bot` and to `at`, the moment the
    /// offer was made. The code opens nothing: it only tells the server that the
    /// caller holds what the offering call shipped.
    pub(crate) fn mint_offer(&self, bot: &EntityId, at: jiff::Timestamp) -> String {
        let mut offers = self.offers.lock().expect("the offers are poisoned");
        let code = loop {
            let code = jojobot_domain::handle::draw(OFFER_CODE_LEN);
            if !offers.contains_key(&code) {
                break code;
            }
        };
        if offers.len() >= OFFERS_KEPT
            && let Some(oldest) = offers
                .iter()
                .min_by_key(|(_, (_, made))| *made)
                .map(|(code, _)| code.clone())
        {
            offers.remove(&oldest);
        }
        offers.insert(code.clone(), (bot.clone(), at));
        code
    }

    /// **Take an offer's code, once.** Answers the moment of the offer when the
    /// code was made for `bot` and has not been taken. A code made for another
    /// bot is left in place for its owner, and a code nobody made answers
    /// nothing.
    pub(crate) fn take_offer(&self, code: &str, bot: &EntityId) -> Option<jiff::Timestamp> {
        let mut offers = self.offers.lock().expect("the offers are poisoned");
        match offers.get(code) {
            Some((made_for, _)) if made_for == bot => offers.remove(code).map(|(_, made)| made),
            _ => None,
        }
    }

    pub(crate) fn flights(&self) -> &Arc<crate::request::Flights> {
        &self.flights
    }

    pub(crate) fn role_renewals(&self) -> &Arc<crate::session::renewals::RoleRenewals> {
        &self.role_renewals
    }

    /// An empty registry — one per process.
    pub fn new() -> Self {
        Self::default()
    }

    /// Count one call this run made, so a thing shown can say how many calls
    /// ago it was. **Keyed by the run's public name**, and a name the registry
    /// does not hold is not counted: nothing is allocated for a stranger.
    pub(crate) fn note_call(&self, name: &str) {
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .tick(name);
    }

    /// Count one starred rule of `bot` that this run unstarred.
    pub(crate) fn note_unstar(&self, name: &str, bot: &str) {
        *self
            .unstars
            .lock()
            .expect("the unstar ledger is poisoned")
            .entry((name.to_string(), bot.to_string()))
            .or_default() += 1;
    }

    /// How many starred rules of `bot` this run has unstarred.
    pub(crate) fn unstarred_by(&self, name: &str, bot: &str) -> usize {
        self.unstars
            .lock()
            .expect("the unstar ledger is poisoned")
            .get(&(name.to_string(), bot.to_string()))
            .copied()
            .unwrap_or(0)
    }

    /// Remember the things a read answer returned.
    #[cfg(test)]
    pub(crate) fn note_shown(&self, name: &str, body: &serde_json::Value) {
        self.note_names(name, crate::seen::entities_in(body));
    }

    pub(crate) fn note_names(&self, name: &str, returned: Vec<crate::seen::Shown>) {
        if returned.is_empty() {
            return;
        }
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .record(name, returned);
    }

    /// Remember how the things a read served stood at that moment.
    pub(crate) fn note_held(
        &self,
        name: &str,
        served: Vec<(crate::seen::Held, crate::seen::Version)>,
    ) {
        if served.is_empty() {
            return;
        }
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .hold(name, served);
    }

    /// What one run holds, and how each stood when it was served.
    pub(crate) fn held_by(&self, name: &str) -> Vec<(crate::seen::Held, crate::seen::Version)> {
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .held_by(name)
    }

    /// Remember which parts of the things a read served the session received.
    pub(crate) fn note_shapes(
        &self,
        name: &str,
        shapes: Vec<(crate::seen::Held, crate::seen::Shape)>,
    ) {
        if shapes.is_empty() {
            return;
        }
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .hold_shapes(name, shapes);
    }

    /// Which texts of each held thing a run was served.
    pub(crate) fn shapes_by(
        &self,
        name: &str,
    ) -> std::collections::HashMap<crate::seen::Held, crate::seen::Shape> {
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .shapes_by(name)
    }

    /// Forget everything one run was shown and asked about.
    pub(crate) fn forget_shown(&self, name: &str) {
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .forget_session(name);
    }

    /// Drop a merged-away handle from what every session was shown.
    pub(crate) fn note_merged(&self, handle: &str) {
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .forget(handle);
    }

    /// Ask, once, about the thing a creation sits beside. See [`crate::seen`].
    pub(crate) fn consult_creation(
        &self,
        sid: &str,
        created: &crate::seen::Creation,
        is_rare: &dyn Fn(&str) -> bool,
    ) -> Option<crate::seen::Noticed> {
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .consult(sid, created, is_rare)
    }

    /// **Wait for the right to place sections under `key`**, and hold it until the
    /// guard drops: from the read of the neighbours, through the mint, to the
    /// last write built on it. Different keys never wait on each other.
    ///
    /// **Not called with a name.** What the key is — the thing's permanent id —
    /// is decided by `Jojobot::hold_placing`, which resolves the name a caller
    /// has; this only holds what it is given.
    ///
    /// An entry nobody holds or waits on is dropped on the next call, so a key
    /// that names nothing leaves no slot behind once its caller is gone.
    pub(crate) async fn hold_placing(&self, key: &str) -> tokio::sync::OwnedMutexGuard<()> {
        #[cfg(test)]
        {
            let pause = self
                .placing_pause
                .lock()
                .expect("the placing pause is poisoned")
                .clone();
            if let Some(pause) = pause {
                pause.hold().await;
            }
        }
        let gate = {
            let mut held = self.placing.lock().expect("the placing map is poisoned");
            held.retain(|_, gate| Arc::strong_count(gate) > 1);
            held.entry(key.to_string()).or_default().clone()
        };
        gate.lock_owned().await
    }

    /// **Stop the next caller to take a placement lock on `pause`**, once armed, after it has
    /// resolved its key and before it takes the lock.
    #[cfg(test)]
    pub(crate) fn pausing_placement(&self, pause: Arc<crate::memory::testing::ListingPause>) {
        *self
            .placing_pause
            .lock()
            .expect("the placing pause is poisoned") = Some(pause);
    }

    /// **A bot was renamed**: an offer made to it is still its own.
    pub fn rebind_bot(&self, from: &EntityId, to: &EntityId) {
        let mut offers = self.offers.lock().expect("the offers are poisoned");
        for (made_for, _) in offers.values_mut().filter(|(made_for, _)| made_for == from) {
            *made_for = to.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot(slug: &str) -> EntityId {
        EntityId(format!("bot:{slug}"))
    }

    #[test]
    fn an_offer_code_is_taken_once_by_the_bot_it_was_minted_for() {
        let registry = SessionRegistry::new();
        let at: jiff::Timestamp = "2026-10-09T10:00:00Z".parse().expect("a moment");
        let code = registry.mint_offer(&bot("gamma"), at);

        // Another bot's try takes nothing and leaves the code for its owner.
        assert_eq!(registry.take_offer(&code, &bot("delta")), None);
        // The owner takes the moment of the offer, once.
        assert_eq!(registry.take_offer(&code, &bot("gamma")), Some(at));
        assert_eq!(registry.take_offer(&code, &bot("gamma")), None);
        // A code nobody minted is nothing.
        assert_eq!(registry.take_offer("not-a-code", &bot("gamma")), None);
    }

    #[test]
    fn two_offers_carry_two_codes() {
        let registry = SessionRegistry::new();
        let at: jiff::Timestamp = "2026-10-09T10:00:00Z".parse().expect("a moment");
        let (first, second) = (
            registry.mint_offer(&bot("gamma"), at),
            registry.mint_offer(&bot("gamma"), at),
        );
        assert_ne!(first, second);
        assert_eq!(registry.take_offer(&second, &bot("gamma")), Some(at));
        assert_eq!(registry.take_offer(&first, &bot("gamma")), Some(at));
    }

    #[test]
    fn the_registry_keeps_the_newest_offers_and_no_more() {
        let registry = SessionRegistry::new();
        let start: jiff::Timestamp = "2026-10-09T10:00:00Z".parse().expect("a moment");
        let codes: Vec<String> = (0..OFFERS_KEPT + 1)
            .map(|i| {
                let at = start + jiff::SignedDuration::from_secs(i as i64);
                registry.mint_offer(&bot("gamma"), at)
            })
            .collect();
        // The oldest is gone; the newest is held.
        assert_eq!(registry.take_offer(&codes[0], &bot("gamma")), None);
        assert!(
            registry
                .take_offer(&codes[OFFERS_KEPT], &bot("gamma"))
                .is_some()
        );
        assert!(registry.take_offer(&codes[1], &bot("gamma")).is_some());
    }
}

#[cfg(any(test, feature = "testing"))]
pub(crate) mod held_values;
