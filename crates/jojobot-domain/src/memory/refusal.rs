//! The refusal vocabulary of the domain: every way a memory write or read says no.

use super::*;

/// Why a memory operation failed. Adapters map their transport/parse errors into
/// these; the domain and the MCP layer speak only this vocabulary.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MemoryError {
    /// A declaration changes how keys already held are folded (rule 472).
    #[error("the declaration of '{incoming_name}' changes how held keys fold", incoming_name = .incoming.name)]
    RefusalForFoldMoves {
        incoming: Box<types::DeclaredType>,
        moved: Vec<(types::FoldMove, usize)>,
        token: String,
        reason_owed: bool,
    },
    /// The owner and chart heads are the callers that may change a role object.
    /// `act` names the refused operation, as a refusal says it.
    #[error("the role '{role}' may only be changed by its owner or a chart head")]
    HandleDeclined {
        role: EntityId,
        act: String,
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
    /// **The write would finish a thing while something it needs is not met.**
    ///
    /// The write is well formed, and the thing stays as it is. A caller who
    /// finishes it anyway sends the same write again with the token this refusal
    /// minted and a reason, and the reason is kept (rule 769).
    #[error(
        "this cannot be finished while what it needs is unmet: {}. Finish each need, or send \
         the same write again with the override_token this refusal carries and an \
         override_reason",
        needs.join(", ")
    )]
    UnmetNeeds {
        /// The thing the write finishes, as its handle.
        subject: String,
        /// Each need that is not met, as `handle (why)`. A boxed slice, so the error
        /// stays under the size clippy holds an error to.
        needs: Box<[String]>,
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
        /// The handles of the damaged things, when the reader knows them apart
        /// from the sentence. Empty when it names them only in `what`.
        things: Vec<EntityId>,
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
pub(super) fn live_addresses(nearest: &[String]) -> String {
    if nearest.is_empty() {
        return "; it has no claims yet".to_string();
    }
    format!("; addresses here: {}", nearest.join(", "))
}

/// Name the handle a never-loaded refusal was reached through, when there is
/// one to name.
pub(super) fn attempted_handle(attempted: &Option<String>) -> String {
    match attempted {
        Some(handle) => format!("'{handle}': "),
        None => String::new(),
    }
}

/// Render the guard's nearby candidates for an error message.
pub(super) fn nearest_handles(nearest: &[guard::EntityMatch]) -> String {
    if nearest.is_empty() {
        return String::new();
    }
    let list: Vec<String> = nearest
        .iter()
        .map(|m| format!("{} ({})", m.handle, m.name))
        .collect();
    format!("; did you mean: {}", list.join(", "))
}
