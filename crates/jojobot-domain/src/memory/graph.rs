//! **The graph query: say the shape you want, and get that shape back.**
//!
//! Three axes, and they combine. **Select** says which objects the answer is
//! about — one named handle, a kind, the things that answer a type, a key and
//! the value it holds. **Include** says what of each object comes back — its
//! facts, its prose, or neither. **Follow** says which edges to walk and how
//! far, and the answer NESTS: a walked object carries the objects it reached,
//! each carrying its own.
//!
//! **Nesting is the reason this exists.** A flat list of hits answers "which
//! people are in Shelbyville"; it cannot answer "which people are in
//! Shelbyville, and what does each of them eat" without the caller holding the
//! first answer and asking again per row. The shape is the answer.
//!
//! **It is vocabulary plus one pure resolution.** [`resolve`] takes the store's
//! own documents and returns objects; nothing here does I/O, so the walk is
//! testable without a store and identical whichever store answers.

use std::collections::BTreeMap;

use super::filter::{Filter, Order, Test};

use super::{
    EdgeShape, EntityId, EntityKind, Fact, FactAddress, FactStatus, MemoryError, types,
    validate_form,
};
use crate::log::claims::State;

#[cfg(any(test, feature = "testing"))]
mod testing;

/// **How far a walk may go.** A bound rather than a preference: an edge may
/// point back at where it came from, and a walk with no ceiling on a graph with
/// a cycle in it is one that returns when the process dies.
///
/// The visited set already stops a cycle repeating; this stops a query asking
/// for a subgraph nobody can read.
pub const MAX_DEPTH: usize = 5;

/// **What a key filter is asked OF**, which is two different questions under
/// one shape.
///
/// *Which friends have eaten three or more donuts* is about what each friend
/// HOLDS — the newest write of the key, or the total when the key is a counter.
/// *Which visits cost more than fifty* is about occurrences, and no folding
/// answers it: it wants the individual record.
///
/// **They were one question once and the answer was the record's**, which made
/// the first question quietly unanswerable: it returned the friends holding a
/// single record saying three and left out the friend with three records of
/// one. It returned rows and read like an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    /// **What the thing holds**, over its writes folded together — the same map
    /// the type question is asked of. The default, because it is the question a
    /// caller asking about a THING is asking.
    #[default]
    Thing,
    /// **What one record says.** An object is selected when a single record of
    /// its answers every filter of this scope, and it arrives carrying the
    /// records that answered.
    Record,
}

impl Scope {
    /// The token this reads and writes as.
    pub fn as_token(self) -> &'static str {
        match self {
            Scope::Thing => "thing",
            Scope::Record => "record",
        }
    }

    /// The scope a token names, or nothing when it names none.
    pub fn of_token(token: &str) -> Option<Scope> {
        match token.trim() {
            "thing" => Some(Scope::Thing),
            "record" => Some(Scope::Record),
            _ => None,
        }
    }
}

/// **One key, and optionally the value it must hold.**
///
/// `value: None` asks only that the key is carried at all — which is a
/// different question from any particular value and the one to ask when you
/// want everything that records a thing rather than everything that records it
/// one way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldFilter {
    /// The key, exactly as it is spelled. Matching is structural, so nothing
    /// has to have declared it.
    ///
    /// **`None` asks about the VALUE under any key at all** — *is this held as
    /// a value anywhere on this thing*, as opposed to sitting in its prose.
    /// That is what *did somebody record this so it can be asked for later*
    /// reduces to, and it is the question a caller has when it knows what was
    /// written and not where it went.
    ///
    /// A filter naming neither a key nor a value asks nothing and is refused.
    pub key: Option<String>,
    /// The value it must hold, compared whole and trimmed. `None` matches any
    /// value.
    pub value: Option<String>,
    /// **How the two values are compared**, and it is licensed by what the key
    /// was declared to hold rather than chosen freely. Equality needs no
    /// declaration and is the default.
    pub compare: types::Compare,
    /// **What this is asked of** — what the thing holds, or what one record
    /// says. [`Scope::Thing`] unless the caller says otherwise.
    pub scope: Scope,
    /// **A whole expression, as one filter.** When it is here the filter IS this
    /// tree, asked in `scope`, and `key`, `value` and `compare` say nothing. It is
    /// how an expression a caller wrote rides where a key filter rides, so it
    /// narrows a selection and a walk the way a key filter does.
    pub tree: Option<Filter>,
}

impl FieldFilter {
    /// A filter asking only that the key is there.
    pub fn key(key: &str) -> Self {
        FieldFilter {
            key: Some(key.trim().to_string()),
            value: None,
            compare: types::Compare::Equals,
            scope: Scope::Thing,
            tree: None,
        }
    }

    /// **A filter asking that SOME key holds this value**, without naming
    /// which.
    ///
    /// **It reads the fields and never the prose**, which is the whole of the
    /// question: a string somebody wrote into a sentence is not a value
    /// anything can be asked for later, and an answer that could not tell the
    /// two apart would be the breadth verb rather than this one.
    pub fn anywhere(value: &str) -> Self {
        FieldFilter {
            key: None,
            value: Some(value.trim().to_string()),
            compare: types::Compare::Equals,
            scope: Scope::Thing,
            tree: None,
        }
    }

    /// A filter asking that the key holds this value.
    pub fn holding(key: &str, value: &str) -> Self {
        FieldFilter {
            value: Some(value.trim().to_string()),
            ..FieldFilter::key(key)
        }
    }

    /// A filter asking that the key's value stands in some relation to this
    /// one — the ordering a declaration licenses.
    pub fn comparing(key: &str, compare: types::Compare, value: &str) -> Self {
        FieldFilter {
            compare,
            ..FieldFilter::holding(key, value)
        }
    }

    /// **A whole filter tree, asked in one scope** — what an expression reads
    /// into.
    pub fn expression(tree: Filter, scope: Scope) -> Self {
        FieldFilter {
            key: None,
            value: None,
            compare: types::Compare::Equals,
            scope,
            tree: Some(tree),
        }
    }

    /// **This filter as a leaf of the filter tree**, the one thing a key filter
    /// is evaluated by. A key with no value asks only that the key is carried;
    /// a key with a value asks the comparison; no key asks about the value under
    /// any key at all.
    pub fn as_filter(&self) -> Filter {
        if let Some(tree) = &self.tree {
            return tree.clone();
        }
        match (&self.key, &self.value) {
            (Some(key), None) => Filter::exists(key),
            (Some(key), Some(wanted)) => Filter::comparing(key, self.compare, wanted),
            (None, Some(wanted)) => Filter::anywhere(Test::of(self.compare, wanted)),
            // Refused before it reaches here; false rather than true so a
            // filter that asked nothing cannot select everything.
            (None, None) => Filter::Any(Vec::new()),
        }
    }
}

