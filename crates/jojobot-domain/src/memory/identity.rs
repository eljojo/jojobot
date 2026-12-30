//! Identity: the kind, the handle, the entity and its lineage.

use super::*;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

/// **A kind: the namespace in a handle, and the schema of what it names**
/// (rule 213).
///
/// It carries its token rather than being a variant, because **the set of
/// kinds is data** — a declaration in the store, seeded at startup and held in
/// [`kinds`]. A closed enum made the nouns one person's life contains a fact
/// about the software, which is the thing nothing else in this repository does.
///
/// The token is `&'static str` so a kind stays `Copy` and free to pass around:
/// [`kinds::intern_declared`] gives a loaded token that lifetime. The set is small and
/// loaded at startup, so what it costs is bounded by the number of kinds that
/// have ever been declared to one process.
///
/// `project` is jojobot's own personal-goal sense (trips, big rocks, builds),
/// deliberately not schema.org's Organization-subtype meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, schemars::JsonSchema)]
#[schemars(transparent)]
pub struct EntityKind(&'static str);

impl EntityKind {
    /// **Whether things of this kind are computed at the read and held in no
    /// store**: a run, and a week of usage. The index does not hold them, so a
    /// browse of the kind is decided from the documents the caller projects.
    pub fn is_projected(self) -> bool {
        self == EntityKind::SESSION || self == EntityKind::USAGE
    }

    /// A kind from a token this crate already holds for the life of the
    /// process — the constructor [`kinds::parse`] uses once it has decided a
    /// token really is a kind.
    pub(crate) const fn of(token: &'static str) -> Self {
        EntityKind(token)
    }

    /// The wire token — the `kind:` prefix of an id and the frontmatter value.
    pub const fn as_token(self) -> &'static str {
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
    /// a thing holds under a key is decided by the per-key write ordinal — an edit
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

crate::closed_set! {
    /// Whether an entity's doc is read on every boot or fetched when the
    /// conversation reaches for it. Tolerant on read — an unknown value means
    /// on-demand, which is the cheap, safe side.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum Boot {
        /// Read every boot.
        Always => "always",
        /// Fetched when something reaches for it.
        #[default]
        OnDemand => "on-demand",
    }

    /// The wire token written to the frontmatter's `boot` field.
    pub fn as_token;
    const ALL;
}

impl Boot {
    /// Parse a caller's token without the stored-value fallback.
    pub fn parse_input(raw: &str) -> Result<Self, String> {
        let other = raw.trim();
        Self::ALL.into_iter().find(|variant| variant.as_token() == other).ok_or_else(|| {
            format!(
                "boot must be `always` or `on-demand`, got '{other}'. `always` marks this entity \
                     as part of the core an assistant loads every session; `on-demand` is the \
                     default. It does not name a mailbox — a bot's box is opened with the bot and is \
                     named for it."
            )
        })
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
    /// handles, and has no word for this. It is here because resolving a mention needs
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
}
