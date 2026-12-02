//! The **run registry** — who holds which key, and what each run is called.
//!
//! **A run has two values and they are not interchangeable.** Its public NAME is
//! six characters, minted at the boot, and it is the only thing records, mail
//! and answers ever carry about the run. Its KEY is the secret the boot hands
//! the run: 26 drawn characters behind a fixed prefix, sent in `sid` on every
//! call, and the only credential. A name read off a role's holder names a run
//! and cannot act as it.
//!
//! Four properties, each load-bearing:
//!
//! * **opaque** — neither value says anything about what the run is working on;
//! * **hard to guess** — the key is 130 bits of OS entropy, and is stored only
//!   as its SHA-256, so a read of the store cannot produce one;
//! * **hard to confuse** — the alphabet excludes the glyphs that read as one
//!   another, so a name copied by eye survives the trip;
//! * **checked before anything is allocated** — a call carrying a key finds the
//!   run by the key's hash, and a value that is no key allocates nothing.
//!
//! **The registry is process-wide, never per connection.** The transport builds
//! one handler per MCP session and most clients open a fresh one per tool call,
//! so a map living on the handler would forget every run it ever issued.
//!
//! **A restart empties it, and the board fills it back**: every run's name and
//! key hash are written on the card the run created, so
//! [`SessionRegistry::rebuild_from`] recovers them at startup. What does NOT
//! come back is a run that never wrote a card — there is nothing on the board
//! carrying it — and that one is *gone*: blocked, never silently swapped for a
//! new session.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use jojobot_domain::memory::EntityId;
use jojobot_domain::session::{
    KEY_VOID, MintedRun, RUN_LEN, Session, SessionId, hash_key, is_readable_sid, mint_key,
};

// The name type, its alphabet and its shape rule are the domain's — a session
// answers to it, and the store persists it. Re-exported so callers reach one
// vocabulary rather than two names for one thing.
pub use jojobot_domain::session::{RetiredBy, Sid, is_readable_sid as is_readable};

/// The answer that chooses a fresh session over any of the resumable ones.
/// Deliberately a word rather than a name: it is not a session, and giving it
/// a name would mean minting one for a session that may never be written.
pub const NEW: &str = "new";

/// How many characters an offer's code has.
const OFFER_CODE_LEN: usize = 8;

/// How many collisions minting will ride out before giving up.
///
/// Reaching it means the registry holds a large fraction of a billion live
/// names, which is not a state this server gets into — but "unreachable" is
/// not a thing to write an `expect` about when the alternative is one honest
/// error the door can report.
const MINT_ATTEMPTS: usize = 64;

/// Draw one candidate name — [`jojobot_domain::handle::draw`] at the length of
/// a run's name. The draw itself is shared with every other drawn id, so there
/// is one alphabet, one entropy source and one place either can change.
pub fn draw() -> String {
    jojobot_domain::handle::draw(RUN_LEN)
}

/// **Whether a run holds a key**, and which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyState {
    /// The SHA-256 of the key the run holds.
    Held(String),
    /// The run holds no key: it was taken away (the run wrapped) or the run began
    /// before keys existed. Nothing opens it but a pick-up by its name.
    Void,
}

impl KeyState {
    /// The state a stored `key_hash` says: a hash, the word that voids one, or
    /// nothing at all. A run that began before keys existed keeps a NULL hash and
    /// reads as holding no key.
    pub fn from_stored(stored: Option<&str>) -> Self {
        match stored {
            None | Some(KEY_VOID) => KeyState::Void,
            Some(hash) => KeyState::Held(hash.to_string()),
        }
    }

    /// The text the card stores this as.
    pub fn to_stored(&self) -> Option<String> {
        match self {
            KeyState::Held(hash) => Some(hash.clone()),
            KeyState::Void => Some(KEY_VOID.to_string()),
        }
    }
}

/// What a run is: whose it is, what it is called, and the card it landed on —
/// `None` until the first real write materializes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handle {
    /// The identity this session is one run of. **A session is bound to it at
    /// boot and never switches**, so this is what refuses somebody else's run.
    pub(crate) bot: EntityId,
    /// **The run's public name.** What every record, answer and refusal calls
    /// the run. It is never a credential.
    pub(crate) name: Sid,
    /// The store's card, once there is one. For a run begun with a name minted
    /// at its boot the card's id is the name; for a run of the older shape it
    /// is an id the store minted.
    pub(crate) card: Option<SessionId>,
    /// Whether the run holds a key, and which.
    pub(crate) key: KeyState,
    /// **The zone this run resolves days against**, as the IANA name the caller
    /// supplied at the door, or nothing when it supplied none.
    ///
    /// Held here as well as on the card because the card is lazy: a run that has
    /// only read has no row yet, and its reads are day-grained too.
    pub(crate) zone: Option<String>,
    /// **The day this run says it is in**, when it stated one. Carried beside
    /// the zone for the same reason: a run outlives a restart, and the sweep
    /// reads this frame rather than the server's clock.
    pub(crate) day: Option<jiff::civil::Date>,
    /// **When another sitting last took this run over**, on the server's clock:
    /// by a resume. A pick-up writes
    /// a key and no chronology entry, so without this the run would still read
    /// as quiet to the next asker, and two asks made together would both be
    /// handed a key. Kept on the card with the key, so a restart keeps it.
    pub(crate) taken_at: Option<jiff::Timestamp>,
    /// **The newest key that stopped opening this run**, kept beside the card's
    /// key because the registry's map of retired keys is by hash and bounded, and
    /// the card carries one per run.
    pub(crate) last_retired: Option<jojobot_domain::session::RetiredKey>,
}