/// **Every filter of one scope, as one tree.** An AND of leaves, which is how a
/// list of key filters has always combined.
fn all_of_scope<'f>(filters: impl Iterator<Item = &'f FieldFilter>, scope: Scope) -> Filter {
    Filter::All(
        filters
            .filter(|f| f.scope == scope)
            .map(FieldFilter::as_filter)
            .collect(),
    )
}

/// **A filter has to ask something.**
///
/// A key spelled empty is a caller mistake, and so is a filter naming neither a
/// key nor a value: it selects everything or nothing depending on which way the
/// predicate happens to fall, and neither is an answer anybody asked for.
fn validate_filter(field: &FieldFilter) -> Result<(), MemoryError> {
    if field.tree.is_some() {
        return Ok(());
    }
    match (&field.key, &field.value) {
        (Some(key), _) if key.trim().is_empty() => Err(MemoryError::InvalidQuery(
            "a key filter names no key".into(),
        )),
        (None, None) => Err(MemoryError::InvalidQuery(
            "a key filter names neither a key nor a value, so it asks nothing. Name the key to \
             ask what it holds, or name the value to ask whether anything holds it"
                .into(),
        )),
        _ => Ok(()),
    }
}

/// **Which objects the answer is about.** Every field narrows, and they
/// combine: a kind AND a type AND a key's value describe one set, not three.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selection {
    /// One entity by handle. **A named subject always comes back**, even when
    /// the filters below match none of its facts — naming a handle asks for
    /// that object, where a filter asks which objects, and answering "no such
    /// thing" to the first because of the second would make a typo and an
    /// empty page read alike.
    pub subject: Option<EntityId>,
    /// Every entity of one kind.
    pub kind: Option<EntityKind>,
    /// **Only the direct children of this entity.** A property of the object
    /// itself, like its kind, so it combines with `kind`: the roles of one bot
    /// is a kind and a parent. One level, never a subtree, for the reason
    /// `list_entities`' own parent argument is.
    pub parent: Option<EntityId>,
    /// **Only the roots**: things with no parent, or filed under a handle
    /// nothing standing answers to. A property of the object itself, like its
    /// kind and parent, so it combines with `kind`. The index's unreachable
    /// list asks the same question: nobody's child is a root.
    pub roots: bool,
    /// **Objects that answer this type**, matched structurally over the keys
    /// their records carry — never over what anybody declared them to be.
    ///
    /// Asked of the THING: the newest write of each key on it, so an object
    /// described over several records answers a type that no one of them
    /// answers alone. See [`super::folded_fields`].
    ///
    /// A partial answer is an answer. An object carrying some of the keys comes
    /// back saying which it lacks, because a filter that kept only whole ones
    /// would hide exactly the objects worth finding.
    pub answers_type: Option<types::DeclaredType>,
    /// Objects carrying these keys and the values named. **Each filter says
    /// what it is asked of** — what the thing holds, or what one record says
    /// (see [`Scope`]) — and the ones asked of a record must all hold on the
    /// SAME record, because they describe a single record rather than a pair of
    /// separate questions.
    pub fields: Vec<FieldFilter>,
    /// **The order the selected objects come back in**: a key and a direction,
    /// applied to the whole selection before any cut, so a page of the answer is
    /// a page of the order. `None` keeps handle order. See [`Order`].
    pub order: Option<Order>,
    /// **Records around a day**, on the clock this names. See [`Nearness`].
    pub near: Option<Nearness>,
    /// **The selection is every thing that owes something**, because the call
    /// asks what is owed and a view's overdue question names no kind: the
    /// overdue pass keeps only the things that carry keys a carrier speaks for,
    /// whatever their kind. It counts as naming what to recall, so a view that
    /// asks `overdue` need not select a kind.
    pub owed: bool,
    /// **Readiness is asked of the work**, because the call is a view that asks
    /// what is ready or the whole plan. Readiness is a question about work and
    /// only work answers it, so it names what to recall as a kind does.
    pub ready: bool,
    /// **The things defrag has not reviewed**, because the call asks for the
    /// review queue or is a view that does. Every kind can wait for defrag, so
    /// it names what to recall as `owed` does and the pass keeps what waits.
    pub unreviewed: bool,
}

/// **The ways a recall says what it is about.** A selection that uses none of
/// them asks for the whole store, which is not a question
/// ([`Selection::narrows_nothing`]). **This is the one list**: the test of a
/// selection, the test of a view's keys and the sentences that tell a caller
/// what would narrow are all built from [`Narrowing::ALL`], so adding a way
/// here is the only edit that teaches all three.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Narrowing {
    /// One named handle.
    Subject,
    /// A kind.
    Kind,
    /// The direct children of a thing.
    Parent,
    /// The things that sit under nothing standing.
    Roots,
    /// What has fallen due, whatever kinds owe something.
    Overdue,
    /// What can be started, or the whole plan: readiness asked of the work.
    Readiness,
    /// What defrag has not reviewed: a thing whose newest write is later than
    /// its review stamp, or that has none.
    Unreviewed,
    /// The things answering a declared type.
    AnswersType,
    /// A filter on keys, the `fields` of a call or a `where` line.
    Filter,
    /// Records around a day.
    Near,
}

impl Narrowing {
    /// Every way a recall can narrow.
    pub const ALL: [Narrowing; 10] = [
        Narrowing::Subject,
        Narrowing::Kind,
        Narrowing::Parent,
        Narrowing::Roots,
        Narrowing::Overdue,
        Narrowing::Readiness,
        Narrowing::Unreviewed,
        Narrowing::AnswersType,
        Narrowing::Filter,
        Narrowing::Near,
    ];

    /// **The key a view holds it under**, as a caller writes it in `sets`, or
    /// `None` for a way a view cannot hold: a view is a question asked by name,
    /// and the thing it is about or the day it reads around are the asker's.
    pub fn view_spelling(self) -> Option<&'static str> {
        match self {
            Narrowing::Kind => Some("selects"),
            Narrowing::Parent => Some("parent"),
            Narrowing::Overdue => Some("asks: overdue"),
            Narrowing::Readiness => Some("asks: ready or asks: plan"),
            Narrowing::Unreviewed => Some("asks: unreviewed"),
            Narrowing::AnswersType => Some("answers_type"),
            Narrowing::Filter => Some("where"),
            Narrowing::Subject | Narrowing::Roots | Narrowing::Near => None,
        }
    }

    /// Does a view with these fields narrow in this way?
    fn held_by_view(self, fields: &BTreeMap<String, String>) -> bool {
        let held = |key: &str| {
            fields
                .get(key)
                .is_some_and(|value| !value.trim().is_empty())
        };
        match self {
            Narrowing::Kind => held("selects"),
            Narrowing::Parent => held("parent"),
            Narrowing::Overdue => fields.get("asks").map(String::as_str) == Some("overdue"),
            Narrowing::Readiness => fields
                .get("asks")
                .is_some_and(|word| super::readiness::Ask::named(word).is_some()),
            Narrowing::Unreviewed => fields.get("asks").map(String::as_str) == Some("unreviewed"),
            Narrowing::AnswersType => held("answers_type"),
            Narrowing::Filter => held("where"),
            Narrowing::Subject | Narrowing::Roots | Narrowing::Near => false,
        }
    }

    /// **The keys that would narrow a view**, spelled as a caller writes them.
    pub fn view_keys() -> Vec<&'static str> {
        Narrowing::ALL
            .into_iter()
            .filter_map(Narrowing::view_spelling)
            .collect()
    }
}

