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

use jiff::civil::Date;

use super::filter::{Filter, Order, Test};
use super::{
    EdgeShape, EntityId, EntityKind, Fact, FactAddress, FactStatus, MemoryError, decline,
    readiness, types, validate_form,
};
use crate::log::claims::{Moment, Passes};

pub use asked::{Asked, AskedFollow, Word};

mod asked;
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

    /// The scope a word names. A word left out is the thing.
    pub fn asked(word: Option<&str>) -> Result<Scope, MemoryError> {
        match word.map_or("", str::trim) {
            "" | "thing" => Ok(Scope::Thing),
            "record" => Ok(Scope::Record),
            other => Err(MemoryError::InvalidQuery(format!(
                "scope must be thing or record, got '{other}'"
            ))),
        }
    }
}

/// **One thing asked of what is held**, and what it is asked of: one key and its value, or a whole
/// line over keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldFilter {
    pub scope: Scope,
    pub filter: Filter,
    /// Whether it was asked as a line, whose keys have to be known.
    pub in_words: bool,
}

impl FieldFilter {
    /// A line over keys, and what it is asked of.
    pub fn in_words(scope: Scope, filter: Filter) -> FieldFilter {
        FieldFilter {
            scope,
            filter,
            in_words: true,
        }
    }

    /// **One key filter as a caller says it.** A key alone asks that it is there; a value alone
    /// asks whether anything holds it, whichever the key, and never reads the prose. A filter
    /// naming neither asks nothing and is refused.
    pub fn asked(
        key: Option<&str>,
        value: Option<&str>,
        compare: Option<&str>,
        scope: Option<&str>,
    ) -> Result<FieldFilter, MemoryError> {
        let refused = |words: &str| Err(MemoryError::InvalidQuery(words.into()));
        match (key, value) {
            (Some(key), _) if key.trim().is_empty() => {
                return refused("a key filter names no key");
            }
            (None, None) => {
                return refused(
                    "a key filter names neither a key nor a value, so it asks nothing. Name the \
                     key to ask what it holds, or name the value to ask whether anything holds it",
                );
            }
            _ => {}
        }
        Ok(FieldFilter {
            scope: Scope::asked(scope)?,
            filter: Filter::leaf(key, Test::named(compare, value)?),
            in_words: false,
        })
    }
}

/// Whether what is held answers every filter asked in this scope.
fn all_hold(filters: &[FieldFilter], scope: Scope, held: &BTreeMap<String, String>) -> bool {
    let mut asked = filters.iter().filter(|filter| filter.scope == scope);
    asked.all(|asked| asked.filter.holds(held))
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
}

/// **The keys that would narrow a view**, spelled as its owner writes them. What the thing is about
/// and the day it is read around are the asker's, so no view holds them.
pub const VIEW_NARROWS_BY: [&str; 7] = [
    "selects",
    "parent",
    "asks: overdue",
    "asks: ready or asks: plan",
    "asks: unreviewed",
    "answers_type",
    "where",
];

/// **Does a view's own fields narrow its question?** A view's key filters are
/// records on the view and are not in its fields; a view that holds only those
/// is judged when it is asked, on the whole question.
pub fn view_narrows(fields: &BTreeMap<String, String>) -> bool {
    let held = |key: &str| fields.get(key).map_or("", |value| value.trim());
    let asks = held("asks");
    ["overdue", "unreviewed"].contains(&asks)
        || readiness::Ask::named(asks).is_some()
        || ["selects", "parent", "answers_type", "where"]
            .iter()
            .any(|key| !held(key).is_empty())
}