/// What [`SessionRegistry::rebuild_from`] found on the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rebuilt {
    /// How many runs were put back.
    pub recovered: usize,
    /// **How many cards carried a name that failed the shape check.** Held
    /// apart from `recovered` rather than folded into the gap a missing name
    /// leaves, because the two say different things: a card with no name is
    /// the ordinary pre-handle case, and a card with an unreadable one is
    /// damage a restart should be able to say out loud.
    pub unreadable: usize,
}

/// Minting found no free name. See [`MINT_ATTEMPTS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoFreeHandle;

impl std::fmt::Display for NoFreeHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("no free session name could be minted")
    }
}

/// **What the registry remembers about a key that no longer opens its run**, so
/// the sitting that held it is told why rather than that it never existed. The
/// newest such key of each run is kept on its card and comes back with a
/// restart; an older one is forgotten by a restart and reads as unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retired {
    /// The run it was the key of, by its public name.
    pub name: Sid,
    /// The identity that run belongs to.
    pub bot: EntityId,
    /// When it stopped opening the run, on the server's clock.
    pub at: jiff::Timestamp,
    /// Why it stopped.
    pub by: RetiredBy,
}

/// How many retired keys the registry remembers. The oldest are forgotten
/// first, so a loop of resumes cannot grow it without bound.
const RETIRED_KEPT: usize = 1024;

/// **A run that has just been minted**: its public name and the key only it
/// holds. The key is handed to the caller once and kept nowhere else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Minted {
    /// The run's public name.
    pub name: Sid,
    /// The run's key. Shown once, in the boot's answer.
    pub key: String,
}

#[cfg(test)]
impl Minted {
    /// **The key**, for the tests that call a verb as the run they minted.
    pub(crate) fn as_str(&self) -> &str {
        &self.key
    }
}

#[cfg(test)]
impl std::fmt::Display for Minted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.key)
    }
}

/// The two maps the registry holds runs in. **One writer lock covers both**, so
/// a name and the hash that finds it can never disagree.
#[derive(Debug, Default)]
struct Held {
    /// Every run this process knows, by its public name.
    by_name: HashMap<String, Handle>,
    /// The name of the run each key hash opens.
    by_hash: HashMap<String, String>,
    /// Keys that stopped opening their run, by hash, and the order they did.
    retired: HashMap<String, Retired>,
    retired_order: std::collections::VecDeque<String>,
}

impl Held {
    /// Set a run's key state, keeping the hash index in step with it. The key
    /// it replaces is remembered as retired when a reason is given.
    fn set_key(&mut self, name: &str, key: KeyState, retire: Option<(jiff::Timestamp, RetiredBy)>) {
        let Some(handle) = self.by_name.get_mut(name) else {
            return;
        };
        // **The trail the card will hold, worked out before the key changes**:
        // it needs the key being replaced.
        let trail = handle.trail_after(retire);
        let replaced = match &handle.key {
            KeyState::Held(old) => Some(old.clone()),
            _ => None,
        };
        if let Some(old) = replaced {
            self.by_hash.remove(&old);
            if let Some((at, by)) = retire {
                let retired = Retired {
                    name: handle.name.clone(),
                    bot: handle.bot.clone(),
                    at,
                    by,
                };
                self.remember_retired(old, retired);
            }
        }
        // **Marked whatever key the run held**, including none: a run that
        // began before keys existed replaces nothing when it is picked up, and
        // it must still read as just taken to the next asker.
        let Some(handle) = self.by_name.get_mut(name) else {
            return;
        };
        handle.last_retired = trail.retired;
        handle.taken_at = trail.taken_at;
        if let KeyState::Held(new) = &key {
            self.by_hash.insert(new.clone(), name.to_string());
        }
        handle.key = key;
    }

    /// Keep a key that stopped opening its run, forgetting the oldest kept once
    /// the registry holds [`RETIRED_KEPT`].
    fn remember_retired(&mut self, hash: String, retired: Retired) {
        if self.retired_order.len() >= RETIRED_KEPT
            && let Some(oldest) = self.retired_order.pop_front()
        {
            self.retired.remove(&oldest);
        }
        self.retired_order.push_back(hash.clone());
        self.retired.insert(hash, retired);
    }
}

impl Handle {
    /// **The key history the card should hold once the key changes** the way
    /// `retire` says: the key being replaced becomes the run's retired key when
    /// it is a held one, and a resume marks the run as just taken over.
    pub(crate) fn trail_after(
        &self,
        retire: Option<(jiff::Timestamp, RetiredBy)>,
    ) -> jojobot_domain::session::KeyTrail {
        let mut trail = self.trail();
        if let (KeyState::Held(old), Some((at, by))) = (&self.key, &retire) {
            trail.retired = Some(jojobot_domain::session::RetiredKey {
                hash: old.clone(),
                at: *at,
                by: *by,
            });
        }
        if let Some((at, RetiredBy::Resumed)) = &retire {
            trail.taken_at = Some(*at);
        }
        trail
    }