/// **Does a view's own fields narrow its question?** A view's key filters are
/// records on the view and are not in its fields; a view that holds only those
/// is judged when it is asked, on the whole question.
pub fn view_narrows(fields: &BTreeMap<String, String>) -> bool {
    Narrowing::ALL.iter().any(|way| way.held_by_view(fields))
}

impl Selection {
    /// **Does this selection choose anything at all?**
    ///
    /// A selection that narrows nothing is a request for the whole store,
    /// which is not a question — and it is also what a caller who named only a
    /// record to trace has sent, so the two readers of this condition are the
    /// refusal and the fill that makes the refusal unnecessary. One definition,
    /// because a second could come to disagree about what counts as a
    /// question: it is [`Narrowing::ALL`] asked of this selection, and every
    /// refusal that lists what narrows is built from the same list.
    pub fn narrows_nothing(&self) -> bool {
        // A caller that handed in the set to read has already narrowed.
        !Narrowing::ALL.iter().any(|way| self.narrowed_by(*way))
    }

    /// What it asks of the values a thing holds: every filter of that scope, and any key of the
    /// type it names.
    pub fn asked_of_things(&self) -> Filter {
        let fields = self
            .fields
            .iter()
            .filter(|field| field.scope == Scope::Thing);
        let of_type = self.answers_type.iter().map(|declared| {
            let keys = declared
                .fields
                .iter()
                .map(|field| Filter::exists(&field.key));
            Filter::Any(keys.collect())
        });
        Filter::All(fields.map(FieldFilter::as_filter).chain(of_type).collect())
    }

    /// Does this selection narrow in this one way?
    fn narrowed_by(&self, way: Narrowing) -> bool {
        match way {
            Narrowing::Subject => self.subject.is_some(),
            Narrowing::Kind => self.kind.is_some(),
            Narrowing::Parent => self.parent.is_some(),
            Narrowing::Roots => self.roots,
            Narrowing::Overdue => self.owed,
            Narrowing::Readiness => self.ready,
            Narrowing::Unreviewed => self.unreviewed,
            Narrowing::AnswersType => self.answers_type.is_some(),
            Narrowing::Filter => !self.fields.is_empty(),
            Narrowing::Near => self.near.is_some(),
        }
    }

    /// Does this fact answer every filter asked of a record. A fact carrying no
    /// field answers none of them.
    pub fn keeps(&self, fact: &Fact) -> bool {
        all_of_scope(self.fields.iter(), Scope::Record).holds(&fact.fields)
            && self.near.is_none_or(|near| near.holds(Days::of(fact)))
    }
}

/// **Which of a claim's clocks a neighbourhood read compares.**
///
/// The two answer different questions and a read that silently picked one
/// would mislead. *What did Milhouse say back in August* asks when the claim is
/// true OF. *What was filed that week* asks when jojobot took it in.
///
/// ⚠️ **The staleness date is deliberately not here.** Its own definition is a
/// fact about our knowledge rather than about the world, and nothing fires on
/// it, so it places no claim in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Clock {
    /// **The day the claim was MADE** — the default, because *what did they say
    /// back in August* is a question about when things were said.
    ///
    /// ⛔️ **Not the day the thing happened.** That is its own field now, and
    /// this clock does not read it: a claim recorded in October about a summer
    /// event sits in October here, which is where a caller asking what was
    /// recorded that week expects to find it.
    #[default]
    RecordedOn,
    /// **The day jojobot took the record in.**
    ///
    /// ⚠️ **Not every record carries one.** A record written before the stamp
    /// existed has none and keeps none, so a read on this clock cannot place
    /// it. Those are counted and reported rather than dropped: a smaller answer
    /// that says nothing about what it could not reach is the failure this
    /// whole read exists to avoid.
    TakenIn,
    /// **The day the thing HAPPENED**, [`ClaimAttributes::happened_at`] rather than
    /// either clock above. *What was going on around then* asks this one:
    /// a claim recorded in October about a summer trip sits in summer here,
    /// which is where a caller asking what was happening that week expects
    /// to find it — the opposite placement from [`Clock::RecordedOn`].
    ///
    /// ⚠️ **Not every claim carries one.** A claim with no event day of its
    /// own cannot be placed on this clock, and is counted rather than
    /// silently dropped — the same contract [`Clock::TakenIn`] already
    /// keeps.
    HappenedAt,
}

/// **What else was recorded around a day.**
///
/// Things near in time cue one another, and real questions arrive shaped as
/// *when plus who*. Every claim already carries its dates; this is what lets
/// them be asked associatively.
///
/// ⛔️ **Not a query language and not inference.** A window over dates the
/// store already holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Nearness {
    /// The day the question is asked around.
    pub day: jiff::civil::Date,
    /// **How far either side counts as near**, in days. Symmetric: what came
    /// just before a day and just after it are equally what surrounded it.
    pub within_days: u32,
    /// Which clock is compared.
    pub clock: Clock,
}

/// **The days a claim's clocks read.** A served fact and a stored claim both hand them over,
/// so a day is tested with no claim built.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Days {
    pub(crate) recorded_at: jiff::civil::Date,
    pub(crate) inserted_at: Option<jiff::Timestamp>,
    pub(crate) happened_at: Option<jiff::civil::Date>,
    pub(crate) happened_through: Option<jiff::civil::Date>,
}

impl Days {
    pub(crate) fn stored(claim: &crate::log::claims::ClaimBody) -> Self {
        Self {
            recorded_at: claim.recorded_at,
            inserted_at: claim.inserted_at,
            happened_at: claim.attributes.happened_at,
            happened_through: claim.attributes.happened_through,
        }
    }

    fn of(fact: &Fact) -> Self {
        Self {
            recorded_at: fact.recorded_at,
            inserted_at: fact.inserted_at,
            happened_at: fact.attributes.happened_at,
            happened_through: fact.attributes.happened_through,
        }
    }
}