impl Selection {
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
        Filter::All(
            fields
                .map(|field| field.filter.clone())
                .chain(of_type)
                .collect(),
        )
    }

    /// Does this fact answer every filter asked of a record. A fact carrying no
    /// field answers none of them.
    pub fn keeps(&self, fact: &Fact) -> bool {
        all_hold(&self.fields, Scope::Record, &fact.fields)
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Include {
    /// The object's facts.
    pub facts: bool,
    /// The object's prose — the human half of its page, **whole**. A charter is
    /// prose; so is a portrait. Nothing here knows which is which.
    pub prose: bool,
    /// A bot's prose, under the name a reader asks for it by.
    pub charter: bool,
    /// Only these keys of each object, when the question names any.
    pub keys: Option<Vec<String>>,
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
            charter: false,
            keys: None,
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
    pub fn asked(word: Option<&str>) -> Result<Direction, MemoryError> {
        match word.map_or("", str::trim) {
            "" | "out" => Ok(Direction::Out),
            "in" => Ok(Direction::In),
            other => Err(MemoryError::InvalidQuery(format!(
                "direction must be out or in, got '{other}'"
            ))),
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
        all_hold(&self.keeping, Scope::Thing, fields)
    }

    /// Whether one claim answers the filters asked of claims.
    pub fn keeps(&self, claim: &Fact) -> bool {
        all_hold(&self.keeping, Scope::Record, &claim.fields)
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
    /// What is asked of a thing that needs more than its values.
    pub passes: Passes,
    /// **The day lateness is counted from**, when a view asks what has fallen due: the day of the
    /// asker, whatever day the question is about. Such a question names what to recall, because
    /// only the things that owe something answer it.
    pub late_from: Option<Date>,
    /// The claim whose claims built on it are asked for.
    pub built_on: Option<FactAddress>,
    /// The view the question was asked by.
    pub view: Option<EntityId>,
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

    /// **Whether the question says what it is about.** One that does not asks for the whole
    /// store, and it is also what a caller who named only a claim to trace has sent.
    pub fn narrows(&self) -> bool {
        let select = &self.select;
        select.subject.is_some()
            || select.kind.is_some()
            || select.parent.is_some()
            || select.roots
            || select.answers_type.is_some()
            || !select.fields.is_empty()
            || select.near.is_some()
            || self.late_from.is_some()
            || self.passes.ready.is_some()
            || self.passes.unreviewed
    }

    /// **Whether the question can be asked of this moment.** Every reader asks this first: a
    /// comparison no declaration licenses is refused, and never answered with none.
    ///
    /// **A type a read carries is never judged here**, for the reason
    /// `search` does not: the declaring path judges a declaration, and a type
    /// already kept answers every read it answered before a rule was added.
    pub fn sound(&self, now: &Moment) -> Result<(), MemoryError> {
        let refused = |words: String| Err(MemoryError::InvalidQuery(words));
        let select = &self.select;
        if !self.narrows() {
            let Some(view) = &self.view else {
                return refused(
                    "name what to recall: a subject, a kind, a parent, a type, a key, a where \
                     line, a view, unreviewed, a day to look near, or a record's own address — \
                     history_record, built_on or records"
                        .into(),
                );
            };
            let say = format!(
                "the view '{view}' narrows nothing as it is asked. A view narrows by one of these \
                 keys: {}. A key written `$name` narrows only when its input is sent. Or ask with \
                 a subject, kind, parent, answers_type or fields of your own beside the view, \
                 which win over it",
                VIEW_NARROWS_BY.join(", ")
            );
            return Err(decline("ViewNarrowsNothing", view, say).into());
        }
        // A subject is judged by form: a query has no store of its own to ask.
        if let Some(subject) = &select.subject {
            validate_form(subject)?;
        }
        // **The kind a selection names is the kind whose declaration governs its
        // filters.** A walk's `keeping` reaches objects of any kind, so no one kind's
        // declaration is asked of it and any declaration licenses.
        let (kinds, declared) = (now.kind_set(), now.declared());
        let kind = select.kind.map(|kind| kind.as_token());
        for asked in &select.fields {
            asked.filter.validate(&kinds, declared, kind)?;
        }
        let Some(follow) = &self.follow else {
            return Ok(());
        };
        for asked in &follow.keeping {
            asked.filter.validate(&kinds, declared, None)?;
        }
        if follow.depth == 0 {
            return refused(
                "a walk of no hops follows nothing: give a depth of at least 1, or ask for no \
                 walk at all"
                    .into(),
            );
        }
        if follow.depth > MAX_DEPTH {
            return refused(format!("a walk goes at most {MAX_DEPTH} hops"));
        }
        if let Along::Relation(name) = &follow.along
            && relation_field(name, declared).is_none()
        {
            let known = reference_keys(declared);
            return refused(format!(
                "no declaration makes '{name}' a relation. A relation is a KEY some type declared \
                 to hold a reference: walk it outbound to reach what a record points at, or \
                 inbound to reach the records pointing here. {}",
                match known.is_empty() {
                    true => "No type declares a reference key yet".to_string(),
                    false => format!("There is: {}", known.join(", ")),
                },
            ));
        }
        now.know_the_walk(follow)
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
///
/// The declared key itself comes back, for a walk that has to read the cell the way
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
