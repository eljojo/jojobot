//! **The set of kinds, held in memory and filled from the store.**
//!
//! A kind is the namespace in a handle and the schema of the thing it names
//! (rule 213). The set of them was a closed enum compiled into this crate,
//! which made the nouns one person's life contains a fact about the software
//! — the violation this repository names everywhere else: nothing
//! instance-specific is compiled in.
//!
//! So the set is a **declaration in the store**, and this module is where a
//! process keeps the copy it parses against. **The set is loaded, never read
//! per parse**: a handle is parsed constantly, and a lookup that reached the
//! store on every parse would be a performance defect shipped as a feature.
//!
//! # What is NOT here
//!
//! **No row for a kind that a caller declares.** The store holds what such a kind
//! is; this holds its token, so that a handle of it parses.

use std::collections::BTreeSet;
use std::sync::{OnceLock, RwLock};

use super::EntityKind;
use super::types::{Field, ValueType};

mod set;
pub use set::KindSet;

/// One kind the software ships.
pub struct Kind {
    /// The prefix of an id and the frontmatter value.
    pub token: &'static str,
    /// **Names only**, no `@context`, no CURIEs, no JSON-LD: the recognition benefit is the word,
    /// which models know from pretraining, not the machinery. It is schema.org's word, or its
    /// nearest, where that says something true of the kind: `SoftwareApplication` is the nearest
    /// for a non-human actor. It is the plain word everywhere else: `Product` for a pet would
    /// state the one thing that kind exists to deny, schema.org's `Thread` is a conversation,
    /// and its `Decision` is no kind of thing.
    pub served_as: &'static str,
    pub sort: Sort,
    keys: fn() -> Vec<Field>,
}

/// Which rules the keys of a kind meet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Plain,
    /// A manager writes its spec and only the app it is bound to writes its status
    /// ([`bot_request`](super::bot_request)).
    Request,
}

/// The row of a shipped kind.
pub fn shipped(token: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.token == token)
}

/// **The keys a shipped kind carries**, and most of them carry none.
///
/// What a `person` or a `place` holds is not the software's to decide, and a
/// kind that names no key is coherent: its identity is its row. A kind names
/// keys only where the software knows the shape — where the thing exists
/// BECAUSE the software has a use for it. `work` and `project` name the
/// project-management keys below; `promise` and `view` name theirs.
///
/// **`rhythm` declares the WHOLE loop.** Every key the
/// check-in verb writes and the overdue read reads is named here: the two the
/// arithmetic needs, the policy that chooses between them, what the check-in
/// found, and the note. A key the machinery uses and the kind does not name is
/// a second vocabulary, and a session learns whichever it reads first.
///
/// **Its required set is two keys.** A loop is a name and the day somebody last
/// looked at it; everything else is what they had to hand at the time. A
/// required key is a refusal waiting to happen, and a loop nobody has written a
/// cadence for is still a loop.
pub fn keys_of(token: &str) -> Vec<Field> {
    shipped(token).map_or_else(Vec::new, |kind| (kind.keys)())
}