impl Nearness {
    /// **Where a claim sits on the chosen clock**, or nothing when this clock
    /// cannot place it.
    fn placed(&self, days: Days) -> Option<jiff::civil::Date> {
        match self.clock {
            Clock::RecordedOn => Some(days.recorded_at),
            Clock::TakenIn => days
                .inserted_at
                .map(|at| at.to_zoned(jiff::tz::TimeZone::UTC).date()),
            Clock::HappenedAt => days.happened_at,
        }
    }

    /// Is this claim inside the window.
    ///
    /// **On [`Clock::HappenedAt`], a claim carrying [`ClaimAttributes::happened_through`]
    /// occupies the whole closed range from `happened_at` to it** — the day
    /// asked about is near when it falls inside that range, or within the
    /// window of whichever end it is closer to. A claim with no
    /// `happened_through` has a range of one day, which is
    /// [`ClaimAttributes::happened_at`] alone: the single-day case is unchanged.
    pub(crate) fn holds(&self, days: Days) -> bool {
        if self.clock == Clock::HappenedAt {
            let Some(start) = days.happened_at else {
                return false;
            };
            let end = days.happened_through.unwrap_or(start);
            if start <= self.day && self.day <= end {
                return true;
            }
            let nearest = if self.day < start { start } else { end };
            let span = self.day.since(nearest).map(|s| s.get_days().abs());
            return span.is_ok_and(|days| days <= i64::from(self.within_days) as i32);
        }
        self.placed(days).is_some_and(|at| self.holds_day(at))
    }

    /// Whether this clock can place these days at all.
    pub(crate) fn places(&self, days: Days) -> bool {
        self.placed(days).is_some()
    }

    /// Is a day inside the window, either side of the day asked about.
    pub fn holds_day(&self, at: jiff::civil::Date) -> bool {
        let span = self.day.since(at).map(|s| s.get_days().abs());
        span.is_ok_and(|days| days <= i64::from(self.within_days) as i32)
    }

    /// **A fact this clock cannot place at all.** Counted, never silently
    /// dropped.
    pub fn unplaceable(&self, fact: &Fact) -> bool {
        !self.places(Days::of(fact))
    }
}

/// **What of each object comes back.**
///
/// Both may be off: a caller that wants the shape of the graph and not its
/// contents gets handles and the edges between them, which is the cheapest
/// useful answer and a legitimate question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Include {
    /// The object's facts.
    pub facts: bool,
    /// The object's prose — the human half of its page, **whole**. A charter is
    /// prose; so is a portrait. Nothing here knows which is which.
    pub prose: bool,
    /// **Serve a shape's sources alongside it, on the same listing.**
    ///
    /// Off by default: a shape already carries its sources' content in its own
    /// words, so the listing that also carries the shape leaves them out and
    /// says how many and how to reach them. This only ever narrows
    /// [`Object::facts`] — a record asked for by name (`history_record`, or a
    /// mark's own address) is still served whole, because elision applies to
    /// the listing rather than to the record.
    pub stood_for: bool,
    /// **Count what sits under each object it selected, and say when it was last written.**
    /// Off by default. Each selected object then carries [`Object::children`], taken
    /// from one pass over the inventory the walk already read.
    pub counted: bool,
    /// **The status of the records the call lists**, when it asked for one. The
    /// fold of a shape's sources asks [`lists`] with it, so a shape the call
    /// will not list folds nothing out. It applies to the objects the call
    /// selected, never to those a walk reached.
    pub status: Option<FactStatus>,
}

/// **Whether a call that asked for `status` lists this record.** The one
/// question both the listing and the fold of a shape's sources ask.
pub fn lists(status: Option<FactStatus>, fact: &Fact) -> bool {
    status.is_none_or(|want| fact.status == want)
}

impl Default for Include {
    /// Facts, and no prose. Facts are what this verb has always answered with,
    /// and prose is a page rather than a row: shipping every object's page
    /// unasked is the cost a caller cannot decline.
    fn default() -> Self {
        Include {
            facts: true,
            prose: false,
            stood_for: false,
            counted: false,
            status: None,
        }
    }
}

/// **Which end of an edge a walk leaves by.**
///
/// An edge is written on the record that draws it, so the two directions are
/// two different questions. From a person, `Out` reaches the party they are
/// attending. From the party, `In` reaches its guests. A walk that could only
/// go one way would answer half the questions and give no sign of the half it
/// dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Direction {
    /// The edges this object's own records draw.
    #[default]
    Out,
    /// The edges other objects' records draw AT this one.
    In,
}

impl Direction {
    /// The token this reads and writes as.
    pub fn as_token(self) -> &'static str {
        match self {
            Direction::Out => "out",
            Direction::In => "in",
        }
    }

    /// The direction a token names, or nothing when it names none.
    pub fn of_token(token: &str) -> Option<Direction> {
        match token.trim() {
            "out" => Some(Direction::Out),
            "in" => Some(Direction::In),
            _ => None,
        }
    }
}

/// **What a walk travels along.**
///
/// Two vocabularies, and they are not the same thing. An **edge shape** is one
/// of the five names for a link nobody typed. A **relation** is a link a
/// declaration made: a key some type declared to hold a reference, which a walk
/// can follow by the key's own name. A value that is a handle is a link under
/// any key, declared or not; the declaration adds the kind the value must point
/// at and that walk by name, and never decides whether the link exists.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Along {
    /// Any edge at all — "whatever it is connected to".
    #[default]
    AnyEdge,
    /// One edge shape.
    Edge(EdgeShape),
    /// **A declared relation: the KEY some type declared to hold a reference.**
    /// [`Follow::direction`] says which way to travel it.
    Relation(String),
}

/// **What a walk travelled along to reach an object.** The answer's half of
/// [`Along`], and it names one link rather than a set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// An edge, by its shape.
    Edge(EdgeShape),
    /// A declared relation, by the name it was followed under.
    Relation(String),
    /// **A handle written into a claim's own words** — an admission that the
    /// link is there, weaker even than [`EdgeShape::Connection`]'s: nobody
    /// drew it on purpose, an entity's name just appears in a sentence. Never
    /// rendered as an edge, so a reader cannot mistake one for the other.
    Mention,
    /// **A claim's `refs`** — the entities it touches with no claim about how.
    Ref,
    /// **A field whose value is another thing's handle**, under any key. The
    /// value being a handle is what makes it a link; declaring the key a
    /// reference adds the kind it must point at and a walk by the key's name,
    /// never whether the link exists.
    Field,
}

impl Link {
    /// The token this reads as — the shape's own, the relation's name, or a
    /// fixed word for the two kinds of link with no name of their own.
    pub fn token(&self) -> &str {
        match self {
            Link::Edge(shape) => shape.as_token(),
            Link::Relation(name) => name.as_str(),
            Link::Mention => "mention",
            Link::Ref => "ref",
            Link::Field => "field",
        }
    }
}

