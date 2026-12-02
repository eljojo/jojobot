//! Identity: the kind, the handle, the entity and its lineage.

use super::*;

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
    /// process — the constructor [`kinds::parse`] uses once it has decided a
    /// token really is a kind.
    pub(crate) fn of(token: &'static str) -> Self {
        EntityKind(token)
    }

    /// The wire token — the `kind:` prefix of an id and the frontmatter value.
    pub fn as_token(self) -> &'static str {
        self.0
    }

    /// **A kind from a token this process has seen declared.** Strict — unlike the
    /// tolerant `status`/`provenance` cells, an unknown kind has no safe
    /// fallback: guessing one would file a record under a noun the user never
    /// chose.
    ///
    /// **This is decoding, never admission.** It answers whether this process has
    /// seen the kind declared; whether the kind is declared now is the store's
    /// [`KindSet`](kinds::KindSet) at admission. A stored record of a kind later
    /// dropped still reads (rule 677). A shipped kind always parses, and a token
    /// nobody declared is not a kind.
    pub fn from_token(token: &str) -> Option<Self> {
        kinds::parse(token).ok()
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
        kinds::parse(&token).map_err(serde::de::Error::custom)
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
