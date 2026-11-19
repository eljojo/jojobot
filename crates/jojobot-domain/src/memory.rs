//! Memory — facts, portraits, rules-and-receipts.
//!
//! Provenance is a *type*, not a convention: a fact the user stated is
//! testimony; anything derived is inference, and inference is the default.
//! Making this an enum means every place that consumes a fact must decide how
//! it treats the two — the compiler lists the sites.
//!
//! This module carries the [`Memory`] port and the records it moves — the
//! [`Entity`] (a noun, one of ten [`EntityKind`]s) and the [`Fact`] (an
//! assertion about one). Six verbs, bound by one invariant: a write succeeds
//! only if the read path returns it. There is no privileged owner entity — the
//! user is a person like any other. The port is pure (no rmcp, no reqwest);
//! adapters behind it (the in-memory fake, the real store) live outside this
//! crate, and the write guard ([`guard`]) sits on their write paths.
//!
//! **This is user-agnostic software: no user PII, fixtures included.** Records
//! name roles and synthetic placeholders; every real specific is data, read from
//! the store at runtime.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

mod validation;
pub use validation::{validate_new_handle, validate_shape};
mod typed_guard;
pub use typed_guard::{guard_fit, validate_edge, validate_resolved_edge};

pub mod authorship;
pub(crate) mod bookkeeping;
pub mod bot_request;
pub mod capacity;
pub mod claim_walk;
pub mod document;
pub mod done_gate;
pub mod entitlement;
pub mod entries;
mod field_writes;
pub mod filter;
pub use field_writes::{FieldWrite, KeyTrails, RecordFieldWrite};
pub mod graph;
pub mod guard;
pub use guard::Override;
pub mod holders;
pub mod kinds;
pub mod likeness;
mod links;
pub mod list;
pub mod mention;
pub mod merge;
pub mod must;
pub mod numbered;
pub mod order;
pub mod owned;
mod prose_rules;
pub mod readiness;
pub mod receipt;
pub mod review;
pub mod search;
pub mod seats;
mod stale_claim;
pub use stale_claim::{refuses_a_displaced_backing, refuses_a_stale_revision};
pub mod stored;
pub mod text_edit;
pub mod thread_writers;
pub mod types;
pub mod unmapped;
pub mod view_inputs;
pub mod words;
pub mod write_origin;

pub use links::*;

pub use receipt::Receipt;
pub use seats::{CarriedSeats, carried_seats_status};

/// **A kind: the namespace in a handle, and the schema of what it names**
/// (rule 213).
///
/// It carries its token rather than being a variant, because **the set of
/// kinds is data** — a declaration in the store, seeded at startup and held in
/// [`kinds`]. A closed enum made the nouns one person's life contains a fact
/// about the software, which is the thing nothing else in this repository does.
///
/// The token is `&'static str` so a kind stays `Copy` and free to pass around:
/// [`kinds::intern`] gives a loaded token that lifetime. The set is small and
/// loaded at startup, so what it costs is bounded by the number of kinds that
/// have ever been declared to one process.
///
/// `project` is jojobot's own personal-goal sense (trips, big rocks, builds),
/// deliberately not schema.org's Organization-subtype meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, schemars::JsonSchema)]
#[schemars(transparent)]
pub struct EntityKind(&'static str);

impl EntityKind {
    /// People in the user's life and public figures alike (artists included).
    pub const PERSON: EntityKind = EntityKind("person");
    /// An activity with a status funnel: big rocks, builds, processes, trips.
    pub const PROJECT: EntityKind = EntityKind("project");
    /// Venues, destinations, trails, informal spots.
    pub const PLACE: EntityKind = EntityKind("place");
    /// A dated occurrence: shows, stays, outings, festivals.
    pub const EVENT: EntityKind = EntityKind("event");
    /// A creative/media artifact with its own identity: sets, albums, posts.
    pub const WORK: EntityKind = EntityKind("work");
    /// A named possession with a history: bikes, plants, tools.
    ///
    /// **A computer is a [`MACHINE`](EntityKind::MACHINE).** The two kinds
    /// divide by the question asked of them: a fleet asks which of its members
    /// stopped in the night, and an answer carrying the bike pump answers
    /// nobody.
    pub const THING: EntityKind = EntityKind("thing");
    /// Clubs, venues-as-institutions, labels, schools, vendors.
    pub const ORG: EntityKind = EntityKind("org");
    /// The glue noun: interest areas, and the anchor for world-facts that
    /// attach to no person, place, or project.
    pub const TOPIC: EntityKind = EntityKind("topic");
    /// An AI identity: a handle, the charter its doc's prose carries, the rules
    /// and memory its facts carry, and the mailbox it owns. A noun like any
    /// other — **nothing about a bot is compiled in**; a bot is data in the
    /// operator's own store, and this kind is only what lets it be one.
    pub const BOT: EntityKind = EntityKind("bot");
    /// **A question asked by name** — a query over the graph, held as a record
    /// so that asking for it is naming it.
    ///
    /// **A kind rather than a function**, because the software ships some and
    /// the operator declares others, and those have to be the same shape: a
    /// list of queries in the code would be a catalogue of the ones somebody
    /// thought of, and the operator's own would need a second path (rule 106).
    /// As records they go through one door and nothing running a view can tell
    /// which half supplied it.
    pub const VIEW: EntityKind = EntityKind("view");

    /// **One mortal run of a bot.** A session is addressable so a bot can ask
    /// the graph about its own past runs — and it is not written through the
    /// memory verbs. Its life is a state machine the session verbs hold: bound
    /// to its bot, wrapped once and never reopened, and only an abandoned run
    /// walks back.
    pub const SESSION: EntityKind = EntityKind("session");
    /// A companion animal: a dog, a cat, a horse.
    ///
    /// **Not a `thing`.** `thing` is a named possession, and a pet is not one.
    /// The kind set follows the life it models rather than its own tidiness, so
    /// a part of that life this size gets a noun of its own instead of the
    /// nearest one already here.
    pub const PET: EntityKind = EntityKind("pet");
    /// A cyclical thing: a loop that comes round on a cadence, and the
    /// question it answers is which ones have gone quiet.
    ///
    /// **A kind rather than a key on the thing the loop is about**, because two
    /// loops on one object have to be told apart and as entities they are two
    /// handles. A text label naming them would be identity one layer below
    /// where the near-miss guard can see it.
    ///
    /// **It is one of the two kinds that require a parent** ([`validate_entity`],
    /// with [`EntityKind::PROMISE`]): the parent says whose job the loop is, and
    /// a rhythm nobody owns is a modelling failure rather than a valid shape.
    pub const RHYTHM: EntityKind = EntityKind("rhythm");
    /// **Something somebody has to do by a day**: a thing borrowed that has to
    /// go back, a reply owed, a delivery pledged. It falls due on a date it
    /// carries, and the question it answers is what is owed and late.
    ///
    /// **A kind rather than a key on the thing it is about.** A commitment
    /// about a thing is its own object: it accumulates its own events
    /// (chased, deferred, delivered), two commitments can exist about one
    /// thing, and the thing's record stays about the thing — the argument that
    /// makes a loop an entity and not a key on a plant.
    ///
    /// **It requires a parent**, like a rhythm: the parent says whose job it
    /// is to keep. What it is about is a key (`regarding`), because a promise
    /// with nothing to point at is still a promise.
    ///
    /// **Not a plan, and not a bigger promise.** A promise is a basic low-level
    /// object: no cadence, no arithmetic, nothing that fires. Being surfaced
    /// ends nothing; it ends when somebody records how.
    pub const PROMISE: EntityKind = EntityKind("promise");
    /// A computer: a server, a laptop, a router, a virtual guest on another.
    ///
    /// **The kind names the OBJECT and not a role it plays.** `host` and
    /// `server` are both roles one machine takes over another or for someone,
    /// and a fleet holds machines that take neither: a guest running on
    /// another machine is not a host, and a machine that serves nothing is
    /// still in the fleet. So the noun is the one that stays true of every
    /// member, and which machine hosts which is a link between two of them.
    ///
    /// **Not a `thing`.** `thing` is a named possession, and the question a
    /// fleet asks — which of these stopped in the night — reads back nothing
    /// when the answer arrives mixed with the bike pump.
    pub const MACHINE: EntityKind = EntityKind("machine");
    /// An ongoing line in somebody's life: a situation rather than a task.
    /// `@person:milhouse is moving to @place:shelbyville in the spring` is a
    /// thread — everything about the move lands on it, and a thought that
    /// points at it only says the move is still live.
    ///
    /// **Not a `project`.** A project is an activity with a status funnel and
    /// it ENDS WHEN IT IS DONE. A thread has no funnel and no done: it ends
    /// when it stops being TRUE. The move is not a milestone list moving
    /// toward completion — it is a fact about where somebody's life stands,
    /// true until it is not.
    ///
    /// **Not a `topic`.** `topic` is the glue noun for a world-fact that
    /// belongs to no person, place, or project — the anchor for something
    /// nobody's story owns. A thread belongs to somebody's life; it is never
    /// the anchor of last resort, it is the thing the story is ABOUT.
    pub const THREAD: EntityKind = EntityKind("thread");

    /// **What was decided on a thread, held apart from what was gathered around
    /// it.** A decision is a child of the thread, and its words are an ordinary
    /// record on it: testimony when the operator decided. It declares no key of
    /// its own.
    ///
    /// **Reading the thread puts its standing decisions first.** A decision that
    /// changes is never reworded: a new decision child names the one it replaces
    /// in a record's `derived_from`, and the old child is archived with its
    /// reason, so what was decided when stays readable.
    ///
    /// **Not a claim on the thread.** A claim is one of the thread's records and
    /// is read in the order the records come; a decision is a thing of its own
    /// that the read of its parent pulls ahead of them.
    pub const DECISION: EntityKind = EntityKind("decision");

    /// **A seat one session holds at a time**, as its own object: the child of
    /// the bot that holds it. Its plain keys say who holds it, when it was last
    /// claimed and which runtime agent is running it, and a watcher's marks
    /// about the seat sit on it too, so every fact about one role is in one
    /// place.
    ///
    /// **Not a bot and not a rule.** A bot is an identity that can hold several
    /// seats; a rule binds a bot's behaviour; a role is the lease on one seat.
    /// Only the claim itself writes its holder and its claim moment.
    pub const ROLE: EntityKind = EntityKind("role");

    /// **A grant to do one gated act**, held by one session: the right, the
    /// target it is for, who holds it, who issued it, the voucher it descends
    /// from and where it stands. Only the engine writes one — see
    /// [`crate::voucher`].
    ///
    /// **Not a role.** A role answers *is this seat occupied*; a voucher answers
    /// *may this session do this act on this target*, and three of the four acts
    /// are not about a seat at all.
    pub const VOUCHER: EntityKind = EntityKind("voucher");

    /// **A code the operator holds, waiting to be presented on a boot**: the bot
    /// it is for, a keyed hash of the code, when it was issued, where it stands
    /// and how many wrong codes were presented. Only the engine writes one — see
    /// [`crate::challenge`].
    ///
    /// **Not a voucher.** A challenge grants nothing; a boot that presents its
    /// code is given a voucher.
    pub const CHALLENGE: EntityKind = EntityKind("challenge");

    /// **A long piece of markdown, held by section** (rule 449). The thing is the
    /// document and each of its sections is one record on it, so a claim can cite
    /// a part of it, an edit reaches one part, and a part has a history of its
    /// own. See [`document`].
    pub const DOCUMENT: EntityKind = EntityKind("document");

    /// **An ordered set of short entries hung on the thing it is about.** Each
    /// entry is one claim on the list, and the list's `tick` setting says what
    /// ticking an entry does.
    pub const LIST: EntityKind = EntityKind("list");

    /// **What each bot's runs add up to in one ISO week**, computed from run
    /// history at the read and stored nowhere. See [`crate::usage`].
    pub const USAGE: EntityKind = EntityKind("usage");

    /// **When am I next away, and when was I last there.** A trip names where it
    /// departs from and where it arrives, both places, and the two days. The
    /// keys belong to the kind, so a trip is held to them from its first write
    /// and answers the type questions with no type declared.
    ///
    /// **Not an event.** An event is something that happened or will; a trip is
    /// a journey with two ends, and the two ends are what make it walkable from
    /// either place.
    pub const TRIP: EntityKind = EntityKind("trip");

    /// **A manager's request for a bot to run**, whose status only the app bound
    /// to it writes. See [`bot_request`].
    pub const BOT_REQUEST: EntityKind = EntityKind(bot_request::KIND);

    /// **The kinds the software ships**, in the order they are seeded and
    /// listed. Not "every kind there is": that is [`kinds::all`], which answers
    /// from what this process loaded.
    pub const ALL: [EntityKind; 25] = [
        EntityKind::PERSON,
        EntityKind::PROJECT,
        EntityKind::PLACE,
        EntityKind::EVENT,
        EntityKind::WORK,
        EntityKind::THING,
        EntityKind::ORG,
        EntityKind::TOPIC,
        EntityKind::BOT,
        EntityKind::PET,
        EntityKind::RHYTHM,
        EntityKind::PROMISE,
        EntityKind::MACHINE,
        EntityKind::VIEW,
        EntityKind::SESSION,
        EntityKind::THREAD,
        EntityKind::DECISION,
        EntityKind::ROLE,
        EntityKind::VOUCHER,
        EntityKind::CHALLENGE,
        EntityKind::DOCUMENT,
        EntityKind::LIST,
        EntityKind::USAGE,
        EntityKind::TRIP,
        EntityKind::BOT_REQUEST,
    ];

    /// **Whether things of this kind are computed at the read and held in no
    /// store**: a run, and a week of usage. The index does not hold them, so a
    /// browse of the kind is decided from the documents the caller projects.
    pub fn is_projected(self) -> bool {
        self == EntityKind::SESSION || self == EntityKind::USAGE
    }

    /// A kind from a token this crate already holds for the life of the
    /// process — the constructor [`kinds::resolve`] uses once it has decided a
    /// token really is a kind.
    pub(crate) fn of(token: &'static str) -> Self {
        EntityKind(token)
    }

    /// The wire token — the `kind:` prefix of an id and the frontmatter value.
    pub fn as_token(self) -> &'static str {
        self.0
    }

    /// **A kind from a token this process has loaded.** Strict — unlike the
    /// tolerant `status`/`provenance` cells, an unknown kind has no safe
    /// fallback: guessing one would file a record under a noun the user never
    /// chose.
    ///
    /// It answers from the loaded set rather than from any list here, which is
    /// what makes the set data. A token nobody declared is not a kind, and
    /// [`kinds::resolve`] says which kind of nothing it found.
    pub fn from_token(token: &str) -> Option<Self> {
        kinds::resolve(token).ok()
    }
}

/// **A kind crosses the wire as its token**, exactly as it did when the set
/// was an enum: one lowercase word, in the `kind:` prefix and the frontmatter
/// cell. Written by hand rather than derived because the type carries a
/// borrowed token, and read back through the loaded set, so a stored kind
/// nobody declares any more is refused on the way in rather than resurrected.
impl Serialize for EntityKind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for EntityKind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let token = String::deserialize(deserializer)?;
        kinds::resolve(&token).map_err(serde::de::Error::custom)
    }
}

impl std::fmt::Display for EntityKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_token())
    }
}

/// A noun jojobot knows about. Stable; never true/false. Everything points at an
/// entity by its id, so the id is a stable typed string with the grammar
/// `kind:slug` (`person:alpha`) — the **handle**: identity, not position. There is
/// no privileged `self`/owner entity: the user is a person like any other.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct EntityId(pub String);

impl EntityId {
    /// An id from its two parts: `new(Project, "atlas")` → `project:atlas`.
    pub fn new(kind: EntityKind, slug: impl AsRef<str>) -> Self {
        EntityId(format!("{}:{}", kind.as_token(), slug.as_ref().trim()))
    }

    /// A person entity id from a bare handle: `person("alpha")` → `person:alpha`.
    /// If the handle already carries a `kind:` prefix it is used verbatim. The
    /// bare-handle default stays `person` because that is what the wire has
    /// meant since slice 1; every other kind must be spelled out.
    pub fn person(handle: impl AsRef<str>) -> Self {
        let h = handle.as_ref().trim();
        if h.contains(':') {
            EntityId(h.to_string())
        } else {
            EntityId(format!("person:{h}"))
        }
    }

    /// Borrow the underlying id string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The id's kind, or `None` if it doesn't parse — a read never panics on a
    /// hand-edited id.
    pub fn kind(&self) -> Option<EntityKind> {
        self.0
            .split_once(':')
            .and_then(|(k, _)| EntityKind::from_token(k))
    }

    /// The token before the colon, whatever it is — **the prefix as written**,
    /// which is what a refusal has to name and what the loaded set is asked
    /// about. Empty when the id carries no colon at all.
    pub fn kind_token(&self) -> &str {
        self.0.split_once(':').map(|(k, _)| k).unwrap_or("")
    }

    /// The id's slug — the part after the kind. Empty for a malformed id.
    pub fn slug(&self) -> &str {
        self.0.split_once(':').map(|(_, s)| s).unwrap_or("")
    }
}

impl std::fmt::Display for EntityId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A fact's light, local id — unique within its home doc. Facts stay
/// light/local until something must point at one directly (supersede/merge);
/// only then do they earn a global typed id. The store mints it on capture.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FactId(pub String);

impl FactId {
    /// Borrow the underlying id string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// **Where this row sits in the order its home was written in.**
    ///
    /// A local id is `f` and a number counted up from the rows already on the
    /// page, so the number is monotonic within one home and says which of two
    /// rows was written later. It is read from the id rather than kept beside
    /// it: an ordinal stored twice is an ordinal that can disagree.
    ///
    /// **It orders the records, and it does not order the writes.** Which value
    /// a thing holds under a key is decided by [`KeyWrite::ordinal`] — an edit
    /// to an old record is a new write on an old row, so ranking records here
    /// would answer with the value that edit replaced.
    ///
    /// `None` for an id in any other shape, which nothing here mints.
    pub fn ordinal(&self) -> Option<u64> {
        self.0.trim().strip_prefix('f')?.parse().ok()
    }
}

impl std::fmt::Display for FactId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Whether an entity's doc is read on every boot or fetched when the
/// conversation reaches for it. Tolerant on read — an unknown value means
/// on-demand, which is the cheap, safe side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Boot {
    /// Read every boot.
    Always,
    /// Fetched when something reaches for it.
    #[default]
    OnDemand,
}

impl Boot {
    /// The wire token written to the frontmatter's `boot` field.
    pub fn as_token(self) -> &'static str {
        match self {
            Boot::Always => "always",
            Boot::OnDemand => "on-demand",
        }
    }

    /// Parse a `boot` field; anything but the exact `always` token is on-demand.
    pub fn from_token(value: &str) -> Self {
        match value.trim() {
            "always" => Boot::Always,
            _ => Boot::OnDemand,
        }
    }
}

/// An entity as its doc's frontmatter carries it. **Lean and uniform across all
/// ten kinds** — no per-kind fields: what varies between a person and a place
/// is the *facts* about them, not the record's shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entity {
    /// The handle — identity, never position. Immutable in this milestone.
    pub id: EntityId,
    /// **Set when this thing was folded into another one, and never afterwards
    /// unset.**
    ///
    /// The row stays because nothing here is deleted, and it keeps resolving
    /// because a handle somebody wrote down must not stop answering. What it
    /// stops being is a THING: a read that lands here is told where it went,
    /// so a fold cannot leave a husk that answers half a question and calls
    /// it whole.
    ///
    /// `None` is the ordinary case and means this thing is its own.
    #[serde(default)]
    pub merged_into: Option<EntityId>,
    /// The kind, always the one its handle carries.
    pub kind: EntityKind,
    /// Display name. Free text for humans; renamed freely, nothing moves.
    pub name: String,
    /// The other names this entity answers to — the nickname, the short form,
    /// the initials. SKOS's split: `name` is the preferred label, these are the
    /// alternate ones, and **nothing distinguishes them but preference** — the
    /// guard and search treat every label alike (see [`Entity::labels`]).
    /// Absent in docs written before the field existed, which read as none.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// **The names of the things folded into this one**, read from the merge
    /// events when the thing is listed, and written by nobody.
    ///
    /// A merge carries no name onto the survivor. The survivor answers to the names
    /// of what was folded into it because [`Entity::labels`] reads this beside its
    /// own, and a reader is shown them apart from `aliases`, which holds only what
    /// a caller wrote. A name the survivor already holds is not repeated here.
    /// They come in the handle order of the folded things, whatever order a store
    /// lists its rows in. Empty on a thing nobody merged into.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folded_names: Vec<String>,
    /// Where this entity came from — **never invented**. An entity exists
    /// because the user named it or a real source produced it.
    pub source: String,
    /// The cross-link to this entity in the task layer, if there is one, in
    /// whatever form that layer addresses things.
    pub crm: Option<String>,
    /// The entity this one sits **under**, if it sits under anything. A root
    /// has none, and most entities are roots.
    ///
    /// **An entity can have children, and a fact lives on the most specific
    /// entity it is about.** A flat entity silts the way a 10,000-line source
    /// file silts: everything about it lands on one page. The tree is the fix —
    /// detail moves down onto a child, and reading becomes zooming instead of
    /// loading.
    ///
    /// Single-parent, and **the pointer lives on the child**. Upward is the
    /// direction that is one value; downward is a set, and a set stored on the
    /// parent would be a second place the same truth lives. Children are
    /// therefore *derived* ([`Memory::children`]), never stored.
    ///
    /// Absent in docs written before the field existed, which read as a root.
    #[serde(default)]
    pub parent: Option<EntityId>,
    /// Boot tier.
    pub boot: Boot,
    /// **The name this thing keeps when its handle changes** (rule 205).
    ///
    /// A handle is a path and a path moves: a thing is renamed, reparented or
    /// retyped, and everything holding the old handle is left pointing at
    /// nothing. So a row wears a second name that nobody chose and nobody can
    /// change, and text that names this thing stores THAT.
    ///
    /// ⛔️ **Never accepted from a caller and never served outward.** The
    /// handle stays the only public name: a caller sends handles, reads
    /// handles, and has no word for this. It is on the port because the two
    /// stores both have to answer for it and because resolving a mention needs
    /// to travel both ways — handle to badge on the way in, badge to handle on
    /// the way out.
    ///
    /// **`None` is a row written before the column existed**, and a store fills
    /// those in at startup rather than leaving them. It is not a default and
    /// not a value: a row sharing a default with every other row would make the
    /// column look populated while saying nothing.
    #[serde(skip)]
    pub badge: Option<String>,
    /// **Out of every default read, reachable by handle — mirrors
    /// [`FactStatus::Archived`] on a fact.**
    ///
    /// `None` is the ordinary case. `Some` carries why, in the operator's own
    /// words, never a fixed category, and when — one switch for every reason
    /// an entity stops being current, the same shape a claim's own archived
    /// state already has: the broad door excludes it, the direct one serves
    /// it whole.
    ///
    /// **This is the entity's own state, and never a claim about it.**
    /// Archiving says the SUBJECT is out of scope; it asserts nothing about
    /// any claim already on record, which stand exactly as written.
    ///
    /// Absent in docs written before the field existed, which read as not
    /// archived.
    #[serde(default)]
    pub archived: Option<Archived>,
}

/// **Why and when an entity was archived** — an entity's own analogue of a
/// fact's [`FactStatus::Archived`], carried as data rather than a second
/// enum: the reason is never a fixed category, and the day is the store's
/// own stamp, not a caller's guess.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Archived {
    /// Why, in the operator's own words. A mistaken write, one that should
    /// not have happened, somebody not relevant at all — examples, never an
    /// enumeration this type could exhaust.
    pub reason: String,
    /// When this entity was archived. Stamped by the store, never a caller.
    pub at: jiff::Timestamp,
}

/// **One rename event: a handle a thing used to answer to, and the badge it
/// still answers to under whatever handle it wears now** (rule 243).
///
/// Kept forever, one row per event: the reference this exists to protect is
/// one written under the FIRST handle a thing ever wore, so keeping only the
/// newest former handle would break exactly that case — silently, since a
/// miss on it would read no differently from a handle that never existed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormerHandle {
    /// The handle this thing no longer answers to.
    pub former: EntityId,
    /// The badge it answers to now — never the handle, which is what makes
    /// this survive the thing being renamed again after this event.
    pub badge: String,
    /// The day this handle stopped being current.
    pub changed_at: Date,
}

/// **The entities sitting directly under `parent`**, from an inventory already
/// read. The one place "whose child is it" is decided: [`Memory::children`] lists
/// them by handle and the walk counts them for a subject, so the two cannot
/// disagree about who is whose. `parent` is the current handle of the parent.
///
/// **A thing folded into another is not a child of anything any more.** It stays
/// as a row that forwards to the survivor, and the survivor is where the thing
/// lives now, so the row is left out here and the survivor's own parent decides.
/// An archived child is still a child: it is listed, and a count can tell it apart.
pub fn children_in<'a>(all: &'a [Entity], parent: &EntityId) -> Vec<&'a Entity> {
    all.iter()
        .filter(|e| e.parent.as_ref() == Some(parent) && e.merged_into.is_none())
        .collect()
}

/// **Who stands under whom, for every parent at once**, from an inventory already
/// read. [`children_in`] asked of each parent: archived children stand and a thing
/// folded into another stands under nothing. The two decide it separately, one for a
/// parent and one for all of them, and a case holds them equal.
pub fn children_index(all: &[Entity]) -> std::collections::HashMap<EntityId, Vec<EntityId>> {
    let mut index: std::collections::HashMap<EntityId, Vec<EntityId>> = Default::default();
    for entity in all.iter().filter(|e| e.merged_into.is_none()) {
        if let Some(parent) = &entity.parent {
            index
                .entry(parent.clone())
                .or_default()
                .push(entity.id.clone());
        }
    }
    index
}

/// **Resolve a handle that may be stale.** A direct match wins; failing that,
/// the handle's own rename history is checked, and the entity now wearing
/// that badge is returned. `None` means nothing — not now, not ever —
/// answered to this handle, which is what tells a genuinely unknown handle
/// apart from one that moved.
pub fn resolve_handle<'a>(
    id: &EntityId,
    known: &'a [Entity],
    former: &[FormerHandle],
) -> Option<&'a Entity> {
    numbered::resolve_through(id, known, former)
}

/// **The other direction of the same fact**: the entity currently wearing a
/// badge, for a store whose own key IS the badge — so a claim's home is one
/// lookup, never a walk, whatever a thing has been renamed to since.
pub fn entity_wearing<'a>(badge: &str, known: &'a [Entity]) -> Option<&'a Entity> {
    known.iter().find(|e| e.badge.as_deref() == Some(badge))
}

/// **A resolved home that is itself a forwarding row is `AlreadyMerged`,
/// never a bare miss on whatever it no longer holds.** A fact address
/// minted before a fold still resolves its handle — the row is real, and
/// stays real, per [`Entity::merged_into`] — but every claim that was ever
/// filed under it moved to the survivor and was renumbered getting there,
/// so no local id under this row answers the address anymore. Checked once,
/// wherever a resolved home's own row is what a caller is about to be told
/// is missing, rather than repeated at each such call.
pub fn already_merged(attempted: &EntityId, entity: &Entity) -> Option<MemoryError> {
    entity
        .merged_into
        .as_ref()
        .map(|into| MemoryError::AlreadyMerged {
            attempted: attempted.to_string(),
            into: into.to_string(),
        })
}

impl Entity {
    /// Every name this entity answers to: its display name first, then its
    /// aliases, then the names of what was folded into it, blanks dropped.
    ///
    /// **The one definition of "what is this thing called."** The write guard
    /// screens against it and the search index ingests it, so a nickname cannot
    /// be findable but unrecognized, or recognized but unfindable.
    pub fn labels(&self) -> Vec<&str> {
        std::iter::once(self.name.as_str())
            .chain(self.aliases.iter().map(String::as_str))
            .chain(self.folded_names.iter().map(String::as_str))
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect()
    }

    /// **The one definition of "belongs in a default browse."** `false` once
    /// archived, and `false` once folded into another thing, which is no
    /// longer a thing: the handle keeps answering and says where it went, but a
    /// listing does not offer it. Every listing that browses rather than names
    /// a handle filters on this; a direct read by handle never calls it.
    pub fn browsable(&self) -> bool {
        self.archived.is_none() && self.merged_into.is_none()
    }

    /// **A thing a browse leaves out because it was folded into another** and
    /// not because it was archived: the one a browse counts apart, so a reader
    /// can tell the two reasons from each other. An entity both folded and
    /// archived is counted as archived.
    pub fn left_out_as_folded(&self) -> bool {
        self.archived.is_none() && self.merged_into.is_some()
    }
}

/// An entity about to be created. `override_token` is the token the write
/// guard's own refusal minted, handed back — the caller's evidence that it read
/// what it is overriding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntity {
    /// The handle to create.
    pub id: EntityId,
    /// Display name.
    pub name: String,
    /// The other names it answers to; empty is the ordinary case.
    pub aliases: Vec<String>,
    /// Where it came from — required, and never invented by jojobot.
    pub source: String,
    /// Optional cross-link to this entity in the task layer.
    pub crm: Option<String>,
    /// **The session making this write** — the `sid` of the run that sent it,
    /// when it came in on one. A store records it with the version this write
    /// leaves. Nothing else reads it; a write no session made leaves it empty.
    pub session: Option<String>,
    /// The entity to create this one **under**, if it is not a root. Screened
    /// by [`guard::decide_parent`]: the parent must already exist, and nothing
    /// may be its own parent.
    ///
    /// **Set here and nowhere else.** There is deliberately no `parent` on
    /// [`EntityPatch`]: reparenting would have to move the child's page in the
    /// store as well as rewrite its frontmatter, and that is a decision this
    /// milestone does not make. Because parentage is fixed at creation, a cycle
    /// deeper than self-parenting is unreachable — a fresh entity has no
    /// children to be caught below.
    pub parent: Option<EntityId>,
    /// Boot tier.
    pub boot: Boot,
    /// The token a previous call's refusal minted, handed back after the caller
    /// read the candidates and judged them a different entity. It lifts only
    /// the refusal that minted it, and never an exact handle collision.
    pub override_token: Option<String>,
    /// **Why the caller insists**, sent beside `override_token`. A refusal that
    /// rests on the name alone is lifted only when this is present
    /// ([`guard::MatchReason::needs_a_reason`]); the reason is kept on the new
    /// thing's first claim by the caller that wrote it.
    pub override_reason: Option<String>,
}

impl NewEntity {
    /// An entity with the two fields that are always required, defaults
    /// elsewhere — the common shape.
    pub fn new(id: EntityId, name: impl Into<String>, source: impl Into<String>) -> Self {
        NewEntity {
            id,
            name: name.into(),
            aliases: Vec::new(),
            source: source.into(),
            crm: None,
            session: None,
            parent: None,
            boot: Boot::default(),
            override_token: None,
            override_reason: None,
        }
    }

    /// Every name this write claims — the same set [`Entity::labels`] reads off
    /// a stored one, so the guard screens the incoming record exactly as it
    /// screens the ones already there.
    pub fn labels(&self) -> Vec<&str> {
        std::iter::once(self.name.as_str())
            .chain(self.aliases.iter().map(String::as_str))
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect()
    }
}

/// A metadata edit to an existing entity. **The handle is not in here**: a
/// rename changes identity and is screened like a creation, a separate gated
/// operation rather than a field edit — and it rewrites no pointer, since
/// every one of them already holds the permanent id rather than the name
/// (rule 268). A `None` field is left alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntityPatch {
    /// New display name. Screened by the write guard exactly as a creation is —
    /// otherwise the guard is trivially side-steppable: create under a
    /// throwaway name, then rename onto the collision.
    pub name: Option<String>,
    /// The whole alias set, replaced. `None` leaves it alone; `Some(vec![])`
    /// clears it — "it has none" is a thing a caller must be able to say, and a
    /// field that only ever grows is one nobody can correct.
    pub aliases: Option<Vec<String>>,
    /// New source.
    pub source: Option<String>,
    /// New cross-link to this entity in the task layer.
    pub crm: Option<String>,
    /// **The session making this edit**, recorded with the version it leaves.
    /// See [`NewEntity::session`].
    pub session: Option<String>,
    /// The token the relabel refusal minted, handed back after the caller read
    /// the candidates and judged them different. Same mechanism, and the same
    /// type, as [`NewEntity::override_token`].
    pub override_token: Option<String>,
    /// Why the caller insists, as [`NewEntity::override_reason`].
    pub override_reason: Option<String>,
}

/// An in-place edit to one addressed fact. A `None` field is left alone; this is
/// fix-the-source, so the row is rewritten rather than appended beside.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FactPatch {
    /// New crisp claim.
    pub content: Option<String>,
    /// New nuance / why / merge notes.
    pub details: Option<String>,
    /// **A find and replace over the text a reader is served**, made instead of
    /// sending that text back whole. [`mention::Mentioning`] is the one layer
    /// that holds both spellings of a mention, so it applies this edit to the
    /// stored text and no other layer does: it clears the field before the
    /// patch goes to the store below. It cannot be sent beside the text it
    /// changes.
    pub text_edit: Option<text_edit::TextEdit>,
    /// New lifecycle state. A refutation is **not** one of these: rewrite
    /// `content` to state the negative truth instead (see [`FactStatus`]).
    pub status: Option<FactStatus>,
    /// **A new day the claim was made on** — see [`Fact::recorded_at`]. `None`
    /// leaves the record's existing day untouched, exactly as every other field
    /// this patch does not name; a record rewritten with no day given keeps the
    /// day of the claim it replaces, on purpose. The day an operator corrected
    /// a claim is the fact a later reader most wants, and it is not always the
    /// day the call is made — the same reason [`Memory::retract`] carries a
    /// date of its own.
    pub recorded_at: Option<Date>,
    /// **The day the thing happened**, when an edit names one. `None` leaves
    /// whatever the record already says, exactly as every unnamed field does —
    /// so learning WHEN something happened after the fact is an ordinary edit.
    pub happened_at: Option<Date>,
    /// **Take the happened-on day off**, leaving a claim that says nothing
    /// about when the thing happened.
    ///
    /// Its own flag rather than an absent [`FactPatch::happened_at`], for the
    /// reason [`FactPatch::clear_edge`] is one: absent means the patch does not
    /// mention it. **And it is the repair for the failure this column exists to
    /// end** — a day somebody approximated is taken off rather than replaced
    /// with another guess.
    pub clear_happened_at: bool,
    /// **The far end of the span, when an edit names one** — see
    /// [`Fact::happened_through`]. `None` leaves whatever the record already
    /// says, exactly as [`FactPatch::happened_at`] does.
    pub happened_through: Option<Date>,
    /// **Take the far end off**, leaving a single-day claim (or an
    /// undated one, if [`FactPatch::clear_happened_at`] is also set) rather
    /// than a span. Its own flag for the reason `clear_happened_at` is one.
    pub clear_happened_through: bool,
    /// New provenance. Promoting a claim to testimony additionally requires
    /// [`FactPatch::confirmed_by_user`].
    pub provenance: Option<Provenance>,
    /// New standing. Settling an open claim requires a
    /// [`FactPatch::receipt`] — see [`check_standing`]. Reopening is free.
    pub standing: Option<Standing>,
    /// **The receipt a promotion to settled carries** — see [`Receipt`]. Settling
    /// an open claim needs one ([`check_standing`]); a patch that names none
    /// leaves the claim's receipt alone, and reopening the claim takes it off.
    pub receipt: Option<Receipt>,
    /// A typed edge to attach. `None` leaves any existing edge alone; this
    /// milestone writes one edge per fact, so setting it replaces. To take one
    /// off, see [`FactPatch::clear_edge`].
    pub edge: Option<Edge>,
    /// **Take the edge off**, leaving a claim that points at nothing.
    ///
    /// Its own flag rather than an absent [`FactPatch::edge`], for the reason
    /// every other pair here is a pair: an absent edge is a patch that does not
    /// mention edges, and a rewrite that does not mention them must leave the
    /// one already there alone.
    ///
    /// **It is what a disproved claim needs.** [`FactStatus`] says a refutation
    /// is a rewrite to the negative truth rather than a status, and the record
    /// stays active — so *the guest was there* corrected to *the guest was not there* would
    /// otherwise keep an attendance edge behind a sentence denying it, with no
    /// way to remove it. Taking the claim back is not the exit: a retraction is
    /// one-way and says the claim should never have been recorded, which is a
    /// different thing from being wrong.
    pub clear_edge: bool,
    /// **Fields to set.** Each key named is written; a key the record already
    /// carries and this does not name is left alone, so an edit reaches one
    /// field without restating the rest.
    pub fields: BTreeMap<String, String>,
    /// **Fields to remove**, by key. Its own list rather than an empty value in
    /// [`FactPatch::fields`]: an empty value is a value somebody wrote, and
    /// setting a key to nothing and taking the key off the record are two
    /// different edits.
    ///
    /// A key that is not on the record is not an error. The patch says what
    /// the record must not carry afterwards, and it does not.
    pub clear_fields: Vec<String>,
    /// **The claim this one was worked out from** — see
    /// [`Fact::derived_from`].
    ///
    /// **An edit can set it, because lineage is learned late.** A claim is
    /// often written before anybody notices what it rests on, and this rail
    /// fixes the source in place rather than appending a correction beside it:
    /// a pointer that could only be set at capture would decay into a graph
    /// that is right about the claims somebody happened to understand first.
    ///
    /// The named claim must exist, exactly as it must at capture.
    pub derived_from: Option<FactAddress>,
    /// **Take the lineage pointer off**, leaving a claim that rests on nothing
    /// recorded. Its own flag rather than an empty value, for the reason the
    /// cleared keys are their own list.
    pub clear_derived_from: bool,
    /// **The claims to mark this record as standing for** — see
    /// [`Fact::stands_for`]. `None` leaves the mark alone; `Some` replaces it
    /// whole, exactly as [`FactPatch::edge`] replaces rather than merges.
    ///
    /// **An empty set is refused, not stored** — see [`validate_stands_for`].
    /// A patch that means "take the mark off" says so with
    /// [`FactPatch::clear_stands_for`], the same way every other pair here
    /// separates "leave alone", "set", and "take off" into three states
    /// rather than trying to read the third off an empty second.
    ///
    /// Every named claim must exist, exactly as [`FactPatch::derived_from`]
    /// must.
    pub stands_for: Option<Vec<FactAddress>>,
    /// **Take the mark off**, leaving a record that stands for nothing named.
    /// Its own flag rather than an empty [`FactPatch::stands_for`], for the
    /// reason [`FactPatch::clear_derived_from`] is its own flag too.
    pub clear_stands_for: bool,
    /// **A new day to look again on** — see [`Fact::stale_after`]. It is the
    /// caller's judgement about how long a reading stays trustworthy, so a
    /// caller may move it; the stamp that says when jojobot took the record in
    /// is the store's and is not here.
    pub stale_after: Option<Date>,
    /// **Take the day off**, leaving a claim that makes no promise about how
    /// long it stays good. Its own flag rather than an empty value in
    /// [`FactPatch::stale_after`], for the reason `clear_fields` is its own
    /// list: leaving it alone and taking it off are two different edits.
    pub clear_stale_after: bool,
    /// The user's explicit confirmation, required to promote a claim to
    /// testimony. Settling one that is open takes a [`FactPatch::receipt`]
    /// instead. jojobot infers freely; it never blesses on its own.
    pub confirmed_by_user: bool,
    /// **The moment before which a thought already in the room this edit
    /// joins counts as aged out** — [`NewFact::aged_before`], for an edit.
    /// Computed by the caller from the bot's own run-start moments and set
    /// only when the edit could make the record a thought; it names no
    /// change, so it never makes a patch a change.
    pub aged_before: Option<jiff::Timestamp>,
    /// **This edit renews or releases a role's lease, and says whose.** The
    /// store applies it only while that sid still holds the role — see
    /// [`crate::session::RoleMove`]. A patch with none is an ordinary edit or
    /// a claim, which the store decides as it always did.
    pub role_move: Option<crate::session::RoleMove>,
    /// **The session making this edit** — the `sid` of the run that sent it, when
    /// a run did. Never a caller's claim about itself: the verb fills it from the
    /// session the call came in on. A store records it beside the write, and
    /// [`settle_rewrite`] compares it with the session of the claim's first write.
    pub session: Option<String>,
    /// **The keys of [`FactPatch::fields`] that are this record's SETTING bag**:
    /// what the record sets on the thing, apart from its own fields. Every key
    /// here is also a key of `fields`, which holds both bags' values. A key is
    /// written under one bag at a time, so a key a record already holds under the
    /// other is refused ([`classes_for_write`]).
    pub sets: std::collections::BTreeSet<String>,
    /// **The keys of [`FactPatch::fields`] that jojobot computed** rather than
    /// the caller wrote: a check-in's schedule, a moved due day, a role's lease.
    /// They reach the thing whatever bag the caller's keys go in
    /// ([`classes_for_write`]).
    pub derived: std::collections::BTreeSet<String>,
    /// **The revision of the claim the caller read**, when it wants the edit
    /// refused if the claim has moved on since: the number of times the claim
    /// has been written, which `recall` serves as `revision_count` (a claim
    /// written once is revision 1). A store compares it with the claim's
    /// writes inside the transaction that would append the next one, and a
    /// difference is [`MemoryError::StaleRevision`] with nothing written.
    /// `None` is the edit as it always was.
    pub expected_revision: Option<usize>,
    /// **The keys this claim must still back** when the edit is written, checked
    /// whether or not `expected_revision` is named, because that counts this
    /// claim's writes only ([`refuses_a_displaced_backing`]). Empty is the edit as it
    /// always was.
    pub must_back: std::collections::BTreeSet<String>,
    /// **The token and written reason of a caller who insists on an edit a
    /// type's `must` turns away**, as [`NewFact::must_override`].
    pub must_override: Option<must::Override>,
    /// **The caller's day**, as [`NewFact::must_day`].
    pub must_day: Option<Date>,
}

/// **A find and replace reaches a store only after the mention layer applied
/// it.** That layer turns the edit into the stored text and clears the field, so
/// a store that still holds one was handed an edit nothing applied. Writing the
/// claim without the change would look like a success, so it is refused.
pub fn refuses_an_unapplied_text_edit(patch: &FactPatch) -> Option<MemoryError> {
    patch.text_edit.as_ref().map(|edit| {
        MemoryError::InvalidFact(format!(
            "a find and replace of the {} reached a store that does not apply it: it is applied \
             by the layer that holds both spellings of a mention, so send the edit through \
             that layer",
            edit.field.as_str()
        ))
    })
}

/// **The role an entity IS, when it is a role object**: the slug of its handle.
/// `None` for anything else, which is every write that has nothing to do with a
/// lease.
pub fn role_named_by(subject: &EntityId) -> Option<String> {
    let (kind, slug) = subject.as_str().split_once(':')?;
    (kind == EntityKind::ROLE.as_token()).then(|| slug.to_string())
}

/// **Whether a patch is the plain renewal of a lease and nothing else**: the
/// renewal move, the holder and the moment, and no other member. This is the one
/// patch a store may answer by keeping the lease moment in the heartbeat home and
/// appending nothing. A patch that also carries the claim's words, another key, an edge or
/// any other member is an ordinary edit with a renewal inside it, and a store
/// that kept only the moment would answer `Written` for an edit it dropped.
pub fn is_a_plain_renewal(patch: &FactPatch) -> bool {
    use crate::session::{ROLE_CLAIMED_AT, ROLE_HOLDER, RoleMoveKind};
    patch
        .role_move
        .as_ref()
        .is_some_and(|m| m.kind == RoleMoveKind::Renew)
        && patch.fields.contains_key(ROLE_CLAIMED_AT)
        && patch
            .fields
            .keys()
            .all(|key| key == ROLE_CLAIMED_AT || key == ROLE_HOLDER)
        && FactPatch {
            fields: BTreeMap::new(),
            derived: Default::default(),
            role_move: None,
            ..patch.clone()
        } == FactPatch::default()
}

/// **The store's atomic decision on a write to a role object**, taken against
/// the role's state as read in the same act as the write: `None` lets it land.
///
/// One function for the three writes a role takes. A renewal or a release
/// (`role_move`) applies only while its own sid still holds the role, so one
/// that arrives after the holder gave the role up is refused. A claim, which
/// names a holder and a moment in `fields`, is decided by
/// [`crate::session::claim_role`]. Anything else written to a role object, such
/// as the agent key or a watcher's mark, is not a lease question and lands.
/// `state` is [`crate::session::role_state`] of the role object.
pub fn refuses_role_write(
    role: &str,
    role_move: Option<&crate::session::RoleMove>,
    fields: &BTreeMap<String, String>,
    state: &crate::session::RoleState,
) -> Option<MemoryError> {
    if let Some(role_move) = role_move {
        return (state.holder.as_deref() != Some(role_move.claimant.as_str())).then(|| {
            MemoryError::RoleNotHeld {
                role: role.to_string(),
                claimant: role_move.claimant.clone(),
            }
        });
    }
    let (claimant, now) = crate::session::role_claim_in(fields)?;
    match crate::session::claim_role(
        &claimant,
        state.holder.as_deref(),
        state.claimed_at,
        now,
        crate::session::LEASE_FRESHNESS,
    ) {
        crate::session::LeaseClaim::Refused { holder, until } => Some(MemoryError::RoleTaken {
            role: role.to_string(),
            holder,
            until,
        }),
        crate::session::LeaseClaim::Taken => None,
    }
}

/// The promotion gate: a claim may only become testimony on the user's explicit
/// confirmation. Everything else — demotion, a no-op restatement, a status flip
/// — is free. This is one face of the cross-kind invariant (the other being
/// draft → confirmed for rules), so it lives in the domain where both adapters
/// call it and neither can forget it.
pub fn check_promotion(
    current: Provenance,
    requested: Provenance,
    confirmed_by_user: bool,
) -> Result<(), MemoryError> {
    // **Only the user's own word is gated, and it is gated from everywhere.**
    // A machine-read claim is not a step on a ladder towards testimony: it is a
    // different answer to a different question, and promoting one to testimony
    // still means saying the user said it. Everything else moves freely,
    // including testimony downward — a claim somebody decides they misheard is
    // a correction, and refusing it would keep the wrong answer.
    let promoting = current != Provenance::Testimony && requested == Provenance::Testimony;
    if promoting && !confirmed_by_user {
        return Err(MemoryError::UnconfirmedPromotion);
    }
    Ok(())
}

/// Where a claim came from. The default is [`Provenance::Inference`]: anything
/// not tied to the user's own words is a hypothesis until confirmed. Stored in
/// its **own** table column — never folded into the content — so a claim that
/// happens to end in a marker glyph can't be misread as inference.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Provenance {
    /// The user said or confirmed it.
    Testimony,
    /// **An agent read it out of a system of record**, confidently, and says
    /// which system and what it read.
    ///
    /// Neither of the other two: filing a bank's own statement as a derivation
    /// makes a system of record read as a guess, and filing it as testimony
    /// puts words in the user's mouth. **What makes it usable later is the
    /// attribution** — a claim carrying this must name where it was read
    /// ([`READ_FROM`]), because *who confirmed it and on what* is the whole
    /// question a later reader asks.
    Observation,
    /// jojobot (or Claude) derived it. Carries no more authority than a guess.
    #[default]
    Inference,
}

impl Provenance {
    /// The wire token this provenance is written and read back as.
    pub fn as_token(self) -> &'static str {
        match self {
            Provenance::Testimony => "testimony",
            Provenance::Observation => "observation",
            Provenance::Inference => "inference",
        }
    }

    /// Parse a `provenance` cell. Only the exact `testimony` token yields
    /// testimony; everything else — the default, a blank cell, an unknown
    /// value — is inference. This is deliberately lenient and one-directional:
    /// a garbled cell degrades to the *less*-trusted class, never up to
    /// testimony, and no fact is ever dropped.
    pub fn from_token(cell: &str) -> Self {
        match cell.trim() {
            "testimony" => Provenance::Testimony,
            "observation" => Provenance::Observation,
            _ => Provenance::Inference,
        }
    }
}

/// **How sure anyone is of a claim.** [`Provenance`] answers who backs it;
/// this answers how sure they are. The two are independent, which is why they
/// are two fields: the operator stating something first-hand and hedging it has
/// no honest single-field answer.
///
/// **Two values, and it stays two.** Open or settled — not a confidence level,
/// a score, or a degree. Whether a claim is still open to being wrong is a fact
/// about it rather than a measurement of it.
///
/// All four pairings are legal. Settling is gated on a receipt
/// ([`check_standing`]) and nothing else, so a derived claim somebody has since
/// checked or confirmed says exactly that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    /// Nobody is treating this as open to question.
    Settled,
    /// Still open to being wrong — a hedge, or an inference nobody confirmed.
    Open,
}

impl Standing {
    /// The wire token this standing is written and read back as.
    pub fn as_token(self) -> &'static str {
        match self {
            Standing::Settled => "settled",
            Standing::Open => "open",
        }
    }

    /// Read a standing back **in the light of the claim's provenance**: an
    /// absent cell means what that claim meant before the column existed, so
    /// a record from an earlier era keeps saying what it always said without
    /// being rewritten. A garbled value degrades to `open`, never toward a
    /// claim being more settled than the record can vouch for.
    pub fn parse(cell: &str, provenance: Provenance) -> Self {
        match cell.trim() {
            "" => Standing::default_for(provenance),
            "settled" => Standing::Settled,
            _ => Standing::Open,
        }
    }

    /// What a claim's standing is when nobody said. Derived from provenance
    /// rather than flat: the operator's word is settled unless it is hedged, a
    /// session's guess is open until the operator confirms it. A flat `Settled`
    /// would declare every old guess a fact, and a flat `Open` would reopen
    /// every claim the operator ever stated flatly.
    pub fn default_for(provenance: Provenance) -> Self {
        match provenance {
            Provenance::Testimony => Standing::Settled,
            // **A confident read of a system of record is settled**, and the
            // guard that keeps it honest is on the source rather than here: a
            // claim carrying this provenance without naming where it was read
            // is refused, so nothing reaches this line unattributed. Reading it
            // back as a hypothesis would be the opposite of what it records.
            Provenance::Observation => Standing::Settled,
            Provenance::Inference => Standing::Open,
        }
    }
}

/// The standing gate, and the twin of [`check_promotion`].
///
/// **Settling an open claim carries a receipt** ([`Receipt`]): a check that
/// ran, or the operator's confirmation with its day and place. The operator's
/// flag alone is no longer the key, because it recorded nothing about why.
/// Settling is the only move gated; a declared standing at capture is not a
/// promotion.
///
/// It says nothing about provenance. The two fields answer different questions
/// — who backs a claim, and how sure anyone is — so a settled inference is an
/// inference with its receipt, and it reads back as one.
///
/// Reopening is free, exactly as demotion to inference is free. Nothing is
/// risked by a claim admitting it might be wrong.
pub fn check_standing(
    current: Standing,
    requested: Standing,
    receipt: Option<&Receipt>,
) -> Result<(), MemoryError> {
    let settling = current == Standing::Open && requested == Standing::Settled;
    if settling && receipt.is_none() {
        return Err(MemoryError::UnreceiptedSettling);
    }
    Ok(())
}

/// **The standing a fresh capture lands on.** One function so the fake and the
/// real store cannot come to disagree about what a silent `standing` means.
///
/// A capture declares its standing on honour, exactly as it declares its
/// provenance on honour: the gate is on promotion, never on assertion.
pub fn standing_of(new: &NewFact) -> Standing {
    new.standing
        .unwrap_or(Standing::default_for(new.provenance))
}

/// The shape of a fact's structured edge — a **closed** set of five, and the
/// only shapes this milestone writes. The general edges vocabulary
/// (`receiptOf`, `supersedes`, `derivedFrom`, …) still arrives with the graph
/// milestone: [`EdgeShape::Connection`] is not that vocabulary arriving early,
/// because it names no relation at all. It is the shape for a link whose
/// nature was never recorded.
///
/// These exist because ask-across — "which friends are in Shelbyville?", "what's
/// connected to Duff Fest?" — must never rest on an AI scanning prose. A fact that
/// puts an entity somewhere, in something, at something, or about something
/// produces a typed edge **at capture**, so a cross-entity question is an edge
/// walk instead of fifty sequential reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeShape {
    /// The subject is somewhere. Object is a [`EntityKind::PLACE`].
    Location,
    /// The subject belongs to something. Object is an [`EntityKind::ORG`].
    Membership,
    /// The subject was at something. Object is an [`EntityKind::EVENT`].
    Attendance,
    /// The subject is about something — the open shape: any kind of object.
    About,
    /// **The subject is connected to something, and nobody recorded how.**
    ///
    /// Not a weaker `about`, and the distinction is the reason it exists.
    /// `about` asserts that the record is ABOUT that entity — a claim somebody
    /// made, and one a reader is entitled to act on. This one admits only that
    /// a link is there; its nature is deferred, not implied. Filing an unknown
    /// link as `about` would launder it into an assertion nobody made, and
    /// everything downstream would read it as one.
    ///
    /// Deferred is not absent: the pointer is real and walks like any other
    /// edge, because an edge that cannot be followed is not an edge.
    Connection,
}

impl EdgeShape {
    /// Every shape, in declaration order.
    pub const ALL: [EdgeShape; 5] = [
        EdgeShape::Location,
        EdgeShape::Membership,
        EdgeShape::Attendance,
        EdgeShape::About,
        EdgeShape::Connection,
    ];

    /// The **input and storage** token — what a caller passes and what the
    /// table's `edges` cell holds.
    pub fn as_token(self) -> &'static str {
        match self {
            EdgeShape::Location => "location",
            EdgeShape::Membership => "membership",
            EdgeShape::Attendance => "attendance",
            EdgeShape::About => "about",
            EdgeShape::Connection => "connection",
        }
    }

    /// A legacy schema.org alias accepted by shape filters. Answers use
    /// [`Self::as_token`] so their shape can be copied into writes.
    pub fn as_name(self) -> &'static str {
        match self {
            EdgeShape::Location => "location",
            EdgeShape::Membership => "memberOf",
            EdgeShape::Attendance => "attendee",
            EdgeShape::About => "about",
            // **Not `about`, and not a synonym for it.** schema.org's own word
            // for a link whose nature is unstated: it relates these two and
            // says nothing more, which is exactly the claim being made.
            EdgeShape::Connection => "relatedTo",
        }
    }

    /// Parse a shape token. Strict, like [`EntityKind::from_token`]: an unknown
    /// shape has no safe fallback — guessing one would file an edge the user
    /// never drew.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_token() == token.trim())
    }

    /// **The one place a word naming a shape is understood when a caller
    /// FILTERS by it**: the writable token or a legacy schema.org alias.
    /// Both filter the same shape. Writes
    /// stay on [`Self::from_token`], because a drawn edge is only ever drawn
    /// by its token.
    pub fn from_word(word: &str) -> Option<Self> {
        let word = word.trim();
        Self::ALL
            .into_iter()
            .find(|s| s.as_token() == word || s.as_name() == word)
    }

    /// The kind this shape's object must be, or `None` where any kind will do.
    /// A `location` pointing at a person is a mis-drawn edge, not a nuance.
    pub fn object_kind(self) -> Option<EntityKind> {
        match self {
            EdgeShape::Location => Some(EntityKind::PLACE),
            EdgeShape::Membership => Some(EntityKind::ORG),
            EdgeShape::Attendance => Some(EntityKind::EVENT),
            EdgeShape::About => None,
            // Any kind, for the same reason `about` takes any kind — and a
            // stronger one: refusing a kind here would be jojobot deciding what
            // the link means, which is the one thing it does not know.
            EdgeShape::Connection => None,
        }
    }
}

impl std::fmt::Display for EdgeShape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_token())
    }
}

/// A fact's typed edge: one shape, one object entity. One edge per fact in this
/// milestone — written atomically with the fact it belongs to, and covered by the
/// same read-back invariant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    /// Which of the four shapes.
    pub shape: EdgeShape,
    /// The entity the edge points at. Validated, and required to **already
    /// exist** exactly as a subject is: a typo'd object gets candidates back and
    /// an unrecognized one gets refused, so an edge never points at a node
    /// nobody else references.
    pub object: EntityId,
}

impl Edge {
    /// An edge from its two parts.
    pub fn new(shape: EdgeShape, object: EntityId) -> Self {
        Edge { shape, object }
    }
}

/// A fact's lifecycle state. Lifecycle is a **status flip**, never a deletion:
/// an id is never destroyed while anything might reference or re-derive it.
///
/// **There is no `negated`.** A refutation is an ordinary
/// [`update_fact`](Memory::update_fact) that rewrites the content to state the
/// negative truth — "does NOT play the theremin" is a fact like any other, and
/// it reads back as the current truth rather than as a flag beside a claim the
/// reader then has to adjudicate. That is fix-the-source; a card is what is so
/// today, and the journal keeps the history.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum FactStatus {
    /// The current truth.
    #[default]
    Active,
    /// **Out of the default read, reachable by pointer — one switch for
    /// every reason a claim stops being current.**
    ///
    /// One value where there used to be two: a claim a later one replaced,
    /// and a claim taken back because it should never have stood. Both are
    /// the same shape from a reader's side — a row kept so references
    /// survive, marked so a default search does not surface it — and
    /// nothing downstream needed to tell them apart. The one place that
    /// tried, [`graph::walk`](crate::memory::graph::walk)'s taken-back flag,
    /// got it wrong for exactly one of the two, silently: a link from a
    /// replaced claim came back unflagged. That asymmetry was the defect;
    /// one switch removes it rather than fixing it in one more place.
    ///
    /// **Why it stopped being current is a note, in words.** [`Fact::details`]
    /// carries it, exactly as it carries any other nuance, and never as a
    /// negative rewrite of the claim itself — a negative is sayable as an
    /// ordinary fact about the world, never as the shape a correction takes.
    /// A replacement, when there is one, is an ordinary new record whose
    /// [`Fact::derived_from`] names this one: no new pointer, the one this
    /// store already walks both ways.
    ///
    /// **Arrives two ways.** An ordinary [`update_fact`](Memory::update_fact)
    /// sets it when a claim changed or was never true and something says so
    /// now; [`Memory::retract`] sets it one-way, through its own dedicated
    /// account (see [`check_retractable`]), for a claim with no replacement.
    /// Either way, nothing takes a row back out of it.
    Archived,
}

impl FactStatus {
    /// The wire token this status is written and read back as.
    pub fn as_token(self) -> &'static str {
        match self {
            FactStatus::Active => "active",
            FactStatus::Archived => "archived",
        }
    }

    /// Parse a `status` cell. Lenient in one direction only: a blank or garbled
    /// cell reads as active rather than dropping the fact — but a fact is never
    /// *promoted* out of archived by a bad cell, because that token is matched
    /// exactly.
    ///
    /// The retired **`superseded`**, **`retracted`** and **`negated`** tokens
    /// all map to archived. Rows carrying any of them are on disk — a real
    /// store's own migration backfills them too, but a read must not depend
    /// on a backfill having run — and removing a variant must not hard-fail a
    /// read any more than adding one may: the behaviour that mattered —
    /// excluded from a default search — is the same, and the row is
    /// rewritten in the current spelling on its next touch (lazy migration,
    /// no sweep).
    pub fn from_token(cell: &str) -> Self {
        match cell.trim() {
            "archived" | "superseded" | "retracted" | "negated" => FactStatus::Archived,
            _ => FactStatus::Active,
        }
    }
}

/// The global address of a fact: its home doc's entity handle plus the row's
/// local id, written `person:alpha#f3`. Local ids are only unique within a doc, so
/// every cross-doc reference is doc-qualified and can never collide. `recall`
/// returns one with every fact; `update_fact` targets one — that pairing is what
/// makes day-to-day editing possible at all.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FactAddress {
    /// The entity whose doc holds the row.
    pub home: EntityId,
    /// The row's light, doc-local id.
    pub local: FactId,
}

impl FactAddress {
    /// An address from its two parts.
    pub fn new(home: EntityId, local: FactId) -> Self {
        FactAddress { home, local }
    }

    /// Parse the wire form `kind:slug#local-id`. Both halves are validated —
    /// an address arrives from a client and is used to select a row to rewrite.
    pub fn parse(raw: &str) -> Result<Self, MemoryError> {
        let bad = || MemoryError::InvalidAddress(raw.to_string());
        let (home, local) = raw.trim().split_once('#').ok_or_else(bad)?;
        let home = EntityId(home.to_string());
        validate_subject(&home).map_err(|_| bad())?;
        let local = local.trim();
        if local.is_empty() || !local.bytes().all(is_slug_byte) {
            return Err(bad());
        }
        Ok(FactAddress::new(home, FactId(local.to_string())))
    }
}

impl std::fmt::Display for FactAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}#{}", self.home, self.local)
    }
}

/// The slug charset: `[a-z0-9-]`. Deliberately narrow — no newline (forge a row
/// or a `###` header), no `|` (forge a cell), no backtick (forge a fence), no
/// space, no uppercase (so a handle has exactly one spelling).
fn is_slug_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
}

impl Fact {
    /// **Has this claim gone past the day somebody said to look again?**
    ///
    /// `false` when nobody set one. **Absence means no promise was made** —
    /// not that the claim is fresh, and not that it is stale. Reading it as
    /// stale would make every record in the store suspect.
    pub fn is_stale(&self, as_of: Date) -> bool {
        self.stale_after.is_some_and(|day| day < as_of)
    }
}

/// **A slug**: `[a-z0-9-]+`, or such a slug followed by `/` and a whole number,
/// once or more — `<collection>/<N>`, the handle a member of a numbered
/// collection answers to ([`numbered`]). The number is in its one spelling.
fn slug_shaped(slug: &str) -> bool {
    match slug.rsplit_once('/') {
        Some((head, number)) => {
            numbered::whole_number(number).is_some() && number.trim() == number && slug_shaped(head)
        }
        None => !slug.is_empty() && slug.bytes().all(is_slug_byte),
    }
}

/// Validate an entity id before it is written anywhere. Ids are **structured**
/// (`kind:slug`, slug `[a-z0-9-]+`), never free text — so an adversarial
/// subject can neither forge markdown nor invent a kind. This is the primary
/// defence; escaping-on-write is the belt-and-suspenders.
///
/// **The refusal says which thing is wrong**, and the kind half of that has two
/// answers rather than one. A process that loaded no kinds refuses `bot:gamma`
/// exactly as it refuses a typo, and a caller told "unknown kind" about the
/// most ordinary handle in the system has no way forward from it (rule 68).
pub fn validate_subject(subject: &EntityId) -> Result<(), MemoryError> {
    validate_shape(subject)?;
    // The kind is asked of the loaded set, which is what makes the answer say
    // what is really wrong: nothing seeded this process, or nobody declared
    // this kind.
    kind_refusal(subject, kinds::resolve(subject.kind_token()).map(drop))
}

/// [`validate_subject`], with the kind asked of one store's own set. The same
/// two refusals, so a store that holds its own kinds answers as the process set
/// did.
pub fn validate_subject_in(kinds: &kinds::KindSet, subject: &EntityId) -> Result<(), MemoryError> {
    validate_shape(subject)?;
    kind_refusal(subject, kinds.standing(subject.kind_token()))
}

/// **A kind is declared under a name that parsing accepts, spelled as parsing
/// spells it**, so a store never holds a kind no handle can wear. Parsing trims,
/// and a store keeps the token it is handed, so a padded name is refused instead
/// of kept as a spelling no handle carries. One check for both, through
/// [`kinds::KindToken`].
pub fn validate_kind_declaration(token: &str) -> Result<(), MemoryError> {
    let parsed = kinds::KindToken::parse(token)
        .map_err(|why| MemoryError::InvalidType(format!("'{token}': {why}")))?;
    if parsed.as_str() != token {
        return Err(MemoryError::InvalidType(format!(
            "'{token}': a kind's name carries no padding; declare '{}'",
            parsed.as_str()
        )));
    }
    Ok(())
}

/// **The two failures have two repairs, so they are two errors.** A caller can
/// spell a kind differently; nobody can spell their way out of a store that
/// declares nothing.
fn kind_refusal(
    subject: &EntityId,
    standing: Result<(), kinds::NotAKind>,
) -> Result<(), MemoryError> {
    match standing {
        Ok(()) => Ok(()),
        Err(kinds::NotAKind::SetNeverLoaded) => Err(MemoryError::KindsNeverLoaded {
            attempted: Some(subject.as_str().to_string()),
        }),
        Err(why) => Err(MemoryError::InvalidSubject(format!(
            "'{}': {why}",
            subject.as_str()
        ))),
    }
}

/// Validate a value destined for a **frontmatter line** (`name`, `source`).
/// A frontmatter field is one line inside a fenced block, so a newline would
/// forge a field and a backtick could close the fence. Rejected outright rather
/// than escaped: unlike a fact's content, these are short labels, and silently
/// mangling a name is worse than refusing it.
pub fn validate_field(label: &str, value: &str) -> Result<(), MemoryError> {
    let v = value.trim();
    if v.is_empty() {
        return Err(MemoryError::InvalidEntity(format!("{label} is empty")));
    }
    if v.chars().count() > 200 {
        return Err(MemoryError::InvalidEntity(format!(
            "{label} may be 200 characters and this one is {}",
            v.chars().count()
        )));
    }
    if v.chars().any(|c| c == '`' || c.is_control()) {
        return Err(MemoryError::InvalidEntity(format!(
            "{label} must be one plain line (no newline, no backtick)"
        )));
    }
    Ok(())
}

/// Validate an alias set. Each alias is a frontmatter label like `name` — one
/// plain line, non-empty, no backtick — with one rule of its own: **no comma**.
/// The block carries the whole set on a single comma-separated line, so an alias
/// containing a comma would come back as two aliases, neither of them what
/// anyone wrote.
pub fn validate_aliases(aliases: &[String]) -> Result<(), MemoryError> {
    for alias in aliases {
        validate_field("alias", alias)?;
        if alias.contains(',') {
            return Err(MemoryError::InvalidEntity(format!(
                "alias '{alias}' contains a comma, which separates aliases"
            )));
        }
    }
    Ok(())
}

/// Validate the optional `crm` link — a cross-link to this entity in the task
/// layer, in whatever form that layer addresses things.
///
/// **The grammar belongs to the task layer, not to jojobot.** One system
/// addresses a task `card:874` and another `ENG-421`, and a validator that
/// accepted one shape refused every other layer the link outright, leaving the
/// entity no way to record it. So the screening is only what the frontmatter
/// line needs: one plain token, non-empty, no backtick — the same
/// [`validate_field`] rules every other label takes — with **no whitespace and
/// no comma**, so the reference cannot split into two on the way back out.
pub fn validate_crm(crm: &str) -> Result<(), MemoryError> {
    validate_field("crm", crm)?;
    if crm.trim().chars().any(|c| c.is_whitespace() || c == ',') {
        return Err(MemoryError::InvalidEntity(format!(
            "crm must be one reference with no space and no comma, got '{crm}'"
        )));
    }
    Ok(())
}

/// The line that opens a document's machine-readable fact table.
///
/// **jojobot's document schema is jojobot's, not a store's.** A store decides
/// how a document is fetched and saved; the shape *inside* it — a metadata
/// block, a prose half, a fact table under this header — is this domain's, and
/// it has been all along: a fact's content is one line here because a table
/// cell is, and a field carries no backtick because it sits inside a fenced
/// block. Naming the header here makes that ownership explicit, and it is what
/// lets [`validate_prose`] bind every adapter equally instead of one of them
/// keeping a private copy the others could not enforce.
pub const FACTS_HEADER: &str = "### ⚙ facts";

pub use prose_rules::{RESERVED_PROSE_LINES, normalize_prose, validate_prose};

/// Validate everything an entity write carries: the handle's grammar, its
/// required labels, and the `crm` and `parent` pointers if present.
/// Both adapters call this, so neither can accept a record the other would
/// refuse.
///
/// A `parent` is an entity handle, so it is held to the handle grammar — the
/// same defence [`validate_subject`] gives every other id that reaches the
/// store. Whether that handle *resolves*, and whether it is this entity's own,
/// are the guard's questions ([`guard::decide_parent`]), not this one's: those
/// come back blocked-with-candidates, and this comes back malformed.
pub fn validate_entity(
    id: &EntityId,
    name: &str,
    aliases: &[String],
    source: &str,
    crm: Option<&str>,
    parent: Option<&EntityId>,
) -> Result<(), MemoryError> {
    validate_write_subject(id)?;
    validate_new_handle(id)?;
    validate_field("name", name)?;
    validate_aliases(aliases)?;
    validate_field("source", source)?;
    if let Some(crm) = crm {
        validate_crm(crm)?;
    }
    if let Some(parent) = parent {
        validate_subject(parent)?;
    }
    // **A rhythm names whose job it is, or it is not written.** The parent is
    // the answer: a maintenance loop sits under the thing maintained, a review
    // loop under the bot that has to carry it through. A rhythm under nothing
    // would surface at a boot with no way to say what it is a loop ON, so the
    // absent parent is a modelling failure rather than a shape to store and
    // repair later.
    if id.kind() == Some(EntityKind::RHYTHM) && parent.is_none() {
        return Err(MemoryError::InvalidEntity(format!(
            "'{id}' is a rhythm and names no parent. A rhythm is a loop ON something, and the \
             parent says whose job it is — the thing maintained, or the bot that carries the \
             review. Send this again with parent set to the handle it is a loop on"
        )));
    }
    // **A promise names whose job it is to keep, or it is not written** — the
    // same rule, for the same reason: a promise under nobody would surface in
    // what is owed with no way to say who owes it.
    if id.kind() == Some(EntityKind::PROMISE) && parent.is_none() {
        return Err(MemoryError::InvalidEntity(format!(
            "'{id}' is a promise and names no parent. The parent says whose job it is to keep \
             it — the person or the bot who owes it. Send this again with parent set to that \
             handle"
        )));
    }
    Ok(())
}

/// **A subject a WRITE may name.** Every check [`validate_subject`] makes, and
/// one more: a session is not written through the memory verbs.
///
/// ⚠️ **Separate from the read check on purpose.** A session is readable — that
/// is the whole point of giving it a handle — so the reads that validate a
/// subject must keep accepting one. Only the writes refuse.
///
/// **Selectable must not mean writable.** A session's life is a state machine
/// the session verbs hold: bound to its bot, wrapped once and never reopened,
/// and only an abandoned run walks back. A memory write onto its handle would
/// step past all three, and no read has any reason to.
pub fn validate_write_subject(subject: &EntityId) -> Result<(), MemoryError> {
    validate_subject(subject)?;
    refuse_unwritable(subject)
}

/// [`validate_write_subject`], with the kind asked of one store's own set.
pub fn validate_write_subject_in(
    kinds: &kinds::KindSet,
    subject: &EntityId,
) -> Result<(), MemoryError> {
    validate_subject_in(kinds, subject)?;
    refuse_unwritable(subject)
}

fn refuse_unwritable(subject: &EntityId) -> Result<(), MemoryError> {
    if subject.kind() == Some(EntityKind::SESSION) {
        return Err(MemoryError::InvalidSubject(format!(
            "'{subject}' is a session, and a session is not written through the memory verbs. \
             Its chronology is appended with journal, corrected with amend_journal, and closed \
             with wrap_session. Read it here; change it there"
        )));
    }
    // **A week of usage is computed from the history of runs when it is read and
    // held nowhere**, so there is nothing to write to and nothing to create.
    if subject.kind() == Some(EntityKind::USAGE) {
        return Err(MemoryError::WeekOfUsageWritten(subject.clone()));
    }
    Ok(())
}

/// A line break, either byte. A bare `\r` is refused as hard as `\n`: while the
/// store preserves the byte nothing breaks, but a store that normalizes line
/// endings (`\r` → `\n`, which markdown pipelines routinely do) splits the row —
/// and the split ends the table's contiguous run of `|` lines, so **every fact
/// below it is unread too**, not just the one carrying the CR.
fn breaks_the_row(value: &str) -> bool {
    value.contains('\n') || value.contains('\r')
}

/// A fact's content must be one non-empty line — a table cell is one line, and
/// an empty claim is not a claim.
/// The key that marks a record as a retraction, holding the ADDRESS it takes
/// back — not a handle, so it is deliberately not a walkable link: the target
/// is a row, and rows are reached by address.
pub const RETRACTS: &str = "retracts";

/// The key that marks a record as the account of a merge, holding the HANDLE
/// that was merged away.
///
/// A handle rather than an address, unlike [`RETRACTS`]: a merge happens to a
/// thing, where a retraction happens to a row.
///
/// ⚠️ **The word is deliberately not "fold".** In this codebase a thing's
/// fields are every write on it, FOLDED — one word already has that meaning,
/// and giving it a second one here would make both unreadable.
pub const MERGED_FROM: &str = "merged_from";

/// **How long a field key may be**, in characters.
///
/// **The domain says the number and the store holds what the domain admits.**
/// The column carrying a key is 191 characters wide and sits inside a primary
/// key, where widening is bounded by the index rather than by preference — so
/// the answer here is a limit under the column, not a wider column.
///
/// **128 is the number the other half of that key already gets.** A write is
/// addressed by the thing and the key together, and an entity id is bounded at
/// 128 by [`validate_subject`]. One rule for both halves beats two numbers
/// nobody can derive from each other, and it leaves 63 characters of headroom
/// under the column, so a key that passes here cannot reach the wall even if a
/// store lengthens it on the way in.
///
/// It refuses no real key: a key is a name a caller invents for one property,
/// and the longest this software ships is under twenty characters.
pub const MAX_KEY_CHARS: usize = 128;

/// **Keys only engine accounts may carry.** Neither a copied merge marker nor
/// a caller's retraction marker may acquire the authority of an engine account.
pub fn reserved_key(key: &str) -> bool {
    matches!(key.trim(), RETRACTS | MERGED_FROM)
}

/// **Read metadata a public write drops before validation**, with a receipt.
/// Internal accounts still carry their reserved markers and bookkeeping keys.
pub fn copied_read_key(kind: Option<EntityKind>, key: &str) -> bool {
    reserved_key(key)
        || review::SERVER_WRITTEN_KEYS.contains(&key.trim())
        || (entries::places_its_records(kind) && entries::is_minted_key(key))
}

/// **Where a machine-read claim was read**, and it is required on one.
///
/// The system that was read — an app, a service, a statement. It is a field on
/// the claim rather than an edge because a claim carries ONE edge, and spending
/// it here would forbid the claim from also saying where it happened or who it
/// is about.
pub const READ_FROM: &str = "read_from";

/// **What was read there**, when the reader has a handle for it: a reference,
/// an id, a line. Optional — the system is what a later reader needs to go
/// back to, and refusing a claim for want of an identifier would push an agent
/// to file it as a guess, which is the answer this provenance exists to stop.
pub const READ_REF: &str = "read_ref";

/// **Why a claim was archived**, when the archive said. It rides on the archived
/// record's own fields and never reaches the thing, and it leaves the claim's
/// details as they were.
pub const ARCHIVE_REASON: &str = "archive_reason";

/// **A claim read out of a system of record has to say which one.**
///
/// *Who confirmed it and on what* is the question the third provenance exists
/// to answer, and a token without an attribution answers only half of it —
/// while reading back as settled. **So the check is on the source, never on
/// the standing** (rule 68): the way forward is the same call naming where it
/// was read, or the same call as an ordinary derivation.
pub fn validate_provenance_source(
    provenance: Provenance,
    fields: &BTreeMap<String, String>,
) -> Result<(), MemoryError> {
    if provenance != Provenance::Observation {
        return Ok(());
    }
    let named = fields
        .get(READ_FROM)
        .is_some_and(|value| !value.trim().is_empty());
    if named {
        return Ok(());
    }
    Err(MemoryError::UnsourcedObservation)
}

/// **A record's fields may not use the key jojobot writes itself, and a key
/// has a length.**
///
/// Checked on the write path in the domain, so both adapters answer for it — a
/// rule enforced in one store and not the other is a rule that holds until
/// somebody switches stores.
pub fn validate_fields(fields: &BTreeMap<String, String>) -> Result<(), MemoryError> {
    if let Some(key) = fields.keys().find(|k| reserved_key(k)) {
        return Err(MemoryError::InvalidFact(format!(
            "a record's fields cannot use '{key}' as a key: jojobot writes that key itself, on \
             the record it writes when something is taken back, and it names the record that was \
             taken back. Rename the key — anything else is yours to choose."
        )));
    }
    // **The mark is jojobot's.** An item that starts with it reads back as the id
    // of whatever wears that badge, so a caller's value that did would draw a link
    // the existence guard never asked about.
    if let Some((key, _)) = fields.iter().find(|(_, value)| {
        value
            .split(',')
            .any(|item| item.trim().starts_with(mention::MARK))
    }) {
        return Err(MemoryError::InvalidFact(format!(
            "a value under '{key}' starts with '{}', which is how jojobot stores a link to a \
             thing, and only jojobot writes it. Write the handle (kind:slug) to link a thing, \
             or leave the '{}' off.",
            mention::MARK,
            mention::MARK,
        )));
    }
    // **A ceiling is a whole number, or it is not written.** A value a ceiling
    // key cannot hold leaves the container at its default with nothing to say so.
    for (key, value) in fields {
        if let Some(refusal) = capacity::ceiling_value_refusal(key, value) {
            return Err(refusal);
        }
    }
    if let Some(key) = fields.keys().find(|k| k.chars().count() > MAX_KEY_CHARS) {
        return Err(MemoryError::InvalidFact(format!(
            "a field key may be {MAX_KEY_CHARS} characters and '{}…' is {}. A key names one \
             property of a thing, so shorten the name — what it HOLDS has no such limit, and a \
             key that is carrying a sentence probably wants to be a value.",
            key.chars().take(24).collect::<String>(),
            key.chars().count(),
        )));
    }
    Ok(())
}

/// **A mark that stands for nothing is refused, not stored** — see
/// [`FactPatch::stands_for`].
///
/// `Some(&[])` is a state that pair has no honest reading for: not "leave
/// alone" (that is `None`), not "take it off" (that is
/// [`FactPatch::clear_stands_for`]). A build that stored it anyway would let
/// a session interrupted right after starting a mark, before naming anyone
/// in it, read back as a mark standing for nothing — indistinguishable from
/// a real, deliberate empty fold, which does not exist. Refusing it is what
/// makes every mark that IS stored a real one.
///
/// **Nor may a mark name the same address twice** — the count of names would
/// overstate the count of distinct sources, which is the one thing a mark's
/// count must never do.
///
/// **Self-reference is checked separately, by the adapter, not here.** This
/// runs on the addresses exactly as the patch named them — the caller's own
/// spelling, not yet resolved to a storage key — and the record being
/// edited is not visible from a pure function over the patch alone. A store
/// checks self-reference itself, once both sides are resolved to the same
/// key space; comparing an unresolved name against a resolved one here would
/// silently pass a self-reference through whenever a badge is in play.
pub fn validate_stands_for(stands_for: &[FactAddress]) -> Result<(), MemoryError> {
    if stands_for.is_empty() {
        return Err(MemoryError::InvalidFact(
            "a mark cannot stand for an empty set. To take the mark off, clear it — setting it \
             to nothing is not the same edit."
                .to_string(),
        ));
    }
    let mut named = std::collections::BTreeSet::new();
    if let Some(twice) = stands_for
        .iter()
        .find(|address| !named.insert(address.to_string()))
    {
        return Err(MemoryError::InvalidFact(format!(
            "{twice} is named more than once in the same mark. The count is the number of \
             distinct sources, so a repeat would overstate it."
        )));
    }
    Ok(())
}

/// **One layer in the other order**: a record that another active shape names
/// as a source cannot itself be marked as standing for others, or a shape would
/// stand on a shape and the pile's bottom would be out of reach of a read one
/// layer deep.
///
/// `holders` are the active records that name `marked` as a source, as the
/// caller reads their addresses; the stores find them, each in its own way, and
/// this one function judges them (rule 498). The refusal names the first and
/// two routes that open: mark the pile from the top, or take the holder's mark
/// off first.
pub fn refuses_marking_a_source(
    marked: &FactAddress,
    holders: &[FactAddress],
) -> Option<MemoryError> {
    let holder = holders.first()?;
    Some(MemoryError::InvalidFact(format!(
        "{marked} is a source of {holder}, so it cannot be marked as standing for others: a \
         shape may only name sources that are not themselves shapes. Mark the pile from the \
         top instead (update_fact on {holder} with `stands_for` naming every source, new ones \
         too), or take the mark off {holder} first (update_fact on it with \
         `clear_stands_for`)"
    )))
}

/// **Nor may an edit take that key back off.**
///
/// The set path is screened so the marker cannot be forged; the clear path is
/// the same key on the same rail, and unscreened it defeats the same rule from
/// the other side. Removing it makes [`Fact::is_retraction`] answer false, so
/// the account becomes retractable — the reversal one-way exists to forbid —
/// and the only machine-readable link from the marked row to the record saying
/// why is gone.
///
/// **It refuses the one move, never the record.** A retraction account is an
/// ordinary record in every other respect, and every key on it but this one is
/// still the caller's to set and clear: a screen that locked the record would
/// break the floor rule's promise that a record can always be repaired.
pub fn validate_cleared_fields(cleared: &[String]) -> Result<(), MemoryError> {
    if let Some(key) = cleared.iter().find(|k| reserved_key(k)) {
        return Err(MemoryError::InvalidFact(format!(
            "a record's fields cannot clear '{key}': jojobot writes that key itself, on the \
             record it writes when something is taken back, and taking it off would leave a \
             retraction that no longer reads as one. If the retraction was a mistake, capture \
             what is so now as a new record — every other key on it is yours to clear."
        )));
    }
    Ok(())
}

/// **The checks a new claim faces before any store is asked.** Shared by the
/// store's capture, by the creation that writes its own first claim, and by the
/// check of a batch's items, so an item is refused for the same reasons a single
/// claim is.
pub fn validate_new_fact(fact: &NewFact) -> Result<(), MemoryError> {
    validate_new_fact_with(fact, validate_write_subject)
}

/// [`validate_new_fact`], with the subject's kind asked of one store's own set.
pub fn validate_new_fact_in(kinds: &kinds::KindSet, fact: &NewFact) -> Result<(), MemoryError> {
    validate_new_fact_with(fact, |subject| validate_write_subject_in(kinds, subject))
}

fn validate_new_fact_with(
    fact: &NewFact,
    subject_check: impl FnOnce(&EntityId) -> Result<(), MemoryError>,
) -> Result<(), MemoryError> {
    if !fact.also_written.is_empty() {
        return Err(MemoryError::InvalidFact(
            "records written in the same act belong to the creation of a thing; no other \
             write takes them"
                .into(),
        ));
    }
    subject_check(&fact.subject)?;
    validate_content(&fact.content)?;
    if let Some(edge) = &fact.edge {
        validate_edge(edge)?;
    }
    validate_happened_span(fact.happened_at, fact.happened_through)?;
    validate_fields(&fact.fields)?;
    validate_provenance_source(fact.provenance, &fact.fields)?;
    Ok(())
}

pub fn validate_content(content: &str) -> Result<(), MemoryError> {
    if content.trim().is_empty() {
        return Err(MemoryError::InvalidFact("content is empty".into()));
    }
    if breaks_the_row(content) {
        return Err(MemoryError::InvalidFact(
            "content spans multiple lines; a claim is one line, and the rest goes in details, \
             which capture and update_fact take with paragraph breaks"
                .into(),
        ));
    }
    Ok(())
}

/// **An end with no start names a span nobody can read** — the same rule
/// [`types::ValueType::DateRange`] enforces for a caller-declared key,
/// applied to the two struct fields a NAMED date field holds instead of one
/// slashed string. Called against the state a write would RESULT in, never
/// against a patch's own arguments alone: a patch naming only the end is
/// valid when a start already stands on the record it edits.
pub fn validate_happened_span(
    happened_at: Option<Date>,
    happened_through: Option<Date>,
) -> Result<(), MemoryError> {
    if happened_through.is_some() && happened_at.is_none() {
        return Err(MemoryError::InvalidFact(
            "happened_through names an end with no start: send happened_at too, or leave \
             happened_through off until it does"
                .into(),
        ));
    }
    Ok(())
}

/// **What a rewrite of a claim is allowed to be, decided before the patch
/// applies.**
///
/// A claim is its own session's to rewrite and nobody else's testimony. **What a
/// testimony claim says is its words, its details and the value fields it
/// carries**, in its own fields and in its setting bag alike. A patch that rewrites either is
/// refused unless the caller's session is the one that wrote the claim, and a
/// claim with no recorded session is refused the same way, because nothing says
/// the caller wrote it. The refusal names the route: archive it, then capture the
/// corrected claim derived from it. **Only testimony is protected**: an inference
/// or an observation is rewritten as it always was, whoever wrote it.
///
/// **A resend says nothing new**: words and details sent back as they stand, and
/// fields sent back with the values they hold, are not a rewrite, so a status
/// move or a describing key that carries them lands. **Archiving carries its
/// reason in the details**, so what a patch that archives writes there is not a
/// rewrite either.
///
/// **What only describes the record says nothing the operator said**, so a patch
/// that sets or clears nothing but describing keys is not a rewrite, and neither
/// is one that moves the due moment jojobot works out, or one that carries the
/// review stamp jojobot sets when defrag writes, or one that changes only
/// the order key of a document's section, which is layout, or a move of the status, which is the route itself, or of the standing, whose
/// settling asks for a receipt on its own.
///
/// A rewrite of the words that sends no provenance keeps the claim's own when
/// the session wrote the claim or the claim is an inference. Any other session
/// must say how the new words are known ([`apply_fact_patch`] asks). Another
/// session's rewrite reopens a settled inference unless it brings a receipt.
///
/// `written_in` is the session of the claim's FIRST write: the session that
/// brought the claim in. `declared` is the types the store holds, which say which
/// keys only describe their record.
pub fn settle_rewrite(
    address: &FactAddress,
    fact: &Fact,
    mut patch: FactPatch,
    written_in: Option<&str>,
    declared: &[types::DeclaredType],
) -> Result<FactPatch, MemoryError> {
    // **An archive's reason is not the claim's details.** Details sent with a move
    // to archived are the reason: they go to the record's own `archive_reason`
    // field and the details the claim holds stay. Details the claim already holds,
    // sent back, are no reason, and are taken out.
    if patch.status == Some(FactStatus::Archived)
        && let Some(sent) = patch.details.take()
        && let Some(reason) = normalize_details(Some(&sent))
        && fact.details.as_ref() != Some(&reason)
    {
        patch.fields.insert(ARCHIVE_REASON.to_string(), reason);
    }
    // **Words sent back as they stand are not a rewrite**, and are taken out of
    // the patch so nothing downstream asks how unchanged words are known.
    let rewrites_words = patch
        .content
        .as_deref()
        .is_some_and(|words| words.trim() != fact.content.trim());
    if !rewrites_words {
        patch.content = None;
    }
    // **The details are the claim's words too**, and a resend of the details the
    // claim holds, spaced as the store keeps them, is no more a rewrite than a
    // resend of its content. **Archiving is the route itself, and it carries its
    // reason in the details**, so a patch that archives rewrites nothing the
    // operator said by what it writes there.
    let archives = patch.status == Some(FactStatus::Archived);
    let rewrites_details = !archives
        && patch
            .details
            .as_deref()
            .is_some_and(|details| normalize_details(Some(details)) != fact.details);
    if !rewrites_details {
        patch.details = None;
    }
    // **Setting a key, changing one and taking one off are the same rewrite.** A
    // key set to the value the claim already holds, or taken off a claim that does
    // not carry it, changes nothing. **Some keys are not the operator's
    // words**: one that only describes the record, the due moment jojobot works
    // out, which moves with the status and which a caller's own copy of is
    // refused elsewhere, the review stamp jojobot sets when defrag writes, which
    // a caller's own copy of is refused elsewhere too, and the order key of a
    // document's section or a list's entry and the two a move of an entry writes,
    // which the server mints and which say where the record sits, never what it
    // says, the reason an archive gives, which jojobot writes from the archive's
    // details and a caller's own copy of is refused elsewhere.
    let held = |key: &str| fact.fields.get(key).map(|value| value.trim());
    let rewrites_values = patch
        .fields
        .iter()
        .map(|(key, value)| (key.trim(), Some(value.trim())))
        .chain(patch.clear_fields.iter().map(|key| (key.trim(), None)))
        .any(|(key, value)| {
            key != crate::attention::DUE_ON
                && key != ARCHIVE_REASON
                && !review::is_bookkeeping_key(key)
                && !(entries::is_placement_key(key)
                    && entries::places_its_records(address.home.kind()))
                // **The seam between two sections is the engine's to set**: a lead
                // that only gains or loses whitespace moves no word.
                && !(key == document::EDGES
                    && address.home.kind() == Some(EntityKind::DOCUMENT)
                    && value.zip(held(key)).is_some_and(|(sent, held)| {
                        document::differs_only_by_a_blank_lead(held, sent)
                    }))
                && types::fold_of(key, declared) != types::Fold::Describes
                && held(key) != value
        });
    if !rewrites_words && !rewrites_details && !rewrites_values {
        return Ok(patch);
    }
    let own = matches!(
        (patch.session.as_deref(), written_in),
        (Some(caller), Some(writer)) if caller == writer
    );
    if fact.app_stamp.is_some() {
        return Err(MemoryError::AppClaimRewritten {
            address: address.to_string(),
        });
    }
    if fact.provenance == Provenance::Testimony && !own {
        return Err(MemoryError::TestimonyRewritten {
            address: address.to_string(),
        });
    }
    if rewrites_words {
        receipt::keep_on_rewrite(fact, &mut patch, own);
    }
    Ok(patch)
}

/// **This patch's field edits laid over the fold a thing holds now**: each key the
/// patch sets takes the patch's value, and each key it clears goes. It is the
/// cheap answer to "would this patch change a guarded key", asked before the patch
/// has been applied to its record, and it picks which refusal is worded.
///
/// **It is not the fold the thing will hold.** A clear here removes a key even
/// when another record still holds it, and a set wins even when a newer record
/// writes the same key. Nothing that writes may read it as the next fold; that is
/// what [`stood_after`] answers.
pub fn fold_after_field_edits(
    before: &BTreeMap<String, String>,
    patch: &FactPatch,
) -> BTreeMap<String, String> {
    let mut after = before.clone();
    for (key, value) in &patch.fields {
        after.insert(key.trim().to_string(), value.clone());
    }
    for key in &patch.clear_fields {
        after.remove(key.trim());
    }
    after
}

/// Apply an in-place edit to a fact — **the** definition of what an update
/// means, called by every adapter so none can drift. Enforces the promotion gate
/// before touching anything, so a rejected promotion leaves the fact untouched.
/// Passing `details: Some("")` clears the details; omitting it leaves them.
pub fn apply_fact_patch(fact: &mut Fact, patch: &FactPatch) -> Result<(), MemoryError> {
    if let Some(requested) = patch.provenance {
        check_promotion(fact.provenance, requested, patch.confirmed_by_user)?;
    }
    // **A receipt is trimmed and held to having something in it before the
    // gate reads it**, so a blank one cannot settle a claim.
    let receipt = patch.receipt.clone().map(Receipt::validated).transpose()?;
    // **A receipt says why a claim is settled**, so it rides only with a claim
    // that will stand settled: a move to settled, or a claim that is settled
    // already, where it replaces the receipt. Asked of the standing the claim
    // will have, beside the settle gate it belongs to.
    receipt::rides_only_settled(receipt.as_ref(), patch.standing.unwrap_or(fact.standing))?;
    if let Some(requested) = patch.standing {
        check_standing(fact.standing, requested, receipt.as_ref())?;
    }
    // **A replaced claim restates how it is known, every time.** Checked
    // before the content itself: a patch that fails both this and shape
    // validation is told about the missing provenance, the one thing no
    // amount of editing the words can fix.
    if patch.content.is_some() && patch.provenance.is_none() {
        return Err(MemoryError::UnstatedProvenance);
    }
    if let Some(content) = &patch.content {
        validate_content(content)?;
    }
    if let Some(edge) = &patch.edge {
        validate_edge(edge)?;
    }
    // **Asked of the state this write would RESULT in**, not of the patch's
    // own arguments — a patch naming only the end is valid when a start
    // already stands, and a patch clearing the start while an end still
    // stands is exactly the shape this refuses.
    let resulting_happened_at = if patch.clear_happened_at {
        None
    } else {
        patch.happened_at.or(fact.happened_at)
    };
    let resulting_happened_through = if patch.clear_happened_through {
        None
    } else {
        patch.happened_through.or(fact.happened_through)
    };
    validate_happened_span(resulting_happened_at, resulting_happened_through)?;
    // The same gate the write path has, on the other verb that can reach a
    // record's fields — see [`reserved_key`]. **Both of the patch's key lists**:
    // the reserved key is as unwritable off a record as onto one.
    validate_fields(&patch.fields)?;
    validate_cleared_fields(&patch.clear_fields)?;
    if let Some(stands_for) = &patch.stands_for {
        validate_stands_for(stands_for)?;
    }

    let reworded =
        (patch.content.as_deref().map(normalize_content)).is_some_and(|c| c != fact.content);
    if let Some(content) = &patch.content {
        fact.content = normalize_content(content);
    }
    if patch.details.is_some() {
        fact.details = normalize_details(patch.details.as_deref());
    }
    if let Some(status) = patch.status {
        fact.status = status;
    }
    if let Some(day) = patch.recorded_at {
        fact.recorded_at = day;
    }
    // **Set, cleared, or left alone** — three states, because a patch that does
    // not mention the day must not take it off, and a day somebody guessed has
    // to be removable without inventing a replacement.
    if patch.clear_happened_at {
        fact.happened_at = None;
    } else if let Some(day) = patch.happened_at {
        fact.happened_at = Some(day);
    }
    if patch.clear_happened_through {
        fact.happened_through = None;
    } else if let Some(day) = patch.happened_through {
        fact.happened_through = Some(day);
    }
    if let Some(provenance) = patch.provenance {
        fact.provenance = provenance;
    }
    // **A patch moves the axis it names and no other.** The two fields answer
    // different questions, so a promotion carrying a standing with it would be
    // the coupling `standing` exists to remove — and it would move it without
    // passing the gate that guards it. A caller meaning both says both.
    if let Some(standing) = patch.standing {
        // **A claim that is open again is not promoted**, so it carries no
        // receipt; the writes keep the one that settled it. Cleared before
        // set, so a patch naming both meant the receipt it named.
        if standing == Standing::Open {
            fact.receipt = None;
        }
        fact.standing = standing;
    }
    receipt::carry(fact, reworded, receipt);
    // **Cleared before set**, the order every pair here uses: a caller naming
    // both meant the edge it named.
    if patch.clear_edge {
        fact.edge = None;
    }
    if let Some(edge) = &patch.edge {
        fact.edge = Some(edge.clone());
    }
    // **Cleared first, then set**, so a patch naming one key in both lists
    // leaves the value it asked for rather than depending on which list the
    // reader walked first.
    for key in &patch.clear_fields {
        fact.fields.remove(key.trim());
    }
    for (key, value) in &patch.fields {
        fact.fields.insert(key.trim().to_string(), value.clone());
    }
    // **Cleared before set, for the reason the keys are.** A caller that names
    // both meant the day it named.
    if patch.clear_stale_after {
        fact.stale_after = None;
    }
    // **Cleared before set**, the same order every other pair here uses.
    if patch.clear_derived_from {
        fact.derived_from = None;
    }
    if let Some(source) = &patch.derived_from {
        fact.derived_from = Some(source.clone());
    }
    // **Cleared before set**, the same order every other pair here uses.
    if patch.clear_stands_for {
        fact.stands_for = Vec::new();
    }
    if let Some(stands_for) = &patch.stands_for {
        fact.stands_for = stands_for.clone();
    }
    if let Some(day) = patch.stale_after {
        fact.stale_after = Some(day);
    }
    // **Asked of the claim as it will STAND, and last, so every way in is
    // covered by one question.** A machine read names the system it was read
    // from, and an edit can reach that state two ways: by moving the claim to
    // `observation`, and by taking the source off one that is already there.
    // Both leave the state [`validate_provenance_source`] exists to make
    // unreachable, and a check on the patch alone would see only the first.
    //
    // **It runs here rather than at the verb** so that both stores and the
    // double answer for it from one place. A guard on `capture` alone leaves
    // the edit path free to turn a guess into a system read of a system nobody
    // named, while the served description promises it cannot.
    //
    // **A claim that already carries its source may be moved without naming it
    // again.** What the rule protects is an attribution on the record, and
    // asking the after-state is what makes that fall out rather than being a
    // second case somebody has to remember.
    validate_provenance_source(fact.provenance, &fact.fields)?;
    Ok(())
}

/// **The key a bot's own capacity is read from** — an ordinary field, folded
/// like any other. No bot carries one until somebody writes it, and a bot
/// with none is uncapped: the same "nothing computes without the key" rule
/// every other carrier in this store already follows.
pub const THOUGHT_CAPACITY: &str = "thought_capacity";

/// **The key a thought's own body cap is read from** — folded exactly like
/// [`THOUGHT_CAPACITY`], on the container that holds the room rather than on
/// the thought itself. A container that writes it is bound by it wherever
/// it is set. A container that never wrote it is bound by
/// [`DEFAULT_THOUGHT_BODY_CAP`] only if it carries a [`THOUGHT_CAPACITY`]:
/// the default is part of what a capacity means, never a rule on a thing
/// that has no room.
pub const THOUGHT_BODY_CAP: &str = "thought_body_cap";

/// **The cap a container's room enforces when it carries a
/// [`THOUGHT_CAPACITY`] and has never written [`THOUGHT_BODY_CAP`] of its
/// own.** The operator's choice, not a structural constant — a container may
/// still widen or narrow it, subject to the same self-ceiling rule
/// [`THOUGHT_CAPACITY`] carries.
pub const DEFAULT_THOUGHT_BODY_CAP: usize = 200;

/// **The key a bot's own boot seats are read from** — an ordinary field,
/// folded like [`THOUGHT_CAPACITY`]. It is how many of the bot's marked rules
/// one boot carries. A bot with none carries [`crate::text::CARRIED_RULES`].
pub const RULE_SEATS: &str = "rule_seats";

/// **How many seats a bot's boot has**, from the fields it folds to. A value
/// that is not a whole number above zero reads as no key at all, so a bot
/// never boots with nothing because of a mistyped number.
pub fn rule_seats_of(fields: &BTreeMap<String, String>) -> usize {
    fields
        .get(RULE_SEATS)
        .and_then(|held| held.trim().parse::<usize>().ok())
        .filter(|seats| *seats > 0)
        .unwrap_or(crate::text::CARRIED_RULES)
}

/// **The key naming the role a bot claims at every boot.** An ordinary field,
/// folded like [`RULE_SEATS`]. A boot that names no `claim` claims this role
/// as if it had; a bot with none boots as it always did. A bot cannot give
/// itself a role, for the reason it cannot raise its own ceiling.
pub const CLAIMS_ROLE: &str = "claims_role";

/// **The key a bot's own ageing threshold is read from** — an ordinary field,
/// folded like [`THOUGHT_CAPACITY`], on the thing that holds the room. It is
/// how many runs a thought may go untouched before it ages out of the count.
/// A bot with none ages on [`AGES_AFTER_RUNS`]. A bot cannot set its own, for
/// the reason it cannot raise its own capacity: a ceiling that its holder can
/// move is no ceiling.
pub const THOUGHT_AGES_AFTER_RUNS: &str = "thought_ages_after_runs";

/// **How many runs a thought may go untouched on this bot's room**, from the
/// fields it folds to. A value that is not a whole number above zero reads as
/// no key at all, so a mistyped setting never ages every thought at once.
pub fn ages_after_runs_of(fields: &BTreeMap<String, String>) -> usize {
    ages_after_runs_setting(fields).unwrap_or(AGES_AFTER_RUNS)
}

/// **The bot's own setting, when it holds a usable one.** `None` is "ages on
/// the default", and a caller that must say where the number came from asks
/// this instead of [`ages_after_runs_of`].
pub fn ages_after_runs_setting(fields: &BTreeMap<String, String>) -> Option<usize> {
    fields
        .get(THOUGHT_AGES_AFTER_RUNS)
        .and_then(|held| held.trim().parse::<usize>().ok())
        .filter(|runs| *runs > 0)
}

/// **Who may write a key, relative to the thing it is written about.** A key
/// the build ships declares one of these, and one predicate
/// ([`refuses_unlicensed_write`] and its two twins) judges every write against
/// it. There is no second mechanism: a key that needs a new relation adds an
/// arm here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MayWrite {
    /// **Only the thing itself.** A bot's own account of itself.
    Subject,
    /// **Only a different identity.** The thing a key binds cannot write it: a
    /// ceiling only holds if raising it costs something other than asking.
    DifferentIdentity,
    /// **Only a bot above the thing on its chain.**
    Ancestor,
    /// **The chart's own relation.** A managed bot is moved only by its chain;
    /// an unmanaged leaf is adopted only by the operator's assistant. A chart
    /// head places itself. Nobody puts a thing under its own report, whoever
    /// asks (decision log 381).
    Superior,
    /// **On a thread: only a bot above the bots that write into it; on anything
    /// else: only a different identity.** A thread's ceiling binds the bots that
    /// write into it, by a thought or by a live record, and a ceiling holds only if raising it
    /// costs those bots something other than asking. So none of them sets it, and
    /// a bot above one of them on the chart does. A thread nobody has written into
    /// binds nobody yet, so any bot sets its first ceiling. A write that read no
    /// chart is one nobody may make, as for the other chart relations.
    ///
    /// **A record ceiling binds the bots that wrote the records of any thing**,
    /// not only a thread's thoughts: a caller that read those bots into the
    /// lineage's `writers` has the same rule applied to a thing of any kind, and
    /// a caller that did not has the different-identity rule off a thread.
    WritersSuperior,
    /// **On the record `on` names: anybody while the key is unheld; once it is
    /// held, only the bot that heads the chart.** A key every instance needs
    /// once, whose first writer cannot be told from any other bot, and whose
    /// later value decides where mail lands. A bot heads the chart when nothing
    /// is above it and something reports to it. With nobody at the head, a held
    /// value is changed by nobody (rule 349: the way forward is a head, and the
    /// refusal says so). **On any other record the key is nobody's business**:
    /// the same word may mean something else on another thing.
    HeadOnceHeld {
        /// The handle of the one record this applies to.
        on: &'static str,
    },
    /// **On a bot request: only a bot above its target, and the target never
    /// moves.** On anything else the key is nobody's business, because the same
    /// word may mean something else there ([`bot_request`]).
    RequestSpec,
    /// **On a bot request: no bot.** The app named in the request's
    /// `bound_app` writes it, through its own grant ([`bot_request`]).
    RequestStatus,
    /// **On a bot request: nobody.** jojobot works it out from each write of the
    /// spec ([`bot_request`]).
    RequestGeneration,
}

/// **A key the build guards, and who may write it.** The table is the build's
/// own and nothing a caller can reach: a declaration an MCP call could make
/// would let a bot lock the others out of a key (rule 360).
#[derive(Debug, Clone, Copy)]
pub struct GuardedKey {
    /// The key, as it is spelled on a record.
    pub key: &'static str,
    /// Who may write it, relative to the thing it is written about.
    pub may: MayWrite,
}

/// **The key a bot's manager is written under.** The chart is a chain of these.
pub const REPORTS_TO: &str = "reports_to";

/// **The release notes a bot has been told**, by id, a comma list on the bot. Only
/// jojobot writes it: the start pass after a note reaches the bot's box, and the
/// creation of a bot, which is told every note its build ships (rule 493). It lives
/// on the bot rather than in the box, so a quarantine or a box repair cannot undo
/// it. The spelling is stored and nothing outside this process declares it.
pub const RELEASE_NOTES_TOLD: &str = "release_notes_told";

/// **The key that names the operator**, on the instance's own record. It decides
/// whose box operator mail lands in. The spelling is stored in a fields bag and
/// nothing outside this process declares it, so a case pins the literal.
pub const OPERATOR: &str = "operator";

/// **The identity the build ships and every instance boots**, the operator's
/// assistant. The handle is written whole because the bright-line gate reads
/// handle-shaped text. The spelling is a handle nothing outside this process
/// declares, so a case pins the literal.
pub const ASSISTANT: &str = "bot:assistant";

/// **Whether this writer is the operator's assistant**, which adopts unmanaged
/// bots and is exempt from the container writers' rule ([`MayWrite::WritersSuperior`]).
pub fn is_the_assistant(writer: &EntityId) -> bool {
    writer.as_str() == ASSISTANT
}

/// **The one bot exempt from the writers' rule on `key`**: the assistant on a
/// record ceiling (rule 383), and nobody on any other key. The licence and the
/// refusals that name who may both read it, so the two cannot disagree (rule
/// 498).
pub fn exempt_from_the_writers(key: &str) -> Option<&'static str> {
    (key == capacity::RECORD_CAPACITY).then_some(ASSISTANT)
}

/// **The record the instance holds about itself**, the one [`OPERATOR`] is
/// guarded on. The spelling is a handle a person typed once, and nothing outside
/// this process declares it, so a case pins the literal.
pub const INSTANCE_RECORD: &str = "topic:instance";

/// **The keys this build guards.** Its own room's capacity, its own thoughts'
/// body cap, how long a thought of its own may go untouched, its own boot seats
/// and the role its boot claims: each binds the thing it is read off, so each
/// is a different-identity key. The capacity, the record capacity and the ageing
/// of a thread are the exceptions: they bind the bots that write into the
/// thread, so each is written by a bot above one of them. The record capacity
/// binds the same way on any other kind that carries it. And the chart: who a bot reports to is changed only by a
/// superior. And who the operator is:
/// named by any bot while nobody is, changed afterwards only by the head of the
/// chart.
pub const GUARDED_KEYS: [GuardedKey; 19] = [
    GuardedKey {
        key: THOUGHT_CAPACITY,
        may: MayWrite::WritersSuperior,
    },
    GuardedKey {
        key: capacity::RECORD_CAPACITY,
        may: MayWrite::WritersSuperior,
    },
    GuardedKey {
        key: THOUGHT_BODY_CAP,
        may: MayWrite::DifferentIdentity,
    },
    GuardedKey {
        key: THOUGHT_AGES_AFTER_RUNS,
        may: MayWrite::WritersSuperior,
    },
    GuardedKey {
        key: RULE_SEATS,
        may: MayWrite::DifferentIdentity,
    },
    GuardedKey {
        key: CLAIMS_ROLE,
        may: MayWrite::DifferentIdentity,
    },
    // A bot says its role claims need an agent. Like `claims_role` it binds the
    // bot it is written on, so that bot cannot write it.
    GuardedKey {
        key: crate::session::role_agent::REQUIRES_AGENT,
        may: MayWrite::DifferentIdentity,
    },
    GuardedKey {
        key: REPORTS_TO,
        may: MayWrite::Superior,
    },
    GuardedKey {
        key: OPERATOR,
        may: MayWrite::HeadOnceHeld {
            on: INSTANCE_RECORD,
        },
    },
    GuardedKey {
        key: bot_request::TARGET_BOT,
        may: MayWrite::RequestSpec,
    },
    GuardedKey {
        key: bot_request::DESIRED,
        may: MayWrite::RequestSpec,
    },
    GuardedKey {
        key: bot_request::MACHINE,
        may: MayWrite::RequestSpec,
    },
    GuardedKey {
        key: bot_request::MODEL,
        may: MayWrite::RequestSpec,
    },
    GuardedKey {
        key: bot_request::BOUND_APP,
        may: MayWrite::RequestSpec,
    },
    GuardedKey {
        key: bot_request::GENERATION,
        may: MayWrite::RequestGeneration,
    },
    GuardedKey {
        key: bot_request::OBSERVED_STATE,
        may: MayWrite::RequestStatus,
    },
    GuardedKey {
        key: bot_request::OBSERVED_GENERATION,
        may: MayWrite::RequestStatus,
    },
    GuardedKey {
        key: bot_request::RUNTIME_REF,
        may: MayWrite::RequestStatus,
    },
    GuardedKey {
        key: bot_request::LAST_RESULT,
        may: MayWrite::RequestStatus,
    },
];

/// **Whether a fold, served as handles, names `subject` as its manager.** The
/// one comparison every store's question "does anything report to this" makes,
/// so the stores cannot come to disagree about what a report is.
pub fn reports_to(fold: &BTreeMap<String, String>, subject: &EntityId) -> bool {
    fold.get(REPORTS_TO)
        .is_some_and(|manager| manager.trim() == subject.as_str())
}

/// **The guarded keys that bind a ceiling or the chart on every kind**, which
/// are all of them but the rows that guard a bot request. Those mean something
/// on a request alone, so a record that sets one is no setting of a ceiling.
pub fn ceiling_keys() -> impl Iterator<Item = &'static GuardedKey> {
    GUARDED_KEYS.iter().filter(|rule| {
        !matches!(
            rule.may,
            MayWrite::RequestSpec | MayWrite::RequestStatus | MayWrite::RequestGeneration
        )
    })
}

/// **The bots that have written a thought into `thread`**, read off the claims
/// the bots hold: one on the bot that draws a `connection` edge at the thread,
/// that the bot wrote itself ([`Fact::written_by_another`]), whatever has become
/// of it. Nearest-written first, each once. The one reading
/// every store's [`Lineage::writers`] comes from.
pub fn writers_in(thread: &EntityId, claims: &[Fact]) -> Vec<EntityId> {
    let mut writers: Vec<EntityId> = Vec::new();
    for claim in claims {
        let points_at_it = claim
            .edge
            .as_ref()
            .is_some_and(|edge| edge.shape == EdgeShape::Connection && &edge.object == thread);
        if points_at_it
            && !claim.written_by_another
            && claim.home.kind() == Some(EntityKind::BOT)
            && !writers.contains(&claim.home)
        {
            writers.push(claim.home.clone());
        }
    }
    writers
}

/// **How far up a chain is read.** A chart deeper than this is a loop or a
/// mistake, and a read that ran on would never return.
pub const MAX_CHAIN: usize = 32;

/// **The chart around a write**, read by whoever makes it: the bots above the
/// thing, the manager the write names, and the bots above that one. Built only
/// for a write that touches a key whose relation needs it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lineage {
    /// The subject is being created; existing subjects are adopted, not created.
    pub creating: bool,
    /// The bots above the thing on its chain, nearest first.
    pub above: Vec<EntityId>,
    /// The manager the write names, if it names one.
    pub named: Option<EntityId>,
    /// The bots above `named` on its chain, nearest first.
    pub above_named: Vec<EntityId>,
    /// Whether another thing reports to the subject, making it a chart head
    /// when it has no manager. Asked only when giving an unmanaged thing a manager.
    pub has_reports: bool,
    /// **The guarded keys the subject holds now.** Read for a write that touches
    /// a key whose relation asks whether it is already held.
    pub holds: std::collections::BTreeSet<String>,
    /// **The bots that head the chart**: nothing above them, and something
    /// reports to them. Read only for a write whose subject holds a key only the
    /// head may change, because that is the one question that asks, and it is
    /// what a refusal names.
    pub heads: Vec<EntityId>,
    /// **The bots that write into the subject**, decided once by
    /// [`thread_writers`]: those that kept a thought in a thread (a claim on the
    /// bot that draws a `connection` edge at it, whatever its status, because
    /// archiving a thought is how a full room makes way and must not free the bot
    /// from the ceiling), and those that wrote a live record of the subject.
    pub writers: Vec<EntityId>,
    /// **The bots above any of [`writers`](Self::writers) on their chains.**
    pub above_writers: Vec<EntityId>,
}

/// What a write is judged against when its key's relation needs the chart.
/// `None` is "not read", which such a key treats as "nobody may": a write that
/// forgot to read the lineage fails closed.
pub type Managers<'a> = Option<&'a Lineage>;

/// **A walk up a chain, one read at a time.** The caller reads the manager of
/// [`at`](Self::at), hands it to [`step`](Self::step), and repeats until `at`
/// is `None`. The walk owns the parts that must not differ between the three
/// places that read a chart: it stops at a loop, at a value that is no handle
/// and at [`MAX_CHAIN`].
pub struct ChainWalk {
    seen: Vec<EntityId>,
    at: Option<EntityId>,
}

impl ChainWalk {
    /// Start below `start`: the first read is `start`'s own manager.
    pub fn from(start: &EntityId) -> ChainWalk {
        ChainWalk {
            seen: vec![start.clone()],
            at: Some(start.clone()),
        }
    }

    /// The bot whose manager is read next, or `None` when the walk is over.
    pub fn at(&self) -> Option<&EntityId> {
        self.at.as_ref()
    }

    /// Take the manager just read for [`at`](Self::at): the value of its
    /// `reports_to`, if it has one.
    pub fn step(&mut self, held: Option<&str>) {
        self.at = held
            .and_then(manager_in)
            .filter(|next| !self.seen.contains(next))
            .filter(|_| self.seen.len() <= MAX_CHAIN);
        if let Some(next) = &self.at {
            self.seen.push(next.clone());
        }
    }

    /// The bots above the start, nearest first.
    pub fn above(self) -> Vec<EntityId> {
        self.seen.into_iter().skip(1).collect()
    }
}

/// **The manager a `reports_to` value names**, when it names one.
pub fn manager_in(value: &str) -> Option<EntityId> {
    let named = EntityId(value.trim().to_string());
    validate_subject(&named).is_ok().then_some(named)
}

/// **Whether a write touches a key whose relation needs the chart read**, and
/// the manager it names, if it names one. `Some` means the caller has to build
/// a [`Lineage`] before asking; `None` means none of the keys here need one.
pub fn chart_wanted(
    subject: &EntityId,
    keys: &[&GuardedKey],
    written: &BTreeMap<String, String>,
) -> Option<Option<EntityId>> {
    keys.iter()
        .any(|rule| {
            matches!(
                rule.may,
                MayWrite::Ancestor
                    | MayWrite::Superior
                    | MayWrite::HeadOnceHeld { .. }
                    | MayWrite::WritersSuperior
                    | MayWrite::RequestSpec
            )
        })
        .then(|| {
            // **A request has no manager of its own, so the bot it names is its
            // target and nothing else**: a `reports_to` beside it would pick the
            // chain that judges the target.
            let named = match bot_request::is_request(subject) {
                true => written.get(bot_request::TARGET_BOT),
                false => written
                    .get(REPORTS_TO)
                    .or_else(|| written.get(bot_request::TARGET_BOT)),
            };
            named.and_then(|value| manager_in(value))
        })
}

/// **The guarded keys a fold holds now**: a key with a value that is not blank.
/// The one reading every store's [`Lineage::holds`] comes from, so they cannot
/// come to disagree about what "held" means.
pub fn held_guarded_keys(fold: &BTreeMap<String, String>) -> std::collections::BTreeSet<String> {
    GUARDED_KEYS
        .iter()
        .filter(|rule| fold.get(rule.key).is_some_and(|v| !v.trim().is_empty()))
        .map(|rule| rule.key.to_string())
        .collect()
}

/// **Whether the bots that head the chart must be read** for a subject that
/// holds `holds`: some key it holds is one only the head may change.
pub fn heads_wanted(holds: &std::collections::BTreeSet<String>) -> bool {
    GUARDED_KEYS
        .iter()
        .any(|rule| matches!(rule.may, MayWrite::HeadOnceHeld { .. }) && holds.contains(rule.key))
}

/// **Whether a write naming `fields` needs the chart read first.**
pub fn needs_the_chart(
    subject: &EntityId,
    fields: &BTreeMap<String, String>,
) -> Option<Option<EntityId>> {
    chart_wanted(subject, &guarded_keys_in(fields), fields)
}

/// **Whether a change to the fold needs the chart read first**: some key whose
/// relation needs it is a key the change touches. The manager named is the one
/// the fold will hold afterwards.
pub fn chart_wanted_by_change(
    subject: &EntityId,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> Option<Option<EntityId>> {
    let touched: Vec<&GuardedKey> = GUARDED_KEYS
        .iter()
        .filter(|rule| before.get(rule.key) != after.get(rule.key))
        .collect();
    chart_wanted(subject, &touched, after)
}

/// **The things folded into `survivor`, directly or through other folds.** Their
/// rows stay and forward, and their names are carried onto the survivor, so they
/// are the survivor's own earlier selves. A screen of a rename against other
/// things leaves them out, or the survivor would be a near miss of itself.
/// A forwarding row that loops is the walk's [`claim_walk::MergeLoop`], by the
/// one walk in [`claim_walk`].
pub fn folded_into(
    survivor: &EntityId,
    index: &[Entity],
) -> Result<Vec<EntityId>, claim_walk::MergeLoop> {
    claim_walk::folded_into_walk(survivor.clone(), |at| {
        index
            .iter()
            .filter(|row| row.merged_into.as_ref() == Some(at))
            .map(|row| row.id.clone())
            .collect()
    })
}

/// **The keys a fold is served with the handle they name**: the manager a bot
/// reports to, and who the operator is. Each holds the permanent id of an entity,
/// and a licence is judged on handles, so two folds are only comparable once both
/// are served. Without it a resend of the value a key holds reads as a change,
/// because the stored fold names an id and the patch names the handle.
pub const SERVED_KEYS: [&str; 3] = [REPORTS_TO, OPERATOR, bot_request::TARGET_BOT];

/// **The id a stored field value names**, with the mention mark taken off. A
/// store keeps the permanent id of the entity a field names, bare under a key
/// declared a reference and behind [`mention::MARK`] under any other, and the
/// lookup that turns it into a handle is asked about the id alone.
fn stored_id(stored: &str) -> EntityId {
    let stored = stored.trim();
    EntityId(
        stored
            .strip_prefix(mention::MARK)
            .unwrap_or(stored)
            .to_string(),
    )
}

/// **The id a served key stores**, with the mention mark taken off, for each of
/// [`SERVED_KEYS`] a fold holds.
pub fn stored_served_ids(fold: &BTreeMap<String, String>) -> Vec<EntityId> {
    SERVED_KEYS
        .iter()
        .filter_map(|key| fold.get(*key))
        .map(|stored| stored_id(stored))
        .collect()
}

/// **A fold served with its manager and its operator as the handles they answer
/// to today.** A store keeps the permanent id of the entity a field names, and
/// the chart is judged in handles, so every fold handed to a chart question passes
/// through here first, in every store. The lookup is the store's own, since only
/// it holds the table of ids; `handle_of` is asked once for each of
/// [`SERVED_KEYS`] the fold holds, with [`stored_served_ids`]. A fold that holds
/// none comes back as it was. An id that nothing wears is the lookup's to keep as
/// written.
pub fn with_manager_served(
    fold: &BTreeMap<String, String>,
    mut handle_of: impl FnMut(&EntityId) -> EntityId,
) -> BTreeMap<String, String> {
    let mut served = fold.clone();
    for key in SERVED_KEYS {
        if let Some(stored) = fold.get(key) {
            served.insert(key.to_string(), handle_of(&stored_id(stored)).to_string());
        }
    }
    served
}

/// **Why a chart write is refused.**
enum Why {
    /// The caller is not licensed.
    NotLicensed,
    /// The write would put `subject` under one of its own reports.
    Cycle(String),
}

/// **Whether the bots that write into a thing license `caller`**: not one of them,
/// and, when there are any, above one of them on the chart.
fn writers_license(lineage: &Lineage, caller: &EntityId) -> bool {
    !lineage.writers.contains(caller)
        && (lineage.writers.is_empty() || lineage.above_writers.contains(caller))
}

/// **Whether `caller` may write a key declared as `may` about `subject`.**
fn licensed(
    may: MayWrite,
    key: &str,
    subject: &EntityId,
    caller: &EntityId,
    lineage: Managers,
) -> Result<(), Why> {
    let yes = match may {
        MayWrite::Subject => caller == subject,
        MayWrite::DifferentIdentity => caller != subject,
        // **Fails closed on a thread**, like the chart relations. Elsewhere the
        // key is a different identity's, except a record ceiling, which also
        // binds the bots that wrote the records of the thing when the caller
        // read them into the lineage (see `Jojobot::refuses_a_filler_widening`).
        MayWrite::WritersSuperior
            if subject.kind() != Some(EntityKind::THREAD) && key != capacity::RECORD_CAPACITY =>
        {
            caller != subject
        }
        // **The assistant is exempt from the writers' rule on a record ceiling**,
        // a thread's thought writers included, and from nothing else: a thing
        // still does not set its own ceiling.
        MayWrite::WritersSuperior if subject.kind() != Some(EntityKind::THREAD) => {
            caller != subject
                && (exempt_from_the_writers(key) == Some(caller.as_str())
                    || lineage.is_none_or(|l| writers_license(l, caller)))
        }
        MayWrite::WritersSuperior => lineage.is_some_and(|l| {
            writers_license(l, caller) || exempt_from_the_writers(key) == Some(caller.as_str())
        }),
        MayWrite::Ancestor => lineage.is_some_and(|l| l.above.contains(caller)),
        // **Fails closed**: a write that forgot to read the lineage is one
        // nobody may make, as for the other chart relations. A record the key
        // is not guarded on is nobody's business, with or without a lineage.
        MayWrite::HeadOnceHeld { on } => {
            subject.as_str() != on
                || lineage.is_some_and(|l| !l.holds.contains(key) || l.heads.contains(caller))
        }
        MayWrite::RequestSpec => bot_request::spec_licensed(key, subject, caller, lineage),
        MayWrite::RequestStatus | MayWrite::RequestGeneration => !bot_request::is_request(subject),
        MayWrite::Superior => {
            let Some(l) = lineage else {
                return Err(Why::NotLicensed);
            };
            // **Nobody puts a thing under its own report, whoever asks.** The
            // manager named may not be the thing, nor sit below it.
            if let Some(named) = &l.named
                && (named == subject || l.above_named.contains(subject))
            {
                return Err(Why::Cycle(named.to_string()));
            }
            match (l.above.is_empty(), &l.named) {
                // A thing with a manager: only the bots above it change that.
                (false, _) => l.above.contains(caller),
                // A head places itself. Only the operator's assistant adopts
                // an unmanaged leaf: adoption also grants its mailbox.
                (true, Some(named)) => {
                    if l.has_reports {
                        caller == subject
                    } else if l.creating {
                        caller == named || l.above_named.contains(caller)
                    } else {
                        is_the_assistant(caller)
                    }
                }
                // Nothing to change: no manager, and none named.
                (true, None) => false,
            }
        }
    };
    yes.then_some(()).ok_or(Why::NotLicensed)
}

/// **The bots that may make a write**, for a refusal to name (rule 261).
fn who_may_write(may: MayWrite, key: &str, subject: &EntityId, lineage: Managers) -> Vec<String> {
    let names = |bots: &[EntityId]| bots.iter().map(ToString::to_string).collect::<Vec<_>>();
    match (may, lineage) {
        (MayWrite::Ancestor, Some(l)) => names(&l.above),
        (MayWrite::HeadOnceHeld { .. }, Some(l)) => names(&l.heads),
        (MayWrite::WritersSuperior, Some(l)) => l
            .above_writers
            .iter()
            .filter(|bot| !l.writers.contains(bot))
            .map(ToString::to_string)
            // **The exempt bot is named unless it is the thing itself**: a thing
            // does not set its own ceiling, so naming it would name a bot the
            // licence refuses.
            .chain(
                exempt_from_the_writers(key)
                    .filter(|bot| *bot != subject.as_str())
                    .filter(|bot| !l.above_writers.iter().any(|above| above.as_str() == *bot))
                    .map(str::to_string),
            )
            .collect(),
        (MayWrite::RequestSpec, Some(l)) => bot_request::who_may_spec(key, l),
        (MayWrite::Superior, Some(l)) if !l.above.is_empty() => names(&l.above),
        // The head of a chart places itself, so it is the one the refusal names.
        (MayWrite::Superior, Some(l)) if l.has_reports && l.named.is_some() => {
            vec![subject.to_string()]
        }
        (MayWrite::Superior, Some(l)) if l.creating => l
            .named
            .iter()
            .chain(&l.above_named)
            .map(ToString::to_string)
            .collect(),
        (MayWrite::Superior, Some(l)) if l.named.is_some() => vec![ASSISTANT.to_string()],
        _ => Vec::new(),
    }
}

/// **The relation a refusal is worded for.** A key licensed to the writers'
/// superiors reads as a different identity's on anything but a thread, which is
/// how it is judged there. A record ceiling reads as the writers' when the
/// lineage names the bots that wrote the records of the thing.
fn worded_for(may: MayWrite, subject: &str, key: &str, lineage: Managers) -> MayWrite {
    let judged_by_writers = subject.starts_with("thread:")
        || (key == capacity::RECORD_CAPACITY && lineage.is_some_and(|l| !l.writers.is_empty()));
    match may {
        MayWrite::WritersSuperior if !judged_by_writers => MayWrite::DifferentIdentity,
        other => other,
    }
}

/// **Who may write, in words**, for a refusal to name them. The bots are
/// named, and the operator never is: the assistant holds the head of the chart,
/// above every bot that has a chain.
fn who_may(may: MayWrite, subject: &str, allowed: &[String]) -> String {
    let bots = || allowed.join(", ");
    match may {
        MayWrite::Subject => format!("only '{subject}' itself may write it"),
        MayWrite::DifferentIdentity => {
            "only a different identity may raise or lower it".to_string()
        }
        MayWrite::HeadOnceHeld { .. } if allowed.is_empty() => format!(
            "it is already set on '{subject}', and only the bot that heads the chart may change \
             or remove it. No bot heads the chart yet: place a bot at the top of it, a bot with \
             reports and nothing above it, and that bot can make the change"
        ),
        MayWrite::HeadOnceHeld { .. } => format!(
            "it is already set on '{subject}', and only the bot that heads the chart may change \
             or remove it: {}",
            bots()
        ),
        MayWrite::WritersSuperior if allowed.is_empty() => format!(
            "no bot is recorded above the bots that write into '{subject}', and none of them \
             may write it: place one of them under a manager, and that manager can"
        ),
        MayWrite::WritersSuperior if allowed.iter().any(|bot| bot == ASSISTANT) => format!(
            "none of the bots that write into '{subject}' may write it, only a bot above one of \
             them or the assistant, which holds the head of the chart: {}",
            bots()
        ),
        MayWrite::WritersSuperior => format!(
            "none of the bots that write into '{subject}' may write it, only a bot above one of \
             them: {}",
            bots()
        ),
        MayWrite::RequestSpec if allowed.is_empty() => format!(
            "no bot is recorded above the target of '{subject}' to write it, or the request \
             already holds its target_bot, which is fixed once set"
        ),
        MayWrite::RequestSpec => format!(
            "only a bot above the target of '{subject}' may write it: {}",
            bots()
        ),
        MayWrite::RequestStatus => format!(
            "no bot writes it: only the app named in the bound_app of '{subject}' does, through \
             its own grant"
        ),
        MayWrite::RequestGeneration => format!(
            "no one writes it: jojobot works it out from each write of the spec of '{subject}'"
        ),
        MayWrite::Ancestor | MayWrite::Superior if allowed.is_empty() => {
            format!("no bot is recorded above '{subject}' to write it")
        }
        MayWrite::Ancestor => format!("only a bot above '{subject}' may write it: {}", bots()),
        MayWrite::Superior => format!(
            "only the bots that may place '{subject}' in the chart may write it: {}",
            bots()
        ),
    }
}

/// The text of [`MemoryError::KeyNotYours`]. The different-identity relation
/// keeps the words the four ceilings have always had.
fn key_not_yours(subject: &str, key: &str, may: MayWrite, allowed: &[String]) -> String {
    match may {
        MayWrite::DifferentIdentity => format!(
            "'{subject}' cannot set its own {key}: only a different identity may raise or lower it"
        ),
        _ => format!(
            "'{subject}' cannot write {key}: {}",
            who_may(may, subject, allowed)
        ),
    }
}

/// The text of [`MemoryError::MergeCarriesGuardedKeys`].
fn merge_carries(
    duplicate: &str,
    survivor: &str,
    keys: &str,
    may: MayWrite,
    allowed: &[String],
) -> String {
    match may {
        MayWrite::DifferentIdentity => format!(
            "merging '{duplicate}' into '{survivor}', the caller's own bot, would carry {keys} \
             onto it: only a different identity may set it"
        ),
        _ => format!(
            "merging '{duplicate}' into '{survivor}' would carry {keys} onto it, and {}",
            who_may(may, survivor, allowed)
        ),
    }
}

/// **The refusal for a key `caller` may not write about `subject`.**
fn refusal(why: Why, rule: &GuardedKey, subject: &EntityId, lineage: Managers) -> MemoryError {
    match why {
        Why::Cycle(manager) => MemoryError::ChartCycle {
            subject: subject.to_string(),
            manager,
        },
        Why::NotLicensed => MemoryError::KeyNotYours {
            subject: subject.to_string(),
            key: rule.key.to_string(),
            may: worded_for(rule.may, subject.as_str(), rule.key, lineage),
            allowed: who_may_write(rule.may, rule.key, subject, lineage),
        },
    }
}

/// **Whether a write's own fields name a guarded key.** The cheap question a
/// caller asks before it spends a read on resolving who the write is about.
pub fn names_a_guarded_key(fields: &BTreeMap<String, String>) -> bool {
    !guarded_keys_in(fields).is_empty()
}

/// **Whether a bag of fields names a key that binds a ceiling or the chart**,
/// which is every guarded key but the rows that guard a bot request. A thought
/// that is no request and holds a request's word (`model`, `machine`) is no
/// setting of either.
pub fn names_a_ceiling_key(fields: &BTreeMap<String, String>) -> bool {
    ceiling_keys().any(|rule| fields.contains_key(rule.key))
}

/// **The guarded keys a bag of fields names**, in the table's order.
pub fn guarded_keys_in(fields: &BTreeMap<String, String>) -> Vec<&'static GuardedKey> {
    GUARDED_KEYS
        .iter()
        .filter(|rule| fields.contains_key(rule.key))
        .collect()
}

/// **A key may only be written by whom it declares.**
///
/// `subject` is who the write is about; `caller` is who is making it. A write
/// naming a guarded key in its own fields, from a caller its declaration does
/// not license, is refused — never a kind question, because the field is
/// freeform on every subject already and the only fact that matters is who is
/// setting it.
///
/// `None` is not "allowed" so much as "not this write's business": a write
/// naming no guarded key, or one its declaration licenses, has nothing here to
/// refuse.
pub fn refuses_unlicensed_write(
    subject: &EntityId,
    caller: &EntityId,
    fields: &BTreeMap<String, String>,
    lineage: Managers,
) -> Option<MemoryError> {
    refuses_unlicensed_write_by(&GUARDED_KEYS, subject, caller, fields, lineage)
}

/// [`refuses_unlicensed_write`] against a table of the caller's choosing, so a
/// case can hold every relation without the build declaring a key for each.
pub fn refuses_unlicensed_write_by(
    table: &[GuardedKey],
    subject: &EntityId,
    caller: &EntityId,
    fields: &BTreeMap<String, String>,
    lineage: Managers,
) -> Option<MemoryError> {
    table
        .iter()
        .filter(|rule| fields.contains_key(rule.key))
        .find_map(|rule| {
            licensed(rule.may, rule.key, subject, caller, lineage)
                .err()
                .map(|why| refusal(why, rule, subject, lineage))
        })
}

/// **The edit-and-retraction twin of [`refuses_unlicensed_write`].**
///
/// A fresh capture either names a guarded key in its own fields or it does not,
/// so reading the raw write is enough to judge it. An edit or a retraction is
/// different: what binds is the FOLD — the newest write of the key among active
/// records — and a write can change that without ever spelling the key in what
/// it sends. Clearing the key, writing it with surrounding whitespace the fold
/// trims away, or moving the record that carried the newest write out of the
/// fold (archiving it, retracting it) all change the fold identically to a
/// write that named the key outright, and a guard reading only the raw write
/// cannot tell any of them apart from an edit that never touched the key.
///
/// So this reads the fold on both sides of the write instead: `before` is what
/// `subject` folds to now, `after` is what it would fold to once this write
/// lands — [`stood_after`] for an edit, the same shape built by hand for a
/// retraction, since a retraction carries no [`FactPatch`] of its own. A write
/// that leaves the two answers equal is not this guard's business, whatever it
/// changed to get there.
pub fn refuses_unlicensed_change(
    subject: &EntityId,
    caller: &EntityId,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    lineage: Managers,
) -> Option<MemoryError> {
    refuses_unlicensed_change_by(&GUARDED_KEYS, subject, caller, before, after, lineage)
}

/// [`refuses_unlicensed_change`] against a table of the caller's choosing.
pub fn refuses_unlicensed_change_by(
    table: &[GuardedKey],
    subject: &EntityId,
    caller: &EntityId,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    lineage: Managers,
) -> Option<MemoryError> {
    table
        .iter()
        // **The generation moves with every change of a request's spec**, written
        // by jojobot in the same edit, so the fold changing is not a caller's
        // write of it. A caller's own copy is refused by the verb before the edit.
        .filter(|rule| rule.may != MayWrite::RequestGeneration)
        .filter(|rule| before.get(rule.key) != after.get(rule.key))
        .find_map(|rule| {
            licensed(rule.may, rule.key, subject, caller, lineage)
                .err()
                .map(|why| refusal(why, rule, subject, lineage))
        })
}

/// **A merge cannot carry a guarded key onto a thing the caller may not write
/// it on.**
///
/// A merge folds everything the duplicate holds onto the survivor, so merging a
/// thing that carries a guarded key into a survivor the caller is not licensed
/// to write it on sets that key through a door [`refuses_unlicensed_write`]
/// does not watch. `survivor` and `duplicate` are both handles as they answer
/// now, and `carried` is what the duplicate holds, read in the same act as the
/// merge: a read taken before it leaves a gap a second session of the same bot
/// can write a key into.
///
/// `None` is not "allowed" so much as "not this merge's business": a duplicate
/// carrying no guarded key, or a survivor the caller may write it on, has
/// nothing here to refuse.
pub fn refuses_merge_carrying(
    caller: &EntityId,
    survivor: &EntityId,
    duplicate: &EntityId,
    carried: &BTreeMap<String, String>,
    lineage: Managers,
    duplicate_lineage: Managers,
) -> Option<MemoryError> {
    refuses_merge_carrying_by(
        &GUARDED_KEYS,
        caller,
        survivor,
        duplicate,
        carried,
        lineage,
        duplicate_lineage,
    )
}

/// **A merge cannot fold a bot into one that sits below it in the chart.**
///
/// The fold re-points everything that named the duplicate at the survivor, a
/// bot's manager included. A bot that reports to the duplicate then reports to
/// the survivor, so when the survivor is itself that bot's report, directly or
/// through the chain, the survivor becomes its own manager. No key the duplicate
/// carries says so, which is why [`refuses_merge_carrying`] cannot see it: the
/// loop is made by the forwarding alone. `above_survivor` is the chain above the
/// survivor, read in the same act as the merge, and the merge is refused with
/// the cycle refusal when the duplicate is on it. `None` is not "allowed" so much
/// as "not this check's business": a duplicate on nobody's chain above the
/// survivor makes no loop.
pub fn refuses_merge_below_the_duplicate(
    survivor: &EntityId,
    duplicate: &EntityId,
    above_survivor: &[EntityId],
) -> Option<MemoryError> {
    above_survivor
        .contains(duplicate)
        .then(|| MemoryError::ChartCycle {
            subject: survivor.to_string(),
            manager: duplicate.to_string(),
        })
}

/// [`refuses_merge_carrying`] against a table of the caller's choosing.
pub fn refuses_merge_carrying_by(
    table: &[GuardedKey],
    caller: &EntityId,
    survivor: &EntityId,
    duplicate: &EntityId,
    carried: &BTreeMap<String, String>,
    lineage: Managers,
    duplicate_lineage: Managers,
) -> Option<MemoryError> {
    if duplicate == survivor {
        return None;
    }
    // **A request's own keys are judged on the request**, whatever the
    // survivor is: a survivor that is no request licenses them for anyone,
    // so a spec would land on it unjudged. The generation and the status
    // are nobody's, which refuses the fold of a request for every caller.
    // The refusal names the same thing and chart that judged the key.
    let judged_on = |rule: &GuardedKey| {
        let on_the_request = bot_request::is_request(duplicate)
            && matches!(
                rule.may,
                MayWrite::RequestSpec | MayWrite::RequestStatus | MayWrite::RequestGeneration
            );
        match on_the_request {
            true => (duplicate, duplicate_lineage),
            false => (survivor, lineage),
        }
    };
    let mut barred: Vec<&GuardedKey> = Vec::new();
    for rule in table.iter().filter(|rule| carried.contains_key(rule.key)) {
        let (judged, chart) = judged_on(rule);
        match licensed(rule.may, rule.key, judged, caller, chart) {
            Ok(()) => {}
            // A merge that would invert the chart is the chart's own refusal.
            Err(why @ Why::Cycle(_)) => return Some(refusal(why, rule, survivor, lineage)),
            Err(Why::NotLicensed) => barred.push(rule),
        }
    }
    let first = barred.first()?;
    let (judged, chart) = judged_on(first);
    // **The route of taking the keys off the duplicate is named only when it
    // opens**: the clear meets the same licence, asked of the duplicate.
    let clear_opens = barred
        .iter()
        .all(|rule| licensed(rule.may, rule.key, duplicate, caller, duplicate_lineage).is_ok());
    Some(MemoryError::MergeCarriesGuardedKeys {
        duplicate: duplicate.to_string(),
        survivor: survivor.to_string(),
        keys: barred
            .iter()
            .map(|rule| rule.key)
            .collect::<Vec<_>>()
            .join(", ")
            .into(),
        may: worded_for(first.may, judged.as_str(), first.key, chart),
        allowed: who_may_write(first.may, first.key, judged, chart),
        clear_opens,
        judged_on_duplicate: judged == duplicate,
    })
}

/// **Whether a thought that joins a room, or comes back into it, has no slot to
/// take.**
///
/// `count` is the room as it stands, from [`count_room`]: every OTHER active
/// connection-edged fact the subject carries, with the quiet ones outside the
/// count and counted in `aged_out`. The edited record is not in it, so a refusal
/// lists only thoughts a caller could archive to make way, and `live` is what the
/// room holds now, exactly as a capture's refusal reports it.
///
/// An edit has no drop and no borrow: an edit that finds the room full is
/// refused outright, and the way forward is archiving a live thought or
/// writing the thought through [`capture`](crate::memory::Memory::capture),
/// which can name a drop.
pub fn refuses_room_overflow(home: &EntityId, count: RoomCount) -> Option<MemoryError> {
    if count.full() {
        Some(MemoryError::RoomFull {
            subject: home.to_string(),
            live: count.live.len(),
            capacity: count.capacity,
            aged_out: count.aged_out.len(),
            room: count.live,
        })
    } else {
        None
    }
}

/// **Whether a thought's content and details together leave it over its own
/// container's body cap.** `details` is the thought's details as they are stored
/// (see [`normalize_details`]): a thought is a pointer, and details that were
/// left out of the count would be the way to fit a whole state under a short
/// line. An ordinary claim's details are never counted, because the caller asks
/// this only of a thought. `cap` is what the container wrote as [`THOUGHT_BODY_CAP`], and it
/// binds wherever it is set. With none, [`DEFAULT_THOUGHT_BODY_CAP`] binds
/// only a container that carries a [`THOUGHT_CAPACITY`] — `capacity` is that
/// value as the container folds to — and a container with neither is not
/// capped at all. Only asked of a write that leaves `home` carrying an
/// active, connection-edged claim on itself: an ordinary claim is never
/// capped (`pm/feature-briefs/carried-state.md`), so the caller decides
/// whether this write makes or keeps a thought before it asks.
pub fn refuses_thought_over_cap(
    home: &EntityId,
    content: &str,
    details: Option<&str>,
    cap: Option<usize>,
    capacity: Option<usize>,
) -> Option<MemoryError> {
    let cap = cap.or_else(|| capacity.map(|_| DEFAULT_THOUGHT_BODY_CAP))?;
    let len = content.chars().count() + details.map_or(0, |details| details.chars().count());
    if len > cap {
        Some(MemoryError::ThoughtTooLong {
            subject: home.to_string(),
            len,
            cap,
        })
    } else {
        None
    }
}

/// **Whether a merge would leave the survivor holding thoughts its room
/// cannot take.**
///
/// A merge moves the duplicate's claims onto the survivor, so each active
/// connection-edged one becomes a thought of the survivor's: the same claim
/// `capture` would have weighed against the room and the body cap, arriving
/// by a door that weighed nothing. `incoming` is every claim the duplicate
/// holds and `room` is the survivor's room as it stands now. A merge that
/// brings no thought has nothing for either check to say.
///
/// The body cap is read first, as `capture` reads it, and names the thought
/// that is over by its address on the duplicate. The room is full when what
/// it holds and what arrives together pass the capacity. A merge has no drop
/// and no borrow, and it does not age any thought out of the count: the way
/// forward is archiving thoughts, or shortening the one that is over.
pub fn refuses_merge_into_room(
    survivor: &EntityId,
    incoming: &[Fact],
    room: Vec<Fact>,
    capacity: Option<usize>,
    cap: Option<usize>,
) -> Option<MemoryError> {
    let arriving = thought_room(incoming);
    for thought in &arriving {
        if let Some(MemoryError::ThoughtTooLong { len, cap, .. }) = refuses_thought_over_cap(
            survivor,
            &thought.content,
            thought.details.as_deref(),
            cap,
            capacity,
        ) {
            return Some(MemoryError::MergeThoughtTooLong {
                subject: survivor.to_string(),
                thought: thought.address().to_string(),
                len,
                cap,
            });
        }
    }
    let capacity = capacity?;
    if arriving.is_empty() || room.len() + arriving.len() <= capacity {
        return None;
    }
    Some(MemoryError::MergeOverfillsRoom {
        subject: survivor.to_string(),
        live: room.len(),
        capacity,
        incoming: arriving.len(),
        room,
    })
}

/// **A role's holder and claim moment are the claim's to write, never an
/// ordinary capture or edit's.**
///
/// Checked against a set of field KEYS rather than a `NewFact`/`FactPatch`,
/// so the same call covers a write naming them (`fields`) and a write
/// dropping them (`clear_fields`) alike — the two halves of the same
/// mistake, and the reason a ceiling's own guard (`refuses_unlicensed_write`)
/// only ever checked the first is what makes a bot able to clear its own
/// capacity by patch.
///
/// On a role object, the keys `holder` and `claimed_at` are the role's own; the
/// role is named by the object's handle. The same keys on anything else are
/// ordinary, and so are the `role/<role>/...` keys an older build kept on a bot:
/// no start leaves one, and nothing reads one as a lease. The agent key and a
/// watcher's marks on a role object are plain keys and are not caught.
///
/// The claim path (`orientation::orient::decide_role_claim`) and the
/// renewal path write these fields directly through the `Memory` trait,
/// never through this call — it guards the ordinary, caller-facing surface
/// only, the same split `refuses_unlicensed_write` already draws between a
/// verb's own guard and what the trait itself allows.
pub fn refuses_role_fields<'a>(
    subject: &EntityId,
    keys: impl IntoIterator<Item = &'a String>,
) -> Option<MemoryError> {
    let role = role_named_by(subject)?;
    keys.into_iter()
        .find(|key| *key == crate::session::ROLE_HOLDER || *key == crate::session::ROLE_CLAIMED_AT)
        .map(|key| MemoryError::RoleFieldGuarded {
            role,
            key: key.clone(),
        })
}

/// **A bot's own live thoughts, out of everything captured about it.**
///
/// A thought is an ordinary claim on a bot's own handle drawing a
/// `connection` edge at its pointer, **written by that bot** — no new field, no
/// declared type; the edge carve already established this needs no new shape.
/// A claim another bot wrote is an ordinary claim and takes no seat
/// ([`Fact::written_by_another`]). The room is the ACTIVE ones: an archived
/// thought stops occupying a slot the moment it is archived, so the count a
/// write checks itself against is always the room as it stands, never as it
/// once did.
pub fn thought_room(captured: &[Fact]) -> Vec<Fact> {
    captured
        .iter()
        .filter(|f| f.status == FactStatus::Active)
        .filter(|f| is_thought(f))
        .cloned()
        .collect()
}

/// **Whether a claim, active or not, is a thought**: it draws a `connection`
/// edge and no other bot is known to have written it. The one test (rule 498)
/// behind [`thought_room`], a write's own check and an edit's.
pub fn is_thought(fact: &Fact) -> bool {
    authorship::is_thought_of(fact.edge.as_ref(), fact.written_by_another)
}

/// **Which claims on a bot are rules currently binding it** — active and drawing
/// no `connection` edge ([`authorship::is_connection`]), so another bot's
/// connection claim is neither this bot's rule nor, by [`is_thought`], its thought. The
/// boot and a write that stars a rule both need exactly this filter to decide whether the seats
/// are full; shared here so the two cannot drift apart.
pub fn rules_in_force(recalled: &[Fact]) -> Vec<Fact> {
    recalled
        .iter()
        // Engine bookkeeping shares the bot's records, never its rules.
        .filter(|rule| review::is_rule(rule))
        .cloned()
        .collect()
}

/// **The one route that changes a rule's star.** `starred` describes its
/// claim and never folds onto the bot, so `update_entity`, which writes only a
/// thing's keys, cannot reach it. Every message that tells a caller to star or
/// unstar a rule says this, so the route is spelled once.
pub const STAR_ROUTE: &str = "A star is changed with update_fact on the rule's address and \
    fields {starred: \"true\"} or {starred: \"false\"}; update_entity cannot, because starred \
    stays on its claim.";

/// **How many runs a bot's own thought may go untouched before it ages out
/// of the room a capacity write counts against, when the bot carries no
/// setting of its own.**
///
/// The default is twenty: the PM decided it on 10-04 and the decision stands.
/// A bot's room reads [`THOUGHT_AGES_AFTER_RUNS`] first and falls back to this.
pub const AGES_AFTER_RUNS: usize = 20;

/// **The moment before which a thought counts as aged out**, given a bot's
/// own run-start moments in any order and the number of runs a thought may go
/// untouched ([`ages_after_runs_of`]). `None` when the bot has not yet run
/// that many times — the question is not askable yet, so nothing is ever aged
/// before it is.
///
/// **Counted in runs, never in days** — a worker booting once per task and
/// an assistant booting once a day age at their own pace, and neither reads
/// a clock to do it.
pub fn aging_cutoff(
    run_starts: &[jiff::Timestamp],
    ages_after_runs: usize,
) -> Option<jiff::Timestamp> {
    if ages_after_runs == 0 || run_starts.len() < ages_after_runs {
        return None;
    }
    let mut starts = run_starts.to_vec();
    starts.sort_unstable_by(|a, b| b.cmp(a));
    Some(starts[ages_after_runs - 1])
}

/// **A bot's room, counted once.** What the room holds that counts against its
/// capacity, what has gone quiet and is outside the count, and the capacity they
/// are weighed against. Every reader that says how full a room is (the receipt
/// of a write, the room read, the check that admits a thought) takes the answer
/// from [`count_room`], so no two of them can count it two ways.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomCount {
    pub capacity: usize,
    /// Active, connection-edged and touched within the window.
    pub live: Vec<Fact>,
    /// Active, connection-edged and untouched past the window: still there,
    /// still active, outside the count.
    pub aged_out: Vec<Fact>,
}

impl RoomCount {
    /// **Whether a thought that joins the room, or comes back into it, finds no
    /// slot:** the live count has reached the ceiling. The same count is
    /// [`over`](Self::over) only once it passes it.
    pub fn full(&self) -> bool {
        self.live.len() >= self.capacity
    }

    /// **Whether the room holds more than its ceiling.** A borrow, or a room
    /// seeded that way, leaves it so; the count says it.
    pub fn over(&self) -> bool {
        self.live.len() > self.capacity
    }

    /// **Whether a room read has something to say about the room:** a thought has
    /// gone quiet, or the room is over its ceiling.
    pub fn worth_a_block(&self) -> bool {
        !self.aged_out.is_empty() || self.over()
    }
}

/// **Count a room.** `nominal` is [`thought_room`] of the bot's claims; the
/// others are as [`split_by_age`] takes them.
pub fn count_room(
    nominal: Vec<Fact>,
    touched: &std::collections::HashMap<FactId, jiff::Timestamp>,
    aged_before: Option<jiff::Timestamp>,
    capacity: usize,
) -> RoomCount {
    let split = split_by_age(nominal, touched, aged_before);
    RoomCount {
        capacity,
        live: split.live,
        aged_out: split.aged_out,
    }
}

/// **A bot's own room, split by age.**
///
/// An aged-out thought is neither archived nor written — see
/// [`aging_cutoff`]'s own note on what fires and what does not. It is
/// **named, never silently dropped**: a capacity write must say how many it
/// left out and why, or a bot could never tell "the room is genuinely
/// small" from "the room emptied itself while nobody was told."
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThoughtRoom {
    /// Active, connection-edged, and touched within the window — what a
    /// capacity write counts against.
    pub live: Vec<Fact>,
    /// Active, connection-edged, and untouched past the window — still
    /// there, still active, excluded from the count.
    pub aged_out: Vec<Fact>,
}

/// Split an already-computed [`thought_room`] by age.
///
/// `touched` is each candidate's own last-write moment (`ClaimWrite`'s
/// `written_at`, keyed by the fact's local id) — **never the claim's own
/// `recorded_at`**, which answers a different question. A thought `touched`
/// carries no entry for (a write kept before the substrate recorded one) is
/// never aged: absence is not evidence of age. `aged_before` is
/// [`aging_cutoff`]'s own answer; `None` ages nothing.
pub fn split_by_age(
    room: Vec<Fact>,
    touched: &std::collections::HashMap<FactId, jiff::Timestamp>,
    aged_before: Option<jiff::Timestamp>,
) -> ThoughtRoom {
    let (aged_out, live) = room
        .into_iter()
        .partition(|f| is_quiet(touched.get(&f.id).copied(), aged_before));
    ThoughtRoom { live, aged_out }
}

/// **Whether a thought has gone quiet:** its last write is before the cutoff.
/// A thought with no recorded touch is never quiet, and no cutoff quiets
/// nothing. Every place that weighs a thought against a room asks this.
pub fn is_quiet(touched_at: Option<jiff::Timestamp>, aged_before: Option<jiff::Timestamp>) -> bool {
    matches!((touched_at, aged_before), (Some(at), Some(cutoff)) if at < cutoff)
}

/// **Which bag a write of a key was made under**, stored with the write.
///
/// A record carries two bags: its own fields, and what it sets on its thing. The
/// class is the fact that lasts about a write, and whether the write reaches the
/// thing is a reading of it ([`reaches_the_thing`]). `Legacy` is every write made
/// before the class was kept: it was an own field, and it reached.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
pub enum WriteClass {
    /// Written before the class was kept.
    Legacy,
    /// Written as one of the record's own fields.
    Own,
    /// Written as a setting on the record's thing.
    Sets,
    /// **Written as one of the record's own fields after own fields stopped
    /// reaching their thing.** `Own` is the same key written while they still
    /// did, and keeps reaching: a thing holds what it held before the change.
    Stays,
}

impl WriteClass {
    /// **The spelling the store keeps.** Nothing outside this process declares
    /// it, so one test pins the three tokens by literal.
    pub fn as_token(self) -> &'static str {
        match self {
            WriteClass::Legacy => "legacy",
            WriteClass::Own => "own",
            WriteClass::Sets => "sets",
            WriteClass::Stays => "stays",
        }
    }

    /// The class a stored token names. An unknown token reads as `Legacy`, the
    /// class every write had before one was kept, so a row this build cannot
    /// read still reaches its thing as it always did.
    pub fn from_token(token: &str) -> WriteClass {
        match token {
            "own" => WriteClass::Own,
            "sets" => WriteClass::Sets,
            "stays" => WriteClass::Stays,
            _ => WriteClass::Legacy,
        }
    }
}
// LEGACY_READER(legacy-write-classes): work:q-gate-binary-coverage
/// **Whether a write of this class reaches its thing.** The one reading the fold,
/// the history of a key and the backing of a value all go through, in every store
/// and in the fake. A key written as an own field after own fields stopped
/// reaching ([`WriteClass::Stays`]) stays on its record; every other class
/// reaches, so a row written before that change reads as it always did.
pub fn reaches_the_thing(class: WriteClass) -> bool {
    match class {
        WriteClass::Legacy | WriteClass::Own | WriteClass::Sets => true,
        WriteClass::Stays => false,
    }
}

/// **The class each key of a write is written under**, and the refusal when a
/// key would change bag.
///
/// `held` is the class of each key the record holds NOW: a key whose newest write
/// took it off is not held. A key named under `fields` keeps the class it is held
/// under (a legacy key stays legacy, so correcting an old claim still corrects the
/// thing) and is a new own field when new: [`WriteClass::Stays`] once own fields
/// have stopped reaching their thing (`own_fields_stay`), [`WriteClass::Own`]
/// before. A key named in `sets` is `Sets` when new, when already `Sets`, and when
/// it was an own field: that one MOVES to the setting bag in the same write.
/// A setting named as an own field is [`MemoryError::KeyInOtherBag`], which names
/// the route. A clear keeps
/// the class of the key it clears, so `clear_fields` takes a key off whichever
/// bag holds it.
///
/// **A key jojobot computed is in `derived`, and it reaches its thing.** The
/// check-in schedule, a due day and a role's lease are jojobot's own arithmetic
/// on the thing, not a caller's words on a record. Such a key is `Sets`, except
/// where the record already holds it as a key that reaches (`Legacy` or `Own`),
/// which it keeps, so a patch to an old record never meets the refusal.
///
/// **A describing key cannot be set on a thing**: a label on one record is never a
/// property of the thing, so naming one in `sets` is refused by name.
pub fn classes_for_write(
    held: &BTreeMap<String, WriteClass>,
    written: &BTreeMap<String, String>,
    sets: &std::collections::BTreeSet<String>,
    derived: &std::collections::BTreeSet<String>,
    cleared: &[String],
    declared: &[types::DeclaredType],
    own_fields_stay: bool,
) -> Result<BTreeMap<String, WriteClass>, MemoryError> {
    let mut classes = BTreeMap::new();
    for key in sets {
        let key = key.trim();
        if !written.keys().any(|k| k.trim() == key) {
            return Err(MemoryError::InvalidFact(format!(
                "'{key}' is named as a setting but carries no value: a setting is a key with a \
                 value, and a key is taken off with clear_fields"
            )));
        }
        if types::fold_of(key, declared) == types::Fold::Describes {
            return Err(MemoryError::InvalidFact(format!(
                "'{key}' describes the record that carries it and is never a property of its \
                 thing, so it cannot be set on the thing. Write it as one of the record's own \
                 fields"
            )));
        }
    }
    let new_own_field = if own_fields_stay {
        WriteClass::Stays
    } else {
        WriteClass::Own
    };
    for key in written.keys() {
        let key = key.trim();
        let names_as_setting = sets.iter().any(|s| s.trim() == key);
        let computed = derived.iter().any(|d| d.trim() == key);
        let class = match (held.get(key), names_as_setting) {
            _ if computed => match held.get(key) {
                Some(kept @ (WriteClass::Legacy | WriteClass::Own)) => *kept,
                _ => WriteClass::Sets,
            },
            (None, true) | (Some(WriteClass::Sets), true) => WriteClass::Sets,
            (None, false) => new_own_field,
            (Some(WriteClass::Legacy), false) => WriteClass::Legacy,
            (Some(WriteClass::Own), false) => WriteClass::Own,
            (Some(WriteClass::Stays), false) => WriteClass::Stays,
            // A key jojobot computes is the thing's own state, so a caller's edit of it
            // on the record that holds it goes on reaching the thing.
            (Some(WriteClass::Sets), false) if crate::attention::COMPUTED_KEYS.contains(&key) => {
                WriteClass::Sets
            }
            (Some(WriteClass::Sets), false) => {
                return Err(MemoryError::KeyInOtherBag {
                    key: key.to_string(),
                    held: "a setting on the thing",
                    named: "one of the record's own fields",
                });
            }
            // **An own field named as a setting MOVES to the setting bag in this
            // write.** It is the same key on the same record with the value the
            // caller sent, and from this write the thing holds it. The other way
            // is still two calls (a clear, then a write), because a setting made
            // an own field would take a key off the thing without anybody saying
            // so.
            (Some(WriteClass::Legacy | WriteClass::Own | WriteClass::Stays), true) => {
                WriteClass::Sets
            }
        };
        classes.insert(key.to_string(), class);
    }
    for key in cleared {
        let key = key.trim();
        if let Some(class) = held.get(key) {
            classes.entry(key.to_string()).or_insert(*class);
        }
    }
    Ok(classes)
}

/// **The writes an edit makes on a record's keys**, in the order
/// [`apply_fact_patch`] applies them: a cleared key carries no value, and a set
/// key carries what it puts there.
///
/// It exists so that what the substrate records and what the record reads back
/// are derived from one place. The keys are trimmed here because the patch
/// trims them there, and a substrate holding `" cost"` under a record reading
/// back `cost` is a history nobody can ask for.
///
/// A patch that names no key makes no write. An edit to a claim's content is not
/// a write of a key, and a history that gained an entry every time a sentence
/// was fixed would count sentences.
///
/// **A clear is scoped to the record it addresses**, which is why `carried` —
/// the addressed record's own fields as they read now — is here. Naming a key
/// that record does not carry is a no-op, exactly as [`FactPatch::clear_fields`]
/// says: the patch describes the record, and the record already does not carry
/// it. Writing the clear anyway would take the key off the THING, because a
/// clear is the newest write of its key — a loss no surface the caller sees
/// would report, since the receipt is the addressed record's projection and the
/// record that really holds the key still reads it back.
pub fn writes_of(
    patch: &FactPatch,
    carried: &BTreeMap<String, String>,
) -> Vec<(String, Option<String>)> {
    patch
        .clear_fields
        .iter()
        .map(|key| key.trim().to_string())
        .filter(|key| carried.contains_key(key))
        .map(|key| (key, None))
        .chain(
            patch
                .fields
                .iter()
                .map(|(key, value)| (key.trim().to_string(), Some(value.clone()))),
        )
        .collect()
}

/// **The thing's fields as they will stand once this edit lands** — what
/// [`guard_fit`] weighs the write against.
///
/// Built over the substrate rather than over the records, because that is the
/// only place the answer is: the patch's own writes take the newest ordinals of
/// their keys, so a set replaces the thing's value whichever record held it —
/// and a clear of a key the addressed record carries takes it off the thing when
/// the record is the one holding it, and withdraws only the record's own write
/// when another record holds it. A clear the record does not need writes
/// nothing, so it costs the thing nothing ([`writes_of`]).
///
/// **A status is a write's standing, so an edit that moves the record past
/// re-weighs every key it wrote.** Only writes carried by an active record
/// fold, and the key falls back to the newest write that still counts — which
/// is why this restates the standing of this record's writes rather than only
/// laying the new ones on top.
///
/// `edited` is the record as the patch leaves it: its id says which writes are
/// its, and its status is the standing its writes — old and new — will have.
/// `carried` is that same record as it reads BEFORE the patch, which is what
/// decides whether each clear is a write at all.
pub fn stood_after(
    writes: &[KeyWrite],
    edited: &Fact,
    patch: &FactPatch,
    carried: &BTreeMap<String, String>,
    declared: &[types::DeclaredType],
) -> BTreeMap<String, String> {
    let mut next: Vec<KeyWrite> = writes
        .iter()
        .map(|write| KeyWrite {
            status: if write.fact == edited.id {
                edited.status
            } else {
                write.status
            },
            ..write.clone()
        })
        .collect();
    // In [`writes_of`]'s order and taking the ordinals an append would take, so
    // the guard cannot judge a result the substrate would not produce.
    for (key, value) in writes_of(patch, carried) {
        let ordinal = next
            .iter()
            .filter(|w| w.key == key)
            .map(|w| w.ordinal)
            .max()
            .unwrap_or(0)
            + 1;
        next.push(KeyWrite {
            removed: false,
            key,
            ordinal,
            value,
            fact: edited.id.clone(),
            status: edited.status,
            provenance: edited.provenance,
            standing: edited.standing,
            note: edited.details.clone(),
            recorded_by: edited.app_stamp.clone(),
            writer: None,
            run: None,
            // A write that has not happened has no moment, and the guard that
            // reads this judges values, not ages.
            written_at: None,
        });
    }
    folded_fields(&next, declared)
}

/// **The thing's fields as they will stand once this capture lands** — the
/// capture-side twin of [`stood_after`], and what [`guard_fit`] weighs a new
/// record against.
///
/// A thing's fields are every write on it folded, so a NEW record carrying a
/// key takes that key on the thing exactly as an edit to an old record does.
/// A guard that ran on the edit alone would hold the rule true of one verb
/// while the other walked past it.
///
/// Every key the record carries is a write, taking the next ordinal of its key,
/// which is the ordinal the substrate will give it — a guard judging a result
/// the store would not produce is worse than no guard.
///
/// It reads the declarations for the same reason [`stood_after`] does: how a
/// key folds is declared, so a guard that folded the capture path one way and
/// the edit path another would judge two different things about one store.
pub fn stood_after_capture(
    writes: &[KeyWrite],
    captured: &Fact,
    declared: &[types::DeclaredType],
) -> BTreeMap<String, String> {
    stood_after_record(
        writes,
        &NewRecord {
            id: &captured.id,
            fields: &captured.fields,
            status: captured.status,
            provenance: captured.provenance,
            standing: captured.standing,
            note: captured.details.as_ref(),
            recorded_by: captured.app_stamp.as_ref(),
        },
        declared,
    )
}

/// **The parts of a new record that the write of its keys carries**: what
/// [`stood_after_record`] reads, so a caller that holds no [`Fact`] can ask.
pub struct NewRecord<'a> {
    pub id: &'a FactId,
    pub fields: &'a BTreeMap<String, String>,
    pub status: FactStatus,
    pub provenance: Provenance,
    pub standing: Standing,
    pub note: Option<&'a String>,
    pub recorded_by: Option<&'a crate::app::AppStamp>,
}

/// The fold [`stood_after_capture`] answers, from the parts of the record.
pub fn stood_after_record(
    writes: &[KeyWrite],
    captured: &NewRecord<'_>,
    declared: &[types::DeclaredType],
) -> BTreeMap<String, String> {
    let mut next = writes.to_vec();
    for (key, value) in captured.fields {
        let ordinal = next
            .iter()
            .filter(|w| &w.key == key)
            .map(|w| w.ordinal)
            .max()
            .unwrap_or(0)
            + 1;
        next.push(KeyWrite {
            removed: false,
            key: key.clone(),
            ordinal,
            value: Some(value.clone()),
            fact: captured.id.clone(),
            status: captured.status,
            note: captured.note.cloned(),
            recorded_by: captured.recorded_by.cloned(),
            writer: None,
            run: None,
            provenance: captured.provenance,
            standing: captured.standing,
            written_at: None,
        });
    }
    folded_fields(&next, declared)
}

/// **A write may not drop a thing below its kind's required keys, and may not
/// put in any key that kind declared a value the key does not hold.**
///
/// **Two independent rules, and collapsing them is the mistake this shape
/// exists to avoid.** What a thing must HOLD is the required set — small on
/// purpose, because a required key is a refusal waiting to happen. What a key
/// may CONTAIN is checked every time the key is written, required or optional,
/// because an optional key is welcome rather than unchecked.
///
/// **Both are the KIND's, and a type a caller declared is neither.** A type's
/// keys are the vocabulary a reader asks with; they hold no write to anything.
/// The one thing a type can hold a write to is its `must`, judged by
/// [`must::guard_must`] and not here.
///
/// Strict is a **floor, not a ceiling**: what a kind requires has to survive,
/// and anything else a caller wants to say is welcome. Adding a key is never
/// refused, including a key nothing mentions, and a record that answers no
/// declaration at all is a first-class record.
///
/// **It reads the RESULT, never the change** — the thing's fields as they will
/// stand once the write lands, against the thing's fields as they stand now. A
/// check on the change itself builds a wedge: a thing already missing a key
/// would have every repair to it measured against a rule it already breaks, and
/// the record could never be fixed. Reading the result means **a thing that
/// fits nothing has nothing to protect**, so nothing is refused and it stays
/// repairable.
///
/// **The thing's own KIND governs, and nothing else does.** The guard is asked
/// about one declaration — the one named by the token in front of the thing's
/// handle — so what may be taken off a `pet:` is what the kind `pet` names.
/// **A declared type's keys govern no write.** A type is the vocabulary a caller asks
/// WITH: it says which things answer a shape, and answering a shape is not the
/// same act as being held to one. Governing by resemblance would make any thing
/// that structurally completes any declaration in the store subject to it, with
/// nothing offered and nothing confirmed — a thing on which somebody wrote a
/// kind's five keys would be governed by a kind it is not.
///
/// **A kind that names no keys governs nothing**, and most shipped kinds name
/// none. The loop kind names two required keys, so what this refuses is a write
/// that would take `name` or `last_check_in` off a rhythm. The floor of a kind
/// that names nothing is empty rather than absent: it fills when that kind
/// carries keys.
///
/// **A key is lost three ways, and this refuses two of them.** Taking the key
/// off is one. Putting a value in it that the key does not hold is the other,
/// because holding a key badly is not holding it — so a thing whose venue slot
/// has a pet in it has stopped being a stay just as surely as one with no venue
/// slot. Both fall out of the one definition of the floor
/// ([`types::Match::meets_the_floor`]) rather than being two rules that could
/// come to disagree.
///
/// **The third is a retraction, and it is served on purpose.** Taking a record
/// back is one-way and deliberate, and it says the record should never have
/// been written; a store that refused one because a type would lose a key would
/// make a claim somebody wants taken back impossible to take back. Guard the
/// ordinary writes, never the deliberate ones.
///
/// The refusal names the type and the key, because those are what a caller
/// needs to decide what to do; the value refusal also names what the key wanted
/// and what was sent, since a caller looking at a well-formed handle cannot
/// otherwise see what is wrong with it.
pub fn guard_fit_resolved(
    kind: &str,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    declared: &[types::DeclaredType],
    resolved: &BTreeMap<EntityId, EntityId>,
    open_entries: &[String],
) -> Result<(), MemoryError> {
    // **The prefix as written, never the parsed kind.** A handle whose kind the
    // set never loaded still names one, and a guard that went quiet on an
    // unseeded process would stop refusing rather than say it could not tell.
    for declaration in declared.iter().filter(|d| d.name == kind) {
        // **① What a key HOLDS is checked whenever the key is SET** — required
        // or optional alike, and whether or not the thing meets its floor. The
        // two properties are independent: "the colour has to be a colour" is
        // not "every bike must have a colour".
        //
        // **Only what this write sets.** Asked of the whole result it would
        // re-refuse a bad value already stored, so every repair to a messy
        // thing would be measured against a rule the thing already breaks and
        // the record could never be fixed. Asked behind the floor it would
        // never fire on the write that first puts a value in a key, which is
        // the write worth catching.
        for field in &declaration.fields {
            let Some(value) = after.get(&field.key) else {
                continue;
            };
            if before.get(&field.key) == Some(value) {
                continue;
            }
            // **The words a work item or project may hold are the vocabulary
            // of its `status`, not a reason to refuse.** A word outside the
            // accepted set lands: the answer to the write says so, and the read
            // of the thing counts the word as unfinished (rule 426). What the
            // key holds is still checked: its value type, and the kind a
            // reference points at. Every other named set keeps its refusal until
            // a strictness switch exists.
            let field = &if kinds::holds_columns(kind) && field.key == kinds::STATUS {
                types::Field {
                    one_of: None,
                    ..field.clone()
                }
            } else {
                field.clone()
            };
            if !field.accepts_with_kind(value, &|item| {
                let id = EntityId(item.trim().to_string());
                resolved.get(&id).unwrap_or(&id).kind()
            }) {
                let bad = types::Mistyped {
                    key: field.key.clone(),
                    declared: field.holds,
                    points_at: field.points_at.clone(),
                    one_of: field.one_of.clone(),
                    value: value.clone(),
                    required: field.required,
                };
                let instead = declaration
                    .fields
                    .iter()
                    .filter(|other| {
                        other.key != field.key
                            && other.list
                            && other.holds == types::ValueType::Reference
                            && other.accepts_with_kind(value, &|item| {
                                let id = EntityId(item.trim().to_string());
                                resolved.get(&id).unwrap_or(&id).kind()
                            })
                    })
                    .map(|other| other.key.clone())
                    .collect::<Box<[String]>>();
                return Err(MemoryError::BreaksType {
                    name: declaration.name.clone(),
                    instead,
                    key: bad.key.clone(),
                    wanted: bad.wanted(),
                    value: bad.value,
                });
            }
        }
        // **② The floor, and it is the REQUIRED keys alone.** A thing that held
        // every one of them may not lose one. An optional key goes freely: a
        // thing without it is not a thing with something missing.
        //
        // A thing that did not meet its floor before has nothing this protects.
        if !declaration
            .matched_by(before)
            .is_some_and(|m| m.meets_the_floor())
        {
            continue;
        }
        let lost: Vec<String> = declaration
            .fields
            .iter()
            .filter(|f| f.required)
            .map(|f| f.key.clone())
            .filter(|key| !after.contains_key(key))
            .collect();
        if !lost.is_empty() {
            return Err(MemoryError::BreaksFit {
                name: declaration.name.clone(),
                keys: lost,
            });
        }
    }
    // **A project's list of columns has to hold every shipped status.** A board
    // that dropped one would leave the shipped word meaning nothing there, and
    // "what is waiting" would answer differently from one board to the next.
    // Checked when the list is set, like every other key a kind declares. **The
    // instance's own list is not held to it**: it ADDS words beside the shipped
    // five and need not repeat them. **An empty list is not held to it**: it names
    // no column, so the board uses its default columns, as the deployed release
    // read a blank. Rule 751 keeps the key holding the empty list; the PM ruled
    // that the guard yields to it here, on the card for this bug.
    if kind == EntityKind::PROJECT.as_token()
        && let Some(value) = after.get(kinds::COLUMNS)
        && before.get(kinds::COLUMNS) != Some(value)
        && let Some(listed) = kinds::columns_of(after)
        && kinds::WORK_STATUSES
            .iter()
            .any(|shipped| !listed.iter().any(|column| column == shipped))
    {
        return Err(MemoryError::BreaksType {
            name: kind.to_string(),
            instead: Box::default(),
            key: kinds::COLUMNS.to_string(),
            wanted: format!(
                "a list holding every one of {}",
                kinds::WORK_STATUSES.join(", ")
            ),
            value: value.clone(),
        });
    }
    // **A thing is not finished with an entry still open on a list hung on it.**
    // The store gathers `open_entries` only for a write that moves the thing to
    // done ([`done_gate::moves_to_done`]), so any other write arrives with none.
    if !open_entries.is_empty() && done_gate::moves_to_done(kind, before, after) {
        return Err(done_gate::refusal(open_entries));
    }
    // **A shipped status word cannot be given another meaning, and a word is
    // mapped only to a shipped one.** The instance maps its own words with
    // `status_word/<word>`; a mapping whose word is one of the shipped five
    // would let `done` mean something else on one instance, and "what is
    // finished" would stop being one question. Checked when the mapping is set. Held on any topic carrying one, for the reason the list
    // above is.
    if kind == EntityKind::TOPIC.as_token() {
        for (key, value) in after {
            let Some(word) = key.strip_prefix(kinds::STATUS_WORD) else {
                continue;
            };
            if before.get(key) == Some(value) {
                continue;
            }
            if kinds::WORK_STATUSES.contains(&word.trim()) {
                return Err(MemoryError::RemapsShippedWord {
                    word: word.trim().to_string(),
                    value: value.clone(),
                });
            }
            // **A mapping to a word the software does not ship maps nothing**
            // ([`kinds::meaning_of`] reads it as no meaning), so it is refused
            // when it is set and the five are named.
            if !kinds::WORK_STATUSES.contains(&value.trim()) {
                return Err(MemoryError::BreaksType {
                    name: kind.to_string(),
                    instead: Box::default(),
                    key: key.clone(),
                    wanted: format!("one of {}", kinds::WORK_STATUSES.join(", ")),
                    value: value.clone(),
                });
            }
        }
    }
    // **A view's inputs have to read, and its question may use only the ones it
    // declares.** The view kind's own rule, so it runs whether or not anything
    // declared the kind.
    if kind == EntityKind::VIEW.as_token()
        && let Some((key, wanted)) = view_inputs::breaks_a_view(before, after)
    {
        return Err(MemoryError::BreaksType {
            name: kind.to_string(),
            instead: Box::default(),
            value: after.get(&key).cloned().unwrap_or_default(),
            key,
            wanted,
        });
    }
    // **A loop that cannot say when its next cycle falls due is refused when it
    // is made.** It is the loop kind's own rule and not a declaration's, so it
    // runs whether or not anything declared the kind.
    if kind == EntityKind::RHYTHM.as_token() {
        // A cadence with no `advances_from` is a whole schedule: the policy
        // defaults beside the cadence, in `attention::schedule_of`.
        if crate::attention::leaves_two_cadences(before, after) {
            return Err(MemoryError::InvalidFact(format!(
                "this would leave a rhythm holding both '{}' and '{}', and a rhythm repeats one \
                 way. Send one: '{}' for every N days, or '{}' for a calendar rule such as \
                 FREQ=MONTHLY;BYMONTHDAY=1",
                crate::attention::CADENCE_DAYS,
                crate::attention::RRULE,
                crate::attention::CADENCE_DAYS,
                crate::attention::RRULE,
            )));
        }
        if let Some(refused) = crate::attention::refuses_a_rule(before, after) {
            // **A rule that no day satisfies names the key that holds the day**
            // the loop runs it from, which is the one a caller changes.
            let from = match refused {
                crate::recurrence::RuleRefused::NeverOccurs { from: Some(_) } => format!(
                    ". The loop runs it from '{}': change that day, or the rule",
                    crate::attention::rule_anchor_key(after)
                ),
                _ => String::new(),
            };
            return Err(MemoryError::InvalidFact(format!(
                "'{}' {refused}{from}",
                crate::attention::RRULE
            )));
        }
        if crate::attention::leaves_advances_from_without_a_cadence(before, after) {
            return Err(MemoryError::BreaksSchedule {
                held: crate::attention::ADVANCES_FROM.to_string(),
                missing: crate::attention::CADENCE_DAYS.to_string(),
            });
        }
    }
    Ok(())
}

/// The write guard's verdict on a metadata edit — the gate every adapter runs
/// before [`apply_entity_patch`], so neither can drift into its own idea of when
/// a patch is suspicious.
///
/// Screened against **the labels the entity will wear once the patch lands**,
/// which is the only set that can collide with anything. A patch supplying
/// neither `name` nor `aliases` inherits the entity's current ones, every
/// incoming label is then one it already wears, and [`guard::decide_relabel`]
/// proceeds — so a source/crm edit needs no special case to stay unscreened.
pub fn screen_entity_patch(
    entity: &Entity,
    patch: &EntityPatch,
    index: &[Entity],
) -> guard::Decision {
    let name = patch.name.as_deref().unwrap_or(&entity.name);
    let aliases: &[String] = patch.aliases.as_deref().unwrap_or(&entity.aliases);
    let incoming: Vec<&str> = std::iter::once(name)
        .chain(aliases.iter().map(String::as_str))
        .collect();
    guard::decide_relabel(
        &entity.id,
        &incoming,
        &entity.labels(),
        index,
        patch.override_token.as_deref(),
        patch.override_reason.as_deref(),
    )
}

/// Apply a metadata edit to an entity. Same contract as [`apply_fact_patch`]:
/// validate everything first, mutate only once it all passes.
pub fn apply_entity_patch(entity: &mut Entity, patch: &EntityPatch) -> Result<(), MemoryError> {
    if let Some(name) = &patch.name {
        validate_field("name", name)?;
    }
    if let Some(aliases) = &patch.aliases {
        validate_aliases(aliases)?;
    }
    if let Some(source) = &patch.source {
        validate_field("source", source)?;
    }
    if let Some(crm) = &patch.crm {
        validate_crm(crm)?;
    }

    if let Some(name) = &patch.name {
        entity.name = name.trim().to_string();
    }
    if let Some(aliases) = &patch.aliases {
        entity.aliases = aliases.iter().map(|a| a.trim().to_string()).collect();
    }
    if let Some(source) = &patch.source {
        entity.source = source.trim().to_string();
    }
    if let Some(crm) = &patch.crm {
        entity.crm = Some(crm.trim().to_string());
    }
    Ok(())
}

/// Normalize a fact's optional details the way [`normalize_content`] does its
/// content: edge whitespace can't survive a table cell, and a cell that trims to
/// nothing is no details at all.
pub fn normalize_details(details: Option<&str>) -> Option<String> {
    details
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_string)
}

/// Normalize a fact's content to the form that survives a table round-trip.
///
/// A markdown table cell cannot preserve leading/trailing whitespace, so edge
/// whitespace is not significant and is trimmed here. Both adapters call this on
/// capture, which is what makes the returned fact **byte-identical** to what a
/// later recall reads back — the fake can't preserve whitespace the real store
/// would drop.
pub fn normalize_content(content: &str) -> String {
    content.trim().to_string()
}

/// A fact about to be captured — everything but the id, which the store mints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFact {
    /// The entity this fact is about.
    pub subject: EntityId,
    /// The crisp claim — what surfaces, like a card title.
    pub content: String,
    /// Nuance / why / merge notes — the description under the title.
    pub details: Option<String>,
    /// Who backs it; defaults to inference.
    pub provenance: Provenance,
    /// How sure anyone is. A caller that says nothing gets
    /// [`Standing::default_for`] its provenance, which is what every claim
    /// written before this field meant — so only a hedge has to be asked for.
    pub standing: Option<Standing>,
    /// Lifecycle state; a fresh capture is [`FactStatus::Active`].
    pub status: FactStatus,
    /// **The day the claim was made** — see [`Fact::recorded_at`].
    pub recorded_at: Date,
    /// **The day the thing happened**, when the caller says. `None` is the
    /// ordinary case and says nothing — see [`Fact::happened_at`].
    pub happened_at: Option<Date>,
    /// **The far end of the span**, when the thing happened is a stretch of
    /// days rather than one — see [`Fact::happened_through`]. `None` is the
    /// ordinary case, exactly as `happened_at` being `None` is.
    pub happened_through: Option<Date>,
    /// The typed edge this fact draws, if it draws one. Written atomically with
    /// the fact: an edge is never a second, separately-failing write.
    ///
    /// There is deliberately **no `override_token` on this record.** Every
    /// entity a capture names — its subject, its edge's object, a record's refs
    /// — must already exist (see [`guard::decide_existing`]), so there is no
    /// suspicion for a caller to wave away and no refusal that mints a token: a
    /// new entity is `add_entity` and then this, two steps.
    pub edge: Option<Edge>,
    /// The flat bag of fields this record carries. **Empty is the ordinary
    /// case, not a special one** — see [`Fact::fields`].
    pub fields: BTreeMap<String, String>,
    /// The entities this record points at — see [`Fact::refs`].
    pub refs: Vec<EntityId>,
    /// The claim this one was derived from, if any — see [`Fact::derived_from`].
    /// Written atomically with the fact, exactly as an edge is.
    pub derived_from: Option<FactAddress>,
    /// **When somebody should look at this again** — see [`Fact::stale_after`].
    /// Optional, and most claims never carry one.
    pub stale_after: Option<Date>,
    /// **The receipt this claim carries**, when it was written with one — see
    /// [`Receipt`]. A capture is never refused for lacking one: the gate is on
    /// promotion, never on declaring a standing.
    pub receipt: Option<Receipt>,
    /// **The mark of the app writing this claim**, when an app is. See
    /// [`Fact::app_stamp`].
    pub app_stamp: Option<crate::app::AppStamp>,
    /// **The thought to drop, when this write is what fills the last free
    /// slot in a full room.** Named and archived in the same act as this
    /// fact is written — never as a separate call, because a drop with
    /// nothing yet to show for it is a state the room must never be able to
    /// reach. Ignored when the room the write would join is not full: a
    /// drop is only ever spent, never merely offered.
    pub drop: Option<FactAddress>,
    /// **The one-line reason the dropped thought no longer earns its slot**
    /// — the bot's own testimony, at the moment of the act. Required
    /// whenever `drop` is; archived onto the dropped claim as its own
    /// `details`, the same field an ordinary archive already carries one in.
    pub drop_because: Option<String>,
    /// **The emergency reserve — usable once, and only once, until a drop
    /// brings the room back at or under capacity.** When this write would be
    /// the one that takes a full room over its ceiling and names no drop,
    /// `true` lets it land anyway, over capacity, rather than refusing it.
    /// **Never honoured twice in a row**: a room already over its capacity
    /// (a borrow already outstanding) refuses this write exactly as it
    /// would with `borrow` unset — the ceiling's own answer to "what next"
    /// is steering back to a clean state, not borrowing again. Ignored
    /// wherever `drop` already lands the write, or the room is not at
    /// capacity to begin with: a borrow is only ever spent, never merely
    /// offered.
    pub borrow: bool,
    /// **The moment before which a thought in the room this write joins
    /// counts as aged out** — [`aging_cutoff`]'s own answer, computed by the
    /// caller from the bot's own run-start moments, since a session's own
    /// clock is a different bounded context this record never reaches into
    /// itself. `None` when the bot has not run enough times to ask the
    /// question, or when this write is not a thought at all: ageing never
    /// applies to anything else this record could be.
    pub aged_before: Option<jiff::Timestamp>,
    /// **The bot whose run is writing this claim**, when the caller knows it. A
    /// run's session record begins with its first write, so a store cannot always
    /// read the writer of the claim it is admitting from its own session table;
    /// the caller names the bot, and the store asks it before the table. It decides
    /// whether the claim is a thought at all ([`Fact::written_by_another`]) and is
    /// kept on the write (`fact_write.bot`) as the id the bot is filed under.
    pub written_by_bot: Option<EntityId>,
    /// **The session writing this claim** — see [`FactPatch::session`]. A store
    /// records it beside the claim's first write, and that is the session
    /// [`settle_rewrite`] later asks about. A claim written before the column
    /// existed has none.
    pub session: Option<String>,
    /// **The keys of [`NewFact::fields`] that are this record's SETTING bag** —
    /// see [`FactPatch::sets`].
    pub sets: std::collections::BTreeSet<String>,
    /// **The keys of [`NewFact::fields`] that jojobot computed** — see
    /// [`FactPatch::derived`].
    pub derived: std::collections::BTreeSet<String>,
    /// **Records the engine writes in the same act as this one, about the same
    /// thing** — the records of its own that a new thing is born with. Only the
    /// creation that writes a first claim honours it
    /// ([`Memory::add_entity_with_first_claim`]); every other write refuses a list
    /// that is not empty ([`validate_new_fact`]), so a record is never dropped
    /// without a word.
    pub also_written: Vec<NewFact>,
    /// **The token and written reason of a caller who insists on a claim a
    /// type's `must` turns away** (see [`must`]). The store matches the token
    /// against the rules the claim fails, lifts the rule it was minted for and the
    /// rules refused before it, and the claim lands. A verb sets it only from the
    /// two arguments the caller sent and a reason that counts.
    pub must_override: Option<must::Override>,
    /// **The caller's day**, which a relative day in a type's `must` is counted
    /// from: the day the run stated, else today in its zone. `None` is the
    /// store's own day.
    pub must_day: Option<Date>,
}

impl NewFact {
    /// A fact about `subject` with default provenance (inference) and active
    /// status — the common shape a capture takes.
    pub fn about(subject: EntityId, content: impl Into<String>, recorded_at: Date) -> Self {
        NewFact {
            subject,
            content: content.into(),
            details: None,
            provenance: Provenance::default(),
            standing: None,
            status: FactStatus::default(),
            recorded_at,
            happened_at: None,
            happened_through: None,
            edge: None,
            fields: BTreeMap::new(),
            refs: Vec::new(),
            derived_from: None,
            stale_after: None,
            receipt: None,
            app_stamp: None,
            drop: None,
            drop_because: None,
            borrow: false,
            aged_before: None,
            written_by_bot: None,
            session: None,
            sets: std::collections::BTreeSet::new(),
            derived: std::collections::BTreeSet::new(),
            also_written: Vec::new(),
            must_override: None,
            must_day: None,
        }
    }
}

/// A captured fact — a [`NewFact`] with the id its home assigned and its content
/// normalized to storage form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    /// Light/local id, unique in its home.
    pub id: FactId,
    /// The entity whose doc physically holds this row. With [`Fact::id`] it
    /// forms the fact's global [`FactAddress`] — the handle `update_fact` takes.
    pub home: EntityId,
    /// The entity this fact is about.
    pub subject: EntityId,
    /// The crisp claim.
    pub content: String,
    /// Nuance / why / merge notes.
    pub details: Option<String>,
    /// Who backs this claim — testimony vs inference.
    pub provenance: Provenance,
    /// How sure anyone is — settled vs open. The other axis, and independent
    /// of [`Fact::provenance`]; see [`Standing`].
    pub standing: Standing,
    /// Lifecycle state.
    pub status: FactStatus,
    /// **The day the claim was MADE** — the day somebody said it, decided it,
    /// or worked it out.
    ///
    /// ⛔️ **Not the day the thing happened**, which is [`Fact::happened_at`],
    /// and not the moment the store took the row in, which is
    /// [`Fact::inserted_at`]. **Three questions, three fields, and this one is
    /// the claim's own.**
    ///
    /// It defaults to the day the writing run is in and a caller may name it,
    /// which is what makes a backfill honest: notes dictated today about what
    /// was said last March carry March here and today in `inserted_at`.
    pub recorded_at: Date,
    /// **The day the thing this claim is about happened**, when anybody said.
    ///
    /// ⛔️ **Absent is ordinary and absent is honest.** *Over the summer* is not
    /// a day, and a writer with nowhere to put it will approximate one — which
    /// is a date nobody stated, filed on a claim that may be the operator's own
    /// word. **A claim that says nothing about when the thing happened is a
    /// complete claim.**
    ///
    /// It is the caller's, always: jojobot never derives it, never defaults it,
    /// and never fills it in from the day the claim was made.
    pub happened_at: Option<Date>,
    /// **The far end of the span, when the thing happened is a stretch of days
    /// rather than one** — a festival, a course. `None` is the
    /// ordinary case: a claim about a single day, or one that says nothing
    /// about when at all.
    ///
    /// ⛔️ **Meaningless without [`Fact::happened_at`], and never the far end
    /// of nothing.** A span is the pair or it is not a span — the same reason
    /// [`super::types::ValueType::DateRange`] is one key rather than two. This
    /// field is what a NAMED date gets that the caller-declared escape hatch
    /// already had.
    ///
    /// It is the caller's, exactly as `happened_at` is: never derived, never
    /// defaulted.
    pub happened_through: Option<Date>,
    /// **When jojobot took this record in.** Written by the store, never by a
    /// caller, and never edited afterwards.
    ///
    /// **The two clocks are allowed to disagree, and that is the point rather
    /// than an edge case.** A booking is true of a day that has not happened
    /// yet; a backfill carries years of records that are true of days long
    /// past and arrive this morning. Neither is checked against the other,
    /// because both are ordinary.
    ///
    /// **`None` is a record from before this was recorded**, and it stays
    /// `None`: filling it in would claim jojobot learned something at a moment
    /// nobody observed, which is the one property this stamp exists to make
    /// unforgeable.
    pub inserted_at: Option<jiff::Timestamp>,
    /// **The day after which this reading stops being good**, if anybody said.
    ///
    /// **A fact about our KNOWLEDGE, not about the world.** A pass that runs
    /// out on a date is a claim about the world and belongs in the claim; this
    /// says how long a reading stays good. Nothing outside jojobot knows this
    /// date, which is the test that decides where it lives.
    ///
    /// **Past it, the claim does not stop being true — it stops being
    /// trusted**, and a read says so. `None` is not freshness and not
    /// staleness: it is a claim that **made no promise** about how long it
    /// stays good.
    ///
    /// **Nothing fires on it.** No sweep, no job, no reminder: a claim past its
    /// day says so when somebody reads it, and that is the whole behaviour.
    pub stale_after: Option<Date>,
    /// **The receipt a promotion to settled carried**, if this claim has one.
    /// It never changes [`Fact::provenance`]: a settled inference reads back as
    /// an inference with its receipt. Reopening the claim takes it off; the
    /// writes keep it.
    #[serde(default)]
    pub receipt: Option<Receipt>,
    /// **The mark of the app that wrote this claim**, when an app did. Typed,
    /// never a field key; see [`crate::app::AppStamp`]. Nothing rewrites an
    /// app-stamped claim in place.
    #[serde(default)]
    pub app_stamp: Option<crate::app::AppStamp>,
    /// **Whether the store knows this claim was first written by a run of a
    /// different bot than the thing it is filed on.**
    ///
    /// A claim that draws a `connection` edge on a bot's own handle is a thought
    /// of that bot only if the bot wrote it ([`thought_room`]), so a store that
    /// reads such a claim says whether another bot did. It is worked out at the
    /// read from the session of the claim's first write and the bot that run
    /// belongs to, against the thing the read puts the claim on, and it is stored
    /// nowhere. **`false` is "not known to be another bot's"**: a claim with no
    /// recorded session, a session no run answers to, and every claim a store did
    /// not look up all read `false` and count as the bot's own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub written_by_another: bool,
    /// The typed edge this fact draws, if any. Read tolerantly: a cell the reader
    /// can't parse costs the edge, never the fact.
    pub edge: Option<Edge>,
    /// **The fields this record carries — always, and empty is ordinary.**
    ///
    /// A flat bag, sorted, that jojobot stores and never interprets. There are
    /// no native types and no schema: a key this build has never seen is simply
    /// a key, kept as it was written, and what the real types eventually are
    /// gets derived from what accumulates here. That is why the reader must not
    /// be allowed opinions — it is going to be wrong about the shape, and being
    /// wrong must cost nothing.
    ///
    /// **Nothing has to be declared for a record to carry fields.** While a
    /// field could only be written beside a class name its writer chose, "the
    /// fields of a thing" meant "the fields somebody opted in", and every read
    /// that groups a thing's records ran over that biased sample.
    pub fields: BTreeMap<String, String>,
    /// **The entities this record points at under no key at all.**
    ///
    /// Links whose nature is deferred — see [`EdgeShape::Connection`] for why
    /// that is not the same as `about` and must not be collapsed into it. A
    /// field holding a handle is the same link with the key doing the
    /// annotating; [`Fact::linked`] is what reads both.
    pub refs: Vec<EntityId>,
    /// **The claim this one was derived from, if it was derived from a claim
    /// rather than from an entity.** An edge's object is an [`EntityId`]; a
    /// claim derived from another claim has no entity to point at, only the
    /// other claim's own [`FactAddress`] — a different shape of reference,
    /// not a wider one. One link, with one fixed meaning: this is not a
    /// vocabulary of relations, and it draws no edge of its own.
    pub derived_from: Option<FactAddress>,
    /// **The claims this one stands for.** Where [`Fact::derived_from`] names
    /// the one thing a claim was worked out from, this names the several
    /// claims a record has been marked as standing for — a synthesis, never a
    /// citation. Widening `derived_from` itself to hold a set would break the
    /// property its own doc rests on: one link, one fixed meaning. So the
    /// mark is its own thing, drawing no edge of its own, exactly as
    /// `derived_from` draws none.
    ///
    /// **Empty is the ordinary case.** A record marked as standing for
    /// nothing is not a lesser mark — see [`validate_stands_for`], which
    /// refuses that state outright rather than storing it.
    ///
    /// **The named claims are untouched by carrying this.** Nothing here
    /// supersedes them, moves them, or changes their status; each stays its
    /// own row, at its own address, independently walkable.
    pub stands_for: Vec<FactAddress>,
    /// **The keys of [`Fact::fields`] this record set on its thing**, as against
    /// its own labels. A key is here when the newest write of it on this record
    /// was made under [`WriteClass::Sets`]. A key written before the class was
    /// kept ([`WriteClass::Legacy`]) was an own field that reached, and it is not
    /// here: a reader sees such a record as it always read.
    ///
    /// **Every key here is also a key of `fields`**, which holds both bags. A
    /// reader that wants the two apart splits `fields` by this set.
    pub sets: std::collections::BTreeSet<String>,
    /// **The keys of [`Fact::fields`] whose newest write on this record reaches
    /// the thing**: every key in `sets`, and every own field written before own
    /// fields stayed on their record ([`WriteClass::Legacy`], [`WriteClass::Own`]).
    /// A key that stays ([`WriteClass::Stays`]) is not here. Empty reads as no key
    /// reaching, which is how a record built apart from a store behaves.
    pub reaching: std::collections::BTreeSet<String>,
    /// **The things each key's value links to, by the marks it was stored with**,
    /// served as the handles they answer to now. Filled by a store when the link
    /// rule is on, and empty otherwise. **Whether a value links is decided at the
    /// write and stored as the mark; a reader asks this and never works it out
    /// again from the served words** (rule 646).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub field_links: std::collections::BTreeMap<String, Vec<EntityId>>,
}

impl Fact {
    /// **Every entity this record points at — whatever key it sits under.**
    ///
    /// What makes a field's value a walkable reference is that it IS an entity
    /// handle, not the key it happens to have. [`Fact::refs`] is the unnamed
    /// case, used when there is nothing to call the relationship; `mechanic =
    /// person:alpha` is the same link with the key doing the annotating. **The
    /// key is the annotation** — so a projection keyed on the unnamed list
    /// alone would silently miss every named reference.
    ///
    /// That is also the boundary: a key annotates a link cheaply, and it does
    /// not make the link a place to keep things. An edge growing its own fields
    /// is a node that has not admitted it yet.
    ///
    /// Deduplicated and ordered, so two spellings of the same answer cannot
    /// come back as two answers.
    pub fn linked(&self) -> Vec<EntityId> {
        let mut found: Vec<EntityId> = self.refs.clone();
        found.extend(self.field_handles());
        found.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        found.dedup();
        found
    }

    /// **The field values that name other things** — the half of
    /// [`Fact::linked`] that sits under a key: the links decided at write and
    /// carried in [`Fact::field_links`]; served text is never reinterpreted.
    /// Graph and search use this same read of the claim's field links.
    pub fn field_handles(&self) -> Vec<EntityId> {
        self.field_links.values().flatten().cloned().collect()
    }

    /// **Whether this claim's own span covers a day** — the read a window
    /// asking about `happened_at` needs, because a span is not one date to
    /// compare against, it is every date from [`Fact::happened_at`] through
    /// [`Fact::happened_through`].
    ///
    /// A single-day claim (`happened_through` absent) covers only that day,
    /// exactly as it always has. A claim that says nothing about when the
    /// thing happened covers nothing — there is no date here to ask about.
    pub fn happened_covers(&self, day: Date) -> bool {
        match (self.happened_at, self.happened_through) {
            (Some(start), Some(end)) => start <= day && day <= end,
            (Some(start), None) => start == day,
            (None, _) => false,
        }
    }

    /// Whether this record IS a retraction — the question [`check_retractable`]
    /// asks to refuse retracting one.
    ///
    /// **Read off the key jojobot writes**, which is the key no caller may
    /// write: the marker cannot be forged, where a class name a writer chose
    /// could be typed by anybody.
    pub fn is_retraction(&self) -> bool {
        self.fields.contains_key(RETRACTS)
    }

    /// The address this retraction takes back, if it is one.
    pub fn retracts(&self) -> Option<&str> {
        self.fields.get(RETRACTS).map(String::as_str)
    }
}

/// **One write of one key on one thing, as the fold reads the substrate.**
///
/// [`FieldWrite`] is the same row served to a caller who asked for ONE key's
/// history, so it carries the key implicitly and carries the record's address
/// for a reader who wants to go and look. This one is thing-wide: it names its
/// key, and it carries the two things the fold decides on — where the write
/// sits in that key's order, and whether the record it arrived in still counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyWrite {
    /// The key this write was made under.
    pub key: String,
    /// Its place in the order of writes of THIS key on THIS thing, from one —
    /// what makes one of them the newest.
    pub ordinal: u64,
    /// What the write put there; `None` says it took the key off.
    pub value: Option<String>,
    /// **The key left the thing with this write, whichever claim held it**: a
    /// stored clear from before a clear by a claim that did not hold the key was
    /// refused (rule 677). It is no blank, because a blank is a value on a list
    /// and on a view declaration key. `value` is `None` when this is true.
    pub removed: bool,
    /// The record that carried it, local to the thing — what lets a write about
    /// to change that record's standing be found ([`stood_after`]).
    pub fact: FactId,
    /// The status of the record that carried it.
    pub status: FactStatus,
    /// **Who backs the record that carried it.** A value the user stated and a
    /// value an assistant worked out are different answers, and a fold that
    /// dropped this handed both back identically.
    pub provenance: Provenance,
    /// **How sure anyone was of that record**, the other axis. Both travel with
    /// the write because the write is what a folded value comes from.
    pub standing: Standing,
    /// **The note that record carries beside the claim**, if it carries one.
    ///
    /// A folded value is one sentence out of a record, and the record may say
    /// why: that a date was approximated, what a number counts, what the
    /// operator hedged. **The caveat travels with the value or it sits one hop
    /// away with nothing pointing at it** — and the read a person looks at is
    /// the one that would be missing it.
    pub note: Option<String>,
    /// **The app that wrote the record that carried it**, when one did.
    pub recorded_by: Option<crate::app::AppStamp>,
    /// **Who made this write**, read off the claim write that carried it
    /// ([`write_origin::written_by`]). `None` for a write an older build appended.
    pub writer: Option<crate::actor::Actor>,
    /// **The run that made this write**, and not the claim's first run.
    pub run: Option<String>,
    /// **When the store took this write in.** Stamped by the store at the
    /// append, never by a caller, and the one moment no caller can set or
    /// backdate: what the fold reads to say how old a held value is.
    ///
    /// **`None` is a write from before the store stamped its writes, and it
    /// stays `None`**: filling it in would claim jojobot learned something at a
    /// moment nobody observed. A value held by such a write has no age.
    pub written_at: Option<jiff::Timestamp>,
}

/// **Where a folded value came from, and who stands behind it.**
///
/// A value arrives as a string, and a string is all it carries on its own: a
/// value the user stated this morning and one an assistant guessed two years
/// ago read identically. **Under the default fold exactly one write wins**, so
/// the honest answer is that one claim's own certainty — its address, who backs
/// it, and how sure anyone was.
///
/// **Nothing here is a score and nothing is combined.** A key whose writes are
/// summed has no single winning write, so it has no backing to report and does
/// not appear: a number derived from several claims with different backings
/// would be a confidence somebody invented.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldBacking {
    /// The record whose write is the value being read.
    pub fact: FactId,
    /// Who backs that record.
    pub provenance: Provenance,
    /// How sure anyone was of it.
    pub standing: Standing,
    /// **What that record says beside the claim**, if anything.
    ///
    /// **Absent rather than empty**: a record nobody wrote a note on is not a
    /// record carrying a note that says nothing, and a reader that met an empty
    /// string would have to guess which.
    pub note: Option<String>,
    /// **The app that wrote that record**, when one did, so a reader tells "the
    /// app recorded this value" from "a bot said so". Absent for every record
    /// no app wrote.
    pub recorded_by: Option<crate::app::AppStamp>,
}

/// **Which write each folded value came from**, over the same rows and by the
/// same rule [`folded_fields`] uses.
///
/// One function of the writes, so the value and its backing cannot come to
/// disagree about which write won. **A summing key is absent rather than
/// guessed at** — see [`FieldBacking`].
pub fn folded_backing(
    writes: &[KeyWrite],
    declared: &[types::DeclaredType],
) -> BTreeMap<String, FieldBacking> {
    let mut standing: Vec<&KeyWrite> = writes
        .iter()
        .filter(|w| w.status == FactStatus::Active && !reserved_key(&w.key))
        .collect();
    standing.sort_by(|a, b| a.key.cmp(&b.key).then(a.ordinal.cmp(&b.ordinal)));
    let mut backing = BTreeMap::new();
    for write in standing {
        if types::fold_of(&write.key, declared) != types::Fold::Newest {
            backing.remove(&write.key);
            continue;
        }
        match types::held_value(write, declared) {
            // A clear is a write, and so is a blank: each takes the backing off
            // with the value when it comes from the claim that backs the key, as
            // the fold takes the key off. From any other claim it withdraws that
            // claim's write only, and the key stays backed.
            None => {
                let effect = key_effect(write);
                let held = backing
                    .get(&write.key)
                    .map(|held: &FieldBacking| &held.fact);
                if holder_after(held, &write.fact, effect).is_none() {
                    backing.remove(&write.key);
                }
            }
            Some(_) => {
                let held = backing
                    .get(&write.key)
                    .map(|held: &FieldBacking| &held.fact);
                if holder_after(held, &write.fact, KeyEffect::Sets).is_some() {
                    backing.insert(
                        write.key.clone(),
                        FieldBacking {
                            recorded_by: write.recorded_by.clone(),
                            fact: write.fact.clone(),
                            provenance: write.provenance,
                            standing: write.standing,
                            note: write.note.clone(),
                        },
                    );
                }
            }
        }
    }
    backing
}

/// **How old what a thing holds is.** The moment the store took in its newest
/// write of any kind, and for each key the moment of the write holding its value
/// now. A recall reads the first as the day the object was last learned about
/// and prints a key's own day only where it differs.
///
/// **Absence is the answer where no moment was observed.** A store that stamps
/// nothing, a write from before writes were stamped and a thing nobody has
/// written all give nothing here, and a reader must not turn that into a day.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FieldAges {
    /// The newest moment any write on the thing was taken in: its fields, its
    /// records of any status, and its own row.
    pub newest: Option<jiff::Timestamp>,
    /// For each held key, the moment of the write holding its value. A key
    /// whose holding write carries no moment is absent.
    pub keys: BTreeMap<String, jiff::Timestamp>,
}

/// **What a write does to the claim holding a newest-wins key.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEffect {
    /// A write of a value: the writer holds the key.
    Sets,
    /// A clear, an event about the writer's own write: the key leaves the thing
    /// only when the writer is the one holding it.
    Clears,
    /// A blank, and a stored removal (rule 677): the key leaves the thing
    /// whichever claim held it.
    Removes,
}

/// **Who holds a newest-wins key after one write, given who held it before.**
///
/// The one decision the fold of the fields, the backing and the link walk each
/// take a holder from, so the three cannot disagree about which claim a key
/// comes from (rule 498).
pub fn holder_after<T: PartialEq>(held: Option<T>, writer: T, effect: KeyEffect) -> Option<T> {
    match effect {
        KeyEffect::Sets => Some(writer),
        KeyEffect::Clears => held.filter(|held| *held != writer),
        KeyEffect::Removes => None,
    }
}

/// What a write that holds no value does to the holder of its key: a stored
/// removal and a blank take the key off whichever claim held it, and a clear
/// does so only for the claim holding it.
fn key_effect(write: &KeyWrite) -> KeyEffect {
    if write.value.is_none() && !write.removed {
        KeyEffect::Clears
    } else {
        KeyEffect::Removes
    }
}

/// **A thing's fields: the newest write of each key on it.**
///
/// What a thing IS gets written down a piece at a time — one sitting records
/// what it weighs, another records when it arrives — so the question "does this
/// carry the keys of a type" is asked of the thing and never of one record. Ask
/// it of a record and a thing described over two sittings answers nothing,
/// which is how most things get written down.
///
/// **It folds the writes and not the records, because those two orders
/// disagree.** A record projects its own fields from the newest write each of
/// its keys made, which throws away both when that write happened relative to
/// another record's and the fact that a key was ever taken off. So a key living
/// on two records, whose OLDER record is edited afterwards, folds to the value
/// the edit replaced — and a key cleared on the newest record comes back from
/// an older one. The substrate resolves the same key by its own per-(thing,
/// key) order; there is one right answer and this is where it is read.
///
/// **A clear is a write.** `None` takes the key off the thing when it is the
/// newest write of that key, and it stops doing so the moment somebody writes
/// the key again.
///
/// **Only writes carried by [`FactStatus::Active`] records fold.** A record
/// that was taken back or moved past is not what the thing is now, and a thing
/// that fitted a type on the strength of a retracted claim would be conforming
/// because of something nobody stands behind — so such a write is passed over
/// entirely, and the newest write that still counts wins the key.
///
/// **A key jojobot writes itself never folds** ([`reserved_key`]). What a thing
/// IS is what somebody said about it, and the marker is machinery: it says one
/// record takes another back, which is a fact about the rail and not a property
/// of the thing. Folded in, it would read out as the thing's one property — an
/// agent told a thing IS a fact address, a page rendering it under what the
/// thing is, an index posting for it. The record keeps it, which is where
/// [`Fact::is_retraction`] reads it. **Excluded here rather than at the callers
/// because this is the one fold**, so a second reserved key is out of the dense
/// row the day it is named.
pub fn folded_fields(
    writes: &[KeyWrite],
    declared: &[types::DeclaredType],
) -> BTreeMap<String, String> {
    fold(writes, declared).0
}

/// **When the store took in the write that holds each key's value now.**
///
/// The same fold as [`folded_fields`], read for its other output, so what a key
/// holds and how old it is cannot come from two passes that disagree. A counter
/// is held by its newest write. **A key whose holding write was never stamped
/// is not here**, and neither is a key the fold does not hold: absence is the
/// honest answer where no moment was observed.
pub fn folded_ages(
    writes: &[KeyWrite],
    declared: &[types::DeclaredType],
) -> BTreeMap<String, jiff::Timestamp> {
    fold(writes, declared)
        .1
        .into_iter()
        .filter_map(|(key, moment)| moment.map(|moment| (key, moment)))
        .collect()
}
/// **What each key holds and when its holding write was taken in**, from the one
/// fold, so a held value and its age come out of one pass and cannot disagree. A
/// key whose holding write was never stamped has `None`.
pub fn folded_fields_with_ages(
    writes: &[KeyWrite],
    declared: &[types::DeclaredType],
) -> (
    BTreeMap<String, String>,
    BTreeMap<String, Option<jiff::Timestamp>>,
) {
    fold(writes, declared)
}
// LEGACY_READER(rewritten-reference-list): work:q-gate-binary-coverage
/// The one fold: each held key's value, and the moment of the write holding it.
fn fold(
    writes: &[KeyWrite],
    declared: &[types::DeclaredType],
) -> (
    BTreeMap<String, String>,
    BTreeMap<String, Option<jiff::Timestamp>>,
) {
    let mut standing: Vec<&KeyWrite> = writes
        .iter()
        .filter(|w| w.status == FactStatus::Active && !reserved_key(&w.key))
        .collect();
    // Ordered here rather than trusted from the caller: the order is what the
    // answer IS, and a store that handed its rows over in another one would be
    // deciding the fold with its query plan.
    standing.sort_by(|a, b| a.key.cmp(&b.key).then(a.ordinal.cmp(&b.ordinal)));
    let mut folded = BTreeMap::new();
    let mut moments: BTreeMap<String, Option<jiff::Timestamp>> = BTreeMap::new();
    // A counter's running total, kept beside the row because the row holds text
    // and a total has to keep adding. It is dropped with the key, so a clear
    // ends the total the same way it ends the value.
    let mut totals: BTreeMap<&str, Total> = BTreeMap::new();
    // **The claim whose write holds each newest-wins key.** A clear is an event
    // about one claim's write, decided at its own place in the order: when the
    // claim is the one holding the key, the key leaves the thing and an older
    // write does not return; otherwise only that claim's write is withdrawn and
    // the thing keeps its value.
    let mut holders: BTreeMap<&str, &FactId> = BTreeMap::new();
    for write in standing {
        let Some(value) = types::held_value(write, declared) else {
            // Only a clear is an event about its claim's write. A blank is a write
            // of its own, the newest word on the key, and takes the key off.
            if types::fold_of(&write.key, declared) == types::Fold::Newest {
                let effect = key_effect(write);
                let held = holders.get(write.key.as_str()).copied();
                if holder_after(held, &write.fact, effect).is_some() {
                    continue;
                }
            }
            holders.remove(write.key.as_str());
            folded.remove(&write.key);
            moments.remove(&write.key);
            totals.remove(write.key.as_str());
            continue;
        };
        match types::fold_of(&write.key, declared) {
            types::Fold::Newest => {
                let held = holders.get(write.key.as_str()).copied();
                if let Some(holder) = holder_after(held, &write.fact, KeyEffect::Sets) {
                    holders.insert(write.key.as_str(), holder);
                }
                folded.insert(write.key.clone(), value.clone());
                moments.insert(write.key.clone(), write.written_at);
                continue;
            }
            // **A label on one record is not a property of the thing.** The
            // record keeps the key, and a read of the record still sees it; the
            // thing's fields never do. This is the one fold, so nothing else
            // needs to know.
            types::Fold::Describes => continue,
            types::Fold::Sum => {}
        }
        match totals
            .get(write.key.as_str())
            .copied()
            .unwrap_or_default()
            .plus(value)
        {
            Some(total) => {
                totals.insert(&write.key, total);
                folded.insert(write.key.clone(), total.render());
                moments.insert(write.key.clone(), write.written_at);
            }
            // **A write that is no number adds nothing, and the key still
            // arrives.** The messy record is the truth and the typed path
            // reports it rather than refusing over it — the same posture
            // [`types::Compare::holds_between`] takes when it is asked to
            // compare a value that will not parse. Hiding the key instead would
            // read as one nobody ever wrote.
            None => {
                if !folded.contains_key(&write.key) {
                    folded.insert(write.key.clone(), value.clone());
                    moments.insert(write.key.clone(), write.written_at);
                }
            }
        }
    }
    (folded, moments)
}

/// **A counter's running total.**
///
/// Whole numbers add as whole numbers, because that is what a counter counts
/// and a float sum shows a caller rounding they never wrote. The moment a value
/// arrives that is not whole the total becomes fractional and stays there.
#[derive(Debug, Clone, Copy, Default)]
enum Total {
    #[default]
    Empty,
    Whole(i128),
    Fractional(f64),
}

impl Total {
    /// This total with one more value added, or nothing when the value is no
    /// number at all.
    fn plus(self, value: &str) -> Option<Total> {
        let value = value.trim();
        let held = match self {
            Total::Empty => Total::Whole(0),
            held => held,
        };
        match (held, value.parse::<i64>()) {
            (Total::Whole(running), Ok(added)) => Some(Total::Whole(running + i128::from(added))),
            _ => {
                let running = match held {
                    Total::Fractional(running) => running,
                    Total::Whole(running) => running as f64,
                    Total::Empty => 0.0,
                };
                value
                    .parse::<f64>()
                    .ok()
                    .map(|added| Total::Fractional(running + added))
            }
        }
    }

    /// What the folded row holds.
    fn render(self) -> String {
        match self {
            Total::Empty => "0".to_string(),
            Total::Whole(running) => running.to_string(),
            Total::Fractional(running) => running.to_string(),
        }
    }
}

/// **Whether this row can be taken back, and why not when it cannot.**
///
/// Two different mistakes with two different ways out, which is why they are
/// two sentences rather than one refusal. It lives in the domain because both
/// adapters call it: a rule enforced in one store and not the other is a rule
/// that holds until somebody switches stores.
///
/// **One-way is enforced here rather than intended elsewhere.** Nothing takes
/// a row out of [`FactStatus::Archived`] — not this verb, which refuses a
/// second pass, and not an ordinary edit, which refuses an archived row
/// outright. A rule that only lives in a tool description is a rule until the
/// first caller who did not read it.
pub fn check_retractable(fact: &Fact) -> Result<(), MemoryError> {
    let refuse = |why: String| {
        Err(MemoryError::NotRetractable {
            attempted: fact.address().to_string(),
            why,
        })
    };
    // **Its own variant, because it is not the same refusal.** The other two
    // say the act cannot be performed on this row; this one says it has been
    // — archived already, whether by this verb or by an ordinary edit that
    // marked it so — and the caller is asking for a state jojobot is already
    // holding.
    if fact.status == FactStatus::Archived {
        return Err(MemoryError::AlreadyRetracted {
            attempted: fact.address().to_string(),
        });
    }
    if fact.is_retraction() {
        return refuse(
            "it is itself a retraction. A retraction is the last word on what it takes back; \
             retracting one would be the reversal the one-way rule exists to forbid. If the \
             retraction was a mistake, capture what is so now as a new record"
                .to_string(),
        );
    }
    Ok(())
}

/// The record a retraction leaves behind: **a dated record of its own**, homed
/// with the record it takes back and naming it by address.
///
/// **Two rows rather than one, and this is what an append-only substrate looks
/// like in miniature.** The reason is not written into the row being retracted,
/// because that row is what somebody wrote and a later act does not get to
/// rewrite it. Taking something back is itself a thing that happened, on a day,
/// so it is recorded the way everything else that happened is. The two then
/// read as one story: the retracted row is marked, and the row beside it says
/// why.
///
/// Inference, like any other claim jojobot did not hear from the user
/// directly. The retraction is a real act either way — what is a hypothesis is
/// the REASON, and defaulting a reason to testimony would bless the retracting
/// agent's own account of itself.
///
/// **The reason is optional**, and when it is absent the record says that
/// rather than inventing one. A row still needs content, so there is a
/// sentence here either way; this one states only the act and the absence,
/// which is the whole of what jojobot knows when nobody said why.
pub fn retraction_of(
    target: &Fact,
    reason: Option<&str>,
    date: Date,
) -> Result<NewFact, MemoryError> {
    check_retractable(target)?;
    let reason = reason.map(str::trim).filter(|r| !r.is_empty());
    if let Some(reason) = reason {
        validate_content(reason)?;
    }
    let content = match reason {
        Some(reason) => normalize_content(reason),
        None => "retracted; no reason was given".to_string(),
    };
    Ok(NewFact {
        // **The link is written here, by jojobot, and never by a caller** — a
        // retraction that pointed wherever its author said would be a way to
        // mark somebody else's record taken back. That is why the key is
        // reserved; see [`reserved_key`].
        //
        // **No separate existence screen runs on this value, and none is
        // missing.** `target` is the record `retract`'s own caller read
        // successfully, in the transaction that is about to write this
        // account beside it — `target.address()` names a row that
        // demonstrably exists at the moment this call is made. A screen here
        // would check a value nothing between the read and this write can
        // change.
        fields: [(RETRACTS.to_string(), target.address().to_string())]
            .into_iter()
            .collect(),
        ..NewFact::about(target.subject.clone(), content, date)
    })
}

/// **The dated account a merge writes on the survivor.**
///
/// Built here rather than in each store, exactly as [`retraction_of`] is, so
/// the two stores cannot come to disagree about what the record of a fold looks
/// like.
pub fn merge_account(
    folded: &EntityId,
    survivor: &EntityId,
    reason: Option<&str>,
    date: Date,
) -> Result<NewFact, MemoryError> {
    let reason = reason.map(str::trim).filter(|r| !r.is_empty());
    if let Some(reason) = reason {
        validate_content(reason)?;
    }
    let content = match reason {
        Some(reason) => normalize_content(reason),
        None => format!("folded {folded} into this thing; no reason was given"),
    };
    Ok(NewFact {
        // Written by jojobot and never by a caller — see [`reserved_key`].
        //
        // **No separate existence screen runs on this value, and none is
        // missing.** `merge`'s own caller has already matched both `folded`
        // and `survivor` against the live entity index, by identity, in the
        // same transaction this account is about to land in — this is not a
        // handle resolved or transformed since, it is the exact value just
        // checked. A screen here would check a value nothing between that
        // check and this write can change.
        // **It says what jojobot did, so it takes no slot** under a record
        // ceiling (see [`capacity::ENGINE_RECORD`]): the records that arrive are
        // the only ones a merge adds that a writer chose.
        fields: [
            (MERGED_FROM.to_string(), folded.to_string()),
            (capacity::ENGINE_RECORD.to_string(), "merge".to_string()),
        ]
        .into_iter()
        .collect(),
        ..NewFact::about(survivor.clone(), content, date)
    })
}

impl Fact {
    /// This fact's global address — returned with every read precisely so the
    /// caller can turn around and edit it.
    pub fn address(&self) -> FactAddress {
        FactAddress::new(self.home.clone(), self.id.clone())
    }
}

/// **What an entity's own row held after one write of it** — the keys the
/// `entity` row carries, as that write left them. Aliases are the whole set in
/// order, and `prose` the whole page.
///
/// `parent` and `merged_into` name the thing as it is called now, not as the
/// write held it, because everything that points at a thing stores its
/// permanent id and a rename must not leave an old version naming a handle
/// nothing answers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntitySnapshot {
    /// The kind, as a token.
    pub kind: String,
    /// The display name.
    pub name: String,
    /// Where the entity came from.
    pub source: String,
    /// The cross-link to the task layer, when there was one.
    pub crm: Option<String>,
    /// The entity this one sat under.
    pub parent: Option<EntityId>,
    /// The boot tier, as a token.
    pub boot: String,
    /// Why it was archived, while it was.
    pub archived_reason: Option<String>,
    /// When it was archived, while it was.
    pub archived_at: Option<String>,
    /// The entity it was folded into, once it was.
    pub merged_into: Option<EntityId>,
    /// Every other name it answered to.
    pub aliases: Vec<String>,
    /// The page: everything neither metadata nor claims.
    pub prose: String,
}

/// **One write of an entity's own row**, as the store kept it.
///
/// Mirrors [`ClaimWrite`]: the same ordinal counted from one, the moment the
/// write happened, the session that made it. The entity row stays the
/// projection and answers every current read; this is what that projection
/// leaves out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityVersion {
    /// **Which write this is, counting from one.**
    pub ordinal: usize,
    /// **The thing that wrote this version**, by the handle it answers to now.
    /// A thing's history holds the versions of every thing folded into it, and
    /// this tells which thing each one is.
    pub thing: EntityId,
    /// **When this write happened.**
    pub written_at: Option<jiff::Timestamp>,
    /// **The session that made this write**, when one did and the store kept
    /// it. `None` for a write no session made, and for one kept before the
    /// column existed.
    pub session: Option<String>,
    /// **What the row held after this write.** `None` for a write kept before
    /// the snapshot existed: the earlier values are gone, and nothing fills
    /// them in.
    pub snapshot: Option<EntitySnapshot>,
}

/// **One write of one claim — the substrate a claim read projects from.**
///
/// A claim's own row is a projection: every write of it is kept, and the claim
/// is its newest write. This is one of those writes, and a chain of them is
/// what a claim used to say before somebody corrected it.
///
/// **The address is the RECORD**, where a [`FieldWrite`]'s is the thing and the
/// key. A key's writes are counted across every record that touched it; a
/// claim's writes belong to one claim.
///
/// **A write says when it happened**, which is not when the claim first
/// entered the store: a claim taken in last April and corrected in September
/// has one first-recorded moment and two writes made months apart. Both
/// questions are real and each is answered by its own field —
/// [`Fact::inserted_at`] for the claim, [`ClaimWrite::written_at`] for the
/// write.
///
/// ⚠️ **It does not carry the record's fields.** Those are versioned by their
/// own substrate and by nothing here, so a claim's write reporting them would
/// report today's keys against words from a year ago.
///
/// **It carries [`Fact::refs`] and [`Fact::stands_for`] as each write had
/// them.** The tables that answer a current read hold current state only, so
/// each write keeps its own copy, and a write kept before the store did that
/// carries `None` rather than today's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimWrite {
    /// **Which write this is, counting from one.** The first write is what the
    /// claim first said, and the highest is what it says now.
    pub ordinal: usize,
    /// **When this write happened.**
    ///
    /// `None` for a write kept before the substrate recorded one — which is
    /// every write an older build appended. **It is left empty rather than
    /// filled from the claim**: a moment copied off the claim would report a
    /// year of corrections as one instant, and a wrong field is worse than an
    /// absent one.
    pub written_at: Option<jiff::Timestamp>,
    /// **The session that made this write**, when one did and the store kept
    /// it. `None` for a write kept before the column existed, and for a write
    /// no session made. The first write's session is the one
    /// [`settle_rewrite`] compares with.
    pub session: Option<String>,
    /// **The bot that made this write**, recorded at the write, beside the run. A
    /// run that has written nothing yet is behind no session row, so the bot is
    /// kept here and not found through the run. `None` for a write kept before the
    /// column existed, which is read through its run.
    pub bot: Option<EntityId>,
    /// What the claim said, at this write.
    pub content: String,
    /// What it said underneath, at this write.
    pub details: Option<String>,
    /// Who backed it then. A claim promoted from a guess to the operator's own
    /// word changes this, and the chain is where that shows.
    pub provenance: Provenance,
    /// How sure anybody was then.
    pub standing: Standing,
    /// Whether it stood then. Archiving is a write like any other, so the
    /// write that archived a claim is in the chain rather than beside it.
    pub status: FactStatus,
    /// The day the claim was made, as this write had it.
    pub recorded_at: Date,
    /// **The day the thing happened, as this write had it** — absent when this
    /// write said nothing about it.
    ///
    /// Versioned like everything else the write carries, or a claim that gained
    /// an event day in a later edit would read as one that always had it, and
    /// correcting a guessed day would read as correcting nothing.
    pub happened_at: Option<Date>,
    /// **The far end of the span, as this write had it** — see
    /// [`Fact::happened_through`]. Versioned for the same reason
    /// `happened_at` is.
    pub happened_through: Option<Date>,
    /// The edge it drew then, if it drew one.
    pub edge: Option<Edge>,
    /// What it was worked out from, as this write had it.
    pub derived_from: Option<FactAddress>,
    /// When somebody was to look at it again, as this write had it.
    pub stale_after: Option<Date>,
    /// **The receipt the claim carried at this write**, if it carried one.
    pub receipt: Option<Receipt>,
    /// **The app mark the claim carried at this write**, if it carried one.
    pub app_stamp: Option<crate::app::AppStamp>,
    /// **The entities the record pointed at, as this write had them** — see
    /// [`Fact::refs`]. `None` for a write kept before the store kept them,
    /// which says nothing was recorded, where `Some` of an empty list says the
    /// write pointed at nothing.
    pub refs: Option<Vec<EntityId>>,
    /// **The claims the record stood for, as this write had them** — see
    /// [`Fact::stands_for`]. `None` and `Some` of an empty list differ as they
    /// do for [`ClaimWrite::refs`].
    pub stands_for: Option<Vec<FactAddress>>,
}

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
            happened_at: fact.happened_at,
            happened_through: fact.happened_through,
            edge: fact.edge.clone(),
            derived_from: fact.derived_from.clone(),
            stale_after: fact.stale_after,
            receipt: fact.receipt.clone(),
            app_stamp: fact.app_stamp.clone(),
            refs: Some(fact.refs.clone()),
            stands_for: Some(fact.stands_for.clone()),
        }
    }
}

/// **What a retraction leaves behind: two rows, and both come back.**
///
/// The marked record and the account of why it was marked are one answer,
/// because they are one story — handing back only the mark would leave the
/// caller holding a record it could not explain, and handing back only the
/// account would not prove the mark landed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retraction {
    /// The row that was taken back: same id, same content, same place, now
    /// carrying [`FactStatus::Retracted`].
    pub retracted: Fact,
    /// The retraction itself — a dated event naming what it takes back.
    pub record: Fact,
}

/// **What a merge did** — the survivor as it now stands, the handle that was
/// folded into it, and the dated account of the act.
///
/// The account is a claim like any other, written on the survivor: a merge is
/// the one act here that genuinely destroys structure, so what happened has to
/// be readable from the thing it happened to, long after anybody remembers
/// doing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merge {
    /// The thing that survived, as it stands after the fold.
    pub survivor: Entity,
    /// **The handle that was folded away.** Its row is still there, marked, and
    /// still resolves — see [`Entity::merged_into`].
    pub folded: EntityId,
    /// The dated account of the act, written on the survivor.
    pub record: Fact,
    /// How many claims are served from the survivor now. **Zero is an ordinary answer** — folding an
    /// empty duplicate is exactly the repair this verb exists for.
    pub rehomed: usize,
}

/// **A merge as an appended event** (decision log 292, card 2248): which thing
/// was folded into which, when, in which run, and where each of the folded
/// thing's claims went. The event is written with the fold and never changes.
///
/// A claim's address is local to the thing that holds it, so both sides own an
/// `f1`; the folded thing's claims therefore take new numbers under the
/// survivor, and [`MergeEvent::claims`] is the map from the old number to the new
/// one. [`Memory::moved_address`] reads it, so an address handed out before the
/// merge still names its claim afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeEvent {
    /// The handle that was folded away, as it is served today.
    pub folded: EntityId,
    /// The handle that survived, as it is served today.
    pub survivor: EntityId,
    /// When the fold landed.
    pub merged_at: jiff::Timestamp,
    /// The run that made the merge, when it had one.
    pub session: Option<String>,
    /// Each claim the folded thing held: its local id there, then its local id
    /// under the survivor. Oldest first.
    pub claims: Vec<(FactId, FactId)>,
}

/// **Name on each survivor the things that were folded into it.** A merge carries
/// no name: the folded thing keeps its own, and the survivor answers to them
/// because the stores set [`Entity::folded_names`] from the folds when they list.
/// The names come in the handle order of the folded things, each with its display
/// name first and then its aliases, so every store gives the same order. A name the survivor already answers to is
/// left out, compared without regard to case, and so is a name repeated within
/// the list. A thing that was itself folded away is named for nobody. Shared by
/// every store so a fold gives the same answer in each.
pub fn with_folded_names(entities: &mut [Entity]) -> Result<(), claim_walk::MergeLoop> {
    let mut survivors: Vec<EntityId> = Vec::new();
    for row in entities.iter() {
        if let Some(into) = &row.merged_into
            && !survivors.contains(into)
        {
            survivors.push(into.clone());
        }
    }
    for survivor in survivors {
        let mut folded = folded_into(&survivor, entities)?;
        // One order in every store, whatever order the rows were listed in.
        folded.sort();
        let named: Vec<String> = {
            let Some(own) = entities
                .iter()
                .find(|row| row.id == survivor && row.merged_into.is_none())
            else {
                continue;
            };
            let mut seen: Vec<String> = std::iter::once(own.name.as_str())
                .chain(own.aliases.iter().map(String::as_str))
                .map(str::to_lowercase)
                .collect();
            let mut named = Vec::new();
            for id in &folded {
                let Some(row) = entities.iter().find(|row| &row.id == id) else {
                    continue;
                };
                for name in
                    std::iter::once(row.name.as_str()).chain(row.aliases.iter().map(String::as_str))
                {
                    let key = name.to_lowercase();
                    if !seen.contains(&key) {
                        seen.push(key);
                        named.push(name.to_string());
                    }
                }
            }
            named
        };
        if let Some(row) = entities.iter_mut().find(|row| row.id == survivor) {
            row.folded_names = named;
        }
    }
    Ok(())
}

/// The result of a write that names an entity: it either happened, or the write
/// guard stopped it and is asking. Modelled as a value rather than an error so
/// every caller has to face the question — a blocked write is a decision the AI
/// owes, not a failure to log and move past.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Guarded<T> {
    /// No suspicion, or the caller had already resolved it: this is the record.
    Written(T),
    /// **Nothing was written.** The way out depends on the gate: a creation or a
    /// rename takes one of the candidates or the token this refusal minted
    /// (which never clears an exact handle); a write that only *names* an entity
    /// takes an existing handle or an [`add_entity`](Memory::add_entity) first,
    /// because it cannot create one. `candidates` may be empty — an unrecognized
    /// handle is blocked whether or not anything resembles it.
    Blocked {
        /// The handle the caller tried to write.
        attempted: EntityId,
        /// What the guard found, strongest first.
        candidates: Vec<guard::EntityMatch>,
    },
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

/// **What a write already produced, when [`MemoryError::FoldBehind`] carries
/// it instead of returning it directly.**
///
/// The refresh that runs after a write can fail without the write itself
/// having failed — the row already landed in the store before the refresh
/// is attempted. `Landed` is what lets [`MemoryError::FoldBehind`] hand that
/// row back instead of discarding it: one variant per write this can happen
/// to, holding exactly what that write would otherwise have returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Landed {
    /// What [`Memory::capture`] or [`Memory::update_fact`] wrote.
    Fact(Box<Fact>),
    /// The captures of one call, committed together.
    Facts(Vec<Fact>),
    /// What [`Memory::add_entity_with_first_claim`] or
    /// [`Memory::update_entity_with_claim`] wrote: the thing and its claim.
    Creation(Box<(Entity, Fact)>),
    /// What [`Memory::retract`] wrote.
    Retraction(Box<Retraction>),
    /// What [`Memory::merge`] did.
    Merge(Box<Merge>),
}

/// Why a memory operation failed. Adapters map their transport/parse errors into
/// these; the domain and the MCP layer speak only this vocabulary.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MemoryError {
    /// The owner and chart heads are the callers that may change a role object.
    #[error("the role '{role}' may only be changed by its owner or a chart head")]
    HandleDeclined {
        role: EntityId,
        reparent: bool,
        allowed: Vec<EntityId>,
    },
    /// The instance's operator must stay a person.
    #[error("renaming '{from}' to '{to}' would unseat the operator")]
    RenameWouldUnseatTheOperator { from: EntityId, to: EntityId },
    /// Moving a box into or out of the person kind changes its readers.
    #[error("renaming '{from}' to '{to}' would change who may read its mailbox")]
    MailboxRenameWouldChangeWhoMayRead { from: EntityId, to: EntityId },
    /// A different box already wears the name the destination would take.
    #[error("renaming '{from}' to '{to}' would collide with mailbox '{name}'")]
    MailboxRenameWouldCollide {
        from: EntityId,
        to: EntityId,
        name: String,
        owner: EntityId,
    },
    /// A mailbox read error keeps its lane's error shape and retry word.
    #[error("{0}")]
    MailboxRead(Box<crate::mailbox::MailboxError>),
    /// The commit may have landed, but no result can be reconstructed.
    #[error("{}", crate::request::INDETERMINATE_WRITE)]
    Indeterminate,
    /// The claim is malformed for storage (empty, or spans multiple lines).
    #[error("bad claim: {0}")]
    InvalidFact(String),
    /// The subject id is not a well-formed entity id (see [`validate_subject`]).
    /// Treated as adversarial: it never reaches the store.
    /// **The refusal carries its own reason**, because there are three and they
    /// have three repairs: the handle is not shaped like one, the kind set was
    /// never loaded, or nobody declared that kind. **It does not recite a list
    /// of kinds**: the set is data, so a sentence naming ten of them is one
    /// that goes stale the first time an instance declares an eleventh.
    #[error("invalid entity id {0}")]
    InvalidSubject(String),
    /// **A write onto a week of usage.** A week is computed from the history of
    /// runs when it is read and held in no store, so nothing is written to it and
    /// no such record is made.
    ///
    /// Apart from [`InvalidSubject`](Self::InvalidSubject) because the repair is
    /// the read, not a fixed copy of the same call: the answer must not tell the
    /// caller to send the call again.
    #[error(
        "'{0}' is a week of usage, computed from the history of runs when it is read, so \
         nothing is written to it and no such claim is made. Read it with recall: name the \
         handle as the subject, or ask view: usage"
    )]
    WeekOfUsageWritten(EntityId),
    /// **Nothing loaded the kind set, so no handle can be read** — including
    /// the most ordinary handle in the store.
    ///
    /// Apart from [`InvalidSubject`](Self::InvalidSubject) because the repair
    /// is a different act by a different person (rule 68). That one says the
    /// call carries something wrong and the caller fixes it. This one says the
    /// call is fine: the set is loaded at startup, no verb re-reads it, and
    /// what repairs it is a person restarting the server. Telling a caller to
    /// send the same call again here is advice that cannot succeed.
    ///
    /// `attempted` carries the handle that could not be read, when one was
    /// named. A read that failed on stored rows has no single handle to blame,
    /// and blaming one would be a guess.
    #[error("{}{}", attempted_handle(attempted), kinds::NotAKind::SetNeverLoaded)]
    KindsNeverLoaded {
        /// The handle that could not be read, if the call named one.
        attempted: Option<String>,
    },
    /// A fact address didn't parse (see [`FactAddress::parse`]).
    #[error("bad claim address '{0}': expected kind:slug#local-id, e.g. person:alpha#f3")]
    InvalidAddress(String),
    /// An entity field is malformed for storage (empty, multi-line, or carrying
    /// markdown that would break out of its frontmatter line).
    #[error("invalid entity: {0}")]
    InvalidEntity(String),
    /// The edge doesn't hold: a shape without an object (or the reverse), or an
    /// object of the wrong kind for its shape.
    #[error("invalid edge: {0}")]
    InvalidEdge(String),
    /// The search query can't be served as asked (see
    /// [`SearchQuery::validate`](search::SearchQuery::validate)).
    #[error("invalid query: {0}")]
    InvalidQuery(String),
    /// The type declaration is malformed for storage: no keys, a key named
    /// twice, or a name that is not one plain label (see
    /// [`validate_type`](types::validate_type)). **It never says a record is
    /// wrong** — nothing on this path checks a record against a declaration.
    #[error("invalid type: {0}")]
    InvalidType(String),
    /// **The name belongs to a type the software ships, and a caller cannot
    /// write over one.**
    ///
    /// Not a malformed call: the declaration is well formed and the name is
    /// real. A shipped type is closed — a caller can neither extend it, shrink
    /// it nor replace it — so the way forward is a name of the caller's own,
    /// never the same call sent again.
    ///
    /// Apart from [`InvalidType`](Self::InvalidType) because the fix is
    /// different: that one says fix the declaration, this one says the
    /// declaration is fine and the name is not yours.
    #[error(
        "'{name}' is a type that ships with the software, and a shipped type is closed to callers"
    )]
    ShippedType {
        /// The type name that was declared.
        name: String,
        /// **What a caller's own declaration of this name held, when the
        /// software's write took it over.** `None` when nothing was ever
        /// displaced — the name was the software's from the start, or this
        /// store has no record of what a caller held. See
        /// [`types::Displaced`].
        displaced: Option<types::Displaced>,
    },
    /// **The text repeats what the software already supplies here.**
    ///
    /// Not a malformed call and not a permission problem: the write is well
    /// formed and the address is the caller's own to write. What it carries is
    /// the build's own half, which a caller gets by reading the resolved value
    /// and sending it back — the most ordinary thing a caller does, and the one
    /// that would freeze the build's words as this instance's.
    ///
    /// **The caller does not know this mechanism exists**, so the message says
    /// nothing about provisions, layers or composition. It says the text
    /// repeats what is already there and to send only what is being added.
    #[error(
        "this text repeats what the software already says here, so storing it would keep \
         today's wording after the software has moved on"
    )]
    RepeatsShipped,
    /// **The write would drop the thing below a type it already fits.**
    ///
    /// Not a malformed call: the edit is well formed and the record is real.
    /// What it would cost is a key the thing needs to go on being what it is,
    /// so the way forward is to leave the key where it is or to put its value
    /// somewhere the type can still see — never the same call again.
    #[error(
        "this would leave '{name}' incomplete on this thing: it needs {}",
        keys.join(", ")
    )]
    BreaksFit {
        /// The type that would stop being answered.
        name: String,
        /// The keys it names that the thing would no longer carry.
        keys: Vec<String>,
    },
    /// **The claim's resulting fields do not meet a rule a type declared.**
    ///
    /// The write is well formed. A type carries a `must`, one saved expression
    /// over a record's fields, and this record would stand without meeting it.
    /// The refusal names the type, the rule as it was written and the keys the
    /// rule names that the record does not carry, so the way forward is to
    /// send the same call with one of them.
    #[error(
        "this record does not meet the rule of '{name}': {rule}. {}",
        must::reason(missing, unmet)
    )]
    BreaksMust {
        /// The thing the claim is about, as its handle, or the claim's address for
        /// an edit.
        subject: String,
        /// The type whose rule it is.
        name: String,
        /// The rule, exactly as the declaration wrote it.
        rule: String,
        /// The keys the rule names that the record does not carry.
        missing: Vec<String>,
        /// What the rule asks of a key the record carries but holds the wrong
        /// value under, one sentence for each comparison that failed. Filled
        /// only when no key is missing. **A boxed slice and not a `Vec`**: the
        /// error is returned from many functions, and one more `Vec` here puts it
        /// over the size clippy holds an error to.
        unmet: Box<[String]>,
    },
    /// **The write would leave a rhythm holding `advances_from` and no cadence.**
    ///
    /// A cadence, a number of days or a calendar rule, says how long a cycle is,
    /// and `advances_from` says which date the next one counts from; with the
    /// policy alone there is no cycle to count. The loop is refused when it is
    /// made so the caller can send a cadence in the same call, rather than
    /// learning at its first check-in. A cadence alone is a whole schedule.
    #[error(
        "this would leave a rhythm holding '{held}' and no cadence ('{missing}' or '{}'), so \
         nothing could say when its next cycle falls due",
        crate::attention::RRULE
    )]
    BreaksSchedule {
        /// The schedule key the thing would hold.
        held: String,
        /// The schedule key it would lack.
        missing: String,
    },
    /// **A view asked as it stands narrows nothing.** Judged on the view and
    /// what the caller sent beside it, after the view's optional inputs are filled
    /// or dropped: no kind, subject, parent, overdue or readiness ask, type or
    /// key filter is left, so the call is a request for every record there is,
    /// which is not a question. `Narrowing` lists what would narrow it, and the
    /// refusal is built from that list.
    #[error("the view '{view}' narrows nothing as it is asked")]
    ViewNarrowsNothing {
        /// The view, by handle.
        view: String,
    },
    /// **A number in a numbered collection is already held.** The collection
    /// numbers its members by `key`, and a member of it already holds this
    /// number, archived or not: a number is never reused. There is no override:
    /// the way forward is the next free number, which this names.
    #[error("'{collection}' numbers its members by '{key}', and {holder} already holds {number}")]
    NumberTaken {
        /// The collection that numbers its members.
        collection: String,
        /// The key the members are numbered by.
        key: String,
        /// The number the write asked for.
        number: u64,
        /// The member that holds it.
        holder: String,
        /// The number the next member takes.
        next: u64,
    },
    /// **A number a collection issued once is not issued again.** A retraction
    /// took back the claim that gave `number`, so no member holds it, and the
    /// write asked for it. There is no override: the way forward is `next`.
    #[error(
        "'{collection}' numbers its members by '{key}', and {number} was issued before and taken back"
    )]
    NumberRetired {
        /// The collection that numbers its members.
        collection: String,
        /// The key the members are numbered by.
        key: String,
        /// The number the write asked for.
        number: u64,
        /// The number the next member takes.
        next: u64,
    },
    /// **The write would leave a number in a numbered collection that nobody
    /// holds.** A member of the collection held `number`, and after this write no
    /// member does: it was given a different number, took the key off, moved out
    /// of the collection, or was merged into a thing outside it. **A member keeps
    /// the number it holds**, so a number nobody holds could be handed to a
    /// different member and `<collection>/<number>` would name another one.
    /// There is no override. A retraction is the exception, and it is served on
    /// purpose: it takes back a record that should never have been written.
    #[error("{}", numbered::freed_words(.collection, .key, .number, .holder, .taken_back))]
    NumberFreed {
        /// The collection that numbers its members.
        collection: String,
        /// The key the members are numbered by.
        key: String,
        /// The number no member would hold.
        number: u64,
        /// The member that held it.
        holder: String,
        /// Whether `holder` only carries `number`, which a retraction took from a claim.
        taken_back: bool,
    },
    /// **A collection cannot be founded over members that already break its
    /// promise.** The write sets `numbers_by` on a thing whose descendants hold,
    /// under that key, a value that is no positive whole number or a number
    /// another of them holds. `members` names each, with what it holds. There is
    /// no override: the members are repaired first.
    #[error(
        "'{collection}' cannot number its members by '{key}': {}",
        members.join(", ")
    )]
    MembersBreakNumbering {
        /// The thing the write would make a collection.
        collection: String,
        /// The key the write would number by.
        key: String,
        /// Each member that breaks the promise, as `handle (value)`.
        members: Vec<String>,
    },
    /// **The value is no number, under a key a collection numbers by.** A
    /// numbered member holds a positive whole number in its one spelling.
    #[error(
        "'{collection}' numbers its members by '{key}', and '{value}' is no positive whole \
         number"
    )]
    NotANumber {
        /// The collection that numbers its members.
        collection: String,
        /// The key the members are numbered by.
        key: String,
        /// What the write put under the key.
        value: String,
    },
    /// **The write would leave a bot's boot over its size ceiling.**
    ///
    /// What a boot cannot cut — the essay's core, the snapshot, the charter,
    /// every carried rule's own words — already measures more than the
    /// ceiling allows. The boot never declines, so the refusal is made here,
    /// when the star or the seat count that would cause it is written.
    #[error(
        "this would leave the boot of '{subject}' with {floor} characters it cannot cut, over \
         the {budget} a boot may carry by {over}",
        over = floor - budget
    )]
    BootTooHeavy {
        /// The bot whose boot would be too heavy.
        subject: String,
        /// The size of what the boot cannot cut, once this write lands.
        floor: usize,
        /// What one boot may carry.
        budget: usize,
        /// What the floor is made of, each part with its size in characters,
        /// largest first, so a writer cuts where it helps.
        parts: Vec<(String, usize)>,
        /// **The characters the check kept back for the timestamp the store
        /// will give the new record**, over the narrowest it can render. Zero
        /// when the write was measured with no new record, such as a charter.
        /// A writer about this many characters short of the ceiling is
        /// refused for it, and this is how the refusal says so.
        stamp_margin: usize,
        /// **The longest purpose a filing may give while the boot is over its
        /// ceiling**, set only when the write is a rule filing refused because its
        /// purpose is longer. Without it the refusal reads as the floor's advice
        /// alone, which never says the purpose is the part to cut.
        purpose_cap: Option<usize>,
    },
    /// **A record the write would make cannot be read back whole in one
    /// answer.** The record as a read serves it, beside the rest of that
    /// answer, is over the answer ceiling. A read serves a record whole or not
    /// at all, so the write is refused instead of storing what no reader could
    /// receive.
    #[error(
        "this claim would be {size} characters as a read serves it, and the most one answer \
         can carry of a claim on '{subject}' is {room}"
    )]
    ClaimTooLarge {
        /// The thing the record is on.
        subject: String,
        /// The record as a read would serve it, in characters.
        size: usize,
        /// The most characters of one record the same read can carry.
        room: usize,
    },
    /// **A thing's own row cannot be read back whole in one answer.** Its name,
    /// aliases and folded fields, beside the rest of the answer, are over the
    /// answer ceiling, so no record on it could be served either.
    #[error(
        "'{subject}' would be {size} characters as a read serves it before any claim on it, \
         and the most one answer can carry of it is {room}"
    )]
    ThingTooLarge {
        /// The thing whose row is too big.
        subject: String,
        /// The row as a read would serve it, in characters.
        size: usize,
        /// The most characters of the row one answer can carry.
        room: usize,
    },
    /// **The write would put a value in a key that the key does not hold, on a
    /// thing that already fits the type.**
    ///
    /// The same loss as [`BreaksFit`](Self::BreaksFit) reached the other way:
    /// holding a key badly is not holding it, so the thing stops fitting. It
    /// is a variant of its own because the way forward is different — the key
    /// is not going anywhere and what has to change is the value.
    #[error("'{key}' holds {wanted} on anything that is a '{name}', and '{value}' is not one")]
    BreaksType {
        /// The type the thing would stop fitting.
        name: String,
        /// The other keys of the same type that would take this value, so the
        /// refusal can name where it belongs. Empty when none would.
        instead: Box<[String]>,
        /// The key whose value the type refuses.
        key: String,
        /// What the key was declared to hold, as the declaration spells it —
        /// `date`, or `reference:place`.
        wanted: String,
        /// What the write would have put there, so the caller sees what it
        /// sent rather than being told it was wrong.
        value: String,
    },
    /// **A mapping that gives a shipped status word another meaning.** The word
    /// is one of the five the software ships and it means itself on every
    /// instance, so the write is well formed and cannot land. The way forward is
    /// a word of the instance's own.
    #[error(
        "'{word}' is a shipped status word and means itself, so it cannot be mapped to '{value}'"
    )]
    RemapsShippedWord {
        /// The shipped word the write tried to map.
        word: String,
        /// What the write mapped it to.
        value: String,
    },
    /// The addressed fact doesn't exist, in an entity that does. Never
    /// auto-created, never guessed at — the live addresses come back so the
    /// caller can retarget. An address that misses on its *handle* is
    /// [`MemoryError::UnknownEntity`] instead: different mistake, different fix.
    #[error("no claim at '{attempted}'{}", live_addresses(nearest))]
    UnknownFact {
        /// The address that missed.
        attempted: String,
        /// Addresses that do exist, nearest first.
        nearest: Vec<String>,
    },
    /// **The text a find/replace was applied to changed before the edit was
    /// written.**
    ///
    /// The caller named no revision, so the one the edit was refused on is the
    /// one the call itself read, and a message about "the revision this edit was
    /// made against" would talk about something the caller never sent. Nothing
    /// was written. The way forward is to read the claim again and send the edit
    /// again.
    #[error(
        "the {field} of {address} changed while the edit was being applied; it is at revision \
         {current} now"
    )]
    TextChangedWhileEditing {
        /// The claim's address.
        address: String,
        /// The text the edit searched, `content` or `details`.
        field: String,
        /// The revision the claim is at now.
        current: usize,
    },
    /// **The words an edit looks for do not occur exactly once.**
    ///
    /// `found` is how many times they occur in the text the edit was applied
    /// to: 0 or two and more. Nothing was written. The caller is not looking at
    /// the text it thinks it is, or the words name more than one place.
    #[error(
        "the text to find occurs {found} times in the {field} of {address}, and it has to occur exactly once"
    )]
    TextEditMatches {
        /// The claim's address.
        address: String,
        /// The text searched, `content` or `details`.
        field: String,
        /// How many times the words occur in it.
        found: usize,
    },
    /// **The edit was made against a revision the claim has moved past.**
    ///
    /// The caller named the revision it read, and the claim has been written
    /// since. Nothing was written. The way forward is to read the claim
    /// again, see what the other write changed, and send the edit against the
    /// revision now current.
    #[error(
        "{address} is at revision {current}, and this edit was made against revision {expected}"
    )]
    StaleRevision {
        /// The claim's address.
        address: String,
        /// The revision the caller said it read.
        expected: usize,
        /// The revision the claim is at now.
        current: usize,
    },
    /// **The named object exists and belongs to another identity.**
    ///
    /// Deliberately not [`UnknownEntity`](MemoryError::UnknownEntity), which
    /// would be a lie that protects nothing: the caller is holding the handle,
    /// so denying the object exists hides no fact it does not already have and
    /// only makes every other answer less believable. **A caller has to be able
    /// to tell "you may not read this" from "there is nothing here", because
    /// the two ask for different next moves.**
    ///
    /// **It does not say whose.** Which identity holds a run is a fact about
    /// somebody else's work, and the caller only needs to know the object is
    /// not its own.
    #[error("'{attempted}' is not yours to read")]
    NotYours {
        /// The handle that was named.
        attempted: String,
    },
    /// **A thing's room is at capacity, and the write named nothing to
    /// drop.**
    ///
    /// Never the oldest thought silently pushed out: the point of a cap is
    /// that something must give when something arrives, and giving is the
    /// bound thing's own act, not jojobot's guess. The room rides on the
    /// refusal so naming a drop never costs a second round trip to see what
    /// is in it.
    #[error(
        "'{subject}'s room already holds {live} of {capacity}: a thought has to be given up first"
    )]
    RoomFull {
        /// The thing whose room is full — its own full handle, already
        /// carrying its kind, so nothing here assumes it is a bot.
        subject: String,
        /// How many live thoughts the room already holds.
        live: usize,
        /// The capacity itself.
        capacity: usize,
        /// The room's own contents, so the caller can choose without
        /// reading it separately.
        room: Vec<Fact>,
        /// **How many thoughts aged out of this count** — still there, still
        /// active, excluded from `live` and `room` alike. Named rather than
        /// silently absent: a caller comparing this refusal against what it
        /// captured before must be able to tell "the room is genuinely this
        /// small" from "some of it aged out of the count and is still
        /// there."
        aged_out: usize,
    },
    /// **A bot's rule seats are full, and the write would star one more rule
    /// (rule 591).** Never a rule silently pushed off: the writer unstars one of
    /// the seated rules first. The seated rules ride on the refusal, as
    /// [`MemoryError::RoomFull`]'s room does, so the choice costs no second
    /// read. See [`seats::refuses_a_star`].
    #[error(
        "'{subject}' has {starred} rules starred and {seats} seats: a rule has to be unstarred first"
    )]
    SeatsFull {
        /// The bot, as the caller named it.
        subject: String,
        /// How many seats the bot has.
        seats: usize,
        /// How many of its rules in force are starred now.
        starred: usize,
        /// The starred rules to choose among, oldest first.
        seated: Vec<Fact>,
    },
    /// **A thing holds as many live records as its ceiling allows, and the write
    /// would add past it.** See [`capacity::admit`]. The live records ride on the
    /// refusal, as [`MemoryError::RoomFull`]'s room does, so choosing which to
    /// rewrite or archive costs no second read.
    #[error(
        "'{subject}' already holds {live} live records of {limit}, and this write adds {adding}"
    )]
    OverCapacity {
        /// The thing, as the caller named it.
        subject: String,
        /// How many live records it holds now.
        live: usize,
        /// Its ceiling.
        limit: usize,
        /// How many records the write would add.
        adding: usize,
        /// Whether the thing set the ceiling itself, rather than its kind
        /// supplying it.
        from_setting: bool,
        /// The live records, so the caller can choose.
        records: Vec<Fact>,
    },
    /// **A key written by somebody its declaration does not license.**
    ///
    /// Never a kind question: the field is freeform on every subject already,
    /// and what makes this write refused is who is making it, relative to the
    /// thing it is about. A ceiling only holds if raising it costs something
    /// other than asking — see [`refuses_unlicensed_write`]. The refusal names
    /// who may make the write (rule 261).
    #[error("{}", key_not_yours(.subject, .key, *.may, .allowed))]
    KeyNotYours {
        /// The handle the write was about.
        subject: String,
        /// The key it tried to set.
        key: String,
        /// Who the key's declaration licenses.
        may: MayWrite,
        /// The bots that may make the write, when its relation names them.
        allowed: Vec<String>,
    },
    /// **A chart write that would put a bot under one of its own reports.**
    /// Refused whoever asks (decision log 381): the assistant has no manager,
    /// and a bot below it that named itself the assistant's manager would
    /// invert the chart.
    #[error(
        "naming '{manager}' as the manager of '{subject}' would put '{subject}' under one of \
         its own reports"
    )]
    ChartCycle {
        /// The bot whose manager was being written.
        subject: String,
        /// The manager the write named.
        manager: String,
    },
    /// **A merge that would carry a guarded key onto a thing the caller may not
    /// write it on.** Everything the duplicate holds moves to the survivor and
    /// folds there, so a caller that wrote a key on another thing, which is
    /// allowed, could merge that thing into one it may not write the key on.
    /// See [`refuses_merge_carrying`].
    #[error("{}", merge_carries(.duplicate, .survivor, .keys, *.may, .allowed))]
    MergeCarriesGuardedKeys {
        /// The handle that would be folded away, as it answers now.
        duplicate: String,
        /// The handle that would receive the keys.
        survivor: String,
        /// The guarded keys the duplicate carries, joined with a comma. Boxed
        /// to keep the error within the size a `Result` carries cheaply.
        keys: Box<str>,
        /// Who the first of those keys' declarations licenses.
        may: MayWrite,
        /// The bots that may place the keys on `survivor`, when the relation
        /// names them.
        allowed: Vec<String>,
        /// **Whether the caller may take the keys off `duplicate`**, asked of
        /// the licence a clear would meet, so a refusal names that route only
        /// when it opens.
        clear_opens: bool,
        /// **Whether the key was judged on `duplicate`** and not on `survivor`.
        /// True only when the duplicate is a bot request, whose own keys are
        /// judged on it. False when the request is the survivor.
        judged_on_duplicate: bool,
    },
    /// **A thought's body is over its container's cap.** See
    /// [`refuses_thought_over_cap`] — only ever raised on a write that
    /// leaves `subject` holding an active, connection-edged claim on
    /// itself; an ordinary claim of any length is never this.
    #[error(
        "'{subject}' holds a thought whose content and details are {len} characters together, \
         over its cap of {cap}: put the substance on the thing it points at, and keep the \
         thought itself short"
    )]
    ThoughtTooLong {
        /// The container whose room this thought would sit in.
        subject: String,
        /// How long the content and the details are together, in characters.
        len: usize,
        /// The cap it went over.
        cap: usize,
    },
    /// **A merge would bring more thoughts than the survivor's room holds.**
    /// See [`refuses_merge_into_room`]. The room rides on the refusal, as
    /// [`MemoryError::RoomFull`]'s does, so choosing what to archive costs no
    /// second read.
    #[error(
        "'{subject}'s room holds {live} of {capacity}, and this merge brings {incoming} more \
         thoughts"
    )]
    MergeOverfillsRoom {
        /// The survivor, as the caller named it.
        subject: String,
        /// How many live thoughts the survivor's room holds now.
        live: usize,
        /// The room's capacity.
        capacity: usize,
        /// How many thoughts the duplicate would bring.
        incoming: usize,
        /// The survivor's room as it stands.
        room: Vec<Fact>,
    },
    /// **A merge would bring a thought over the survivor's body cap.** See
    /// [`refuses_merge_into_room`].
    #[error(
        "'{subject}' would hold the thought {thought}, {len} characters long and over its cap \
         of {cap}"
    )]
    MergeThoughtTooLong {
        /// The survivor, as the caller named it.
        subject: String,
        /// Where the thought is now, on the duplicate, so it can be shortened
        /// there before the merge is tried again.
        thought: String,
        /// How long the content is, in characters.
        len: usize,
        /// The cap it went over.
        cap: usize,
    },
    /// **A role's own two fields, named on the ordinary caller-facing
    /// surface.** Never a kind question and never about who is asking: the
    /// claim path and the renewal path are the only writers, and both name
    /// these fields through the `Memory` trait directly rather than through
    /// a verb this guard sits in front of — see [`refuses_role_fields`].
    #[error("'{key}' is a role's lease field: claim the {role} role at boot, not here")]
    RoleFieldGuarded {
        /// The role whose field was named.
        role: String,
        /// The exact key that was named.
        key: String,
    },
    /// **A challenge named on the ordinary caller-facing surface.** The same
    /// refusal as [`MemoryError::VoucherIssued`], for the other engine-only kind
    /// — see [`crate::voucher::refuses_engine_only_write`].
    #[error("'{subject}' is a challenge: challenges are issued, not written")]
    ChallengeIssued {
        /// The challenge that was named.
        subject: String,
    },
    /// **A voucher named on the ordinary caller-facing surface.** Never a
    /// question of who is asking: the engine is the only writer of a voucher, and
    /// it writes through the `Memory` trait rather than through a verb this guard
    /// sits in front of — see [`crate::voucher::refuses_engine_only_write`].
    #[error("'{subject}' is a voucher: vouchers are issued, not written")]
    VoucherIssued {
        /// The voucher that was named.
        subject: String,
    },
    /// **A voucher names a right no code knows.** Refused rather than accepted
    /// and ignored: the behaviour of a right lives in the build — see
    /// [`crate::voucher::refuses_unknown_right`].
    #[error("no code knows the right '{right}'")]
    UnknownRight {
        /// The word that was named.
        right: String,
        /// The words that are known: the shipped rights, then the instance's.
        known: Vec<String>,
    },
    /// **A role is already held, freshly, by somebody else.** The claim
    /// path's own refusal, decided and enforced in the same act as the
    /// write it would otherwise race — see
    /// [`crate::session::claim_role`] and the store's own atomic check
    /// beside wherever it writes a role's two fields.
    #[error("'{role}' is held by '{holder}' until {until}")]
    RoleTaken {
        /// The role that was contested.
        role: String,
        /// Who holds it.
        holder: String,
        /// When the hold goes stale on its own, absent a renewal.
        until: jiff::Timestamp,
    },
    /// **A renewal or a release arrived for a role its sid no longer holds.**
    /// Not a failure of anything: the holder gave the role up, or somebody
    /// else holds it, and applying the write would lease the role to a session
    /// that is over. See [`crate::session::RoleMove`].
    #[error("'{role}' is not held by '{claimant}'")]
    RoleNotHeld {
        /// The role the write named.
        role: String,
        /// The session id it acted for.
        claimant: String,
    },
    /// The named entity doesn't exist. Same rule: report, never create.
    #[error("no entity '{attempted}'{}", nearest_handles(nearest))]
    UnknownEntity {
        /// The handle that missed.
        attempted: String,
        /// What the write guard found nearby.
        nearest: Vec<guard::EntityMatch>,
    },
    /// **Nothing was named to fold, because the two handles are one handle.**
    ///
    /// A fold has to have two sides. Folding a thing into itself would write an
    /// account of an act that did not happen and mark a row as forwarding to
    /// itself, which is a read that never lands.
    #[error("'{attempted}' cannot be folded into itself: name the other handle")]
    NothingToMerge {
        /// The handle that was given as both sides.
        attempted: String,
    },
    /// **A document was merged with something that is not a document.**
    ///
    /// Folding a document into a thing would leave sections that belong to no
    /// document, and folding a thing into a document would leave claims no
    /// reader of the document takes for sections. Two documents merge into one
    /// that holds both.
    #[error(
        "'{document}' is a document and '{other}' is not: a document merges only into \
         another document"
    )]
    DocumentMergedWithAThing {
        /// The handle that is a document.
        document: String,
        /// The handle that is not.
        other: String,
    },
    /// **A thing was folded into one of its own descendants.**
    ///
    /// The folded thing's children are served under the survivor, so a survivor
    /// below it would be served as its own parent. The way forward is to fold the
    /// other way, or to move the survivor out from under the thing first.
    #[error(
        "'{survivor}' sits below '{folded}': '{folded}' cannot be folded into its own \
         descendant"
    )]
    MergeIntoDescendant {
        /// The handle that would be folded away.
        folded: String,
        /// The handle it would be folded into, which sits below it.
        survivor: String,
    },
    /// **The row named was already folded into something else.**
    ///
    /// It is a forwarding row rather than a thing, so it is neither a side to
    /// fold nor a survivor to fold into. **Chains are refused rather than
    /// followed**: a forwarding row that points at another forwarding row stops
    /// answering in one hop, and every read that resolves a handle would have
    /// to walk an unbounded path to find out where it lands.
    #[error("'{attempted}' was already folded into '{into}': name '{into}' instead")]
    AlreadyMerged {
        /// The forwarding handle that was named.
        attempted: String,
        /// Where it forwards to — the handle to use instead.
        into: String,
    },
    /// **Nothing was named to rename.** The source and destination are one
    /// handle, and the call named no parent that differs from the one the
    /// thing already has — so nothing about the call would change anything.
    #[error(
        "'{attempted}' names no change: give a different handle, or a parent that differs from \
         the one it already has"
    )]
    NothingToRename {
        /// The handle that was given as both the source and the destination.
        attempted: String,
    },
    /// **The named handle is not gone — it moved.**
    ///
    /// Distinct from [`UnknownEntity`](Self::UnknownEntity): that is a
    /// handle nothing ever held, with nothing to point a caller toward but
    /// itself. This is a handle something held before a rename moved it —
    /// the caller's evidence is stale but real, so the way forward is naming
    /// what it is called now (rules 261, 262), never a bare miss that reads
    /// the same as a handle that never existed.
    #[error("'{attempted}' was renamed to '{now}': use '{now}' instead")]
    HandleMoved {
        /// The stale handle that was named.
        attempted: String,
        /// What it is called now.
        now: String,
    },
    /// **The named handle is real, and still cannot be moved.**
    ///
    /// Shared by `rename_entity` and `merge`, the two verbs that mutate a
    /// stored row rather than reading one: this is not
    /// [`UnknownEntity`](Self::UnknownEntity) — the handle names a record
    /// the build supplies, so it exists — and for a rename it is not
    /// [`HandleMoved`](Self::HandleMoved) either, since it never moved
    /// anywhere. A build-supplied record has no row: there is nothing under
    /// the handle for either verb to move, on this call or any other,
    /// whether it is named as a rename's source or as either side of a
    /// fold.
    #[error(
        "'{attempted}' is a thing the build supplies: it exists, and nothing is stored under it to move"
    )]
    SuppliedHandle {
        /// The build-supplied handle that was named.
        attempted: String,
    },
    /// **The addressed row is already archived, and that is the state the
    /// caller was asking for.**
    ///
    /// Apart from [`NotRetractable`](Self::NotRetractable) because the two
    /// refuse for opposite reasons. That one says the act cannot be performed
    /// on this row; this one says it has been. Answering a caller who asks for
    /// a retraction jojobot is already holding with "this did not happen and
    /// cannot happen" is false in both directions at once, and a caller acts on
    /// it: the record they wanted taken back is taken back, and they are told
    /// to treat it as live.
    ///
    /// **The row may have reached this state through an ordinary edit** — one
    /// that marked it archived rather than through `retract` — and that does
    /// not change the answer: whichever way it got here, retracting it again
    /// writes nothing.
    ///
    /// **Retract only.** A row refused an ordinary EDIT because it is
    /// archived is a different answer and keeps the other variant: there the
    /// caller asked for something else and the archived state is what stands
    /// in the way, not what they wanted.
    #[error("'{attempted}' is already archived")]
    AlreadyRetracted {
        /// The address that was aimed at.
        attempted: String,
    },
    /// **An entity, not a claim — [`archive_entity`](Memory::archive_entity)'s
    /// own answer to a second pass.** Same shape as
    /// [`AlreadyRetracted`](Self::AlreadyRetracted) and the same reason: the
    /// row jojobot holds is already the state the caller asked for, so a
    /// second archive writes nothing rather than overwriting the reason
    /// already on record. Archiving is one-way, matching a claim's own
    /// archived state: nothing takes an entity back out of it over this
    /// surface.
    #[error("'{attempted}' is already archived")]
    AlreadyArchived {
        /// The handle that was aimed at.
        attempted: String,
    },
    /// **An entity that was never archived, asked to be restored.** The row
    /// jojobot holds is already the state the caller asked for, so a restore
    /// writes nothing, the way a second archive writes nothing.
    #[error("'{attempted}' is not archived")]
    NotArchived {
        /// The handle that was aimed at.
        attempted: String,
    },
    /// **The addressed row cannot be taken back**, and `why` says which of the
    /// two remaining reasons it is: itself a retraction, or an ordinary fact —
    /// which is fixed in place rather than retracted.
    ///
    /// A refusal rather than a no-op: a caller who asked to retract something
    /// and got a shrug would reasonably believe it happened.
    #[error("cannot retract '{attempted}': {why}")]
    NotRetractable {
        /// The address that was aimed at.
        attempted: String,
        /// Which reason, in a sentence that names the way forward.
        why: String,
    },
    /// **A claim read out of a system of record did not say which one.**
    ///
    /// The provenance is the answer to *who backs this*; the source is the
    /// answer to *on what*, and this provenance is worth having only because it
    /// carries both. A token with no attribution reads back settled and cannot
    /// be reassessed by anybody later, which is the use it was asked for.
    #[error(
        "a claim read out of a system of record has to name it: give the field '{READ_FROM}' \
         the system that was read — and '{READ_REF}' what was read there, if you have it — or \
         capture it as an inference instead"
    )]
    UnsourcedObservation,
    /// A claim can only become testimony on the user's explicit confirmation.
    #[error(
        "promoting a claim to testimony requires the user's explicit confirmation \
         (confirmed_by_user); jojobot infers freely but never blesses on its own"
    )]
    UnconfirmedPromotion,
    /// **A content replacement named no provenance.**
    ///
    /// An edit that rewrites `content` and leaves `provenance` unnamed would
    /// carry an observation's source over words that system never held. Refused
    /// rather than silently kept: a caller who meant the same provenance says so
    /// again. The claim's own writing session and an inference are not asked.
    #[error(
        "another session cannot replace a claim's words without saying how they are known: give \
         'provenance' — testimony, observation or inference — even to say it is known as \
         before. Only an inference you rewrite keeps its provenance when you send none"
    )]
    UnstatedProvenance,
    /// **Testimony is not rewritten in place by a session that did not write it.**
    ///
    /// The words belong to whoever said them, and a run that restated the word
    /// `testimony` would go on naming the operator as the source of words they
    /// never said. The way to correct them leaves the original readable.
    #[error(
        "{address} is testimony from an earlier session, so its words, its details and its \
         fields are not rewritten in place: archive it with a reason (update_fact, status: archived, details), \
         then capture the corrected claim with derived_from naming it. The original stays \
         readable: recall the subject with history_record: {address}"
    )]
    TestimonyRewritten {
        /// The claim a rewrite of its words or its fields was refused on.
        address: String,
    },
    /// **A claim an app wrote is not rewritten in place by anyone.** The mark
    /// says the app recorded it, and a rewrite would keep the mark over words
    /// the app never sent.
    #[error(
        "{address} was recorded by an app, so its words, its details and its fields are not \
         rewritten in place: archive it with a reason (update_fact, status: archived, details), \
         then capture the corrected claim with derived_from naming it. The original stays \
         readable: recall the subject with history_record: {address}"
    )]
    AppClaimRewritten {
        /// The claim a rewrite of its words or its fields was refused on.
        address: String,
    },
    /// **A setting is not turned into an own field by a write that names it.** A
    /// record holds a key as a setting on its thing, and a write naming it as one
    /// of the record's own fields is refused rather than taking it off the thing
    /// unasked. (An own field named as a setting moves, and is not this.)
    #[error(
        "'{key}' on this record is held as {held}, and this call names it as {named}. To change \
         its value, send the same call with '{key}' under `sets` and not under `fields`. A \
         setting is not made an own field by naming it: to hold it as an own field instead, \
         clear it with clear_fields, which takes a key off whichever bag holds it, then write \
         it under `fields`"
    )]
    KeyInOtherBag {
        /// The key.
        key: String,
        /// How the record holds it now.
        held: &'static str,
        /// How this call names it.
        named: &'static str,
    },
    /// **An open claim was asked to be settled with no receipt.** Settling
    /// moves standing and never provenance, and what makes the move honest is
    /// the record of why: a check that ran, or the operator's confirmation.
    /// `confirmed_by_user` alone is no longer that record.
    #[error(
        "settling an open claim requires a receipt, one of two shapes: `check` (what was \
         checked, written so another agent can run it again) or `confirmed` (the operator \
         confirmed it: the day, and where, a message id or the session). A receipt records \
         that a check ran or that the operator said so; it does not run the check, and \
         settling never changes who backs the claim. confirmed_by_user no longer settles a \
         claim: it only moves one to testimony"
    )]
    UnreceiptedSettling,
    /// **A receipt was named on a claim that would stay open.** A receipt
    /// records why a claim was settled, so it is accepted with a move to
    /// settled, or on a claim that is settled already, and never on its own
    /// on an open one.
    #[error(
        "a receipt records why a claim is settled, so it goes with `standing: settled`: name \
         both, or send neither. A claim that is settled already takes a new receipt without \
         naming standing"
    )]
    ReceiptWithoutSettling,
    /// The store or its wire failed. An uncertain commit is
    /// [`Indeterminate`](Self::Indeterminate); a rejected concurrent write is
    /// [`Conflict`](Self::Conflict), which calls for a retry rather than repair.
    #[error("store error: {0}")]
    Store(String),
    /// **The store holds something a person has to repair.** It was reached and it
    /// answered, but what it holds is damaged: merge events that lead back to
    /// where they began, a row edited by hand into a shape no write makes. The
    /// same call sent again meets the same damage, so it is not
    /// [`Store`](Self::Store), which says the store could not be reached and that
    /// trying again is reasonable; and it is not
    /// [`Refused`](Self::Refused), which says the call broke a rule. Nothing the
    /// caller changes in the call helps.
    ///
    /// `what` names the damage and the things in it, as handles, for the person
    /// who repairs it. An adapter that keys things by an id names them by the
    /// handle they answer to before it answers.
    #[error("the store holds damage a person must repair: {what}")]
    StoredDamage {
        /// What is damaged and which things are in it.
        what: String,
    },
    /// **The store was reached and refused the write**: a rule it enforces
    /// itself (a key that would be held twice, a reference to nothing, a
    /// required value left out) stopped it. The word is the rule's kind and
    /// nothing else; the server's own account is logged and never crosses.
    ///
    /// **Not [`MemoryError::Store`].** That one says the store could not be
    /// reached and that trying again is reasonable. A refusal is the store
    /// answering promptly and correctly, and the same call sent again meets the
    /// same refusal. A caller told the store is down retries a write that can
    /// never land.
    #[error(
        "the store refused this write on a rule it enforces ({0}); nothing was written, and \
         sending the same call again will meet the same refusal"
    )]
    Refused(String),
    /// **A write collided with another that committed the same instant.**
    ///
    /// The store's own optimistic concurrency caught it before either write
    /// could corrupt the other: nothing here was written, the row is
    /// exactly as it was before the call, and the store itself is working —
    /// it answered promptly and correctly. Retrying is not a guess or an
    /// escalation: the same call, sent again, either lands cleanly against
    /// the now-current state or collides again for the same transient
    /// reason, and either way no person needs to look at anything.
    #[error(
        "this write collided with another that landed the same instant; nothing was written \
         here — the store is working, and retrying the same call is the right response to a \
         transient conflict rather than a mistake in what was sent"
    )]
    Conflict,
    /// **The write landed. Only the in-process fold that mirrors it could not
    /// be refreshed afterward.**
    ///
    /// An adapter that keeps a RAM projection of every thing's fields
    /// re-reads the one thing a write just touched, to keep that projection
    /// current (decision log 292). The write itself already committed
    /// before that re-read runs — there is no undo the store gives back —
    /// so a re-read that fails here must never be reported as the write
    /// having failed. `landed` carries what the write actually produced;
    /// `source` is why the re-read itself could not run.
    ///
    /// **Never [`search::Behind::Unscanned`].** That state means a half was
    /// never read at all; this is reached only after a write landed, which
    /// is the write-path route into [`search::Behind::Stale`] that type's
    /// own doc already names — a committed write whose re-read failed.
    #[error("wrote {landed:?}, but the fold could not be refreshed afterward: {source}")]
    FoldBehind {
        /// What the write produced — never discarded even though this is an
        /// error.
        landed: Landed,
        /// Always [`search::Behind::Stale`]; carried rather than hard-coded
        /// at every call site so a caller reads one value instead of
        /// assuming it.
        behind: search::Behind,
        /// Why the fold's re-read failed.
        #[source]
        source: Box<MemoryError>,
    },
}

/// Render the addresses that do exist. An entity that simply holds nothing says
/// so — trailing off into an empty list ("addresses here: ") named nothing,
/// pointed at nothing, and read like a bug in the server rather than an answer.
fn live_addresses(nearest: &[String]) -> String {
    if nearest.is_empty() {
        return "; it has no claims yet".to_string();
    }
    format!("; addresses here: {}", nearest.join(", "))
}

/// Name the handle a never-loaded refusal was reached through, when there is
/// one to name.
fn attempted_handle(attempted: &Option<String>) -> String {
    match attempted {
        Some(handle) => format!("'{handle}': "),
        None => String::new(),
    }
}

/// Render the guard's nearby candidates for an error message.
fn nearest_handles(nearest: &[guard::EntityMatch]) -> String {
    if nearest.is_empty() {
        return String::new();
    }
    let list: Vec<String> = nearest
        .iter()
        .map(|m| format!("{} ({})", m.handle, m.name))
        .collect();
    format!("; did you mean: {}", list.join(", "))
}

/// **What [`Memory::write_summary`] answers, when a store can answer it.**
///
/// Two counts and two moments — one pair per table a refresh has to read in
/// full when it cannot trust this instead. Equal to the summary a caller
/// cached from an earlier call, it means nothing has been written to either
/// table since; different, in either half, means something has.
///
/// **Coarser than the tables it summarises, on purpose.** It says nothing
/// about which entity or which claim changed, only that the store as a
/// whole did or did not — a refresh that skips a read skips all of it or
/// none of it, so a finer answer would buy nothing here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteSummary {
    /// How many entity writes the store has kept, and the latest one's
    /// moment — `None` when there have been none yet.
    pub entities: (i64, Option<jiff::Timestamp>),
    /// The same pair, for fact writes.
    pub facts: (i64, Option<jiff::Timestamp>),
    /// **The entity table's own content, hashed — never derived from
    /// `entities` above.** `entity_write` is written only on the path THIS
    /// application takes; a row removed or edited directly against the
    /// table it mirrors changes neither its count nor its latest moment,
    /// so a signal built from it alone cannot see rule 60's own supported
    /// path for a record to leave. `None` from a store with no cheap way
    /// to ask the table itself, which is what every store answered before
    /// this field existed.
    pub entity_hash: Option<String>,
    /// The same, for the fact table.
    pub fact_hash: Option<String>,
}

/// **What a set of texts asks to know about**: the badges of the stored marks they hold
/// and the handles they name, typed or bare. The one question a mention layer puts to the
/// store before it renders or resolves, in place of the whole roster.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    /// The badge of each stored mark.
    pub badges: std::collections::BTreeSet<String>,
    /// Each handle a text names, a numbered address included.
    pub handles: std::collections::BTreeSet<EntityId>,
}

impl Wanted {
    /// Whether the texts hold nothing a store could answer.
    pub fn is_empty(&self) -> bool {
        self.badges.is_empty() && self.handles.is_empty()
    }

    /// Ask for what another set of texts holds too.
    pub fn extend(&mut self, other: Wanted) {
        self.badges.extend(other.badges);
        self.handles.extend(other.handles);
    }
}

/// **What [`Memory::names`] answers**, in the shape the pure renderers take.
#[derive(Debug, Clone, Default)]
pub struct Names {
    /// The entity each wanted badge reads as, with every entity its forwarding chain
    /// reaches; the entity each wanted handle wears now; and the numbering marker of
    /// each numbered collection a wanted address names.
    pub known: Vec<Entity>,
    /// Write bindings for numbered or former addresses, including their numbering
    /// markers. A read leaves them out.
    pub members: Vec<Entity>,
    /// The wanted handles and numbered addresses that name nothing.
    pub missed: Vec<EntityId>,
    /// The State's suggestions for a missed address.
    pub offers: mention::Offers,
}

/// The Memory port — six verbs over entities and the facts about them. One real
/// adapter stands behind it in production; a fake stands behind it in
/// tests. Three invariants bind every adapter:
///
/// * **read-back** — a write succeeds only if reading it back through the read
///   path returns it, byte-identical. Writing is not recording.
/// * **the guard is on the write path** — every entity-touching write screens
///   against the index first, so it cannot be skipped by a caller who forgot.
/// * **never create on a miss** — an unknown address or handle errors, or comes
///   back blocked, with the nearest candidates. Guessing is how two people
///   become one; auto-provisioning is how one typo becomes a second person.
///   Only [`add_entity`](Memory::add_entity) brings an entity into existence.
#[jojobot_forward::port(callback = forward_memory, scope = "memory", uses(::jiff::civil::Date,))]
pub trait Memory: Send + Sync {
    /// Read a field from RAM only. `None` means no image; `Some(None)` means unset.
    /// Never falls back to a store read. Decorators forward this capability.
    fn image_field(&self, _entity: &EntityId, _key: &str) -> Option<Option<String>> {
        None
    }

    /// Create an entity. Kind-general: the handle carries the kind. Screened by
    /// the write guard, so this can come back [`Guarded::Blocked`].
    async fn add_entity(&self, new: NewEntity) -> Result<Guarded<Entity>, MemoryError>;

    /// **Create an entity and write its first claim in one act.** The claim is
    /// about the entity being made and runs every guard a [`capture`](Memory::capture)
    /// runs. If the entity's own screen or any guard of the claim refuses, **nothing
    /// is made**: creation is intentional, and a thing with no claim behind a refused
    /// first write is a half-made thing.
    ///
    /// **The claim may carry [`NewFact::also_written`]**: records of the engine's own
    /// about the same thing, written in the same act, so a thing is born with them
    /// or not made. A wrapper forwards the claim whole and they travel with it.
    ///
    /// **A store that cannot do this refuses loudly rather than creating and then
    /// capturing.** A default that did the two writes in turn would leave an empty
    /// thing behind whenever the second refused, and a wrapper that forgot to
    /// forward this would serve that default in production without anyone seeing it.
    async fn add_entity_with_first_claim(
        &self,
        new: NewEntity,
        first: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        let _ = (new, first);
        Err(MemoryError::InvalidFact(
            "this store cannot create a thing and write its first claim in one act".into(),
        ))
    }

    /// **Record an app's event: create the event under its thread, write its
    /// first claim, and spend the app's attempt, in one act.** The attempt is
    /// the pair of the app and its attempt id. A repeat of an attempt that
    /// landed writes nothing and answers the first receipt; the same attempt
    /// with a different body (a different digest) writes nothing and is a
    /// conflict. Two calls racing on one attempt land one write.
    ///
    /// **A store that cannot do this refuses loudly**, for the reason
    /// [`add_entity_with_first_claim`](Memory::add_entity_with_first_claim) does.
    async fn record_app_event(
        &self,
        event: crate::app::AppEvent,
    ) -> Result<crate::app::AppOutcome, MemoryError> {
        let _ = event;
        Err(MemoryError::InvalidFact(
            "this store cannot record an app's event".into(),
        ))
    }

    /// **Edit an entity and write a claim that sets keys on it, in one act.** The
    /// claim is about the entity being edited and runs every guard a
    /// [`capture`](Memory::capture) runs. If the edit's own screen or any guard of
    /// the claim refuses, **nothing is written**: the edit is taken back with the
    /// claim, so a name is never changed under a claim that was refused.
    ///
    /// **A store that cannot do this refuses loudly rather than editing and then
    /// capturing**, for the reason [`add_entity_with_first_claim`](Memory::add_entity_with_first_claim)
    /// does.
    async fn update_entity_with_claim(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
        claim: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        let _ = (handle, patch, claim);
        Err(MemoryError::InvalidFact(
            "this store cannot edit a thing and write a claim about it in one act".into(),
        ))
    }

    /// **The companion claim of an edit, written alone.** It takes the route the
    /// claim of [`update_entity_with_claim`](Memory::update_entity_with_claim)
    /// takes, so the engine's own label on it is not a caller's key, and it
    /// chooses no entity: the layer that knows a record is supplied answers the
    /// edit with its own. It returns the fact and commits the act's request with
    /// it as the receipt.
    ///
    /// **A store that cannot do this refuses loudly**, for the reason
    /// [`add_entity_with_first_claim`](Memory::add_entity_with_first_claim) does.
    // TEMPORARY(9.3.4): goes with `capture_in`, when the edit and its claim become
    // one domain command.
    async fn capture_companion(&self, claim: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        let _ = claim;
        Err(MemoryError::InvalidFact(
            "this store cannot write the companion claim of an edit".into(),
        ))
    }

    /// **Take back a claim and write a claim about the same thing, in one act.**
    /// [`retract`](Memory::retract) with a companion claim, run as a capture runs
    /// it. If any guard of the retraction or of the claim refuses, **nothing is
    /// written**: the retraction is taken back with the claim. The companion is
    /// about the thing the retracted claim is about; any other subject is
    /// [`MemoryError::InvalidFact`].
    ///
    /// A withdrawal that changes a bot request's folded spec carries the next
    /// generation on this claim: a retracted claim's keys leave the thing, so the
    /// number rides on a live claim written in the same act.
    ///
    /// **A store that cannot do this refuses loudly rather than retracting and
    /// then capturing**, for the reason
    /// [`add_entity_with_first_claim`](Memory::add_entity_with_first_claim) does.
    // TEMPORARY(9.3.4) `q-934-jobless-writes-decided-by-old-route`:
    // prepare in the one writer batches the act and its number.
    async fn retract_with_claim(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
        claim: NewFact,
    ) -> Result<Guarded<(Retraction, Fact)>, MemoryError> {
        let _ = (address, reason, date, caller, session, claim);
        Err(MemoryError::InvalidFact(
            "this store cannot take back a claim and write another in one act".into(),
        ))
    }

    /// **Edit a claim and write a claim about the same thing, in one act.**
    /// [`update_fact`](Memory::update_fact) with a companion claim, run as a
    /// capture runs it. If any guard of the edit or of the claim refuses,
    /// **nothing is written**: the edit is taken back with the claim. The
    /// companion is about the thing the edited claim is about; any other subject
    /// is [`MemoryError::InvalidFact`].
    ///
    /// An archive that changes a bot request's folded spec carries the next
    /// generation on this claim: an archived claim's keys leave the thing, so the
    /// number rides on a live claim written in the same act. Answers the edited
    /// claim first and the companion second.
    ///
    /// **A store that cannot do this refuses loudly rather than editing and then
    /// capturing**, for the reason
    /// [`add_entity_with_first_claim`](Memory::add_entity_with_first_claim) does.
    // TEMPORARY(9.3.4) `q-934-jobless-writes-decided-by-old-route`:
    // prepare in the one writer batches the act and its number.
    async fn update_fact_with_claim(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
        claim: NewFact,
    ) -> Result<Guarded<(Fact, Fact)>, MemoryError> {
        let _ = (address, patch, caller, claim);
        Err(MemoryError::InvalidFact(
            "this store cannot edit a claim and write another in one act".into(),
        ))
    }

    /// **Merge one thing into another and write a claim about the survivor, in
    /// one act.** [`merge`](Memory::merge) with a companion claim, run as a capture
    /// runs it. If any guard of the merge or of the claim refuses, **nothing is
    /// written**: the merge is taken back with the claim. The companion is about
    /// the survivor; any other subject is [`MemoryError::InvalidFact`].
    ///
    /// A merge that changes a bot request's folded spec carries the next
    /// generation on this claim, so the number lands with the merge that made the
    /// spec it names. Answers the merge first and the companion second. **The
    /// merge is made in the session the claim names** ([`NewFact::session`]), so
    /// the act has one.
    ///
    /// **A store that cannot do this refuses loudly rather than merging and then
    /// capturing**, for the reason
    /// [`add_entity_with_first_claim`](Memory::add_entity_with_first_claim) does.
    // TEMPORARY(9.3.5) `q-935-merge-admission-in-the-one-writer`:
    // prepare in the one writer batches the act and its number.
    async fn merge_with_claim(
        &self,
        folded: &EntityId,
        survivor: &EntityId,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        claim: NewFact,
    ) -> Result<Guarded<(Merge, Fact)>, MemoryError> {
        let _ = (folded, survivor, reason, date, caller, claim);
        Err(MemoryError::InvalidFact(
            "this store cannot merge two things and write a claim in one act".into(),
        ))
    }

    /// **What a numbered collection adds to a read of it**: the key its members
    /// are numbered by and the number the next member takes (the largest held,
    /// archived members included, plus one). `None` for a thing that numbers
    /// nothing. An unknown handle is [`MemoryError::UnknownEntity`].
    ///
    /// Defaulted off [`list_entities`](Memory::list_entities) and
    /// [`fields`](Memory::fields), like [`children`](Memory::children): a layer
    /// over a store inherits an answer from its own reads, and an adapter that
    /// can do better overrides it.
    async fn numbering_of(
        &self,
        entity: &EntityId,
    ) -> Result<Option<numbered::Numbering>, MemoryError> {
        numbered::numbering_of(self, entity).await
    }

    /// **The numbers a collection holds, as handles, for a miss on
    /// `<collection>/<N>`**: one match for each number held, each with the
    /// member's name. Empty when the handle is no numbered handle or its
    /// collection numbers nothing, so the ordinary near-miss screen answers.
    /// Defaulted off the same reads as [`numbering_of`](Memory::numbering_of).
    async fn numbers_held(&self, asked: &EntityId) -> Result<Vec<guard::EntityMatch>, MemoryError> {
        numbered::numbers_held(self, asked).await
    }

    /// **The numbered collection a thing is**, read through the trait: the key
    /// it carries and every descendant's value under that key. The one read
    /// both defaults above stand on.
    async fn numbered_scope(
        &self,
        collection: &EntityId,
        all: &[Entity],
    ) -> Result<Option<numbered::Numbered>, MemoryError> {
        let held = self.fields(collection).await?;
        let Some(key) = held
            .get(numbered::NUMBERS_BY)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
        else {
            return Ok(None);
        };
        let mut fields = BTreeMap::from([(collection.clone(), held)]);
        for member in numbered::descendants(collection, all) {
            if let Some(value) = self.fields(&member.id).await?.get(&key) {
                fields.insert(
                    member.id.clone(),
                    BTreeMap::from([(key.clone(), value.clone())]),
                );
            }
        }
        let retired = numbered::retired_read(self, collection, all, &key).await?;
        Ok(numbered::collection_of(collection, all, &fields, &retired))
    }

    /// Every entity jojobot knows, optionally filtered to one kind.
    async fn list_entities(&self, kind: Option<EntityKind>) -> Result<Vec<Entity>, MemoryError>;

    /// **Every handle a thing used to answer to, before it does not any
    /// more.**
    ///
    /// One row per rename event, kept forever: a reference written under the
    /// first handle a thing ever wore has to keep resolving, and keeping only
    /// the newest former handle would break exactly that case, silently — a
    /// miss on a twice-renamed thing's first name would read no differently
    /// from a handle that never existed.
    ///
    /// **`rename_entity` writes here.** A store with no rename history
    /// answers empty, same as one that has never renamed anything — but that
    /// is an answer the store gives, not a default standing in for a call
    /// nobody wired. Required rather than defaulted: a decorator or a double
    /// that forwards every other method and forgets this one used to fall
    /// through to an empty answer that looked exactly like "no renames here"
    /// — the compiler now names every implementor instead.
    async fn former_handles(&self) -> Result<Vec<FormerHandle>, MemoryError>;
    /// **Where each folded value came from, and who backs it.**
    ///
    /// [`fields`](Memory::fields) says what a thing holds; this says which
    /// claim each of those values came from and what that claim's own
    /// certainty is. **A value the user stated and a value an assistant worked
    /// out arrive as the same string**, and until a reader can see the
    /// difference it has to treat both the same way.
    ///
    /// A key whose writes are summed is absent: no single write wins it, so
    /// there is no claim whose certainty is the answer — see [`FieldBacking`].
    ///
    /// Defaulted off [`fields`](Memory::fields) and
    /// [`history`](Memory::history), which between them hold everything this
    /// needs: an adapter that can read the writes in one go overrides it.
    async fn backing(
        &self,
        entity: &EntityId,
    ) -> Result<BTreeMap<String, FieldBacking>, MemoryError> {
        // **A key is only backed by one claim when one write wins it.** The
        // declarations say which keys those are, so they are read here rather
        // than assumed: a key whose writes are added together is every write at
        // once, and naming one of them would attach a certainty nobody stated
        // to a number nobody wrote.
        let declared = self.declared_types().await?;
        let mut backing = BTreeMap::new();
        for key in self.fields(entity).await?.into_keys() {
            if types::fold_of(&key, &declared) != types::Fold::Newest {
                continue;
            }
            let writes = self.history(entity, &key).await?;
            // The newest write that still stands is the one the fold kept.
            if let Some(write) = writes
                .iter()
                .rev()
                .find(|w| w.status == FactStatus::Active && w.value.is_some())
            {
                backing.insert(
                    key,
                    FieldBacking {
                        fact: write.fact.local.clone(),
                        provenance: write.provenance,
                        standing: write.standing,
                        note: write.note.clone(),
                        recorded_by: write.recorded_by.clone(),
                    },
                );
            }
        }
        Ok(backing)
    }

    /// **Which claims were worked out from this one** — lineage, walked from
    /// the source's end.
    ///
    /// A claim names the one claim it came from, and that pointer could only be
    /// followed downward: from a claim to what it rests on. This is the other
    /// direction, and it is the question somebody asks the moment a claim is
    /// taken back — **what did we build on this** — which had no answer at all.
    ///
    /// **Records of every status, retracted included**, exactly as the other
    /// reads on this port answer: a reader deciding what is true now filters
    /// for itself, and a reader asking what rested on a withdrawn claim needs
    /// the withdrawn ones most.
    ///
    /// Defaulted off [`list_entities`](Memory::list_entities) and
    /// [`recall`](Memory::recall): an adapter that can select on the pointer
    /// overrides it, and one that cannot is still correct.
    ///
    /// **An address written under a handle the thing no longer wears finds the
    /// same claims as the current one.** A pointer is read back naming its
    /// source by the handle the thing wears now, so the address is resolved
    /// through the thing's rename history, with [`resolve_handle`], before the
    /// pointers are compared.
    async fn built_on(&self, source: &FactAddress) -> Result<Vec<Fact>, MemoryError> {
        validate_subject(&source.home)?;
        let known = self.list_entities(None).await?;
        let former = self.former_handles().await?;
        let source = resolve_handle(&source.home, &known, &former)
            .map(|entity| FactAddress::new(entity.id.clone(), source.local.clone()))
            .unwrap_or_else(|| source.clone());
        let mut standing_on = Vec::new();
        for entity in &known {
            for fact in self.recall(&entity.id).await? {
                if fact.derived_from.as_ref() == Some(&source) {
                    standing_on.push(fact);
                }
            }
        }
        Ok(standing_on)
    }

    /// **The bots that have written a thought into a thread**, read for a write
    /// that sets the thread's ceiling. A thought is a claim on the bot drawing a
    /// `connection` edge at the thread; the claim counts whatever its status.
    /// **A bot that is archived writes nothing, so it is not a writer**: its
    /// thoughts stay where they are and it does not count.
    ///
    /// Defaulted off [`list_entities`](Memory::list_entities) and
    /// [`recall`](Memory::recall), like [`built_on`](Memory::built_on).
    async fn thought_writers(&self, thread: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        validate_subject(thread)?;
        let mut claims = Vec::new();
        for bot in self.list_entities(Some(EntityKind::BOT)).await? {
            claims.extend(self.recall(&bot.id).await?);
        }
        Ok(writers_in(thread, &claims))
    }

    /// **The things that hold `key` with a value its leaf's `test` passes**, the
    /// answer to one leaf of a filter without reading every thing to find it.
    /// Only things that stand in a default browse are answered, of `kind` when one
    /// is named, in handle order.
    ///
    /// **Exactly the things the leaf keeps**, asked of what a thing holds: the
    /// same reading of a value as [`Filter`](filter::Filter) makes, so a value
    /// that is no value of the type an ordering asks about does not match. A store
    /// that keeps its values by key answers from them; this default reads every
    /// thing ([`holders::holding_by_reading`]), and is the answer the others are
    /// held to. **A decorator over another store forwards this**, or the store
    /// beneath cannot answer it from what it keeps.
    async fn keys_holding(
        &self,
        key: &str,
        test: &filter::Test,
        kind: Option<EntityKind>,
    ) -> Result<Vec<EntityId>, MemoryError> {
        holders::holding_by_reading(self, key, test, kind).await
    }

    /// **The head of the things holding `key`, in the order its value places
    /// them**: the first `k` (and every thing tied with the `k`th), smallest first
    /// or largest first, each with the value it holds. `holds` says how the value
    /// is read, a date or a number; a thing whose value is no value of that type
    /// has no place and is not in the head. Only things of `kind` are placed when
    /// one is named, and with `among`, only those things. See
    /// [`holders::OrderedHead`].
    ///
    /// Defaulted to the full read ([`holders::head_by_reading`]) and forwarded by
    /// every decorator, like [`keys_holding`](Memory::keys_holding).
    async fn ordered_first_k(
        &self,
        key: &str,
        holds: types::ValueType,
        direction: filter::Direction,
        kind: Option<EntityKind>,
        among: Option<&[EntityId]>,
        k: usize,
    ) -> Result<holders::OrderedHead, MemoryError> {
        holders::head_by_reading(self, key, holds, direction, kind, among, k).await
    }

    /// **Which records point at this thing through a field**, whatever key
    /// they used.
    ///
    /// A reference key makes a value a link, and this is that link read from
    /// the far end: given a handle, the records elsewhere carrying it. The
    /// caller decides what the keys MEAN — this only says which records name
    /// it — so a reader after entitlements and a reader after anything else
    /// ask the same question and sort the answer themselves.
    ///
    /// **Records of every status**, superseded included, exactly as `recall`
    /// answers: a caller reading who points here is reading history as often
    /// as current truth.
    ///
    /// Defaulted off [`list_entities`](Memory::list_entities) and
    /// [`recall`](Memory::recall), like [`children`](Memory::children): an
    /// adapter that can find the holders without reading every entity
    /// overrides it, and one that cannot is still correct.
    async fn referring_to(&self, target: &EntityId) -> Result<Vec<Fact>, MemoryError> {
        validate_subject(target)?;
        let mut pointing = Vec::new();
        for entity in self.list_entities(None).await? {
            for fact in self.recall(&entity.id).await? {
                if fact_names_target(&fact, target) {
                    pointing.push(fact);
                }
            }
        }
        Ok(pointing)
    }

    /// The entities sitting directly under `parent` — **their handles, and
    /// nothing else.**
    ///
    /// Handles are the whole point. Zooming is the reason the tree exists, and
    /// a parent read that dragged its subtree along would be the silting it was
    /// built to stop: the caller descends deliberately, one level at a time,
    /// paying only for the branch it actually wants. Direct children only, for
    /// the same reason — a level, not a subtree.
    ///
    /// **Derived, never stored.** The pointer lives on the child
    /// ([`Entity::parent`]); this reads the other way down the same one edge,
    /// so a parent and its children cannot come to disagree about who is whose.
    ///
    /// An unknown parent is [`MemoryError::UnknownEntity`], never an empty
    /// list: "nothing is under it" and "there is no such thing" are different
    /// answers, and a caller that cannot tell them apart will read a typo as a
    /// leaf.
    ///
    /// Ordering carries no meaning — nothing records where a child sits among
    /// its siblings. The handles come back sorted only so that two reads of an
    /// unchanged store agree.
    ///
    /// Defaulted off [`list_entities`](Memory::list_entities), like
    /// [`scan_entity`](Memory::scan_entity): an adapter that can do better
    /// overrides it, and one that can't is still correct.
    async fn children(&self, parent: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        validate_subject(parent)?;
        let all = self.list_entities(None).await?;
        // **Three tiers (decision log 272), the same ones `graph::walk`
        // answers with**: a current handle names the parent directly, a
        // handle it used to wear resolves to what it is called now, and
        // only a handle nothing has ever answered to is a near-miss screen.
        let former = self.former_handles().await?;
        let resolved = match resolve_handle(parent, &all, &former) {
            Some(entity) => entity.id.clone(),
            None => {
                return Err(MemoryError::UnknownEntity {
                    attempted: parent.to_string(),
                    nearest: guard::screen(parent, &[], &all),
                });
            }
        };
        let mut handles: Vec<EntityId> = children_in(&all, &resolved)
            .into_iter()
            .map(|e| e.id.clone())
            .collect();
        handles.sort();
        Ok(handles)
    }

    /// Edit an entity's metadata in place. Never the handle. A change to what it
    /// is **called** — its name or its aliases — is screened by the write guard
    /// just as a creation is (see [`screen_entity_patch`]), so this can come
    /// back [`Guarded::Blocked`]. An unknown handle is
    /// [`MemoryError::UnknownEntity`], never a create.
    async fn update_entity(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
    ) -> Result<Guarded<Entity>, MemoryError>;

    /// **Move a handle** — the verb [`EntityPatch`]'s own doc names and does
    /// not implement: a slug change, a retype, a reparent, or any two of the
    /// three together, since all three are the same act (rule 202: retype is
    /// a rename) — the id is one string and this replaces it.
    ///
    /// **What survives the move, on its own**: the badge (never touched —
    /// see [`Entity::badge`]), so every claim's home, every alias, and every
    /// mention or reference a reader resolves through
    /// [`resolve_handle`]/[`entity_wearing`] keeps answering, no rewrite
    /// anywhere (rule 243 — a move rewrites nothing, the path renders on the
    /// way out). **What this verb moves explicitly, because nothing else
    /// would**: every entity naming `from` as its parent is repointed to
    /// `to`, in the same write.
    ///
    /// **A journal beat and a mailbox message follow too (rule 260)**, on the
    /// same terms a mention does: [`crate::session::mention`] and
    /// [`crate::mailbox::mention`] resolve and render them exactly as this
    /// module's own [`mention`] does for a claim's words, and text stored
    /// before either existed was migrated once onto a badge, so this reaches
    /// it as well. The store's own commit history carries no caller text at
    /// all, so there is nothing in it for a rename to reach or fail to reach.
    ///
    /// **What does not follow, and never will**: a handle written as free
    /// prose that never used `@kind:slug` — nothing marks it as a link, so
    /// nothing resolves it. And a thing renamed and later folded into
    /// another resolves through its rename history to the folded row, one
    /// hop short of the survivor — a second, composing lookup this verb does
    /// not perform (a separate card owns that gap).
    ///
    /// `parent`: `None` leaves the current parent alone; `Some(handle)`
    /// reparents to it. There is no way to clear a parent through this verb —
    /// narrower than [`NewEntity::parent`] on purpose, since nothing has
    /// asked for it yet and a field that can be set but never cleared is
    /// smaller than the one that also carries the case nobody has used.
    ///
    /// **The destination faces the same gate a creation does**
    /// ([`guard::decide`]), with `from`'s own row excluded from the screen —
    /// otherwise the thing renames into a collision with its own old name.
    /// The near-miss shape is identical to [`add_entity`](Memory::add_entity)'s,
    /// override token included.
    ///
    /// Two handles that are one handle is
    /// [`MemoryError::NothingToRename`]. A `from` naming nothing this store
    /// ever held is [`MemoryError::UnknownEntity`]; a `from` that named
    /// something *before* an earlier rename moved it is
    /// [`MemoryError::HandleMoved`] instead — told where the thing went,
    /// never a bare miss indistinguishable from a handle that never existed.
    /// **A third answer for a third case**: a `from` naming a record the
    /// build supplies is real and has no row to mutate, which is neither of
    /// the above — [`MemoryError::SuppliedHandle`], never a claim that it
    /// moved to itself.
    async fn rename_entity(
        &self,
        from: &EntityId,
        to: &EntityId,
        parent: Option<EntityId>,
        date: Date,
        resemblance: crate::memory::Override<'_>,
        session: Option<&str>,
    ) -> Result<Guarded<Entity>, MemoryError>;

    /// **Archive an entity: out of every default read, reachable by handle.**
    /// Mirrors [`FactStatus::Archived`] on a fact — one switch, the reason in
    /// the operator's own words rather than an enumerated category, nothing
    /// deleted.
    ///
    /// **One-way, matching a claim's own archived state.** An entity already
    /// archived refuses a second pass with
    /// [`MemoryError::AlreadyArchived`] rather than overwriting the reason
    /// already on record — the same answer
    /// [`check_retractable`] gives a claim jojobot is already holding
    /// archived.
    ///
    /// **Cascades to what hangs off the entity, never to the entity's own
    /// claims or edges — those are read exactly as recorded.** Archiving
    /// says the SUBJECT is out of scope; it is never a claim that anything
    /// said about it was wrong.
    ///
    /// No near-miss screening: this does not touch what the entity is
    /// called, so there is nothing to collide with. `id` naming a build-
    /// supplied record, which has no row to mark, is
    /// [`MemoryError::SuppliedHandle`]; naming a row already folded into
    /// another is [`MemoryError::AlreadyMerged`], for the same reason a
    /// forwarding row is not a thing to rename; naming nothing at all is
    /// [`MemoryError::UnknownEntity`].
    async fn archive_entity(
        &self,
        id: &EntityId,
        reason: &str,
        session: Option<&str>,
    ) -> Result<Entity, MemoryError>;

    /// **Bring an archived entity back into every default read**, and say what
    /// it was archived for: the entity as it stands now, and the archive it was
    /// taken out of.
    ///
    /// Archiving touched only the entity's own state, never its claims, edges or
    /// children, so restoring clears that state and nothing else. The answer
    /// carries the archive it cleared because the row no longer does: whoever
    /// restores has to be able to record what was undone.
    ///
    /// An entity that is not archived is [`MemoryError::NotArchived`], for the
    /// same reason a second archive is [`MemoryError::AlreadyArchived`]. A
    /// build-supplied record is [`MemoryError::SuppliedHandle`], a folded one
    /// [`MemoryError::AlreadyMerged`], and a name that answers to nothing
    /// [`MemoryError::UnknownEntity`].
    async fn restore_entity(
        &self,
        id: &EntityId,
        session: Option<&str>,
    ) -> Result<(Entity, Archived), MemoryError>;

    /// Write a fact and return it with the id its home assigned, its content
    /// normalized. The returned fact must be visible — byte-identical — to a
    /// subsequent [`recall`](Memory::recall) of its subject. **Both entities it
    /// names — the subject and an edge's object — must already exist**
    /// ([`guard::decide_existing`]); this verb never creates one, so a handle it
    /// cannot resolve comes back [`Guarded::Blocked`].
    async fn capture(&self, fact: NewFact) -> Result<Guarded<Fact>, MemoryError>;

    /// Capture one call's records together, or write none. Each continuation
    /// maps an item's index to the earlier heading whose local label it keeps.
    async fn capture_many(
        &self,
        facts: Vec<NewFact>,
        continuation_of: std::collections::BTreeMap<usize, usize>,
    ) -> Result<Guarded<Vec<Fact>>, MemoryError> {
        let _ = (facts, continuation_of);
        Err(MemoryError::InvalidFact(
            "this store cannot capture several records in one act".into(),
        ))
    }

    /// Read back every fact belonging to `subject`, in an unspecified order:
    /// facts *about* it, and facts **homed in its doc** whatever their subject
    /// column says. Home-doc membership counts because a mistyped subject cell
    /// must not be able to hide a doc's own rows from the entity whose page they
    /// sit on. Each carries its [`FactAddress`] — that is what makes them
    /// editable, and it is how such a row gets repaired.
    async fn recall(&self, subject: &EntityId) -> Result<Vec<Fact>, MemoryError>;

    /// Edit one addressed fact in place (fix-the-source). An unknown address is
    /// [`MemoryError::UnknownFact`], never a create. A patch that attaches an
    /// **edge** names an entity, so it faces the write guard and can come back
    /// [`Guarded::Blocked`] — an edit is a write like any other.
    ///
    /// **A retracted row is not editable**, by anyone, for anything: that is
    /// where one-way is actually enforced, since a status flip back to active
    /// would otherwise be an ordinary patch away.
    ///
    /// **`caller` is who is making the edit** — see
    /// [`refuses_unlicensed_change`] and [`refuses_room_overflow`], run
    /// atomically with the write they gate: an edit that would change the
    /// caller's own folded ceiling, or leave its own room over capacity, is
    /// refused rather than landed and reported.
    async fn update_fact(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
    ) -> Result<Guarded<Fact>, MemoryError>;

    /// **Every write of one key on one thing, oldest first** — what the
    /// ordinary read projects away.
    ///
    /// A read answers with current truth: one value per key, the newest write.
    /// This answers with the writes behind it, so the same data serves both
    /// questions — what the key holds now, and every time it was written. The
    /// count is the answer to "how many times", which is why the address is the
    /// thing and the key ([`FieldWrite`]) rather than a record's id.
    ///
    /// A key nobody has written is an empty list, not a miss: the thing exists
    /// and nothing was recorded under that key. An entity that does not exist
    /// is [`MemoryError::UnknownEntity`], exactly as [`recall`](Memory::recall)
    /// answers one.
    async fn history(&self, entity: &EntityId, key: &str) -> Result<Vec<FieldWrite>, MemoryError>;

    /// **Every write of one CLAIM, oldest first** — what the ordinary read
    /// projects away.
    ///
    /// A read answers with the claim as it now stands, which is its newest
    /// write. This answers with the writes behind it, so a session can see what
    /// a claim used to say before somebody corrected it — and can tell a claim
    /// nobody ever made from one somebody made and corrected.
    ///
    /// The address is a record's ([`FactAddress`]), where
    /// [`history`](Memory::history) is asked of a thing and a key. **A claim
    /// that stands has at least one write**, so an empty answer is a store
    /// whose substrate was never filled rather than an ordinary state.
    ///
    /// An address whose home is no entity is [`MemoryError::UnknownEntity`] and
    /// one naming no record on a real entity is [`MemoryError::UnknownFact`],
    /// exactly as every other addressed verb answers them: "there is no such
    /// record" and "the record says nothing" are different answers.
    async fn claim_history(&self, address: &FactAddress) -> Result<Vec<ClaimWrite>, MemoryError>;

    /// **Every write of one ENTITY's own row, oldest first** — what the
    /// ordinary read projects away: the name, aliases, prose and archive state
    /// it held before somebody changed them, and the session that changed them.
    ///
    /// Asked of a thing by handle, where [`claim_history`](Memory::claim_history)
    /// is asked of a record. A handle that names nothing is
    /// [`MemoryError::UnknownEntity`].
    ///
    /// **A store that cannot answer refuses loudly**, for the reason
    /// [`add_entity_with_first_claim`](Memory::add_entity_with_first_claim)
    /// does: a wrapper that forgot to forward this would otherwise answer "no
    /// writes" for every thing.
    async fn entity_history(&self, entity: &EntityId) -> Result<Vec<EntityVersion>, MemoryError> {
        let _ = entity;
        Err(MemoryError::InvalidQuery(
            "this store keeps no history of an entity".into(),
        ))
    }

    /// **The keys of one record that stay on it**: each key whose newest write on
    /// the record was made under a class that does not reach the thing
    /// ([`reaches_the_thing`]). A receipt reads this to say which keys reached the
    /// thing and which did not, from the class the store kept rather than from a
    /// list of key names.
    ///
    /// The keys that only DESCRIBE their record are not in it: no class marks
    /// them, the type that declares them does. A record that holds no key, or
    /// whose keys all reach, answers with the empty set.
    ///
    /// ⚠️ **Defaulted to the empty set so a test double need not answer it, and a
    /// decorator must forward it:** one that leaves it to the default serves "every
    /// key reached" in production. The contract holds each decorator to that.
    async fn keys_kept_off_the_thing(
        &self,
        _address: &FactAddress,
    ) -> Result<std::collections::BTreeSet<String>, MemoryError> {
        Ok(std::collections::BTreeSet::new())
    }

    /// **Every write of every claim on one entity, in one round trip** — the
    /// batched sibling of [`claim_history`](Memory::claim_history), keyed by
    /// each claim's local id.
    ///
    /// A reader that wants one entity's whole write history (a reindex
    /// building a searchable trace of every claim's earlier wordings, say)
    /// pays one query instead of one per fact. Each claim's writes come back
    /// oldest first, exactly as `claim_history` orders them; a claim with one
    /// write still has an entry, with one element in it.
    ///
    /// Defaulted off [`recall`](Memory::recall) and `claim_history` — an
    /// adapter that can read the whole entity in one query overrides it.
    async fn claim_histories(
        &self,
        entity: &EntityId,
    ) -> Result<std::collections::HashMap<FactId, Vec<ClaimWrite>>, MemoryError> {
        let mut histories = std::collections::HashMap::new();
        for fact in self.recall(entity).await? {
            let chain = self.claim_history(&fact.address()).await?;
            histories.insert(fact.id, chain);
        }
        Ok(histories)
    }

    /// **Every merge made, oldest first**, or only those that folded `entity`
    /// away or took it in. A thing nobody merged with has none. A merge made
    /// before events were kept has no event: it reads as it always did.
    ///
    /// Defaulted to none, for a store that keeps no events. ⚠️ **A decorator
    /// must forward it**, or it answers none in production.
    async fn merge_events(
        &self,
        entity: Option<&EntityId>,
    ) -> Result<Vec<MergeEvent>, MemoryError> {
        let _ = entity;
        Ok(Vec::new())
    }

    /// **Where a claim's address went when its thing was merged away**: the
    /// address it has under the survivor, followed through a survivor that was
    /// itself merged later. `None` when the address was not moved by a merge
    /// that kept an event — including one that was never a claim.
    ///
    /// Defaulted to `None`. ⚠️ **A decorator must forward it.**
    async fn moved_address(
        &self,
        address: &FactAddress,
    ) -> Result<Option<FactAddress>, MemoryError> {
        let _ = address;
        Ok(None)
    }

    /// **The claims of a thing that cannot be served**: stored under a key a merge
    /// folded into it and listed in no merge event. Each is named with the
    /// address that reads it, never dropped without a word. A thing nobody merged
    /// into has none.
    ///
    /// Defaulted to none. ⚠️ **A decorator must forward it.**
    async fn unmapped_claims(
        &self,
        entity: &EntityId,
    ) -> Result<Vec<unmapped::UnmappedClaim>, MemoryError> {
        let _ = entity;
        Ok(Vec::new())
    }

    /// **The answers of [`history`](Memory::history) and
    /// [`keys_kept_off_the_thing`](Memory::keys_kept_off_the_thing) for one
    /// thing, in one read.** See [`KeyTrails`].
    ///
    /// Defaulted off those two reads, over the keys the thing holds and the keys
    /// its records carry: right for a store whose writes never take a key off a
    /// record. An adapter that can read every write of the thing in one query
    /// overrides it and so also answers a key that was written and then cleared.
    /// ⚠️ **A decorator must forward it:** one that leaves it to the default
    /// answers from its own `history`, which is correct and as slow as that is.
    async fn key_trails(&self, entity: &EntityId) -> Result<KeyTrails, MemoryError> {
        let mut keys: std::collections::BTreeSet<String> =
            self.fields(entity).await?.into_keys().collect();
        let facts = self.recall(entity).await?;
        for fact in &facts {
            keys.extend(fact.fields.keys().cloned());
        }
        let mut trails = KeyTrails::default();
        for key in keys {
            let writes = self.history(entity, &key).await?;
            if !writes.is_empty() {
                trails.history.insert(key, writes);
            }
        }
        for fact in &facts {
            let kept = self.keys_kept_off_the_thing(&fact.address()).await?;
            if !kept.is_empty() {
                trails.kept_off.insert(fact.id.clone(), kept);
            }
        }
        Ok(trails)
    }

    /// **What the thing HOLDS: one value per key, the newest write winning.**
    ///
    /// The other read of the same substrate [`history`](Memory::history) reads:
    /// that one answers with every write of one key, this one with the standing
    /// value of every key. It is a read the store owes rather than a fold a
    /// caller does for itself, because the order that decides it is the
    /// substrate's own — see [`folded_fields`], which is what an adapter runs
    /// over its rows so the two stores cannot come to disagree about what a
    /// thing holds.
    ///
    /// A thing nobody has written a key on is an empty map, not a miss. An
    /// entity that does not exist is [`MemoryError::UnknownEntity`], exactly as
    /// [`recall`](Memory::recall) and [`history`](Memory::history) answer one:
    /// "nothing is recorded here" and "there is no such thing" are different
    /// answers with different repairs.
    async fn fields(&self, entity: &EntityId) -> Result<BTreeMap<String, String>, MemoryError>;

    /// **When the store took in what the thing holds** — see [`FieldAges`]. The
    /// other output of the fold [`fields`](Memory::fields) reads, so a value and
    /// its age cannot come from two readings that disagree.
    ///
    /// Defaulted to nothing: a store that keeps no moments, and a layer over one
    /// that forgot to forward this, answer "no age" and never a made-up one. An
    /// entity that does not exist is [`MemoryError::UnknownEntity`], as
    /// [`fields`](Memory::fields) answers it.
    async fn field_ages(&self, entity: &EntityId) -> Result<FieldAges, MemoryError> {
        let _ = entity;
        Ok(FieldAges::default())
    }

    /// **Which of these field keys, for this entity, would exactly echo what
    /// this build ships as their default today** — never a refusal and never
    /// a reason to skip storing anything, only a fact worth naming.
    ///
    /// **The bytes are the same either way, and that is the whole design
    /// constraint.** A caller who deliberately chose today's default value
    /// and a caller who echoed one back by accident (reading a resolved
    /// value, then sending the whole thing back) send the identical write —
    /// nothing here can tell the two apart, so nothing here refuses or
    /// silently drops either one. The value is always stored as sent, exactly
    /// as it is today; this only says which keys, if any, happen to equal a
    /// shipped default, so a caller can learn what that means for them.
    ///
    /// **Empty everywhere nothing is shipped.** Defaulted to answering no
    /// echoes at all — only a layer that actually resolves shipped defaults
    /// (a decorator over what the build supplies) has anything to compare
    /// against, and every other implementor has no defaults to echo.
    async fn echoed_defaults(
        &self,
        _entity: &EntityId,
        _fields: &BTreeMap<String, String>,
    ) -> Vec<String> {
        Vec::new()
    }

    /// **The same answer as [`fields`](Memory::fields), carrying a monotone
    /// marker for the writes it reflects.**
    ///
    /// Defaulted to `0` from every adapter that has no cheaper way to say
    /// which of two reads is newer — a marker that can never beat another and
    /// never refuses one, so a caller with no version to compare against
    /// falls back to trusting whichever read lands last, exactly as before
    /// this existed. An adapter whose writes are already counted (`fact_write`
    /// never removes a row) overrides this so a slower read of an earlier
    /// state cannot land after, and overwrite, one already answering for a
    /// later state — the write already happened either way; only which
    /// snapshot a cache keeps is at stake.
    async fn fields_versioned(
        &self,
        entity: &EntityId,
    ) -> Result<(BTreeMap<String, String>, u64), MemoryError> {
        Ok((self.fields(entity).await?, 0))
    }

    /// **Take back an event** — one way, never reversed, and still a write.
    ///
    /// Nothing is removed: the addressed row keeps its id, its content and its
    /// place, and gains [`FactStatus::Retracted`]. Beside it lands the
    /// retraction itself, a dated record naming what it takes back and why
    /// ([`retraction_of`]), so the two read as one story instead of a marked
    /// row nobody can account for.
    ///
    /// **Both rows in one write.** They share a home document, so an adapter
    /// that marks the row and then fails to record the reason has produced the
    /// one state this verb must not leave behind — a record taken back with no
    /// account of why. That is also why it is a verb of its own rather than a
    /// flag on [`update_fact`](Memory::update_fact): the ceremony is the point,
    /// and a boolean is what gets flipped by accident.
    ///
    /// [`check_retractable`] decides what may be taken back; a row that may not
    /// is [`MemoryError::NotRetractable`], and an address naming nothing is
    /// [`MemoryError::UnknownFact`] exactly as an edit's would be.
    ///
    /// **`caller` is who is retracting it** — see
    /// [`refuses_unlicensed_change`], run atomically with the write: taking
    /// back the record that carries the newest write of the caller's own
    /// ceiling is refused for the same reason clearing the key would be.
    async fn retract(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Retraction, MemoryError>;

    /// **Fold one thing into another** — the repair for a duplicate that got
    /// past the write guard.
    ///
    /// A duplicate splits one thing across two handles, and every walk across
    /// the split returns half the file and reports it as whole. **A split thing
    /// is invisible from every entry in it**, which is why the guard alone is
    /// not enough: with a repair the guard only has to be good, and without one
    /// it has to be perfect.
    ///
    /// **The claims are served from the survivor and the folded row stays**,
    /// marked with [`Entity::merged_into`], so a handle somebody wrote down goes on
    /// answering. The merge appends its event and moves no stored row: the event
    /// gives each claim the id it is served under on the survivor. Taking the row away would be a delete, which is closed here;
    /// leaving it unmarked would leave a husk that answers half a question and
    /// calls it whole — the very fault this repairs.
    ///
    /// **The account is written like a retraction's**, on the survivor, and for
    /// the same reason: this is the one act here that genuinely destroys
    /// structure, so what happened has to be readable from the thing it
    /// happened to long after anybody remembers doing it.
    ///
    /// ⛔️ **It does not ask whether the two really were duplicates.** That is
    /// the operator's judgement and not the store's, so folding two unrelated
    /// things is allowed and is recorded exactly as legibly — being able to
    /// read what happened is the whole safeguard.
    ///
    /// Nothing may be folded into itself ([`MemoryError::NothingToMerge`]), a
    /// handle naming nothing is [`MemoryError::UnknownEntity`], a row that
    /// was already folded is not a survivor anything else may be folded into
    /// ([`MemoryError::AlreadyMerged`]) — chains are how a forwarding row stops
    /// answering in one hop — and a handle the build supplies is real and
    /// still has no row for either side of a fold to move
    /// ([`MemoryError::SuppliedHandle`]), exactly as it has none for a
    /// rename.
    ///
    /// **`caller` is who is merging, and the store checks it in the same act as
    /// the merge**: a merge into the caller's own bot that would carry a
    /// ceiling onto it is [`MemoryError::MergeCarriesGuardedKeys`], decided over
    /// what the duplicate holds inside the transaction, so no write can land
    /// between the question and the move.
    async fn merge(
        &self,
        folded: &EntityId,
        survivor: &EntityId,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Merge, MemoryError>;

    /// Replace an entity's **prose** — the human half of its doc, everything
    /// that is neither jojobot's metadata nor its facts. A bot's charter is
    /// prose; so is a portrait, later. Returns the stored text, which a
    /// subsequent [`scan_entity`](Memory::scan_entity) must return unchanged.
    ///
    /// **Replaced whole, never appended**: prose is what is so now, and a page
    /// that accumulated every past version could not be read back. The facts
    /// sharing the doc are untouched. An unknown handle is
    /// [`MemoryError::UnknownEntity`] — this verb never creates a doc to hold
    /// the text, exactly as no other verb here creates on a miss.
    async fn set_prose(
        &self,
        entity: &EntityId,
        prose: &str,
        session: Option<&str>,
    ) -> Result<String, MemoryError>;

    /// Every document in the store, whole: its prose, the entity it is, and the
    /// facts in its table. This is the **index's boot scan** — the search
    /// projection is rebuilt from it by a plain full re-fetch at start, which is
    /// what keeps the index a projection and not a second source of truth.
    async fn scan(&self) -> Result<Vec<search::DocScan>, MemoryError>;

    /// One entity's document, scanned. The incremental half of the same
    /// mechanism: after a write, the index re-reads the touched doc **from the
    /// store** rather than patching itself from what the writer believed — so a
    /// partial-update bug has nowhere to live.
    ///
    /// Defaulted off [`scan`](Memory::scan), so an adapter that can do better
    /// overrides it and one that can't is still correct.
    async fn scan_entity(&self, entity: &EntityId) -> Result<Option<search::DocScan>, MemoryError> {
        Ok(self
            .scan()
            .await?
            .into_iter()
            .find(|d| d.entity.as_ref().is_some_and(|e| &e.id == entity)))
    }

    /// **Whether `entity`'s page holds prose**, which a read that left the page
    /// out says it left out.
    ///
    /// The default reads the whole document with
    /// [`scan_entity`](Memory::scan_entity). The fold answers from the image
    /// without copying the document, and **every wrapper forwards it**, because
    /// one that does not falls back to the default and copies a whole document
    /// for one bit.
    async fn has_prose(&self, entity: &EntityId) -> Result<bool, MemoryError> {
        Ok(self
            .scan_entity(entity)
            .await?
            .is_some_and(|doc| !doc.prose.trim().is_empty()))
    }

    /// **The prose a read of `entity` would answer with, were `own` the half
    /// the instance wrote.** A store that supplies a layer of its own for an
    /// entity joins that layer to `own` exactly as its reads do, so a writer
    /// can measure what a boot WILL serve before it writes.
    ///
    /// The default is `own`, which is right for a store that supplies nothing.
    /// **Every wrapper forwards it**, because one that does not answers with
    /// the default and the layer underneath goes uncounted.
    async fn composed_prose(&self, _entity: &EntityId, own: &str) -> Result<String, MemoryError> {
        Ok(own.trim().to_string())
    }

    /// A cheap signal for whether anything has been written since a caller
    /// last looked, so a refresh can skip paying for [`scan`](Memory::scan)
    /// when nothing changed.
    ///
    /// **`None` means this store offers no such signal.** That is the
    /// default, and it is the only correct one for an adapter that has not
    /// opted in: a caller that cannot tell "unchanged" from "I don't know"
    /// must treat every refresh as if something changed, which is exactly
    /// today's behaviour. Only a store that can answer the question cheaply,
    /// and completely, should return `Some`.
    async fn write_summary(&self) -> Result<Option<WriteSummary>, MemoryError> {
        Ok(None)
    }

    /// **The entities a set of texts names, and nothing else**: what a mention layer needs
    /// to render the stored marks the texts hold and to resolve the handles they write.
    /// Answered by key, without listing the store.
    ///
    /// The State is the only source. A missing or unreadable lender refuses the
    /// read; mention resolution never falls back to entity rows.
    async fn names(&self, wanted: &Wanted) -> Result<Option<Names>, MemoryError> {
        let lender = self.claims_lender().ok_or_else(|| {
            MemoryError::Store("the claims State is unavailable for mentions".into())
        })?;
        crate::log::claims::Reads::new(lender, std::sync::Arc::new(|| Ok(())))
            .names(wanted)
            .await
    }

    /// **How many reads this store answers at once without making one wait.**
    ///
    /// A reader that fans out over many things reads no more at once than this,
    /// so it never queues on the store's own connections. A store backed by a
    /// pool answers the pool's size, and every layer over a store forwards the
    /// answer of the layer beneath. **The default is one**: a store that does
    /// not say is read one thing at a time.
    fn read_width(&self) -> usize {
        1
    }

    /// **The claims State this store keeps, when it keeps one the reads above it
    /// can use**, lent through the handle. Every layer over a store forwards the
    /// answer of the layer beneath. The default is none: a store that does not
    /// say keeps no State a reader can borrow, and the layer above reads it.
    fn claims_lender(&self) -> Option<std::sync::Arc<dyn crate::log::claims::ClaimsLender>> {
        None
    }

    /// **The renewals the heartbeat home holds**, of the role named or of every
    /// role. The fold lays them over the claims State, which no event tells of a
    /// renewal (rule 743). Every layer over a store forwards the answer of the
    /// layer beneath; the default holds none.
    async fn lease_renewals(
        &self,
        only: Option<&EntityId>,
    ) -> Result<Vec<crate::session::LeaseRenewal>, MemoryError> {
        let _ = only;
        Ok(Vec::new())
    }

    /// **Declare a type: a name, and the keys a record of it carries.**
    ///
    /// Write-time help. It tells a writer which keys to fill and what belongs
    /// in them, and it admits nothing: a record carrying these keys answers
    /// this type whether or not this was ever called (see
    /// [`DeclaredType::matched_by`](types::DeclaredType::matched_by)). So this
    /// verb can never make a record findable or stop one being found.
    ///
    /// **The declaration is replaced whole**, for the reason prose is: a type
    /// is the set of keys it names NOW, and one that accumulated every key it
    /// ever named would describe no record. Returns what was stored, which a
    /// subsequent [`declared_types`](Memory::declared_types) must return
    /// unchanged.
    ///
    /// **A type the software ships is the one thing a caller cannot replace**,
    /// and the store is what holds that: it reads the origin of what it already
    /// has under the name and answers [`MemoryError::ShippedType`]. A shipped
    /// declaration may still be written, which is how the software moves its
    /// own type — see [`guard_replacement`](types::guard_replacement).
    ///
    /// A malformed declaration is [`MemoryError::InvalidType`]. Nothing else
    /// is refused — there is no near-miss screen here, because a type name
    /// that resembles another names a second set of keys rather than a second
    /// copy of one thing.
    async fn declare_type(
        &self,
        declared: types::DeclaredType,
        by_session: Option<&str>,
    ) -> Result<types::DeclaredType, MemoryError>;

    /// Every type anybody has declared, each complete with its keys in the
    /// order it declared them.
    ///
    /// **The declarations are not the records**, and a caller reading this is
    /// reading what a writer was told to fill, never what the store holds.
    async fn declared_types(&self) -> Result<Vec<types::DeclaredType>, MemoryError>;

    /// **The same declarations, shared rather than copied.** A read that only
    /// looks at them asks this, and a store that holds them behind its image
    /// hands back the one list it holds. **The default copies**, which is correct
    /// for any store that has nothing shared to hand out.
    async fn declared_types_shared(
        &self,
    ) -> Result<std::sync::Arc<Vec<types::DeclaredType>>, MemoryError> {
        Ok(std::sync::Arc::new(self.declared_types().await?))
    }

    /// **What a caller's own declaration of `name` held, before the software
    /// replaced it under the same name.** `None` when nothing was ever
    /// displaced — the ordinary case for every name.
    ///
    /// **Defaults to `Ok(None)`, and that default is only correct on a store
    /// with nothing to forward to.** A decorator wrapping another `Memory`
    /// must override this to read through its own inner store — a read that
    /// silently stops at the wrong layer of a decorator stack answers
    /// "nothing displaced" for a name that really has one, underneath.
    async fn displaced_type(&self, name: &str) -> Result<Option<types::Displaced>, MemoryError> {
        let _ = name;
        Ok(None)
    }

    /// **Declare a kind** — the namespace a handle carries and the schema of
    /// what it names (rule 213).
    ///
    /// It is a declaration of its own rather than a type with no keys,
    /// because a type with no keys is refused: a schema that names nothing is
    /// not a schema, while a kind that names nothing yet is an ordinary kind.
    /// What the two share is the [`types::Origin`] mechanism, and they share
    /// it rather than each having one.
    ///
    /// **A shipped kind is closed to a caller.** Declaring one again with a
    /// caller's origin is refused, exactly as a shipped type is, so the
    /// software's own nouns cannot be reshaped from outside. Re-declaring a
    /// shipped kind AS shipped is the seed running again and changes nothing.
    /// **The keys are keys like any other**, kept where a schema's keys are
    /// kept and owned by the kind's name. The kind row holds what makes it a
    /// kind; hanging its keys off that row would be one concept in two tables
    /// rather than the two halves of one sentence in the two places they
    /// belong.
    async fn declare_kind(
        &self,
        token: &str,
        origin: types::Origin,
        fields: Vec<types::Field>,
    ) -> Result<bool, MemoryError>;

    /// **Take back an owned row this build no longer ships** — see
    /// [`owned`](super::memory::owned) for what an owned row is and why a boot
    /// reconciles rather than upserts.
    ///
    /// **It removes a kind ONLY when the store holds it as
    /// [`Shipped`](types::Origin::Shipped)**, and the store reads that off the
    /// row rather than trusting the caller of this method. A token naming a
    /// caller's kind, or naming nothing, changes nothing and is not an error:
    /// what the operator declared is not this verb's to take, and saying so in
    /// the storage layer is what makes the composition property hold however
    /// the name got here.
    ///
    /// The kind's keys go with the row. A key row left behind would describe a
    /// kind nothing can be, and the next build to ship that name again would
    /// inherit keys it never declared.
    ///
    /// **No served verb reaches this** (rule 60). It runs at startup, over
    /// rows the software wrote about itself.
    async fn reclaim_kind(&self, token: &str) -> Result<(), MemoryError>;

    /// **Every kind the store holds**, with where each came from.
    ///
    /// This is what a process loads into [`kinds`] at startup. It is a read of
    /// the store rather than of any list in this crate: a kind the store lost
    /// is a kind this process must stop parsing, and a list here could not
    /// say so.
    async fn declared_kinds(&self) -> Result<Vec<(String, types::Origin)>, MemoryError>;

    /// **Is this token a kind THIS store declares?** The answer comes from the
    /// store's own declarations, so two stores in one process each answer for
    /// themselves.
    async fn kind_declared(&self, token: &str) -> Result<Result<(), kinds::NotAKind>, MemoryError> {
        Ok(kinds::standing_in(&self.declared_kinds().await?, token))
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testing;

#[cfg(test)]
mod owner_table_tests;
#[cfg(test)]
mod stored_describing_keys;
#[cfg(test)]
mod tests;