/// **Which edges to walk, and how far.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Follow {
    /// What to travel along: any edge, one shape, or a declared relation.
    pub along: Along,
    /// **Which end to leave by**, for a relation as much as for an edge shape.
    /// `None` is outbound.
    ///
    /// A relation is followed by its KEY, and one key name cannot encode two
    /// ways. The same entity can both hold a key and be pointed at by one: out
    /// of a record, `owner` reaches the handle that record holds; in to an
    /// entity, `owner` reaches every record pointing at it. Without a direction
    /// beside the name the walk answers one of those two questions and gives no
    /// sign of the other.
    pub direction: Option<Direction>,
    /// How many hops. One is the neighbours; two is the neighbours' neighbours.
    pub depth: usize,
    /// **What the walk keeps of what it reaches.** Empty keeps everything,
    /// which is what a walk did before it could filter.
    ///
    /// The same filters a selection takes, asked the same two ways: one asked
    /// of the THING is answered by its folded fields, and one asked of a RECORD
    /// keeps an object when a single record of its answers every filter of that
    /// scope, which then arrives with it. See [`Scope`] — a filter that meant
    /// one thing here and another in a selection would be the defect the scope
    /// exists to name, wearing a second name.
    pub keeping: Vec<FieldFilter>,
    /// **Keep only what FITS this type** — an object whose records carry every
    /// key the type names, between them.
    ///
    /// Fitting is not the same question as [`Selection::answers_type`], which
    /// keeps an object carrying SOME of the keys and reports which it lacks. A
    /// walk narrowed by a partial match could not exclude anything it reached
    /// through one of the type's own keys, which is most of what a walk is for;
    /// and what a caller means by "which of these are pets" is the ones that
    /// are, not the ones that share a field with one.
    pub fits_type: Option<types::DeclaredType>,
}

impl Follow {
    /// One hop along every edge, outbound.
    pub fn hop() -> Self {
        Follow {
            along: Along::AnyEdge,
            direction: None,
            depth: 1,
            keeping: Vec::new(),
            fits_type: None,
        }
    }

    /// The direction this walk leaves by. Outbound unless it says otherwise,
    /// whether the walk follows an edge shape or a relation's key.
    pub fn direction(&self) -> Direction {
        self.direction.unwrap_or_default()
    }

    /// Whether what a thing holds answers the filters asked of things.
    pub fn holds(&self, fields: &BTreeMap<String, String>) -> bool {
        all_of_scope(self.keeping.iter(), Scope::Thing).holds(fields)
    }

    /// Whether one claim answers the filters asked of claims.
    pub fn keeps(&self, claim: &Fact) -> bool {
        all_of_scope(self.keeping.iter(), Scope::Record).holds(&claim.fields)
    }

    /// Is there a filter here that ONE record of what the walk reaches has to
    /// answer? A filter asked of the thing is answered by the fold, and no
    /// record has to carry anything for it.
    pub fn filters_records(&self) -> bool {
        self.keeping.iter().any(|f| f.scope == Scope::Record)
    }
}

/// **The whole query.** Three axes, and they are independent: any selection may
/// carry any include and any follow.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GraphQuery {
    /// Which objects.
    pub select: Selection,
    /// What of each.
    pub include: Include,
    /// Which edges to walk. `None` walks none, and the answer is flat.
    pub follow: Option<Follow>,
    /// **A key whose writes come back on every object in the answer**, oldest
    /// first, and how many of them. `None` asks for none, which is the ordinary
    /// read: current truth, one value per key.
    ///
    /// It is read from the store rather than from the objects' records, because
    /// what a record carries is the projection — the writes it replaced are not
    /// on it any more.
    pub history: Option<Trace>,
}

impl GraphQuery {
    /// The query for one entity's facts — what this verb answered before it
    /// could walk, and still the commonest thing asked of it.
    pub fn subject(subject: EntityId) -> Self {
        GraphQuery {
            select: Selection {
                subject: Some(subject),
                ..Selection::default()
            },
            ..GraphQuery::default()
        }
    }

    /// **Refuse a query that cannot be served, before any read.**
    ///
    /// A selection that narrows nothing is a request for the whole store,
    /// which is not a question. Everything else refused here is a malformed
    /// argument rather than an unlucky one: an id that is no id, a declaration
    /// no store would keep, a key that is no key, a walk of no hops.
    pub fn validate(&self) -> Result<(), MemoryError> {
        let select = &self.select;
        if select.narrows_nothing() {
            return Err(MemoryError::InvalidQuery(
                "name what to recall: a subject, a kind, a parent, a type, a key, a where \
                 line, a view, unreviewed, a day to look near, or a record's own address — \
                 history_record, built_on or records"
                    .into(),
            ));
        }
        // A subject is judged by form: a query has no store of its own to ask.
        if let Some(subject) = &select.subject {
            validate_form(subject)?;
        }
        // **A type a read carries is never judged here**, for the reason
        // `search` does not: the declaring path judges a declaration, and a type
        // already kept answers every read it answered before a rule was added.
        for field in &select.fields {
            validate_filter(field)?;
        }
        for field in self.follow.iter().flat_map(|f| &f.keeping) {
            validate_filter(field)?;
        }
        if let Some(follow) = &self.follow {
            if follow.depth == 0 {
                return Err(MemoryError::InvalidQuery(
                    "a walk of no hops follows nothing: give a depth of at least 1, or ask for no \
                     walk at all"
                        .into(),
                ));
            }
            if follow.depth > MAX_DEPTH {
                return Err(MemoryError::InvalidQuery(format!(
                    "a walk goes at most {MAX_DEPTH} hops"
                )));
            }
        }
        Ok(())
    }
}