    /// The key history this run holds now.
    pub(crate) fn trail(&self) -> jojobot_domain::session::KeyTrail {
        jojobot_domain::session::KeyTrail {
            retired: self.last_retired.clone(),
            taken_at: self.taken_at,
            displaced_by: None,
        }
    }
}

/// Every run this process holds — **and the locks that serialize the callers
/// using them.**
///
/// The two live together because they answer to the same key. A run is what two
/// callers writing to one session have in common, so a lock anywhere else (on
/// the handler, on the store) either excludes too much or, as the per-handler
/// gate did, excludes nothing at all.
#[derive(Debug, Default)]
pub struct SessionRegistry {
    held: RwLock<Held>,
    /// One mutex per key in flight, **keyed by the bot's handle**: a boot
    /// resolves a whole identity's board and a write resolves one run of it, and
    /// the identity is the only name both of them hold. Keyed any more narrowly
    /// the pair that must agree ends up in two queues.
    ///
    /// **Entries are never removed, and none is ever made for a value that has
    /// not proved itself.** A key here is a bot id, or the empty string for a
    /// call whose key opens nothing, so the map is bounded by how many
    /// identities this operator has and a stranger cannot grow it.
    gates: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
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
    /// **When each session was last handed its bot's charter**, on the server's
    /// clock: at the boot that minted it and at every read of the charter. It is
    /// what a charter change is compared against, so the notice ends when the
    /// session has read the text. Process-local: a restart empties it, and a
    /// session this process did not mint is compared from its card's start. A
    /// session that already read the change is then told once more, which is a
    /// repeat and never a miss.
    charter_told: std::sync::Mutex<HashMap<String, jiff::Timestamp>>,
    /// **When each session began**, on the server's clock: the boot that minted
    /// it. A run's record is made by its first write, so this is the moment the
    /// record keeps as the run's start. A write made before the record exists is
    /// then never stamped as earlier than the run it belongs to. Process-local:
    /// a session this process did not mint begins when its record is made.
    began: std::sync::Mutex<HashMap<String, jiff::Timestamp>>,
    /// **The key a challenge's code is hashed with**, drawn when this registry is
    /// made and never stored, so a restart voids every outstanding challenge.
    /// Here because the server builds a handler per connection and this is the
    /// one thing they share. See [`jojobot_domain::challenge`].
    challenge_key: ChallengeKey,
    /// **One code is redeemed at a time.** A coded boot holds it from the check
    /// of the code to the spending of it, so two boots presenting one code cannot
    /// both be given a voucher.
    redeem_lock: tokio::sync::Mutex<()>,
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

    /// The lock a coded boot holds from checking the code to spending it.
    pub(crate) fn redeem_lock(&self) -> &tokio::sync::Mutex<()> {
        &self.redeem_lock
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
        if !self.holds(name) {
            return;
        }
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .tick(name);
    }

    /// Record that this run began at `at`.
    pub(crate) fn note_began(&self, name: &str, at: jiff::Timestamp) {
        self.began
            .lock()
            .expect("the began ledger is poisoned")
            .insert(name.to_string(), at);
    }

    /// When this process minted the run, if it did.
    pub(crate) fn began_at(&self, name: &str) -> Option<jiff::Timestamp> {
        self.began
            .lock()
            .expect("the began ledger is poisoned")
            .get(name)
            .copied()
    }

    /// Record that this run was handed its charter at `at`.
    pub(crate) fn note_charter_told(&self, name: &str, at: jiff::Timestamp) {
        self.charter_told
            .lock()
            .expect("the charter ledger is poisoned")
            .insert(name.to_string(), at);
    }