macro_rules! kinds {
    ($($(#[$doc:meta])* $name:ident = $token:literal, $served:literal, $sort:ident $(=> [$($key:expr),* $(,)?])?;)*) => {
        impl EntityKind {
            $($(#[$doc])* pub const $name: EntityKind = EntityKind::of($token);)*

            /// **The kinds the software ships**, in the order they are seeded and
            /// listed. Not "every kind there is": that is [`all`], which answers
            /// from what this process loaded.
            pub const ALL: [EntityKind; SHIPPED.len()] = [$(EntityKind::$name),*];
        }

        /// **The kinds the software ships**, as tokens, because the set is data. What makes the
        /// shipped ones different from any other kind is not the compiler: it is that a seed
        /// writes them at every startup and a caller cannot redeclare one.
        pub const SHIPPED: [&str; [$($token),*].len()] = [$($token),*];

        static KINDS: &[Kind] = &[$(Kind {
            token: $token,
            served_as: $served,
            sort: Sort::$sort,
            keys: || vec![$($($key),*)?],
        }),*];
    };
}

// The name in the code, the token, the word it is served as, its sort, and the keys it carries.
kinds! {
    /// People in the user's life and public figures alike (artists included).
    PERSON = "person", "Person", Plain;
    /// An activity with a status funnel: big rocks, builds, processes, trips.
    PROJECT = "project", "Project", Plain => [
        // **A project holds the same status as a `work`, and the columns its work
        // moves through.** One word has one meaning across the two kinds, so one
        // function builds the key.
        //
        // **`columns` is the project's own ordered list of statuses**, a
        // superset of the shipped five: the project places those where it likes
        // and adds its own beside them. A work item filed under the project is
        // held to that list on every write that sets its status, and the order
        // is the one a reader walks. A project that lists none holds its work to
        // the shipped five in their shipped order.
        status_key(),
        Field::listing(COLUMNS, ValueType::Text),
        needs_key(),
    ];
    /// Venues, destinations, trails, informal spots.
    PLACE = "place", "Place", Plain;
    /// A dated occurrence: shows, stays, outings, festivals.
    EVENT = "event", "Event", Plain;
    /// A creative/media artifact with its own identity: sets, albums, posts.
    WORK = "work", "CreativeWork", Plain => [
        // **A piece of work, and the keys a bot's own work needs so that none
        // invents its own.** All optional: a work thing is whole with none of
        // them, and a required key is a refusal waiting to happen. Each is a
        // question a cold session asks — what is next, what waits on whom, what
        // stands behind what — answered from the keys instead of from prose.
        //
        // **`owner` and `waiting_on` are references, and `depends_on` a list of
        // them**, because a handle written there is a link whatever the key
        // is called, and the declaration is what makes a record findable from
        // each target. **No `due_on`**: how a key passes from a record up to
        // its thing is not settled, and a deadline-shaped key here would
        // multiply that defect.
        status_key(),
        Field::new("owner", ValueType::Reference),
        Field::pointing_at_any("waiting_on", &[EntityKind::BOT, EntityKind::PERSON]),
        needs_key(),
        Field::new("commit", ValueType::Text),
        Field::new("verified_by", ValueType::Text),
    ];
    /// A named possession with a history: bikes, plants, tools.
    ///
    /// **A computer is a [`MACHINE`](EntityKind::MACHINE).** The two kinds
    /// divide by the question asked of them: a fleet asks which of its members
    /// stopped in the night, and an answer carrying the bike pump answers
    /// nobody.
    THING = "thing", "Product", Plain;
    /// Clubs, venues-as-institutions, labels, schools, vendors.
    ORG = "org", "Organization", Plain;
    /// The glue noun: interest areas, and the anchor for world-facts that
    /// attach to no person, place, or project.
    TOPIC = "topic", "Topic", Plain => [
        // **Who the operator is**, held on the instance's own `topic` record
        // and read by the boot. A reference to a person, so a handle written
        // there is a link and a piece of work that waits on the operator holds
        // the same handle under `waiting_on`. Optional: an instance is whole
        // before anybody has made the operator an entity. It decides whose box
        // operator mail lands in, so the build guards who may write it, in the
        // one rule in `log/claims/who.rs`.
        //
        // **The same record lists the instance's own `columns`**, the words its
        // work may hold beside the shipped five, and maps those words onto
        // shipped ones with `status_word/<word>` keys. The `columns` key is
        // built as a project's is. **The instance's list ADDS words and need not
        // repeat the shipped five**, which a project's list must hold.
        Field::naming(super::OPERATOR),
        Field {
            list: true,
            ..Field::pointing_at(super::OPERATOR_POSTERS, super::EntityKind::BOT)
        },
        Field::listing(COLUMNS, ValueType::Text),
    ];
    /// An AI identity: a handle, the charter its doc's prose carries, the rules
    /// and memory its facts carry, and the mailbox it owns. A noun like any
    /// other — **nothing about a bot is compiled in**; a bot is data in the
    /// operator's own store, and this kind is only what lets it be one.
    BOT = "bot", "SoftwareApplication", Plain => [
        // **Who a bot reports to**, the handle of its manager. A handle held in
        // a field is a link whatever the key is called; declaring the key is
        // what lets the chart be walked by its name, out to a manager and in to
        // everyone who reports there. Optional, because a bot is whole without
        // one. Display only: nothing here acts on it.
        //
        // **What it is working on now**, a link to the work, project or list it
        // points at, so a rename of that thing keeps the link. It names no one
        // kind: a bot works on whatever it was handed. It is a reference and
        // nothing more here; the server writes it and shows it only while the
        // session that wrote it is live.
        Field::naming(super::REPORTS_TO),
        Field::new(WORKING_ON, ValueType::Reference),
    ];
    /// A companion animal: a dog, a cat, a horse.
    ///
    /// **Not a `thing`.** `thing` is a named possession, and a pet is not one.
    /// The kind set follows the life it models rather than its own tidiness, so
    /// a part of that life this size gets a noun of its own instead of the
    /// nearest one already here.
    PET = "pet", "Pet", Plain;
    /// A cyclical thing: a loop that comes round on a cadence, and the
    /// question it answers is which ones have gone quiet.
    ///
    /// **A kind rather than a key on the thing the loop is about**, because two
    /// loops on one object have to be told apart and as entities they are two
    /// handles. A text label naming them would be identity one layer below
    /// where the near-miss guard can see it.
    ///
    /// **It is one of the two kinds that require a parent** ([`validate_entity`](super::validate_entity),
    /// with [`EntityKind::PROMISE`]): the parent says whose job the loop is, and
    /// a rhythm nobody owns is a modelling failure rather than a valid shape.
    RHYTHM = "rhythm", "Rhythm", Plain => [
        Field::required("name", ValueType::Text),
        // **The day of the last check-in**, which is what "when did I last
        // look at this" reads. It is not "the day it last ran": a check-in
        // records what was found, and a refusal is not a run — a key by
        // that name would be written by a skipped cycle and would say the
        // loop ran on a day the record says it did not.
        Field::required("last_check_in", ValueType::Date),
        // **The one thing to carry forward.** A loop that ran and left
        // something to remember is the ordinary case, not the exception.
        Field::new("note", ValueType::Text),
        // **Days between one turn and the next**, and the unit is in the
        // name on purpose: a cadence is always TIME. What a check-in
        // measures — a distance, a reading, a count — is a field on the
        // check-in rather than a unit of the schedule, and a bare
        // `cadence` invites the schedule to grow one.
        //
        // Optional because not every loop has one, and here rather than
        // dropped because a bill paid monthly needs it: an absent column
        // is not an absent requirement.
        Field::new("cadence_days", ValueType::Number),
        // **A calendar rule in place of the number of days**: "the 1st of
        // every month", "every other Thursday", as an RFC 5545 RRULE value.
        // A loop holds this or `cadence_days`, never both; the loop kind
        // refuses the pair when it is written (rule 544).
        Field::new(crate::attention::RRULE, ValueType::Text),
        // **Which date the next cycle counts from when a check-in is
        // late** — the day it fell due, or the day the check-in happened.
        // The two diverge exactly when a check-in is late, which is
        // exactly when picking wrong stops being visible.
        //
        // **The set is the arithmetic's own vocabulary rather than a copy
        // of it**, for the reason the outcome key below reads its own: a
        // second list of the same tokens is two vocabularies that drift.
        // Free text here cost more than elsewhere — a mistyped value stored
        // silently is a value the arithmetic cannot read, and the loop then
        // reads overdue every day.
        Field::one_of(
            "advances_from",
            crate::attention::AdvancesFrom::ALL.map(crate::attention::AdvancesFrom::as_token),
        ),
        // **The date this cycle counts from**, and the loop is next due a
        // cadence after it. It is a second date rather than the same one
        // because what separates the three outcomes is whether the cycle
        // is consumed: a snooze moves this one nowhere while the check-in
        // above still records the contact.
        Field::new("counts_from", ValueType::Date),
        // **The day a calendar rule was first counted from**, written once
        // by the check-in that opens the loop. The rule is expanded from it
        // for the life of the loop, so an `INTERVAL` keeps its weeks.
        Field::new(crate::attention::ANCHORED_ON, ValueType::Date),
        // **The day a snooze lasts until.** The loop falls due on the later
        // of this day and its own, and the next consuming check-in spends
        // it. Optional: most loops are never snoozed.
        Field::new(crate::attention::SNOOZED_UNTIL, ValueType::Date),
        // **What the last check-in found**, and the set is the check-in's
        // own vocabulary rather than a copy of it. A second list of the
        // same three tokens is two vocabularies that drift, and a session
        // learns whichever it reads first.
        Field::one_of(
            "outcome",
            crate::attention::Outcome::ALL.map(crate::attention::Outcome::as_token),
        ),
    ];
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
    PROMISE = "promise", "Promise", Plain => [
        // **A thing somebody has to do by a day.** The keys are what the
        // owed-and-late read asks of it and what a question about it needs, and
        // nothing that describes. **One key is required: the day.** A promise
        // with no day owes nothing, and one whose day is taken off silently
        // stops being owed, so once it holds a day no write may take it away.
        // `regarding` is what it is about, optional because a promise with
        // nothing to point at is still a promise. `ended` is how it ended,
        // and the three words are told apart afterwards because *which
        // promises were kept* and *which stopped mattering* are different
        // questions; a promise carrying none is open. Being surfaced ends
        // nothing.
        Field::required(crate::attention::PROMISED_BY, ValueType::Date),
        Field::new(crate::attention::REGARDING, ValueType::Reference),
        Field::one_of(crate::attention::ENDED, crate::attention::PROMISE_ENDS),
        needs_key(),
    ];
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
    MACHINE = "machine", "Machine", Plain;
    /// **A question asked by name** — a query over the graph, held as a record
    /// so that asking for it is naming it.
    ///
    /// **A kind rather than a function**, because the software ships some and
    /// the operator declares others, and those have to be the same shape: a
    /// list of queries in the code would be a catalogue of the ones somebody
    /// thought of, and the operator's own would need a second path (rule 106).
    /// As records they go through one door and nothing running a view can tell
    /// which half supplied it.
    VIEW = "view", "View", Plain => [
        // **A question asked by name.** No key is required. What a view needs is
        // something that narrows it, and what narrows is `graph::VIEW_NARROWS_BY`, the
        // one list a recall's own selection, the refusal of a view asked as it
        // stands and the texts that name the keys all read. A view that asks what
        // is overdue looks at every kind that owes something and names no kind, so
        // the shipped `view:due` holds no `selects`. A view holding none of those
        // is refused when it is asked, which is where that is guarded.
        // **What the question looks at** — the kind it selects. Optional: an
        // `overdue` ask names no kind (see below).
        Field::new("selects", ValueType::Text),
        // **What of each one comes back**, as the names the read already
        // uses: `facts`, `prose`, `charter`. Optional, and a view that
        // names none answers with the things themselves.
        Field::new("shows", ValueType::Text),
        // **A question the graph answers that a selection cannot** —
        // `overdue`, which is arithmetic over two dates and a cadence, and
        // `ready` and `plan`, which ask about the things a reference list
        // names. They are named asks rather than filters because none is a
        // value held on the thing itself.
        Field::one_of(
            "asks",
            [
                "overdue",
                super::readiness::ASK,
                super::readiness::ASK_PLAN,
                "unreviewed",
            ],
        ),
        // **Which things, as one expression over keys** — the line a recall's
        // `where` takes. A handle written in it is bound to the permanent id
        // when the view is written, so a rename does not break the view.
        Field::new("where", ValueType::Expression),
        // **What `where` is asked of**: what each thing holds now (`thing`,
        // the default), or what one record says.
        Field::one_of("scope", ["thing", "record"]),
        // **The order the things come back in**: a key, then `ascending` or
        // `descending`. Text, read when the view runs.
        Field::new("order", ValueType::Text),
        // **What the view takes**, as `name: type` separated by commas, where a
        // type is `kind <kind>`, `handle`, `date`, `number` or `text` and a trailing `?`
        // lets a call leave the input out. The question uses an input as
        // `$name` in `where`, as `parent` and as `answers_type`; see
        // [`super::view_inputs`].
        Field::new(super::view_inputs::KEY, ValueType::Text),
        // **The day an overdue ask is asked about**, an input written `$name`.
        // A view that asks what is overdue needs no `selects`: the question
        // already answers only the things that carry a due key.
        Field::new(super::view_inputs::AS_OF, ValueType::Text),
        // **Only the direct children of this thing**, a handle or an input
        // written `$name`. Text, read when the view runs.
        Field::new("parent", ValueType::Text),
    ];
    /// **One mortal run of a bot.** A session is addressable so a bot can ask
    /// the graph about its own past runs — and it is not written through the
    /// memory verbs. Its life is a state machine the session verbs hold: bound
    /// to its bot, wrapped once and never reopened, and only an abandoned run
    /// walks back.
    SESSION = "session", "Session", Plain;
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
    THREAD = "thread", "Thread", Plain;
    /// **What was decided on a thread, held apart from what was gathered around
    /// it.** A decision is a child of the thread, and its words are an ordinary
    /// record on it: testimony when the operator decided. Its keys name only the
    /// decisions around it.
    ///
    /// **Reading the thread puts its standing decisions first.** A decision that
    /// changes is never reworded: a new decision child names the one it replaces
    /// in a record's `derived_from`, and the old child is archived with its
    /// reason, so what was decided when stays readable.
    ///
    /// **Not a claim on the thread.** A claim is one of the thread's records and
    /// is read in the order the records come; a decision is a thing of its own
    /// that the read of its parent pulls ahead of them.
    DECISION = "decision", "Decision", Plain => [
        // **What a decision says about the decisions around it**, each a handle to
        // another decision and all optional. `replaces` names the decision this one
        // took the place of; a read of the replaced decision leads to this one.
        // `narrows` and `see_also` are declared so the handles they hold are
        // links, and nothing reads more into them.
        Field::pointing_at("replaces", EntityKind::DECISION),
        Field::pointing_at("narrows", EntityKind::DECISION),
        Field::listing("see_also", ValueType::Reference),
    ];
    /// **A seat one session holds at a time**, as its own object: the child of
    /// the bot that holds it. Its plain keys say who holds it, when it was last
    /// claimed and which runtime agent is running it, and a watcher's marks
    /// about the seat sit on it too, so every fact about one role is in one
    /// place.
    ///
    /// **Not a bot and not a rule.** A bot is an identity that can hold several
    /// seats; a rule binds a bot's behaviour; a role is the lease on one seat.
    /// Only the claim itself writes its holder and its claim moment.
    ROLE = "role", "Role", Plain => [
        // **A seat, and the three keys the software knows about it.** All optional:
        // a released role has no holder, and a role nobody has claimed has none of
        // them. `claimed_at` is text because it holds a MOMENT, to the second, and
        // a lease is 45 minutes; the date type holds a day. A watcher's marks about
        // the seat are plain keys beside these and no kind refuses them.
        Field::new(crate::session::ROLE_HOLDER, ValueType::Text),
        Field::new(crate::session::ROLE_CLAIMED_AT, ValueType::Text),
        Field::new("agent", ValueType::Text),
    ];
    /// **A grant to do one gated act**, held by one session: the right, the
    /// target it is for, who holds it, who issued it, the voucher it descends
    /// from and where it stands. Only the engine writes one — see
    /// [`crate::voucher`].
    ///
    /// **Not a role.** A role answers *is this seat occupied*; a voucher answers
    /// *may this session do this act on this target*, and three of the four acts
    /// are not about a seat at all.
    VOUCHER = "voucher", "Voucher", Plain => [
        // **A grant to do one gated act**, and every key is optional: only the
        // engine writes one, whole, through `crate::voucher::Voucher`, so a
        // required key would guard nothing a caller can reach. `holder` and
        // `issuer` are sids and stay text, because the handle of a run is not
        // its sid. `target` names a bot or a role, so it is text too. `parent`
        // is the link back towards the root and names a voucher.
        Field::new(crate::voucher::RIGHT, ValueType::Text),
        Field::new(crate::voucher::TARGET, ValueType::Text),
        Field::new(crate::voucher::HOLDER, ValueType::Text),
        Field::new(crate::voucher::ISSUER, ValueType::Text),
        Field::pointing_at(crate::voucher::PARENT, super::EntityKind::VOUCHER),
        Field::one_of(
            crate::voucher::STATE,
            crate::voucher::VoucherState::ALL.map(crate::voucher::VoucherState::as_token),
        ),
    ];
    /// **A code the operator holds, waiting to be presented on a boot**: the bot
    /// it is for, a keyed hash of the code, when it was issued, where it stands
    /// and how many wrong codes were presented. Only the engine writes one — see
    /// [`crate::challenge`].
    ///
    /// **Not a voucher.** A challenge grants nothing; a boot that presents its
    /// code is given a voucher.
    CHALLENGE = "challenge", "Challenge", Plain => [
        // **A code waiting to be presented**, every key optional for the reason a
        // voucher's are: only the engine writes one, whole. `bot` names the bot
        // the code is for and is a link. `issued_at` holds a MOMENT, to the
        // second, so it is text; a window is ten minutes and the date type holds
        // a day.
        Field::pointing_at(crate::challenge::BOT, super::EntityKind::BOT),
        Field::new(crate::challenge::CODE_HASH, ValueType::Text),
        Field::one_of(
            crate::challenge::STATE,
            crate::challenge::ChallengeState::ALL
                .map(crate::challenge::ChallengeState::as_token),
        ),
        Field::new(crate::challenge::ISSUED_AT, ValueType::Text),
        Field::new(crate::challenge::WRONG_TRIES, ValueType::Number),
    ];
    /// **A long piece of markdown, held by section** (rule 449). The thing is the
    /// document and each of its sections is one record on it, so a claim can cite
    /// a part of it, an edit reaches one part, and a part has a history of its
    /// own. See [`document`](super::document).
    DOCUMENT = "document", "DigitalDocument", Plain => [
        // **What a reader needs before opening a document**, all optional. The
        // title is the thing's own name, not a key. `one_liner` is the one line
        // saying what it is, the same key a bot carries for the same purpose.
        // `stale_after` is the day past which the document promises nothing, and
        // `resource` the page it mirrors when one still lives elsewhere.
        Field::new("one_liner", ValueType::Text),
        Field::new("stale_after", ValueType::Date),
        Field::new("resource", ValueType::Text),
    ];
    /// **An ordered set of short entries hung on the thing it is about.** Each
    /// entry is one claim on the list, and the list's `tick` setting says what
    /// ticking an entry does.
    LIST = "list", "ItemList", Plain => [
        // **How a tick behaves, and the period a plan covers**, both optional:
        // a bare list is a checklist. `tick` is a closed set of three, the
        // words the brief names; `covers` is one calendar day or one ISO week.
        Field::one_of("tick", ["sink", "leave", "back"]),
        Field::new("covers", ValueType::Period),
    ];
    /// **What each bot's runs add up to in one ISO week**, computed from run
    /// history at the read and stored nowhere. See [`crate::usage`].
    USAGE = "usage", "Usage", Plain => [
        // **A week of one bot's runs**, computed at the read and held nowhere. The
        // dates and the counts are declared so an ordering over them is licensed
        // (`from >= today-7d`, `compactions > 0`, `refused > 0`); no key is
        // required, because nothing is ever written to a usage record. The calls
        // of one verb are keys named for it (`calls_<verb>`), so they are not
        // declared: a bare key asks whether the verb was called. `served_basis` says what
        // `served_chars` is counted by, and `partial` that the reader's day is
        // still inside the week.
        Field::new(crate::usage::WEEK, ValueType::Text),
        Field::new(crate::usage::FROM, ValueType::Date),
        Field::new(crate::usage::TO, ValueType::Date),
        Field::new(crate::usage::RUNS, ValueType::Number),
        Field::new(crate::usage::COMPACTIONS, ValueType::Number),
        Field::new(crate::usage::SERVED_AT_COMPACTION, ValueType::Number),
        Field::new(crate::usage::SERVED_CHARS, ValueType::Number),
        Field::new(crate::usage::SERVED_BY_RUN_START, ValueType::Number),
        Field::new(crate::usage::SERVED_COUNTED_FROM, ValueType::Date),
        Field::new(crate::usage::CALLS, ValueType::Number),
        Field::new(crate::usage::REFUSED, ValueType::Number),
        Field::one_of(crate::usage::SERVED_BASIS, [crate::usage::DAY]),
        Field::new(crate::usage::COUNTED_FROM, ValueType::Date),
        Field::one_of(crate::usage::PARTIAL, ["true", "false"]),
    ];
    /// **When am I next away, and when was I last there.** A trip names where it
    /// departs from and where it arrives, both places, and the two days. The
    /// keys belong to the kind, so a trip is held to them from its first write
    /// and answers the type questions with no type declared.
    ///
    /// **Not an event.** An event is something that happened or will; a trip is
    /// a journey with two ends, and the two ends are what make it walkable from
    /// either place.
    TRIP = "trip", "Trip", Plain => [
        // **When am I next away, and when was I last there.** The two places
        // are references to a place, which is what makes a trip walkable from
        // either end. **All four keys are required to FIT and none to write**: a
        // trip with the two places and no dates is accepted and answers the type,
        // naming the two days it lacks.
        Field::pointing_at("departs_from", EntityKind::PLACE).needed(),
        Field::pointing_at("arrives_at", EntityKind::PLACE).needed(),
        Field::required("leaves_on", ValueType::Date),
        Field::required("returns_on", ValueType::Date),
    ];
    /// **A manager's request for a bot to run**, whose status only the app bound
    /// to it writes. See [`bot_request`](super::bot_request).
    BOT_REQUEST = "bot-request", "BotRequest", Request;
}

/// **The statuses a `work` thing or a `project` holds**, in the order work
/// moves through them: put off, up next, under way, blocked on somebody, over.
///
/// A closed set, and the build's: a status a cold session can ask "what is
/// next" of has to be a word every writer spells the same way. A project that
/// needs a finer state says it under a key of its own, which no kind refuses,
/// or lists the word under `columns`; a word outside the lists still lands, and
/// the answer to the write says so.
pub const WORK_STATUSES: [&str; 5] = ["someday", "next", "now", "waiting", "done"];

/// **The status that finishes a piece of work**: the last of the five. A work
/// item or a project holding it is not owed.
pub const FINISHED: &str = WORK_STATUSES[4];

/// The key a work thing or a project holds its status under.
pub const STATUS: &str = "status";

/// **The shipped kinds that hold a status and finish at [`FINISHED`]**, in the
/// order the kinds are shipped.
pub fn finishing_kinds() -> Vec<&'static str> {
    SHIPPED
        .iter()
        .copied()
        .filter(|kind| holds_columns(kind))
        .collect()
}

/// **The prefix of the keys that say what an instance's own status word
/// means.** `status_word/considering` set to `someday` makes `considering` read
/// as `someday` wherever a status is read. The key lives on the instance's
/// record, beside its `columns`.
pub const STATUS_WORD: &str = "status_word/";

/// **What a status word means**, as one of the shipped five, or `None` when the
/// instance has not said.
///
/// A shipped word means itself, whatever a stored mapping says, so `done` is
/// never remapped. Any other word means what the instance maps it to, provided
/// that is a shipped word; a mapping to anything else maps nothing. An unmapped
/// word has no meaning here, and a caller reads that as not finished.
pub fn meaning_of<'a>(
    word: &'a str,
    instance: &'a std::collections::BTreeMap<String, String>,
) -> Option<&'a str> {
    let word = word.trim();
    if let Some(shipped) = WORK_STATUSES.iter().find(|shipped| **shipped == word) {
        return Some(shipped);
    }
    let mapped = instance.get(&format!("{STATUS_WORD}{word}"))?.trim();
    WORK_STATUSES
        .iter()
        .find(|shipped| **shipped == mapped)
        .copied()
}

/// **The words a work item's or project's status is accepted at**, in the order
/// a reader walks them: the shipped five, then the instance's own columns, then
/// the governing project's, each word once. A project cannot shut out a word
/// the instance lists, because both lists are added to the five and neither
/// replaces it. `project` is the governing project's folded fields, or `None`
/// for a thing under none.
pub fn accepted_words(
    instance: &std::collections::BTreeMap<String, String>,
    project: Option<&std::collections::BTreeMap<String, String>>,
) -> Vec<String> {
    let mut words: Vec<String> = WORK_STATUSES.iter().map(|word| word.to_string()).collect();
    for listed in [columns_of(instance), project.and_then(columns_of)]
        .into_iter()
        .flatten()
        .flatten()
    {
        if !words.contains(&listed) {
            words.push(listed);
        }
    }
    words
}

/// The key a project holds its own ordered list of statuses under.
pub const COLUMNS: &str = "columns";

/// **The key a bot holds for the thing it is working on now.** One spelling,
/// declared on the bot kind and written by the server's one working-on function.
pub const WORKING_ON: &str = "working_on";

/// **Whether a thing of this kind moves through the columns of the project it
/// is filed under** — work does, and so does a project filed under another.
pub fn holds_columns(kind: &str) -> bool {
    kind == "work" || kind == "project"
}

/// **The columns a project lists**, in the order it wrote them — `None` when it
/// lists none, which means its work is held to [`WORK_STATUSES`].
pub fn columns_of(fields: &std::collections::BTreeMap<String, String>) -> Option<Vec<String>> {
    let items: Vec<String> = fields
        .get(COLUMNS)?
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect();
    (!items.is_empty()).then_some(items)
}

/// **The key a kind that can be finished declares so it can need another thing**
/// (rule 768): the things it needs finished first, a list of references, never
/// required. One definition for work, project and promise, the three kinds that
/// have an end state. A kind that names no key of its own stays keyless: giving
/// it one would make it a shipped type and refuse a caller's type named after it.
fn needs_key() -> super::types::Field {
    super::types::Field::listing("depends_on", super::types::ValueType::Reference)
}

/// **The `status` key both work-shaped kinds declare**, built once so the two
/// cannot name different words.
fn status_key() -> super::types::Field {
    super::types::Field::one_of(STATUS, WORK_STATUSES)
}

/// **Why a token is not a kind here.** Two failures, two repairs, and they must not
/// arrive wearing one sentence: a store that holds no kind at all refuses `person`
/// exactly as it refuses a typo, and a reader told "unknown kind" about the most
/// ordinary handle in the system goes hunting for a misspelling that is not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotAKind {
    /// **The store asked holds no kind**, not even the ones the software ships. It was
    /// never seeded, and the repair is a boot that seeds it, never a change to the
    /// handle. Only a store's own [`KindSet`] answers this: a process always parses the
    /// shipped kinds.
    SetNeverLoaded,
    /// Nobody declared this token. The repair is a kind somebody declares, or the
    /// handle spelled the way its kind is.
    NotDeclared {
        /// What the caller asked for.
        token: String,
        /// The kinds that were seen declared, so the refusal carries a way forward
        /// rather than only a no.
        known: Vec<String>,
    },
}