/// **What a view's keys say to ask** — the one reader of a view's vocabulary.
///
/// A view is a record and its keys ARE its question: `selects` names the kind
/// it looks at, `shows` names what of each one comes back, and `asks` names the
/// one question a selection cannot express.
///
/// **Both callers read it here** (rule 51). The served verb fills a call in
/// from a view, and a view's page runs one; a second reader of the same keys
/// is two answers to what a view means, and the page and the verb would come
/// to disagree the first time either grew a key.
///
/// **Nothing is validated here.** Whether `selects` names a kind this instance
/// holds is the caller's question and the answers differ: the verb refuses the
/// call, the page says the view cannot be run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asked {
    /// The kind token the view selects over, exactly as it is written.
    pub selects: Option<String>,
    /// Each thing's records.
    pub facts: bool,
    /// Each thing's prose.
    pub prose: bool,
    /// Each bot's charter, which is its prose under the name a reader asked
    /// for it by.
    pub charter: bool,
    /// **Only what has fallen due.** Arithmetic over dates rather than a value
    /// to filter on, which is why it is a named ask rather than a key filter.
    pub overdue: bool,
    /// **Readiness asked of the work**: only what can be started, or the whole
    /// plan with what blocks the rest — see [`super::readiness`]. A named ask for
    /// the same reason `overdue` is: it asks about the things a reference list
    /// names, which a key filter on the thing cannot.
    pub ready: Option<super::readiness::Ask>,
    /// **Only what defrag has not reviewed**, oldest change first: a named ask
    /// for the reason `overdue` is, since it compares two moments a thing holds.
    pub unreviewed: bool,
    /// **A key filter for every record on the view that carries one** — see
    /// [`asked_by_view`] for the shape a filter record takes. Several
    /// filters are several records; nothing here caps it at one per key.
    pub filters: Vec<FieldFilter>,
    /// **A whole question in one expression**, from the view's `where`. See
    /// [`Asked::filters`], which reads it against the asker's day.
    pub expression: Option<String>,
    /// **What the expression is asked of**, `thing` or `record`, from the view's
    /// `scope`. Absent is the thing.
    pub scope: Option<String>,
    /// **How the objects are ordered**, from the view's `order`: a key, and
    /// `ascending` or `descending` after it. See [`Asked::ordering`].
    pub order: Option<String>,
    /// **A type name to select structurally, by the key `answers_type`** —
    /// unresolved: the caller of [`asked_by_view`] still has to look the
    /// name up, the same way it already does for the argument of the same
    /// name.
    pub answers_type: Option<String>,
    /// **A relation walk, unresolved the same way `answers_type` is.**
    /// `None` when the view names no walk at all — distinct from a walk
    /// that names no shape or relation, which is "any edge".
    pub follow: Option<AskedFollow>,
    /// **The keys of each object's fields the view shows**, from its
    /// `shows_keys`. `None` when it names none, which means every key — a
    /// different question from an empty list.
    pub keys: Option<Vec<String>>,
    /// **What the view takes**, as it is written in its `inputs`: a list of
    /// `name: type`. See [`super::view_inputs`].
    pub inputs: Option<String>,
    /// **Only the direct children of this thing**, from the view's `parent`: a
    /// handle, or an input written `$name`.
    pub parent: Option<String>,
    /// **The day an overdue ask is asked about**, from the view's `as_of`: an input
    /// written `$name`. As the view stores it until [`Asked::filled`] runs, and as
    /// the day the call bound it to after: `None` when the view names none, or
    /// when the input was left out and has no default, which leaves the question
    /// to the run's own day.
    pub as_of: Option<String>,
}

impl Asked {
    /// **The view with a call's inputs filled in.** The call's values are checked
    /// against what the view declares and bound ([`super::view_inputs::bind`]),
    /// the `where` is returned with them in it and every term of a left-out input
    /// dropped, and the `parent` is the thing it names. Both callers of
    /// [`asked_by_view`] fill a view through this, so the page and the verb cannot
    /// bind an input two ways. A view that declares nothing, asked with nothing,
    /// comes back as it was.
    pub fn filled(
        mut self,
        view: &str,
        given: &BTreeMap<String, String>,
        state: &State,
        today: jiff::civil::Date,
    ) -> Result<(Asked, Option<EntityId>), super::view_inputs::Refusal> {
        let declared = super::view_inputs::parse(self.inputs.as_deref().unwrap_or(""))?;
        let bound = super::view_inputs::bind(view, &declared, given, state, today)?;
        if let Some(line) = self.expression.take() {
            self.expression =
                super::filter::expression::with_inputs(&line, &bound).map_err(|e| {
                    super::view_inputs::Refusal {
                        words: format!("Nothing was read: {e}"),
                        nearest: Vec::new(),
                    }
                })?;
        }
        // **The day of an overdue ask is an input's value**, or nothing when the
        // input was left out and has no default.
        self.as_of = self
            .as_of
            .take()
            .map(|word| word.trim().to_string())
            .and_then(|word| match word.strip_prefix('$') {
                Some(name) => bound
                    .get(name)
                    .and_then(|value| value.map(|value| value.text.clone())),
                None => Some(word),
            });
        let parent = match self
            .parent
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            None => None,
            Some(named) => match named.strip_prefix('$').and_then(|name| bound.get(name)) {
                // The input the view names, and what the call bound it to.
                Some(value) => value.and_then(|value| value.handle.clone()),
                // A thing the view names itself, reached through its former
                // handles too, so a rename does not leave it asking after a name.
                None => Some(
                    state
                        .thing_named(&EntityId(named.to_string()))
                        .map_or_else(|| EntityId(named.to_string()), |(_, handle)| handle),
                ),
            },
        };
        // **The type a view asks for may be an input**, written `$name` and bound
        // the way a `parent` is. The write rule makes it a declared text input.
        if let Some(name) = self
            .answers_type
            .as_deref()
            .and_then(|asked| asked.trim().strip_prefix('$'))
            .filter(|name| super::view_inputs::is_a_name(name))
            && let Some(value) = bound.get(name)
        {
            self.answers_type = value.map(|value| value.text.clone());
        }
        Ok((self, parent))
    }

    /// **The view's key filters as a selection takes them**: its filter records,
    /// then its expression, which is read against the asker's day and asked in
    /// the view's scope. Both callers of [`asked_by_view`] run the view's question
    /// through this, so the page and the verb cannot read `where` two ways.
    pub fn filters(&self, today: jiff::civil::Date) -> Result<Vec<FieldFilter>, MemoryError> {
        let mut all = self.filters.clone();
        if let Some(text) = &self.expression {
            let scope = match self.scope.as_deref().map(str::trim) {
                None | Some("") => Scope::Thing,
                Some(token) => Scope::of_token(token).ok_or_else(|| {
                    MemoryError::InvalidQuery(format!(
                        "a view's scope is thing or record, and '{token}' is neither"
                    ))
                })?,
            };
            all.push(FieldFilter::expression(
                super::filter::expression::parse(text, today)?,
                scope,
            ));
        }
        Ok(all)
    }

    /// The view's ordering, when it holds one.
    pub fn ordering(&self) -> Result<Option<Order>, MemoryError> {
        self.order.as_deref().map(Order::in_words).transpose()
    }
}

/// **A view's own relation walk, read off its fields — the pieces
/// [`Follow`] is built from, still as plain strings.** A
/// relation's or a shape's name is not resolved here for the same reason a
/// filter's `fits_type` is not: resolving a declared type needs a read this
/// pure function cannot make, so the caller finishes what this starts,
/// exactly as it already does for the argument of the same shape.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AskedFollow {
    /// One edge shape, by its token — `along:location`, `along:membership`,
    /// and so on for the five shapes.
    pub shape: Option<String>,
    /// A declared relation's key, instead of a shape.
    pub relation: Option<String>,
    /// `in` or `out`. `None` is outbound, the same default the argument of
    /// the same name has.
    pub direction: Option<String>,
    /// How many hops. `None` defaults to 1, the same as the argument.
    pub depth: Option<u32>,
    /// **Keep only what fits this type**, by name, unresolved.
    pub fits_type: Option<String>,
}