    /// When this process last handed the run its charter, if it did.
    pub(crate) fn charter_told_at(&self, name: &str) -> Option<jiff::Timestamp> {
        self.charter_told
            .lock()
            .expect("the charter ledger is poisoned")
            .get(name)
            .copied()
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
    pub(crate) fn note_shown(&self, name: &str, body: &serde_json::Value) {
        let returned = crate::seen::entities_in(body);
        if returned.is_empty() || !self.holds(name) {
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
        if served.is_empty() || !self.holds(name) {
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
        if shapes.is_empty() || !self.holds(name) {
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

    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn note_values(
        &self,
        name: &str,
        values: Vec<(crate::seen::Held, crate::seen::PartValues)>,
    ) {
        if values.is_empty() || !self.holds(name) {
            return;
        }
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .hold_values(name, values);
    }

    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn values_by(
        &self,
        name: &str,
    ) -> std::collections::HashMap<crate::seen::Held, crate::seen::PartValues> {
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .values_by(name)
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

    /// **The lock a caller takes before resolving and writing a session**, keyed
    /// by whatever names that session for this call.
    ///
    /// Returns the mutex rather than a guard, because the caller has to hold it
    /// across awaits and `.lock().await` on a returned guard would drop it at
    /// the end of this expression.
    ///
    /// The span it protects is read-the-board → decide → write-the-card. Two
    /// callers inside it at once both see no live run and both begin one, and
    /// the loser's chronology is orphaned on a card nothing will ever resolve to
    /// again — a session whose story cannot be told, by construction.
    pub fn gate(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.gates
            .lock()
            .expect("the gate map is poisoned")
            .entry(key.to_string())
            .or_default()
            .clone()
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
        let gate = {
            let mut held = self.placing.lock().expect("the placing map is poisoned");
            held.retain(|_, gate| Arc::strong_count(gate) > 1);
            held.entry(key.to_string()).or_default().clone()
        };
        gate.lock_owned().await
    }

    /// How many gate slots the registry holds. Test only: it is what shows that a
    /// value which opens nothing leaves no slot behind.
    #[cfg(test)]
    pub(crate) fn gates_held(&self) -> usize {
        self.gates.lock().expect("the gate map is poisoned").len()
    }

    /// Whether the registry holds a run called `name`.
    pub fn holds(&self, name: &str) -> bool {
        self.held
            .read()
            .expect("the registry is poisoned")
            .by_name
            .contains_key(name)
    }

    /// **Mint a run for `bot`**: its public name and the key only it holds. The
    /// name is drawn at the boot, before any card exists, and is also the id of
    /// the run's card once the run writes.
    pub fn mint(&self, bot: &EntityId) -> Result<Minted, NoFreeHandle> {
        self.mint_with(bot, draw, mint_key)
    }

    /// The same, over caller-supplied draws — **so the collision path is
    /// testable.** A retry nobody has watched happen is a retry nobody knows
    /// works, and it is not a path entropy will produce on demand.
    pub fn mint_with(
        &self,
        bot: &EntityId,
        mut draw_name: impl FnMut() -> String,
        mut draw_key: impl FnMut() -> String,
    ) -> Result<Minted, NoFreeHandle> {
        let mut held = self.held.write().expect("the registry is poisoned");
        for _ in 0..MINT_ATTEMPTS {
            let candidate = draw_name();
            // **Against every run this process has issued, not only the live
            // ones.** A name whose session was wrapped an hour ago is still an
            // answer a caller may be holding, and re-issuing it would point a
            // record's citation at somebody else's session.
            if held.by_name.contains_key(&candidate) {
                continue;
            }
            let key = draw_key();
            let hash = hash_key(&key);
            if held.by_hash.contains_key(&hash) {
                continue;
            }
            let name = Sid(candidate.clone());
            held.by_name.insert(
                candidate.clone(),
                Handle {
                    bot: bot.clone(),
                    name: name.clone(),
                    card: None,
                    key: KeyState::Held(hash.clone()),
                    zone: None,
                    day: None,
                    taken_at: None,
                    last_retired: None,
                },
            );
            held.by_hash.insert(hash, candidate);
            return Ok(Minted { name, key });
        }
        Err(NoFreeHandle)
    }

    /// A run already on a card, for the tests that need to name one particular
    /// run: what a restart rebuilds off the board.
    #[cfg(test)]
    pub fn mint_on_card(&self, bot: &EntityId, card: SessionId) -> Minted {
        let run = self.mint(bot).expect("a free name");
        self.attach_card(&run.name, card);
        run
    }

    /// **The run a key opens**, or `None` for a key the registry is not holding.
    /// The key is hashed and never compared as itself.
    pub fn lookup_key(&self, key: &str) -> Option<Handle> {
        let hash = hash_key(key);
        let held = self.held.read().expect("the registry is poisoned");
        let name = held.by_hash.get(&hash)?;
        held.by_name.get(name).cloned()
    }

    /// **Who a key belongs to, for a log line**: the bot's handle and the run's
    /// public name, or `None` for a key the registry is not holding. The key is
    /// never returned.
    pub fn whose_key(&self, key: &str) -> Option<(String, String)> {
        let handle = self.lookup_key(key)?;
        Some((handle.bot.0, handle.name.0))
    }

    /// What this name addresses, or `None` for one this registry is not holding
    /// — a typo, or a run that never wrote a card for a restart to rebuild it
    /// from. **A name is not a credential**: this is for the callers that
    /// already know which run they mean.
    pub fn lookup_name(&self, name: &str) -> Option<Handle> {
        self.held
            .read()
            .expect("the registry is poisoned")
            .by_name
            .get(name)
            .cloned()
    }

    /// **The runs of `bot` that still hold a key**, by name. A wrapped run's key
    /// is void and is left out. Whether a held run is still active is the
    /// store's to say, and the caller asks it.
    pub fn held_runs_of(&self, bot: &EntityId) -> Vec<Handle> {
        let held = self.held.read().expect("the registry is poisoned");
        let mut runs: Vec<Handle> = held
            .by_name
            .values()
            .filter(|h| &h.bot == bot && matches!(h.key, KeyState::Held(_)))
            .cloned()
            .collect();
        runs.sort_by(|a, b| a.name.0.cmp(&b.name.0));
        runs
    }

    /// **The name the run on this card goes by**, if the registry holds it.
    pub fn name_of_card(&self, card: &SessionId) -> Option<Sid> {
        self.held
            .read()
            .expect("the registry is poisoned")
            .by_name
            .values()
            .find(|h| h.card.as_ref() == Some(card))
            .map(|h| h.name.clone())
    }

    /// **Set what key a run holds**, replacing whatever it held. The caller has
    /// already written the card, so a restart cannot bring the old key back.
    /// `retire` is when and why the key it replaces stopped opening the run, so
    /// the sitting that still holds it is told.
    pub fn set_key(&self, name: &Sid, key: KeyState, retire: Option<(jiff::Timestamp, RetiredBy)>) {
        self.held
            .write()
            .expect("the registry is poisoned")
            .set_key(name.as_str(), key, retire);
    }

    /// **What is known of a key that no longer opens its run**, if it ever did
    /// in this process.
    pub fn retired(&self, key: &str) -> Option<Retired> {
        let held = self.held.read().expect("the registry is poisoned");
        let mut retired = held.retired.get(&hash_key(key))?.clone();
        // A later wrap finishes earlier hosts too. The old pick-up reason
        // must not keep teaching them to boot again after the run wraps.
        if let Some(wrapped) = held
            .by_name
            .get(retired.name.as_str())
            .and_then(|run| run.last_retired.as_ref())
            .filter(|reason| reason.by == RetiredBy::Wrapped)
        {
            retired.by = wrapped.by;
            retired.at = wrapped.at;
        }
        Some(retired)
    }

    /// **Take one run off the board into the registry**, unless the registry
    /// already holds a run by that name. What a restart does for every card,
    /// done for the one card a boot is looking at: a card some other writer
    /// began is still a run of this bot, and its name is public.
    pub fn adopt(&self, session: &Session) {
        let name = session
            .sid
            .clone()
            .unwrap_or_else(|| Sid(session.id.as_str().to_string()));
        if self.holds(name.as_str()) {
            return;
        }
        self.rebuild_from(std::slice::from_ref(session));
    }

    /// **Rebuild from the board** — every run a card carries, put back.
    ///
    /// Called once at startup, eagerly, before the first request: a registry
    /// filled lazily on the first miss would answer differently for the first
    /// caller after a restart than for the second, which is the kind of
    /// difference nobody can reproduce.
    ///
    /// A card written before names were persisted carries none and simply
    /// contributes nothing here. **A card whose name fails the shape check is a
    /// different thing and is counted separately** — see [`Rebuilt::unreadable`].
    /// Nothing this process writes produces one:
    /// `jojobot_adapters::dolt::sessions` proves the column round-trips
    /// unvalidated, so its only source is damage on the board, never the
    /// ordinary pre-handle gap.
    pub fn rebuild_from(&self, sessions: &[Session]) -> Rebuilt {
        let mut held = self.held.write().expect("the registry is poisoned");
        let mut unreadable = 0;
        let mut retired_keys = Vec::new();
        for session in sessions {
            // **A card written before names were kept goes by its own id**, which
            // is a drawn id of the same shape, and holds no key.
            let name = session
                .sid
                .clone()
                .unwrap_or_else(|| Sid(session.id.as_str().to_string()));
            if !is_readable_sid(name.as_str()) {
                unreadable += 1;
                continue;
            }
            let key = KeyState::from_stored(session.key_hash.as_deref());
            if let KeyState::Held(hash) = &key {
                held.by_hash.insert(hash.clone(), name.0.clone());
            }
            let run_name = name.clone();
            held.by_name.insert(
                name.0.clone(),
                Handle {
                    bot: session.bot.clone(),
                    name,
                    card: Some(session.id.clone()),
                    key,
                    // **Off the card, so a restart does not silently reframe a
                    // run that survived it.** The registry is rebuilt from the
                    // board; a zone kept only in the process would be gone
                    // while the run it belongs to is still being worked.
                    zone: session.timezone.clone(),
                    // **`stated_day` first, `started_on` the fallback** — a
                    // resume that moved the day writes the former and leaves
                    // the latter as the creation day it always was.
                    day: session.stated_day.or(session.started_on),
                    taken_at: session.key_trail.taken_at,
                    last_retired: session.key_trail.retired.clone(),
                },
            );
            // **The key the run's newest key replaced comes back with it**, so a
            // sitting that still sends it is told why it stopped opening the run.
            if let Some(retired) = &session.key_trail.retired {
                let named = Retired {
                    name: run_name,
                    bot: session.bot.clone(),
                    at: retired.at,
                    by: retired.by,
                };
                retired_keys.push((retired.hash.clone(), named));
            }
        }
        // **Oldest first**, so the bound forgets the oldest and keeps the keys
        // that stopped opening a run most recently, whatever order the board
        // listed the runs in.
        retired_keys.sort_by_key(|(_, retired)| retired.at);
        for (hash, retired) in retired_keys {
            held.remember_retired(hash, retired);
        }
        Rebuilt {
            recovered: held.by_name.len(),
            unreadable,
        }
    }

    /// **Rebuild from the sessions State the log holds**: every run, with the key it holds,
    /// and the runs a boot handed a key that have not written yet. The bot of a run is read
    /// back as the handle it wears now. A run whose bot has no handle, and a run whose name
    /// fails the shape check, count as `unreadable`.
    pub fn rebuild_from_log(
        &self,
        view: &jojobot_domain::log::projection::FamilyView<'_>,
        now: jiff::Timestamp,
    ) -> Result<Rebuilt, jojobot_domain::session::SessionError> {
        use jojobot_domain::log::sessions as reads;
        let runs = reads::all_sessions(view.sessions)?;
        let keys: HashMap<_, _> = reads::key_verifiers(view.sessions, now)
            .into_iter()
            .map(|key| (key.run.clone(), key))
            .collect();
        let mut held = self.held.write().expect("the registry is poisoned");
        let mut unreadable = 0;
        let mut retired_keys = Vec::new();
        for run in &runs {
            let name = run.sid.clone().unwrap_or_else(|| run.id.0.clone());
            let Some(bot) = view.claims.handle(&run.bot) else {
                unreadable += 1;
                continue;
            };
            if !is_readable_sid(&name) {
                unreadable += 1;
                continue;
            }
            let name = Sid(name);
            let key = keys.get(&run.run).map_or(KeyState::Void, |key| {
                KeyState::Held(key.verifier.as_str().to_string())
            });
            if let KeyState::Held(hash) = &key {
                held.by_hash.insert(hash.clone(), name.0.clone());
            }
            let last_retired =
                run.key_trail
                    .retired
                    .as_ref()
                    .map(|retired| jojobot_domain::session::RetiredKey {
                        hash: retired.verifier.as_str().to_string(),
                        at: retired.at,
                        by: retired.by,
                    });
            if let Some(retired) = &last_retired {
                retired_keys.push((
                    retired.hash.clone(),
                    Retired {
                        name: name.clone(),
                        bot: bot.clone(),
                        at: retired.at,
                        by: retired.by,
                    },
                ));
            }
            held.by_name.insert(
                name.0.clone(),
                Handle {
                    bot,
                    name,
                    card: Some(SessionId(run.id.0.clone())),
                    key,
                    zone: run.timezone.clone(),
                    day: run.stated_day.or(run.started_on),
                    taken_at: run.key_trail.taken_at,
                    last_retired,
                },
            );
        }
        retired_keys.sort_by_key(|(_, retired)| retired.at);
        for (hash, retired) in retired_keys {
            held.remember_retired(hash, retired);
        }
        // **The runs a boot handed a key and that have not written yet**: no card holds
        // them, and the State keeps the key's own record.
        for key in reads::minted_without_a_card(view.sessions, now) {
            let name = key.run.0.clone();
            let hash = key.verifier.as_str().to_string();
            let Some(bot) = view.claims.handle(&key.bot) else {
                unreadable += 1;
                continue;
            };
            if held.by_name.contains_key(&name)
                || held.by_hash.contains_key(&hash)
                || !is_readable_sid(&name)
            {
                continue;
            }
            held.by_hash.insert(hash.clone(), name.clone());
            held.by_name.insert(
                name.clone(),
                Handle {
                    bot,
                    name: Sid(name),
                    card: None,
                    key: KeyState::Held(hash),
                    zone: key.zone.clone(),
                    day: key.day,
                    taken_at: None,
                    last_retired: None,
                },
            );
        }
        Ok(Rebuilt {
            recovered: held.by_name.len(),
            unreadable,
        })
    }

    /// **Put back the runs a boot handed a key and that have not written yet.**
    /// A run with a card is put back by [`rebuild_from`](Self::rebuild_from), so a
    /// name the registry already holds is left as it is. Returns how many it put
    /// back.
    pub fn rebuild_minted(&self, runs: &[MintedRun]) -> usize {
        let mut held = self.held.write().expect("the registry is poisoned");
        let mut put_back = 0;
        for run in runs {
            if held.by_name.contains_key(run.name.as_str())
                || held.by_hash.contains_key(&run.key_hash)
                || !is_readable_sid(run.name.as_str())
            {
                continue;
            }
            held.by_hash
                .insert(run.key_hash.clone(), run.name.0.clone());
            held.by_name.insert(
                run.name.0.clone(),
                Handle {
                    bot: run.bot.clone(),
                    name: run.name.clone(),
                    card: None,
                    key: KeyState::Held(run.key_hash.clone()),
                    zone: run.zone.clone(),
                    day: run.day,
                    taken_at: None,
                    last_retired: None,
                },
            );
            put_back += 1;
        }
        put_back
    }

    /// **Record the zone this run resolves days against**, replacing whatever it
    /// carried.
    ///
    /// The door calls this on every boot that supplies one, resume included: a
    /// run outlives a device hop, so the zone it was born in is not always the
    /// zone it is being worked in.
    pub fn set_zone(&self, name: &Sid, zone: Option<String>) {
        if let Some(handle) = self
            .held
            .write()
            .expect("the registry is poisoned")
            .by_name
            .get_mut(name.as_str())
        {
            handle.zone = zone;
        }
    }

    /// **Record the day this run says it is in**, replacing whatever it held.
    ///
    /// Called on every boot that supplies one, resume included, for the reason
    /// the zone is: a run outlives a device hop and a night, so the day it was
    /// born in is not always the day it is being worked in.
    pub fn set_day(&self, name: &Sid, day: Option<jiff::civil::Date>) {
        if let Some(handle) = self
            .held
            .write()
            .expect("the registry is poisoned")
            .by_name
            .get_mut(name.as_str())
        {
            handle.day = day;
        }
    }

    /// Record the card a run landed on, once the first write materializes one.
    pub fn attach_card(&self, name: &Sid, card: SessionId) {
        if let Some(handle) = self
            .held
            .write()
            .expect("the registry is poisoned")
            .by_name
            .get_mut(name.as_str())
        {
            handle.card = Some(card);
        }
    }

    /// **Move every run bound to `from` onto `to`, in place.**
    ///
    /// A rename that lands on the board does not touch this process's own
    /// cache of who a run answers to — nothing in the write path knows this
    /// registry exists — so a run minted before the rename kept acting as the
    /// OLD identity for the rest of the process: every write it made, every
    /// box it read, attributed to a bot that had just stopped answering to that
    /// name. This is the other half of a rename, called right after the entity
    /// write commits, so a caller who kept the key the door gave them is
    /// renamed too, without minting a new one or losing the card it already
    /// carries.
    ///
    /// Returns how many runs moved, so a rename can say so.
    pub fn rebind_bot(&self, from: &EntityId, to: &EntityId) -> usize {
        let mut held = self.held.write().expect("the registry is poisoned");
        let mut moved = 0;
        for handle in held.by_name.values_mut() {
            if &handle.bot == from {
                handle.bot = to.clone();
                moved += 1;
            }
        }
        // **An offer follows its bot.** It is keyed by the handle the bot wore
        // when the offer was made, so a bot that took the old handle after the
        // rename would otherwise spend a code it was never shipped.
        let mut offers = self.offers.lock().expect("the offers are poisoned");
        for (made_for, _) in offers.values_mut() {
            if made_for == from {
                *made_for = to.clone();
            }
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jojobot_domain::session::{SessionState, is_key};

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

    fn card(name: &str, key_hash: Option<&str>) -> Session {
        Session {
            agent: None,
            id: SessionId(name.to_string()),
            sid: Some(Sid(name.to_string())),
            key_hash: key_hash.map(str::to_string),
            bot: bot("gamma"),
            focus: "reading".into(),
            started_at: "2026-10-09T10:00:00Z".parse().expect("a moment"),
            state: SessionState::Active,
            entries: Vec::new(),
            timezone: None,
            started_on: None,
            served_chars: 0,
            stated_day: None,
            wrap_window: None,
            charter_told_at: None,
            key_trail: Default::default(),
        }
    }

    /// **The collision retry, watched.** Entropy will not produce a collision
    /// on demand, so the draw is supplied: the first candidate is a name the
    /// registry already holds, and minting must ride past it rather than
    /// re-issuing a name somebody else is already using.
    #[test]
    fn minting_rides_past_a_collision_rather_than_re_issuing_a_name() {
        let registry = SessionRegistry::new();
        let taken = registry
            .mint_with(&bot("gamma"), || "abc234".to_string(), mint_key)
            .expect("the first mint takes it");
        assert_eq!(taken.name.as_str(), "abc234");

        let mut drawn = ["abc234", "abc234", "bcd345"].into_iter();
        let mut calls = 0;
        let next = registry
            .mint_with(
                &bot("delta"),
                || {
                    calls += 1;
                    drawn.next().expect("a candidate").to_string()
                },
                mint_key,
            )
            .expect("a free name is found");
        assert_eq!(
            next.name.as_str(),
            "bcd345",
            "the taken name is not re-issued"
        );
        assert_eq!(calls, 3, "…and it drew again for each collision");
        assert_eq!(
            registry.lookup_name("abc234").expect("still held").bot,
            bot("gamma"),
            "the first holder keeps its name"
        );
    }

    /// A draw that never comes up free is an error the door can report, not a
    /// hang and not a duplicate.
    #[test]
    fn minting_gives_up_rather_than_looping_or_duplicating() {
        let registry = SessionRegistry::new();
        registry
            .mint_with(&bot("gamma"), || "abc234".to_string(), mint_key)
            .expect("taken");
        assert_eq!(
            registry.mint_with(&bot("delta"), || "abc234".to_string(), mint_key),
            Err(NoFreeHandle)
        );
    }

    /// **A key opens its run and a name does not.** The two values are told
    /// apart by what the registry will do with them: the key is hashed and finds
    /// the run, and the name finds nothing when it is offered as a key.
    #[test]
    fn a_key_opens_its_run_and_its_name_opens_nothing() {
        let registry = SessionRegistry::new();
        let run = registry.mint(&bot("gamma")).expect("minted");
        assert!(is_key(&run.key), "{}", run.key);
        assert_ne!(run.key, run.name.as_str());

        let opened = registry.lookup_key(&run.key).expect("the key opens it");
        assert_eq!(opened.name, run.name);
        assert_eq!(opened.bot, bot("gamma"));
        assert!(
            registry.lookup_key(run.name.as_str()).is_none(),
            "a name offered as a key opens nothing"
        );
    }

    /// **Replacing a key closes the old one.** The index follows the key state,
    /// so a rotated or voided key stops opening the run at once.
    #[test]
    fn a_replaced_or_voided_key_stops_opening_its_run() {
        let registry = SessionRegistry::new();
        let run = registry.mint(&bot("gamma")).expect("minted");
        let next = mint_key();
        registry.set_key(&run.name, KeyState::Held(hash_key(&next)), None);
        assert!(
            registry.lookup_key(&run.key).is_none(),
            "the old key is closed"
        );
        assert_eq!(
            registry
                .lookup_key(&next)
                .expect("the new key opens it")
                .name,
            run.name
        );

        registry.set_key(&run.name, KeyState::Void, None);
        assert!(
            registry.lookup_key(&next).is_none(),
            "a voided key opens nothing"
        );
        assert!(
            registry.holds(run.name.as_str()),
            "the run is still known by its name"
        );
    }

    /// **A restart brings back the runs the board carries, with the keys they
    /// held.** A card with a hash opens by it, a card with the void word holds
    /// none, and a card from before keys existed is told apart from both.
    #[test]
    fn the_board_puts_back_each_runs_name_and_the_key_it_held() {
        let key = mint_key();
        let board = vec![
            card("abc234", Some(&hash_key(&key))),
            card("bcd345", Some(KEY_VOID)),
            card("cdef", None),
        ];
        let registry = SessionRegistry::new();
        let rebuilt = registry.rebuild_from(&board);
        assert_eq!(
            rebuilt,
            Rebuilt {
                recovered: 3,
                unreadable: 0
            }
        );

        assert_eq!(
            registry.lookup_key(&key).expect("opens").name.as_str(),
            "abc234"
        );
        assert_eq!(
            registry.lookup_name("bcd345").expect("held").key,
            KeyState::Void
        );
        assert_eq!(
            registry.lookup_name("cdef").expect("held").key,
            KeyState::Void
        );
    }

    /// **A name that fails the shape check is counted, not restored.**
    #[test]
    fn a_card_with_a_name_this_build_never_minted_is_counted_apart() {
        let mut broken = card("abc234", None);
        broken.sid = Some(Sid("NOPE".into()));
        let rebuilt = SessionRegistry::new().rebuild_from(&[broken]);
        assert_eq!(
            rebuilt,
            Rebuilt {
                recovered: 0,
                unreadable: 1
            }
        );
    }

    /// **A stranger allocates nothing.** The ledgers are keyed by name and
    /// ignore a name the registry does not hold, so a call that never proved
    /// itself leaves no entry behind.
    #[test]
    fn a_name_the_registry_does_not_hold_leaves_no_ledger_entry() {
        let registry = SessionRegistry::new();
        let shown = serde_json::json!({"id": "person:alpha", "name": "Alpha"});
        registry.note_call("zzzzzz");
        registry.note_shown("zzzzzz", &shown);
        assert!(
            !registry
                .seen
                .lock()
                .expect("the seen ledger")
                .knows("zzzzzz"),
            "a name nobody holds was given a ledger entry"
        );

        // The positive: a run the registry holds is remembered.
        let run = registry.mint(&bot("gamma")).expect("minted");
        registry.note_shown(run.name.as_str(), &shown);
        assert!(
            registry
                .seen
                .lock()
                .expect("the seen ledger")
                .knows(run.name.as_str()),
            "a held run was not remembered, so the negative above proves nothing"
        );
    }

    /// **A restart brings back, from the sessions log, each run's name and the key it held,
    /// and the run a boot gave a key that has not written yet.** The bot of each comes back
    /// as the handle it wears.
    #[tokio::test]
    async fn the_log_puts_back_each_runs_name_and_the_key_it_held() {
        use crate::session::testing::{seed_key, seed_run};
        let jojobot = crate::harness::handler();
        crate::harness::make_bot(&jojobot, "otto").await;
        let written = mint_key();
        let unwritten = mint_key();
        seed_run(
            &jojobot,
            "otto",
            "abc234",
            "shelving",
            jiff::Timestamp::now(),
        )
        .await;
        seed_key(&jojobot, "otto", "abc234", &hash_key(&written)).await;
        seed_key(&jojobot, "otto", "bcd345", &hash_key(&unwritten)).await;

        let registry = SessionRegistry::new();
        let rebuilt = jojobot
            .session_log
            .read(|view| registry.rebuild_from_log(&view, jiff::Timestamp::now()))
            .expect("the State is lent")
            .expect("the runs read");
        assert_eq!(
            rebuilt,
            // The two runs seeded here and the fixture's own, which the write that made the
            // bot began on the log.
            Rebuilt {
                recovered: 3,
                unreadable: 0
            }
        );
        assert!(registry.holds(crate::harness::TEST_RUN));

        let own = registry
            .lookup_key(&written)
            .expect("the key of a run that wrote opens it");
        assert_eq!(own.name.as_str(), "abc234");
        assert_eq!(own.bot, EntityId("bot:otto".into()));
        assert_eq!(own.card, Some(SessionId("abc234".into())));
        let minted = registry
            .lookup_key(&unwritten)
            .expect("the key of a run that has not written opens it");
        assert_eq!(minted.name.as_str(), "bcd345");
        assert_eq!(minted.card, None, "no card holds it yet");
    }
}