impl std::fmt::Display for NotAKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotAKind::SetNeverLoaded => f.write_str(
                "the kind set was never loaded, so a handle cannot be checked against it: this \
                 store holds no kinds. The repair is a boot that reaches the store, not a \
                 different handle — nothing about the one you sent is wrong",
            ),
            NotAKind::NotDeclared { token, known } => {
                write!(
                    f,
                    "no kind is named '{token}'. The kinds here are: {}",
                    known.join(", ")
                )
            }
        }
    }
}

/// **The kind a token names, if this process has seen it declared**: a shipped kind,
/// or one a store's declarations made it intern. **Parsing is decoding and nothing
/// more**: it never interns, so a caller's token never reaches the interner. Whether a
/// kind is declared now is admission's question, asked of the store's [`KindSet`].
pub fn parse(token: &str) -> Result<EntityKind, NotAKind> {
    match interned(token) {
        Some(held) => Ok(EntityKind::of(held)),
        None => Err(NotAKind::NotDeclared {
            token: token.to_string(),
            known: all(),
        }),
    }
}

/// **Is this token among the kinds one store holds?** Asked of a store's own
/// declarations, which is admission's question.
pub fn standing_in(held: &[(String, super::types::Origin)], token: &str) -> Result<(), NotAKind> {
    if held.is_empty() {
        return Err(NotAKind::SetNeverLoaded);
    }
    let known: BTreeSet<&str> = held.iter().map(|(held, _)| held.as_str()).collect();
    if known.contains(token) {
        Ok(())
    } else {
        Err(NotAKind::NotDeclared {
            token: token.to_string(),
            known: known.into_iter().map(str::to_string).collect(),
        })
    }
}