/// Read a view's question off the keys it holds and the records it
/// carries. See [`Asked`].
///
/// **`held` answers `selects`/`shows`/`asks` — bare flags, one value each,
/// where the view's folded fields are exactly the right shape to hold
/// them.** A filter is not: it is several fields naming one question (a
/// key, a value, how they compare, what the comparison is asked of), and a
/// view may carry more than one. Folding them onto the view's own fields
/// would need a delimiter for the list and a parse for the fields inside
/// each entry — a syntax this store does not otherwise have. **A filter is
/// a record instead**, the same shape every other claim on this store
/// already is: its own fields carry `key`, `value`, an optional `compare`
/// and an optional `scope`, exactly the axes [`FieldFilter`] has. Several
/// filters are several records, and two filters on the same key are two
/// records — nothing here caps it at one.
pub fn asked_by_view(held: &BTreeMap<String, String>, facts: &[Fact]) -> Asked {
    let shows = |what: &str| {
        held.get("shows")
            .is_some_and(|s| s.split(',').any(|part| part.trim() == what))
    };
    let filters = facts
        .iter()
        .filter(|f| f.status == FactStatus::Active)
        .filter_map(|f| {
            let key = f.fields.get("key").cloned();
            let value = f.fields.get("value").cloned();
            if key.is_none() && value.is_none() {
                return None;
            }
            let compare = f
                .fields
                .get("compare")
                .and_then(|token| types::Compare::of_token(token))
                .unwrap_or_default();
            let scope = match f.fields.get("scope").map(String::as_str) {
                Some("record") => Scope::Record,
                _ => Scope::Thing,
            };
            Some(FieldFilter {
                key,
                value,
                compare,
                scope,
                tree: None,
            })
        })
        .collect();
    // **`None` when the view names neither a shape nor a relation and asks
    // no depth, direction or fits_type either** — a walk that names nothing
    // is not "any edge", it is no walk, the same distinction `args.follow`
    // being absent already makes for a caller.
    let follow = {
        let shape = held.get("follow_shape").cloned();
        let relation = held.get("follow_relation").cloned();
        let direction = held.get("follow_direction").cloned();
        let depth = held.get("follow_depth").and_then(|d| d.trim().parse().ok());
        let fits_type = held.get("follow_fits_type").cloned();
        if shape.is_none()
            && relation.is_none()
            && direction.is_none()
            && depth.is_none()
            && fits_type.is_none()
        {
            None
        } else {
            Some(AskedFollow {
                shape,
                relation,
                direction,
                depth,
                fits_type,
            })
        }
    };
    Asked {
        selects: held.get("selects").cloned(),
        expression: held.get("where").cloned().filter(|w| !w.trim().is_empty()),
        scope: held.get("scope").cloned(),
        order: held.get("order").cloned().filter(|o| !o.trim().is_empty()),
        facts: shows("facts"),
        prose: shows("prose"),
        filters,
        charter: shows("charter"),
        overdue: held.get("asks").map(String::as_str) == Some("overdue"),
        unreviewed: held.get("asks").map(String::as_str) == Some("unreviewed"),
        ready: held
            .get("asks")
            .and_then(|word| super::readiness::Ask::named(word)),
        answers_type: held.get("answers_type").cloned(),
        inputs: held.get("inputs").cloned().filter(|i| !i.trim().is_empty()),
        parent: held.get("parent").cloned().filter(|p| !p.trim().is_empty()),
        as_of: held.get("as_of").cloned().filter(|d| !d.trim().is_empty()),
        follow,
        // **A list of blanks names no key**, so it narrows nothing, the same
        // as a view that names none.
        keys: held
            .get("shows_keys")
            .map(|list| {
                list.split(',')
                    .map(str::trim)
                    .filter(|key| !key.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .filter(|keys| !keys.is_empty()),
    }
}

/// **A relation is a KEY that some declaration says holds a reference.**
///
/// The name is derived rather than configured: it is the key itself, and the
/// direction says which way to travel it. Out of a record, the key reaches the
/// handle it holds; in to an entity, the key reaches every record pointing at
/// it.
///
/// **A declaration establishes the key IS a relation, and does nothing else
/// here.** Scoping the reverse walk to one type, under a name like `type.key`,
/// excludes nothing: the walked key is by construction one of the type's keys,
/// and answering a type takes only ONE of them, so whatever the walk reaches
/// answers the type. What narrows a walk is [`Follow::fits_type`], asked beside
/// it and answered on the stricter question of whether the thing holds EVERY
/// key.
///
/// **A name is followed only when a declaration backs it.** A value that is a
/// handle under a key nobody declared is still a link, reached by an unscoped
/// walk as a field link; what it cannot be is walked by the key's name.
///
/// **The search asks each declaration the WHOLE question**, because two types
/// may name one key and mean their own thing by it. Stopping at the first
/// declaration owning the name and judging only that one would let a type
/// calling the key text bury another type's reference — and which came first is
/// the store's alphabetical ordering, not anything the caller said.
fn relation_key<'a>(name: &str, declarations: &'a [types::DeclaredType]) -> Option<&'a str> {
    relation_field(name, declarations).map(|f| f.key.as_str())
}

/// **The declared key itself**, for a walk that has to read the cell the way
/// the declaration says it is written.
///
/// A key declared to hold a LIST holds its items separated by commas, and only
/// the declaration says so. A walk holding the key's NAME alone reads a
/// two-item cell as one handle nobody has.
pub(crate) fn relation_field<'a>(
    name: &str,
    declarations: &'a [types::DeclaredType],
) -> Option<&'a types::Field> {
    let name = name.trim();
    declarations.iter().find_map(|d| {
        d.field(name)
            .filter(|f| f.holds == types::ValueType::Reference)
    })
}

/// **Every relation these declarations make followable**, in name order — what
/// a caller who named one that is not there gets offered instead, and what a
/// reader of who-points-here asks about.
pub fn reference_keys(declarations: &[types::DeclaredType]) -> Vec<String> {
    relation_names(declarations)
}

/// **Every relation these declarations make followable**, in name order.
fn relation_names(declarations: &[types::DeclaredType]) -> Vec<String> {
    let mut found: Vec<String> = declarations
        .iter()
        .flat_map(|d| &d.fields)
        .filter(|f| f.holds == types::ValueType::Reference)
        .map(|f| f.key.clone())
        .collect();
    found.sort();
    found.dedup();
    found
}

/// **The half of a query's validation that needs to know what was declared.**
///
/// It is separate because the rest is answerable from the arguments alone and
/// runs before any read: a walk of no hops is malformed whatever the store
/// holds, while a relation nobody declared can only be judged against the
/// declarations.
pub fn check_declared(
    kinds: &super::kinds::KindSet,
    query: &GraphQuery,
    declarations: &[types::DeclaredType],
) -> Result<(), MemoryError> {
    // **The kind a selection names is the kind whose declaration governs its
    // filters.** A walk's `keeping` reaches objects of any kind, so no one kind's
    // declaration is asked of it and any declaration licenses.
    let named_kind = query.select.kind.map(|kind| kind.as_token());
    let selected = query.select.fields.iter().map(|field| (field, named_kind));
    let kept = query
        .follow
        .iter()
        .flat_map(|f| &f.keeping)
        .map(|field| (field, None));
    for (field, kind) in selected.chain(kept) {
        // A comparison against no value asks nothing the tree can read: the
        // leaf of a key with no value is only "is it carried".
        if field.tree.is_none() && field.compare.licensed_by().is_some() && field.value.is_none() {
            return Err(MemoryError::InvalidQuery(format!(
                "'{}' compares against a value and none was given",
                field.compare.as_token(),
            )));
        }
        // **The declaration is what licenses the operator**, and the tree judges
        // it: a comparison on a key nobody declared is refused, naming the
        // declaration that would license it.
        field.as_filter().validate(kinds, declarations, kind)?;
    }
    if let Some(Along::Relation(name)) = query.follow.as_ref().map(|f| &f.along)
        && relation_key(name, declarations).is_none()
    {
        let known = relation_names(declarations);
        return Err(MemoryError::InvalidQuery(format!(
            "no declaration makes '{name}' a relation. A relation is a KEY some type declared to \
             hold a reference: walk it outbound to reach what a record points at, or inbound to \
             reach the records pointing here. {}",
            if known.is_empty() {
                "No type declares a reference key yet".to_string()
            } else {
                format!("There is: {}", known.join(", "))
            },
        )));
    }
    Ok(())
}

/// **How a walk reached an object.** Absent on a root, which nothing reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Via {
    /// What the walk travelled along.
    pub link: Link,
    /// Which way it was walked to get here.
    pub direction: Direction,
    /// **Every claim drawing this link is archived** — taken back, or
    /// replaced by a later one; a walk marks either the same way, because a
    /// reader deciding whether to act on a link does not need to know which.
    ///
    /// An archived claim keeps its link rather than losing it, for the reason
    /// a fact read keeps the claim: dropping it would make an archived claim
    /// and a claim nobody ever made the same answer, and those are different
    /// things a reader acts on differently.
    ///
    /// **A live claim wins.** Two records can draw the same link between the
    /// same pair, and the link is only marked when none of them stands.
    pub retracted: bool,
}

/// **Where a container's decision sits in the order its members are read**: by
/// the number it holds under the key the container numbers by, then by handle.
/// A container that numbers nothing, or a decision with no number, reads in
/// handle order. The one owner of this order (rule 598): the verb's walk and the
/// web page both sort with it.
pub fn decision_order<'a>(
    numbered_by: Option<&str>,
    held: &BTreeMap<String, String>,
    handle: &'a str,
) -> (Option<u64>, &'a str) {
    let number = numbered_by
        .and_then(|key| held.get(key))
        .and_then(|value| value.trim().parse().ok());
    (number, handle)
}

/// **How many replacements a read follows** to the decision that stands. A chain
/// longer than this, or one that loops back on itself, ends here with nothing
/// standing named.
pub const REPLACEMENT_CHAIN_BOUND: usize = 32;

/// **A value one key already holds, and how many things hold it.**
///
/// The count is what makes the list usable for picking: a bare list cannot tell
/// a spelling forty things share from a typo one thing carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueInUse {
    /// The value as it is recorded, exactly.
    pub value: String,
    /// How many of the selected things hold it.
    pub things: usize,
}

/// **The values already recorded under one key**, over the objects a query
/// selected, most used first and then alphabetically.
///
/// **A read, never a rule.** Nothing here constrains a later write: a caller
/// picks a spelling that is already in use, or writes one that is not, and the
/// second is as ordinary as the first. What it removes is the guess — without
/// it, `dark green`, `Dark Green` and `darkgreen` become three values because
/// nobody could see the first one.
///
/// It is asked of each thing's FOLDED fields — what the thing holds now, one
/// value per key — so a value that was written and later replaced is not in
/// use, and a thing counts once however many times it was written.
pub fn values_in_use(held: impl IntoIterator<Item = String>) -> Vec<ValueInUse> {
    let mut counted: BTreeMap<String, usize> = BTreeMap::new();
    for value in held {
        *counted.entry(value).or_default() += 1;
    }
    let mut in_use: Vec<ValueInUse> = counted
        .into_iter()
        .map(|(value, things)| ValueInUse { value, things })
        .collect();
    // The most used first; ties keep the order of the words, so an answer is the same twice.
    in_use.sort_by_key(|in_use| std::cmp::Reverse(in_use.things));
    in_use
}

/// **The two things that have writes behind them.**
///
/// One axis rather than two questions: both ask what the ordinary read projects
/// away, and they differ in what the writes are addressed by. A key's writes
/// are counted across every record that touched it; a claim's belong to one
/// claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trace {
    /// Every write of this key, on each object the query answered with.
    Key(String),
    /// Every write of this one claim, on the object it is filed under.
    Record(FactAddress),
    /// Every write of this one thing's own row, on the object it names.
    Entity(EntityId),
}

/// **How many of a key's writes come back when the caller does not say.**
///
/// The same twenty `list_sent` shows of a bot's own mail, for the same reason:
/// it is enough to see the shape of what is there, and small enough that an
/// answer cannot bury the caller who asked one narrow question. A caller that
/// needs the far end asks for a bigger window.
pub const WRITES_SHOWN: usize = 20;

/// **How many things sit directly under a subject.** The live ones are counted
/// apart from the archived ones, and a thing folded into another is not a child
/// of anything any more. [`State::child_counts`](crate::log::claims::State::child_counts)
/// counts them.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChildCounts {
    /// The parent, by its current handle.
    pub parent: EntityId,
    /// Children that stand.
    pub live: usize,
    /// Children that were archived.
    pub archived: usize,
    /// **Every thing that stands anywhere under the parent**: the live children
    /// and, through them, their own live descendants. An archived child hides
    /// what sits under it, so the total is what a listing of what stands shows.
    pub subtree: usize,
}

impl ChildCounts {
    /// These counts, or `None` for a thing with no child, live or archived.
    pub(crate) fn if_any(self) -> Option<ChildCounts> {
        (self.live + self.archived > 0).then_some(self)
    }
}

#[cfg(test)]
mod tests;