/// **A token that could be a kind's name, whatever any store declares.** Parsing
/// checks this and nothing else: whether a store declares the kind is that
/// store's answer, asked at admission. It holds no `&'static str`, so a caller's
/// token never reaches the interner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindToken(String);

/// The longest a kind's name may be, in bytes.
pub const KIND_TOKEN_LIMIT: usize = 64;

/// Why a token cannot be a kind's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BadKindToken {
    Empty,
    TooLong,
    /// A space, a control character or a `:` or `/`, which handles use.
    BadCharacter(char),
}

impl std::fmt::Display for BadKindToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BadKindToken::Empty => f.write_str("a kind is named by at least one character"),
            BadKindToken::TooLong => {
                write!(f, "a kind's name is at most {KIND_TOKEN_LIMIT} bytes")
            }
            BadKindToken::BadCharacter(c) => write!(
                f,
                "a kind's name holds no spaces, control characters, ':' or '/', and {c:?} is one"
            ),
        }
    }
}

impl KindToken {
    pub fn parse(raw: &str) -> Result<Self, BadKindToken> {
        let token = raw.trim();
        if token.is_empty() {
            return Err(BadKindToken::Empty);
        }
        if token.len() > KIND_TOKEN_LIMIT {
            return Err(BadKindToken::TooLong);
        }
        if let Some(bad) = token
            .chars()
            .find(|c| c.is_whitespace() || c.is_control() || *c == ':' || *c == '/')
        {
            return Err(BadKindToken::BadCharacter(bad));
        }
        Ok(KindToken(token.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// **A loaded token, with the lifetime a kind carries.** A kind is `Copy` and
/// hands out `&'static str`, so a token that arrived at runtime is leaked
/// deliberately: the set is small, loaded at startup, and a token that has
/// been a kind once stays readable for as long as the process runs.
pub fn intern(token: &str) -> &'static str {
    let interned = interner();
    if let Some(held) = interned
        .read()
        .expect("the tokens are not poisoned")
        .get(token)
    {
        return held;
    }
    let mut writing = interned.write().expect("the tokens are not poisoned");
    if let Some(held) = writing.get(token) {
        return held;
    }
    let held: &'static str = Box::leak(token.to_string().into_boxed_str());
    writing.insert(held);
    held
}

/// **The kinds this process has seen declared**, which starts holding [`SHIPPED`]: a
/// shipped kind always parses, so no process is ever "never loaded". It grows only
/// from a declaration (see [`intern`]).
fn interner() -> &'static RwLock<BTreeSet<&'static str>> {
    static INTERNED: OnceLock<RwLock<BTreeSet<&'static str>>> = OnceLock::new();
    INTERNED.get_or_init(|| RwLock::new(SHIPPED.into_iter().collect()))
}

/// **The interned form of a token, when it has been interned.** Never inserts.
pub fn interned(token: &str) -> Option<&'static str> {
    interner()
        .read()
        .expect("the tokens are not poisoned")
        .get(token)
        .copied()
}

/// **Make a store's declared kinds parse**: each token is interned for the life of the
/// process. Called with what a store's declarations hold, never with a caller's token.
pub fn intern_declared<I, S>(tokens: I)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    for token in tokens {
        intern(token.as_ref());
    }
}

/// **The declaration of every kind this build ships**, as `seed` writes them: the
/// kind's name and the keys it carries. The claims reconcile compares these with
/// what the log holds.
pub fn shipped_declarations() -> Vec<super::types::DeclaredType> {
    SHIPPED
        .iter()
        .map(|token| super::types::DeclaredType::shipped(token, keys_of(token)))
        .collect()
}

/// Every kind this process has seen declared, for a refusal to name and a caller to list.
pub fn all() -> Vec<String> {
    interner()
        .read()
        .expect("the tokens are not poisoned")
        .iter()
        .map(|token| token.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Has this token been interned? For a case that pins which tokens may be.
    fn is_interned(token: &str) -> bool {
        interner()
            .read()
            .expect("the tokens are not poisoned")
            .contains(token)
    }
    use crate::attention::Outcome;

    /// **A kind's name is checked for shape and for nothing else.** Every shipped
    /// kind is well formed; empty, over-long and handle-shaped tokens are not.
    #[test]
    fn a_kind_token_is_checked_for_shape_alone() {
        for shipped in SHIPPED {
            assert_eq!(KindToken::parse(shipped).unwrap().as_str(), shipped);
        }
        let long = "k".repeat(KIND_TOKEN_LIMIT + 1);
        //   (the token, the answer)
        let table = [
            ("", Err(BadKindToken::Empty)),
            ("   ", Err(BadKindToken::Empty)),
            (long.as_str(), Err(BadKindToken::TooLong)),
            ("two words", Err(BadKindToken::BadCharacter(' '))),
            ("person:homer", Err(BadKindToken::BadCharacter(':'))),
            ("a/b", Err(BadKindToken::BadCharacter('/'))),
            ("never-declared-kind", Ok("never-declared-kind")),
            ("  padded  ", Ok("padded")),
        ];
        for (token, answer) in table {
            let parsed = KindToken::parse(token).map(|ok| ok.as_str().to_string());
            assert_eq!(parsed, answer.map(str::to_string), "{token:?}");
        }
    }

    /// **A caller's token that no store declares never reaches the interner.**
    /// The interner leaks what it holds, so it may grow only from a declaration.
    #[test]
    fn a_token_nobody_declared_is_never_interned() {
        let stranger = "never-declared-stranger";
        assert!(parse(stranger).is_err());
        assert!(!is_interned(stranger));
        assert!(KindToken::parse(stranger).is_ok());
        assert!(!is_interned(stranger));
    }

    /// **What one store's kinds say about a token, whatever the store.** An
    /// empty set is a store that was never seeded, which is not the same
    /// refusal as a typo; a held token is accepted; any other token is named
    /// with the held kinds, sorted.
    #[test]
    fn a_stores_kinds_answer_a_token_in_one_of_three_ways() {
        use super::super::types::Origin;
        let held = |tokens: &[&str]| -> Vec<(String, Origin)> {
            tokens
                .iter()
                .map(|token| (token.to_string(), Origin::Declared))
                .collect()
        };
        //   (the store's kinds, the token, the answer)
        let table = [
            (held(&[]), "sloth", Err(NotAKind::SetNeverLoaded)),
            (held(&["walrus", "sloth"]), "sloth", Ok(())),
            (
                held(&["walrus", "sloth"]),
                "otter",
                Err(NotAKind::NotDeclared {
                    token: "otter".into(),
                    known: vec!["sloth".into(), "walrus".into()],
                }),
            ),
        ];
        for (kinds, token, answer) in table {
            assert_eq!(standing_in(&kinds, token), answer, "{kinds:?} / {token}");
        }
    }

    /// **A list declares how a tick behaves and which period it covers, and
    /// requires neither.** `tick` is a closed set of three; `covers` holds one
    /// calendar day or one ISO week. A bare list is whole with neither.
    #[test]
    fn the_list_kind_declares_tick_as_a_closed_set_and_covers_as_a_period() {
        use super::super::types::ValueType;
        assert!(SHIPPED.contains(&"list"), "list is a shipped kind");
        let declared = keys_of("list");
        let keys: Vec<(&str, ValueType)> = declared
            .iter()
            .map(|field| (field.key.as_str(), field.holds))
            .collect();
        assert_eq!(
            keys,
            [("tick", ValueType::Text), ("covers", ValueType::Period)]
        );
        let tick = &declared[0];
        assert_eq!(
            tick.one_of.as_deref(),
            Some(&["sink".to_string(), "leave".to_string(), "back".to_string()][..])
        );
        assert!(
            declared.iter().all(|field| !field.required),
            "a list is whole with neither key: {declared:?}"
        );
    }

    /// **A document declares what a reader needs before opening it, and requires
    /// none of it.** Its title is the thing's own name; the one line saying what
    /// it is, the day past which it promises nothing, and the page it mirrors are
    /// optional keys. A document is whole with none of them.
    #[test]
    fn the_document_kind_declares_its_own_optional_fields() {
        use super::super::types::ValueType;
        assert!(SHIPPED.contains(&"document"), "document is a shipped kind");
        let declared = keys_of("document");
        let keys: Vec<(&str, ValueType)> = declared
            .iter()
            .map(|field| (field.key.as_str(), field.holds))
            .collect();
        assert_eq!(
            keys,
            [
                ("one_liner", ValueType::Text),
                ("stale_after", ValueType::Date),
                ("resource", ValueType::Text),
            ]
        );
        assert!(
            declared.iter().all(|field| !field.required),
            "a document is whole with none of them: {declared:?}"
        );
    }

    /// **A view requires no key of its own.** A view that asks what is overdue
    /// looks at every kind that owes something, so it names no kind to select,
    /// and a kind that demanded `selects` would call the shipped `view:due`
    /// incomplete. What a view needs is something that narrows it, and the
    /// ask-time refusal guards that.
    #[test]
    fn the_view_kind_requires_no_key_so_an_overdue_view_is_whole_without_selects() {
        let declared = keys_of("view");
        assert!(
            declared.iter().any(|field| field.key == "selects"),
            "selects is still a key a view may hold: {declared:?}"
        );
        assert!(
            declared.iter().all(|field| !field.required),
            "a view that asks what is overdue selects no kind: {declared:?}"
        );
    }

    /// **The loop kind declares the day a snooze lasts until, as a date.** The
    /// kind is what licenses an ordering on it, so *which loops are put off
    /// past the 20th* can be asked, and the key is one a loop's schedule reads.
    /// Optional: most loops are never snoozed.
    #[test]
    fn the_rhythm_kind_declares_the_snooze_day_as_an_optional_date() {
        let declared = keys_of("rhythm")
            .into_iter()
            .find(|f| f.key == crate::attention::SNOOZED_UNTIL)
            .expect("the rhythm kind names the snooze day");
        assert_eq!(declared.holds, super::super::types::ValueType::Date);
        assert!(
            !declared.required,
            "a loop is whole without one: {declared:?}"
        );
    }

    /// **The key choosing which date a late cycle counts from holds the two
    /// tokens the arithmetic accepts, and there is only one list of them.**
    ///
    /// Free text here is worse than free text elsewhere: a mistyped value is
    /// stored silently, the arithmetic cannot read it, and the loop then reads
    /// overdue every day — a nag nobody asked for, from a typo nothing
    /// reported.
    ///
    /// Both halves, for the reason the outcome case has both: every token the
    /// policy accepts is a value the key takes, and the key takes nothing else.
    #[test]
    fn the_schedule_policy_key_holds_the_two_choices_the_arithmetic_reads() {
        let advances = keys_of("rhythm")
            .into_iter()
            .find(|f| f.key == crate::attention::ADVANCES_FROM)
            .expect("the rhythm kind names the policy key");
        for choice in crate::attention::AdvancesFrom::ALL {
            assert!(
                advances.accepts(choice.as_token()),
                "the key takes {:?}, which the arithmetic reads",
                choice.as_token(),
            );
        }
        assert_eq!(
            advances.one_of.as_deref().map(<[String]>::len),
            Some(crate::attention::AdvancesFrom::ALL.len()),
            "…and it names those and no others: {advances:?}",
        );
        assert!(
            !advances.accepts("whenever"),
            "a value the arithmetic cannot read is not one the key holds either",
        );
    }

    /// **The loop's outcome key holds the check-in's own vocabulary, and there
    /// is only one list of it.**
    ///
    /// Both halves, because each covers how the other passes on a build that is
    /// wrong: every token the verb accepts is a value the key takes, and the key
    /// takes nothing else. A declaration that had copied the three words would
    /// pass today and fail the first time the verb learns a fourth — which is
    /// the drift this asserts against, not the agreement it has right now.
    #[test]
    fn the_outcome_key_holds_the_check_ins_own_vocabulary() {
        let outcome = keys_of("rhythm")
            .into_iter()
            .find(|f| f.key == crate::attention::OUTCOME)
            .expect("the rhythm kind names the outcome key");
        for token in Outcome::ALL {
            assert!(
                outcome.accepts(token.as_token()),
                "the key takes {:?}, which is a word the check-in verb accepts",
                token.as_token(),
            );
        }
        assert_eq!(
            outcome.one_of.as_deref().map(<[String]>::len),
            Some(Outcome::ALL.len()),
            "…and it names those and no others: {outcome:?}",
        );
        assert!(
            !outcome.accepts("swapped"),
            "a word the verb does not accept is not one the key holds either",
        );
    }

    /// **`work` ships the project-management keys, and every one is optional.**
    ///
    /// The spellings are pinned as literals: they are STORED in a fields bag
    /// and nothing outside this process declares them, so a rename that moved
    /// the constant and its assertion together would orphan every record
    /// already written under the old spelling.
    /// **A bot names who it reports to, as a link to another bot, and requires
    /// nothing.** The key is declared so that the chart is walkable by its own
    /// name in both directions: out to a manager, in to everyone who reports
    /// there. The spelling is pinned as a literal because it is stored in a
    /// fields bag and nothing outside this process declares it.
    /// **A bot names what it is working on, as a link to any thing, and
    /// requires nothing.** The spelling is pinned as a literal because it is
    /// stored in a fields bag and nothing outside this process declares it.
    /// **A topic names the operator, as a link to a person, and requires
    /// nothing.** The instance's own record holds it, so the key is declared for
    /// the same reason `reports_to` is: a handle held in a field is a link, and
    /// the declaration is what makes it walkable by its name. The spelling is
    /// pinned as a literal because it is stored in a fields bag and nothing
    /// outside this process declares it.
    #[test]
    fn shipped_work_bot_and_topic_keys_keep_their_declared_shapes() {
        use super::super::types::{Kinds, ValueType};
        // An open reference needs Some(None); None would omit its check.
        for (kind, key, holds, list, points_at) in [
            ("work", "owner", ValueType::Reference, Some(false), None),
            (
                "work",
                "waiting_on",
                ValueType::Reference,
                Some(false),
                None,
            ),
            ("work", "depends_on", ValueType::Reference, Some(true), None),
            ("work", "commit", ValueType::Text, None, None),
            ("work", "verified_by", ValueType::Text, None, None),
            (
                "bot",
                "reports_to",
                ValueType::Reference,
                Some(false),
                Some(Some(crate::memory::EntityKind::BOT)),
            ),
            (
                "bot",
                "working_on",
                ValueType::Reference,
                Some(false),
                Some(None),
            ),
            (
                "topic",
                "operator",
                ValueType::Reference,
                Some(false),
                Some(Some(crate::memory::EntityKind::PERSON)),
            ),
        ] {
            let declared = keys_of(kind);
            let field = declared
                .iter()
                .find(|field| field.key == key)
                .unwrap_or_else(|| panic!("{kind} names '{key}': {declared:?}"));
            assert_eq!(field.holds, holds, "{kind}: {field:?}");
            if let Some(list) = list {
                assert_eq!(field.list, list, "{kind}: {field:?}");
            }
            if let Some(points_at) = points_at {
                assert_eq!(
                    field.points_at,
                    points_at.map(Kinds::one),
                    "{kind}: {field:?}"
                );
            }
        }
        for kind in ["work", "bot", "topic"] {
            let declared = keys_of(kind);
            assert!(
                declared.iter().all(|field| !field.required),
                "{kind}: {declared:?}"
            );
        }
        assert!(keys_of("work").iter().all(|field| field.key != "due_on"));
    }

    /// **The words a work item's status may hold are the shipped five, the
    /// instance's columns and the governing project's, once each and in that
    /// order.** A project cannot take a word the instance lists out of the set,
    /// and the instance cannot take one the project lists.
    #[test]
    fn the_accepted_words_are_the_five_then_the_instances_then_the_projects() {
        let fields = |columns: &str| -> std::collections::BTreeMap<String, String> {
            [(COLUMNS.to_string(), columns.to_string())]
                .into_iter()
                .collect()
        };
        let instance = fields("considering, someday, next, now, waiting, done");
        let project = fields("inbox, someday, next, now, waiting, done, considering");
        assert_eq!(
            accepted_words(&instance, Some(&project)),
            [
                "someday",
                "next",
                "now",
                "waiting",
                "done",
                "considering",
                "inbox"
            ],
        );
        assert_eq!(
            accepted_words(&std::collections::BTreeMap::new(), None),
            WORK_STATUSES,
            "with no list anywhere the five hold",
        );
        assert_eq!(
            accepted_words(&std::collections::BTreeMap::new(), Some(&project)),
            [
                "someday",
                "next",
                "now",
                "waiting",
                "done",
                "inbox",
                "considering"
            ],
            "a project's own order is kept for the words it adds",
        );
    }

    /// **`meaning_of` reads a shipped word as itself and a mapped word as what it
    /// is mapped to, and says nothing for any other.**
    #[test]
    fn a_word_means_itself_when_shipped_what_it_is_mapped_to_otherwise_and_nothing_else() {
        let instance: std::collections::BTreeMap<String, String> = [
            ("status_word/considering", "someday"),
            ("status_word/vague", "finished"),
            ("status_word/done", "someday"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        assert_eq!(meaning_of("next", &instance), Some("next"));
        assert_eq!(meaning_of("considering", &instance), Some("someday"));
        assert_eq!(meaning_of(" considering ", &instance), Some("someday"));
        assert_eq!(meaning_of("done", &instance), Some("done"));
        assert_eq!(meaning_of("vague", &instance), None);
        assert_eq!(meaning_of("unheard of", &instance), None);
    }

    /// **`work` and `project` hold one status vocabulary, and it is a closed
    /// set of five.** Free text here is what the keys exist to end: a status
    /// nobody can compare is one a cold session cannot ask "what is next" of.
    #[test]
    fn work_and_project_hold_the_same_five_statuses() {
        for kind in ["work", "project"] {
            let status = keys_of(kind)
                .into_iter()
                .find(|f| f.key == "status")
                .unwrap_or_else(|| panic!("the {kind} kind names status"));
            assert_eq!(
                status.one_of.as_deref(),
                Some(&["someday", "next", "now", "waiting", "done"].map(String::from)[..]),
                "{kind}: {status:?}",
            );
            assert!(!status.required, "{kind}: {status:?}");
            assert!(status.accepts("waiting"), "{kind}");
            assert!(
                !status.accepts("drafted, not asked"),
                "{kind}: free text is not a status",
            );
        }
        let project = keys_of("project");
        assert_eq!(
            project.iter().map(|f| f.key.as_str()).collect::<Vec<_>>(),
            ["status", "columns", "depends_on"],
            "a project gets the status, its columns and the need work shares: {project:?}",
        );
        assert!(
            project[1].list,
            "the columns are an ordered list: {project:?}"
        );
    }

    /// **Work, project and promise can need another thing, and no other kind
    /// can.** The key is one definition (a list of references, never required),
    /// and its spelling is pinned as a literal: it is stored in a fields bag and
    /// nothing outside this process declares it. A kind that names no key stays
    /// keyless, because a kind that names keys is held as a shipped type and a
    /// caller's type named after it is refused.
    #[test]
    fn only_the_kinds_with_an_end_state_declare_depends_on() {
        use super::super::types::ValueType;
        for kind in SHIPPED {
            let needs: Vec<_> = keys_of(kind)
                .into_iter()
                .filter(|field| field.key == "depends_on")
                .collect();
            if ["work", "project", "promise"].contains(&kind) {
                assert_eq!(needs.len(), 1, "{kind} declares depends_on once");
                assert_eq!(needs[0].holds, ValueType::Reference, "{kind}: {needs:?}");
                assert!(needs[0].list && !needs[0].required, "{kind}: {needs:?}");
            } else {
                assert!(needs.is_empty(), "{kind} stays without a need: {needs:?}");
            }
        }
        assert!(
            keys_of("place").is_empty(),
            "place names no key, so a caller's type named place gates nothing"
        );
    }
}
