//! **A type is a named set of keys, and matching it is STRUCTURAL.**
//!
//! A record carrying the right keys is found by a query for a type whether or
//! not anybody declared it. **Declaring a type is write-time help** — it tells a
//! writer which keys to fill and what belongs in them — and it is never a
//! precondition for a record being findable. That is the whole shape: a
//! declaration describes, it does not admit.
//!
//! **Kind is identity; type is interface.** An entity has one permanent kind
//! baked into its handle, and it may satisfy several types. A type answers the
//! question *which things carry this shape*, and answering a shape never
//! changes what a thing IS. **A declared type governs no write.** The one
//! declaration a write is held to is the one named by the token in front of the
//! thing's handle, which is its kind.
//!
//! **Nothing is hidden.** A record matching some of a type's keys comes back,
//! saying which ones it lacks. A value that does not hold what its key was
//! declared to hold comes back too, flagged. Life is messy and the record is
//! the truth; a read that dropped messy records would hide the ones most worth
//! finding.
//!
//! **A THING is held to its KIND's declaration on the way in, and to no
//! other.** Matching stays structural and reading refuses nothing. A key a
//! write sets has to hold what the kind declared it to hold. And once a thing
//! carries every REQUIRED key of its kind, a write that would leave it without
//! one — by taking it away, or by putting a value in it that the key does not
//! hold — is refused, naming the key and what it wanted. What a kind asks for
//! is a FLOOR: a thing carrying only some of the required keys has no fit to
//! protect and stays free to be messy, an optional key goes freely, and a key
//! no kind mentions is welcome anywhere. A type declared under any other name
//! is vocabulary alone.
//!
//! **No key is registered anywhere.** There is no global list of legal keys and
//! nothing to maintain. What a key holds is the type's that names it, so two
//! types may use one key name and each say what it holds. **How a key folds is
//! the instance's**: [`fold_of`] asks every declaration, and a key any type
//! declares a counter adds up on every thing that holds it. A declaration that
//! would change it for a key already held is [`folds_moved_by`]'s to name.
//!
//! **A type knows where it came from, and that is the one thing a caller
//! cannot write over.** The software ships some types and callers declare the
//! rest. A shipped type is closed: a caller can neither extend it, shrink it
//! nor replace it, and changing one is a change to the software. A caller's
//! own types stay entirely theirs. That is the whole of what [`Origin`] buys,
//! and the protection reads it rather than a list of names.

use std::collections::BTreeMap;

use jiff::civil::Date;

use super::{EntityId, EntityKind, MemoryError};
mod field_checks;

/// **What a key is declared to hold.**
///
/// The smallest set that makes filtering, sorting and joining real. A list is
/// deliberately not here: it is a shape, not a value, and nothing needs one yet.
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
pub enum ValueType {
    /// Anything at all. The default, and the honest answer for prose.
    Text,
    /// A number to sort or compare by.
    Number,
    /// A civil date, in the one spelling this project uses everywhere else.
    Date,
    /// **A span, as ONE value**: two civil dates with a slash between them,
    /// `2026-04-18/2026-04-25`.
    ///
    /// One key rather than two, because two keys cannot say they belong
    /// together — a thing carrying a start and no end reads as a thing with a
    /// key missing rather than as a span nobody finished, and every question
    /// about the span has to know both key names. A date carries no slash, so
    /// the spelling cannot be read two ways.
    DateRange,
    /// **One calendar day or one ISO week**: `2026-10-19` or `2026-W43`. The
    /// period a plan covers, in one value because a plan covers one of the two
    /// and never a span. The week is the ISO one: it starts on a Monday, and
    /// week 53 exists only in a year that has it.
    Period,
    /// Yes or no.
    Boolean,
    /// **Another entity, of a named kind.** The declaration makes the key
    /// walkable by its own name and checks the kind on the write; the value is
    /// a link whether or not the key was declared. This is what makes a
    /// cross-entity question answerable from a type's own fields.
    Reference,
    /// **A line saying which things are wanted**, in the expression a recall's
    /// `where` takes. It must parse, so a view holding one is never saved
    /// unreadable, and a handle written in it is stored as the permanent id the
    /// thing wears (see [`super::mention::bound_expression`]).
    Expression,
}

/// **How a key's writes come down to the one value the key holds.**
///
/// A thing's fields are its writes folded together, and until now every key
/// folded the one way: the newest write wins. That leaves a running total to
/// the agent, which has to read the history, add it up and write the answer
/// back — so the arithmetic lives in whichever session last touched the key
/// rather than in the software, and two sessions can disagree about it.
///
/// **It is a property of the KEY, declared once, and never of a write.** On the
/// write, two callers can disagree about the same key — one adding, one
/// replacing — and the value quietly means two things with nothing to say which.
/// A key IS a counter or it is not.
///
/// **This is not an aggregation language and must not become one.** There is
/// one aggregating fold beyond the default because there is one case for one,
/// and the next belongs here when a second real case arrives (rule 106).
/// [`Fold::Describes`] is not an aggregation: it is the absence of one.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Default,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
pub enum Fold {
    /// The newest write wins. **The default, and it needs no declaration**
    /// (rule 9): a key nobody has declared folds this way, which is how every
    /// key folded before there was a choice.
    #[default]
    Newest,
    /// **A counter: the writes add up.** Three writes of one read back as
    /// three, and how many times the key was written is still the substrate's
    /// own answer — the projection changes, what is stored does not.
    Sum,
    /// **A label on one record, which never folds onto the thing.** The key
    /// says something about the claim that carries it — where it was read, what
    /// it is for, whether it is marked to ride a boot — and wearing it on the
    /// thing the claim is about reads as the thing's own property. The claim
    /// keeps the key and a read of the record still sees it; only the thing's
    /// folded fields lose it.
    ///
    /// **Declared by the build, never by a caller** (rule 360): a bot that
    /// could declare it could stop any key folding for everybody. See
    /// [`validate_type`].
    Describes,
}

impl Fold {
    /// The token this reads and writes as.
    pub fn as_token(self) -> &'static str {
        match self {
            Fold::Newest => "newest",
            Fold::Sum => "sum",
            Fold::Describes => "describes",
        }
    }

    /// The fold a token names, or nothing when it names none.
    pub fn of_token(token: &str) -> Option<Fold> {
        match token.trim() {
            "newest" => Some(Fold::Newest),
            "sum" => Some(Fold::Sum),
            "describes" => Some(Fold::Describes),
            _ => None,
        }
    }
}

/// **Whether a written value is a value at all.** An empty or blank one means
/// unset, the way callers already write it (`line ""`, `shelf ""`), so the fold
/// clears the key for it exactly as for a `None` and never keeps a key holding
/// nothing.
pub fn holds_a_value(value: &str) -> bool {
    !value.trim().is_empty()
}

/// **The keys a view reads as its declaration, which keep a blank written to
/// them.** The runner reads each raw, so a blank one is a declaration naming
/// nothing and the view is refused. Taking the key off instead would run the view
/// unscoped and list everything. This is the one list; the fold asks it.
const VIEW_DECLARATION_KEYS: [&str; 6] = [
    "selects",
    "answers_type",
    "follow_shape",
    "follow_relation",
    "follow_direction",
    "follow_fits_type",
];

/// **Whether any declared type holds this key as a list.** An emptied list keeps
/// its key and holds an empty list (rule 751), so a blank is a value there.
fn holds_a_list(key: &str, declared: &[DeclaredType]) -> bool {
    let key = key.trim();
    declared
        .iter()
        .any(|d| d.field(key).is_some_and(|f| f.list))
}

/// **The value a write gives its key, or none when it takes the key off.** A
/// blank gives none, except on a view's declaration key, where it stays a stored
/// blank, and on a key a declared type holds as a list, where it is an empty list.
pub fn held_value<'a>(write: &'a super::KeyWrite, declared: &[DeclaredType]) -> Option<&'a String> {
    write.value.as_ref().filter(|v| {
        holds_a_value(v)
            || VIEW_DECLARATION_KEYS.contains(&write.key.trim())
            || holds_a_list(&write.key, declared)
    })
}

/// **How a key folds, over everything that has been declared.**
///
/// **A key's fold is the instance's, not the type's.** Every declaration is
/// asked, rather than the first one owning the name, because which of them a
/// store hands over first is its own ordering rather than anything a caller said
/// ([`super::graph`] asks them all about a relation for the same reason). A key
/// any type declares a counter sums, for every thing that holds it.
pub fn fold_of(key: &str, declared: &[DeclaredType]) -> Fold {
    let key = key.trim();
    let declares = |fold: Fold| {
        declared
            .iter()
            .any(|d| d.field(key).is_some_and(|f| f.folds == fold))
    };
    // **The keys that describe a record keep describing them**, whatever a type
    // stored before they were fixed says (rule 342): the build's own
    // declaration of one wins over a counter a caller's type put on it, so a
    // rule's star stays on the rule. On any other key a counter wins over a
    // description, since a key somebody counts is not only a label.
    let build_describes = DESCRIBING_KEYS.contains(&key)
        && declared.iter().any(|d| {
            d.origin == Origin::Shipped && d.field(key).is_some_and(|f| f.folds == Fold::Describes)
        });
    if build_describes {
        Fold::Describes
    } else if declares(Fold::Sum) {
        Fold::Sum
    } else if declares(Fold::Describes) {
        Fold::Describes
    } else {
        Fold::Newest
    }
}

/// **A key whose fold a declaration would change**, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldMove {
    /// The key, as the declaration spells it.
    pub key: String,
    /// How the key folds before the declaration.
    pub from: Fold,
    /// How it folds once the declaration stands.
    pub to: Fold,
}

/// **The keys whose fold `incoming` would change, over everything declared.**
///
/// A key's fold belongs to the instance, not to the type that names it
/// ([`fold_of`] asks every declaration), so a type can change what an existing
/// thing reads back by counting a key it held plain, or by ceasing to. This is
/// the one place that is decided (rule 498): the fold before is [`fold_of`] over
/// `declared`, the fold after is [`fold_of`] over `declared` with `incoming`
/// replacing the type of its name, and a key is named when the two differ, in
/// either direction. The keys looked at are those the replaced type and the
/// incoming one name. How many things hold a key is not known here.
pub fn folds_moved_by(incoming: &DeclaredType, declared: &[DeclaredType]) -> Vec<FoldMove> {
    let mut after: Vec<DeclaredType> = declared
        .iter()
        .filter(|held| held.name != incoming.name)
        .cloned()
        .collect();
    after.push(incoming.clone());
    let mut keys: Vec<&str> = declared
        .iter()
        .filter(|held| held.name == incoming.name)
        .chain(std::iter::once(incoming))
        .flat_map(|held| held.fields.iter().map(|field| field.key.as_str()))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys.into_iter()
        .filter_map(|key| {
            let (from, to) = (fold_of(key, declared), fold_of(key, &after));
            (from != to).then(|| FoldMove {
                key: key.to_string(),
                from,
                to,
            })
        })
        .collect()
}

/// **The items a list value carries**, trimmed, with empty ones left out.
///
/// **This is the one place a list value is read apart.** How a list is stored is
/// the store's business: today a list is one comma-separated value, and a store
/// may come to keep one row or one index term per item. Everything that asks
/// whether a list holds an item asks [`list_holds`], so a change in the shape of
/// a list changes this and the store behind it, and no query built on it.
pub fn list_items(value: &str) -> Vec<&str> {
    value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .collect()
}

/// **A list value after items are added to it and taken off it**, as the whole
/// value a write stores. `held` is what the thing holds now, if anything.
///
/// Removals come first, then additions. A survivor keeps its place; an addition
/// goes to the end, in the order given, and is skipped when the list already
/// holds it. An item to remove that the list does not hold is no error, which is
/// what lets a reference to a thing that is gone come off. A list emptied is an
/// empty value, a list with nothing in it. **Items are read apart by
/// [`list_items`] and written back joined by a comma and a space**, so a change in
/// the stored shape of a list is a change here and in that function only.
pub fn apply_list_delta(held: Option<&str>, add: &[&str], remove: &[&str]) -> String {
    let mut items: Vec<&str> = held.map(list_items).unwrap_or_default();
    items.retain(|item| !remove.iter().any(|gone| gone.trim() == *item));
    for item in add
        .iter()
        .map(|item| item.trim())
        .filter(|item| !item.is_empty())
    {
        if !items.contains(&item) {
            items.push(item);
        }
    }
    items.join(", ")
}

/// **Does this list value hold this item.** Whole items only: `skills` is not in
/// `essay.rs, skills.rs`. The question a `contains` leaf asks, through the seam
/// [`list_items`] names.
pub fn list_holds(value: &str, item: &str) -> bool {
    let item = item.trim();
    !item.is_empty() && list_items(value).contains(&item)
}

/// **How a leaf of a filter compares a value with the one it is looking for.**
///
/// A filter is a tree ([`super::filter::Filter`]): `All`, `Any` and `Not` combine
/// leaves, and each leaf asks one key one question. This enum is the relation a
/// leaf can compare with, and it is not an operator a caller invents. Equality
/// needs nothing. Each of the others is licensed by what a key was DECLARED to
/// hold, and a leaf asking one of them of a key with no declaration behind it is
/// refused by name rather than answered as equality. The declaration is what
/// gives a comparison its meaning, which is the rule that keeps the tree a query
/// language over typed things and not a predicate builder over strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Compare {
    /// The value is that value. Whole and trimmed, never a substring.
    #[default]
    Equals,
    /// Earlier than that date.
    Before,
    /// Later than that date.
    After,
    /// Smaller than that number.
    Less,
    /// Larger than that number.
    Greater,
}

impl Compare {
    /// The token this reads and writes as.
    pub fn as_token(self) -> &'static str {
        match self {
            Compare::Equals => "equals",
            Compare::Before => "before",
            Compare::After => "after",
            Compare::Less => "less",
            Compare::Greater => "greater",
        }
    }

    /// The comparison a token names, or nothing when it names none.
    pub fn of_token(token: &str) -> Option<Compare> {
        match token.trim() {
            "equals" => Some(Compare::Equals),
            "before" => Some(Compare::Before),
            "after" => Some(Compare::After),
            "less" => Some(Compare::Less),
            "greater" => Some(Compare::Greater),
            _ => None,
        }
    }

    /// **What a key must be declared to hold for this comparison to be
    /// licensed**, or nothing for the one that needs no declaration.
    pub fn licensed_by(self) -> Option<ValueType> {
        match self {
            Compare::Equals => None,
            Compare::Before | Compare::After => Some(ValueType::Date),
            Compare::Less | Compare::Greater => Some(ValueType::Number),
        }
    }

    /// **Does the value a record carries stand in this relation to the value
    /// asked for.**
    ///
    /// A record value that does not parse as what the comparison needs does not
    /// match. It is not an error: the record is messy, which the typed path
    /// reports elsewhere and never refuses over.
    pub fn holds_between(self, held: &str, wanted: &str) -> bool {
        let (held, wanted) = (held.trim(), wanted.trim());
        match self {
            Compare::Equals => held == wanted,
            Compare::Before | Compare::After => {
                let (Ok(held), Ok(wanted)) = (
                    held.parse::<jiff::civil::Date>(),
                    wanted.parse::<jiff::civil::Date>(),
                ) else {
                    return false;
                };
                if self == Compare::Before {
                    held < wanted
                } else {
                    held > wanted
                }
            }
            Compare::Less | Compare::Greater => {
                let (Ok(held), Ok(wanted)) = (held.parse::<f64>(), wanted.parse::<f64>()) else {
                    return false;
                };
                if self == Compare::Less {
                    held < wanted
                } else {
                    held > wanted
                }
            }
        }
    }

    /// **Is this a value the comparison can be asked about at all.** The
    /// caller's own half: a date comparison against something that is no date
    /// is a malformed question rather than one with no answers.
    pub fn can_ask_for(self, wanted: &str) -> bool {
        match self.licensed_by() {
            None => true,
            Some(holds) => holds.holds(wanted),
        }
    }
}

impl ValueType {
    /// The token this reads and writes as.
    pub fn as_token(self) -> &'static str {
        match self {
            ValueType::Text => "text",
            ValueType::Number => "number",
            ValueType::Date => "date",
            ValueType::DateRange => "date_range",
            ValueType::Period => "period",
            ValueType::Boolean => "boolean",
            ValueType::Reference => "reference",
            ValueType::Expression => "expression",
        }
    }

    /// The type a token names, or nothing when it names none.
    pub fn of_token(token: &str) -> Option<ValueType> {
        match token.trim() {
            "text" => Some(ValueType::Text),
            "number" => Some(ValueType::Number),
            "date" => Some(ValueType::Date),
            "date_range" => Some(ValueType::DateRange),
            "period" => Some(ValueType::Period),
            "boolean" => Some(ValueType::Boolean),
            "reference" => Some(ValueType::Reference),
            "expression" => Some(ValueType::Expression),
            _ => None,
        }
    }

    /// **Whether a value holds what this key was declared to hold.**
    ///
    /// The value type's own half of the question. [`Field::accepts`] is what a
    /// record is measured against, because a reference may also name the kind
    /// it points at and this cannot see that.
    pub fn holds(self, value: &str) -> bool {
        let value = value.trim();
        match self {
            ValueType::Text => true,
            ValueType::Number => value.parse::<f64>().is_ok(),
            ValueType::Boolean => matches!(value, "true" | "false"),
            ValueType::Date => value.parse::<jiff::civil::Date>().is_ok(),
            // Both ends, in order. A range that ends before it starts is not a
            // span somebody wrote down badly, it is two dates in the wrong
            // slots, and storing it would make every question about the span
            // answer nonsense.
            ValueType::DateRange => match value.split_once('/') {
                Some((from, to)) => {
                    match (
                        from.trim().parse::<jiff::civil::Date>(),
                        to.trim().parse::<jiff::civil::Date>(),
                    ) {
                        (Ok(from), Ok(to)) => from <= to,
                        _ => false,
                    }
                }
                None => false,
            },
            ValueType::Period => period_span(value).is_some(),
            // A handle, which is what makes it walkable. The kind has to be one
            // this store knows, or it is a string with a colon in it.
            ValueType::Reference => EntityId(value.to_string()).kind().is_some(),
            // Read on a fixed day: whether it parses does not depend on which.
            // A saved line may name inputs as `$name`, which stand for values.
            ValueType::Expression => super::filter::expression::reads_saved(value).is_ok(),
        }
    }
}

/// **Where a type came from.**
///
/// Two values, because there are two writers: the software ships a type, or a
/// caller declares one. It is a property of the type and never something a
/// caller states — it is read off how the declaration arrived (rule 9).
///
/// It is what the protection reads. A list of protected names would be an
/// enumeration somebody has to maintain, and it would go stale on the day a
/// type is added to it (rule 106).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Default,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
pub enum Origin {
    /// The software declared it. **Closed**: a caller cannot replace it, and
    /// changing it is a code change.
    Shipped,
    /// A caller declared it. Theirs to redeclare, replace and reshape.
    #[default]
    Declared,
}

impl Origin {
    /// The token this reads and writes as.
    pub fn as_token(self) -> &'static str {
        match self {
            Origin::Shipped => "shipped",
            Origin::Declared => "declared",
        }
    }

    /// The origin a token names, or nothing when it names none.
    pub fn of_token(token: &str) -> Option<Origin> {
        match token.trim() {
            "shipped" => Some(Origin::Shipped),
            "declared" => Some(Origin::Declared),
            _ => None,
        }
    }
}

/// **The kinds a reference may point at**: one or more, in the order the
/// declaration names them, and never none.
///
/// One kind is spelled as it always was (`place`), so a declaration stored
/// before a key could name several reads back unchanged. Several are joined by
/// [`Kinds::SEPARATOR`] (`bot|person`).
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(try_from = "Vec<String>")]
#[schemars(with = "Vec<EntityKind>")]
pub struct Kinds(Repr);

/// **Two sets are equal when they spell the same tokens**, however each was
/// made. A declaration read before its kinds loaded and the same declaration
/// written after they did name one set, so a redeclaration of it changes nothing.
impl PartialEq for Kinds {
    fn eq(&self, other: &Kinds) -> bool {
        self.as_token() == other.as_token()
    }
}

impl Eq for Kinds {}

/// What a set holds: kinds this process has loaded, or the token of a set it
/// could not resolve when a logged declaration was read.
#[derive(Debug, Clone)]
enum Repr {
    Held(Vec<EntityKind>),
    /// **Only [`Kinds::of_logged_token`] makes this.** A committed log member
    /// always decodes, and a build that stopped shipping a kind (or has not
    /// loaded it yet) must not stop the replay. The token stays as written and
    /// narrows from the moment it resolves against the loaded kinds; until then
    /// it narrows nothing.
    Unresolved(String),
}

/// **A set crosses the wire as its kinds' tokens**, held or not.
impl serde::Serialize for Kinds {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.as_token().split(Kinds::SEPARATOR))
    }
}

/// **A set read back goes through [`Kinds::of_logged_token`]**, so a snapshot
/// holding a declaration of a retired kind reads as the log does, and what is
/// stored cannot be a set that names no kind at all.
impl TryFrom<Vec<String>> for Kinds {
    type Error = String;

    fn try_from(tokens: Vec<String>) -> Result<Self, Self::Error> {
        Kinds::of_logged_token(&tokens.join(&Kinds::SEPARATOR.to_string()))
            .ok_or_else(|| "a reference names no kind".to_string())
    }
}

impl Kinds {
    /// What separates the kinds of a set in the declaration's token.
    pub const SEPARATOR: char = '|';

    /// A reference narrowed to one kind.
    pub fn one(kind: EntityKind) -> Kinds {
        Kinds(Repr::Held(vec![kind]))
    }

    /// A reference narrowed to a set of kinds, or nothing for an empty set.
    pub fn any_of(kinds: &[EntityKind]) -> Option<Kinds> {
        let mut named: Vec<EntityKind> = Vec::new();
        for kind in kinds {
            if !named.contains(kind) {
                named.push(*kind);
            }
        }
        (!named.is_empty()).then_some(Kinds(Repr::Held(named)))
    }

    /// Whether a value of this kind may sit under the key. **A set that names a
    /// kind no loaded set holds narrows nothing**, and narrows from the moment
    /// that kind loads.
    pub fn contains(&self, kind: EntityKind) -> bool {
        match &self.0 {
            Repr::Held(kinds) => kinds.contains(&kind),
            Repr::Unresolved(token) => {
                Kinds::of_token(token).is_none_or(|resolved| resolved.contains(kind))
            }
        }
    }

    /// The first kind's token, which is the whole set when it names one.
    pub fn first_token(&self) -> &str {
        match &self.0 {
            Repr::Held(kinds) => kinds[0].as_token(),
            Repr::Unresolved(token) => token.split(Kinds::SEPARATOR).next().unwrap_or(token),
        }
    }

    /// The set as the declaration spells it.
    pub fn as_token(&self) -> String {
        match &self.0 {
            Repr::Held(kinds) => kinds
                .iter()
                .map(|kind| kind.as_token())
                .collect::<Vec<_>>()
                .join(&Kinds::SEPARATOR.to_string()),
            Repr::Unresolved(token) => token.clone(),
        }
    }

    /// The set a token names, or nothing when any part names no kind.
    pub fn of_token(token: &str) -> Option<Kinds> {
        let kinds = token
            .split(Kinds::SEPARATOR)
            .map(|part| EntityKind::from_token(part.trim()))
            .collect::<Option<Vec<_>>>()?;
        Kinds::any_of(&kinds)
    }

    /// **The set a logged declaration names**, which always reads: a token no
    /// loaded set resolves is kept as written (see [`Repr::Unresolved`]). Only
    /// a token that names no kind at all is nothing.
    ///
    /// **Public only because the readers of logged and snapshotted declarations
    /// sit in another crate** (the claims codec; the snapshot reads through
    /// `Deserialize`). Nothing else makes an unresolved set: a write validates
    /// its kinds through [`Kinds::of_token`] and refuses an unloaded one.
    pub fn of_logged_token(token: &str) -> Option<Kinds> {
        Kinds::of_token(token).or_else(|| {
            token
                .split(Kinds::SEPARATOR)
                .all(|part| !part.trim().is_empty())
                .then(|| Kinds(Repr::Unresolved(token.to_string())))
        })
    }
}

/// One key of a type, what it holds, and how its writes fold.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct Field {
    pub key: String,
    pub holds: ValueType,
    /// **The kind a reference points at**, when the declaration names one.
    ///
    /// It sits here rather than inside [`ValueType::Reference`] because what a
    /// key points AT is a narrowing of the value type rather than a value type
    /// of its own: everything that asks whether a key is a reference — the
    /// relation walk, the comparison licence — asks about the value type and
    /// wants the same answer for `place:` and for any handle at all.
    ///
    /// `None` is a reference to anything jojobot knows, and it is what a
    /// declaration that says nothing means: naming a kind NARROWS the key, so
    /// the unnarrowed reference stays the default (rule 62).
    pub points_at: Option<Kinds>,
    /// How the writes of this key come down to one value. [`Fold::Newest`]
    /// unless the declaration says otherwise.
    pub folds: Fold,
    /// **Whether a thing has to hold this key to be one of these at all.**
    ///
    /// The required keys are the minimum that makes a thing that thing, and
    /// they are the only ones fitting is measured against. **An optional key is
    /// welcome and never demanded**: a thing without it is complete, and
    /// nothing about it is missing.
    ///
    /// **Optional is the default** (rule 9), and the reason is not tidiness: a
    /// required key on a KIND is a refusal waiting to happen, so a declaration
    /// says which keys earn one rather than which keys are let off.
    ///
    /// **It says nothing about the VALUE.** The two are independent, and
    /// collapsing them is what turns "the colour has to be a colour" into
    /// "every bike must have a colour".
    ///
    /// ⚠️ **Which of the two a declaration ENFORCES is its owner's question.**
    /// A kind's key is checked whenever it is set and its required set is a
    /// floor a write may not break ([`super::guard_fit`]); a type a caller
    /// declared governs no write at all, and both properties are read by
    /// whoever asks how a thing answers it.
    pub required: bool,
    /// **Whether this key holds a LIST — zero or more of what it declares.**
    ///
    /// Written as its items separated by commas, so `zero or more` includes
    /// zero: an empty value is a list with nothing in it, which is a thing
    /// having none of something rather than a key nobody filled.
    ///
    /// It is a shape on the key rather than a value type of its own, because
    /// every question about the key — what it holds, what kind it points at,
    /// whether a comparison is licensed — has the same answer for one of them
    /// and for many.
    pub list: bool,
    /// **The named set this key holds one of**, when the declaration names one.
    ///
    /// A closed vocabulary: the values are part of the declaration, and a write
    /// outside them is refused. It is what a key wants when the set genuinely
    /// is small, known and finite — and it is not the way to enumerate an
    /// open-ended set, which is a list somebody then has to maintain.
    ///
    /// It sits here rather than inside [`ValueType`] for the reason
    /// [`Field::points_at`] does: naming the values NARROWS what a key holds
    /// rather than saying what kind of thing it holds. Every question about the
    /// key — the comparison licence, the fold, what a list wraps — has the same
    /// answer narrowed and unnarrowed. Keeping it out of the value type is also
    /// what keeps that type a bare copyable enum.
    ///
    /// `None` is a key narrowed to nothing, and it is what a declaration that
    /// says nothing means. `Some` of an empty set is a key nothing can ever be
    /// written to, so [`validate_type`] refuses it rather than the shape making
    /// it unsayable — one rule, in the one place both stores call.
    pub one_of: Option<Vec<String>>,
}

impl Field {
    pub fn new(key: &str, holds: ValueType) -> Field {
        Field {
            key: key.trim().to_string(),
            holds,
            points_at: None,
            folds: Fold::Newest,
            required: false,
            list: false,
            one_of: None,
        }
    }

    /// **A key a thing of this type has to hold.** The ordinary constructor
    /// leaves a key optional, so the required set is what a declaration states
    /// rather than what it forgets to exempt.
    pub fn required(key: &str, holds: ValueType) -> Field {
        Field {
            required: true,
            ..Field::new(key, holds)
        }
    }

    /// **A key holding zero or more of what it declares.**
    pub fn listing(key: &str, holds: ValueType) -> Field {
        Field {
            list: true,
            ..Field::new(key, holds)
        }
    }

    /// The same key, required — for the declarations built through a
    /// constructor that already says something else about the key.
    pub fn needed(self) -> Field {
        Field {
            required: true,
            ..self
        }
    }

    /// **The items a value carries under this key** — the value itself for an
    /// ordinary key, and the comma-separated items for a list.
    ///
    /// An empty list value carries nothing, which is why this can be empty and
    /// why a caller reading it back gets a thing that holds none of something
    /// rather than a key nobody wrote.
    pub fn items<'v>(&self, value: &'v str) -> Vec<&'v str> {
        if !self.list {
            return vec![value];
        }
        list_items(value)
    }

    /// **A label on one record**, which never folds onto the thing. It holds
    /// text, since a label is words about the claim, and it is optional by
    /// nature: no thing holds it, so none could be required to.
    pub fn describing(key: &str) -> Field {
        Field {
            folds: Fold::Describes,
            ..Field::new(key, ValueType::Text)
        }
    }

    /// **A counter.** It holds a number because a total of anything else is not
    /// a total, and [`validate_type`] holds a declaration to that.
    pub fn summing(key: &str) -> Field {
        Field {
            folds: Fold::Sum,
            ..Field::new(key, ValueType::Number)
        }
    }

    /// A reference narrowed to one kind — the declaration saying not just that
    /// this key holds a handle, but which kind of thing is on the other end.
    pub fn pointing_at(key: &str, kind: EntityKind) -> Field {
        Field {
            points_at: Some(Kinds::one(kind)),
            ..Field::new(key, ValueType::Reference)
        }
    }

    /// A reference narrowed to any of a set of kinds. An empty set narrows
    /// nothing.
    pub fn pointing_at_any(key: &str, kinds: &[EntityKind]) -> Field {
        Field {
            points_at: Kinds::any_of(kinds),
            ..Field::new(key, ValueType::Reference)
        }
    }

    /// **A key holding one of a named set**, and nothing else.
    ///
    /// It holds text, because a closed vocabulary is tokens: what narrows the
    /// key is the set, and the value type under it stays the honest widest
    /// answer. A set on a key holding something else is sayable and is nobody's
    /// case yet.
    pub fn one_of<I, S>(key: &str, values: I) -> Field
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Field {
            one_of: Some(
                values
                    .into_iter()
                    .map(|v| v.as_ref().trim().to_string())
                    .collect(),
            ),
            ..Field::new(key, ValueType::Text)
        }
    }

    /// **The declaration as one token**, which is how it crosses the wire and
    /// how a store keeps it: `date`, or `reference` for a handle of any kind,
    /// or `reference:place` for one narrowed to a kind.
    ///
    /// One spelling for both directions, paired with [`Field::of_token`] — a
    /// store column and a served field that disagreed about the spelling would
    /// lose the kind on the first round trip.
    pub fn holds_token(&self) -> String {
        let held = match &self.points_at {
            Some(kinds) => format!("{}:{}", self.holds.as_token(), kinds.as_token()),
            None => self.holds.as_token().to_string(),
        };
        if self.list {
            format!("list:{held}")
        } else {
            held
        }
    }

    /// **The set as one store cell**, its values separated by commas, and
    /// nothing for a key narrowed to nothing.
    ///
    /// The comma is what separates the items of a list value, so the two
    /// spellings agree — and it is why [`validate_type`] refuses a value
    /// carrying one. Paired with [`Field::one_of_from_cell`] for the reason
    /// [`Field::holds_token`] is paired with [`Field::of_token`]: two halves
    /// that disagreed about the spelling would lose the set on the first round
    /// trip.
    pub fn one_of_cell(&self) -> Option<String> {
        self.one_of.as_ref().map(|values| values.join(","))
    }

    /// The set a stored cell names, and nothing for a cell that names none.
    ///
    /// **An empty cell reads as no set rather than as an empty one.** A set
    /// with no values is refused at the declaration, so a cell holding one is
    /// damage — and reading it as a narrowing to nothing would make every write
    /// to that key impossible, where reading it as unnarrowed leaves the key
    /// exactly as wide as a key nobody declared a set for.
    pub fn one_of_from_cell(cell: Option<&str>) -> Option<Vec<String>> {
        let values: Vec<String> = cell?
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .collect();
        (!values.is_empty()).then_some(values)
    }

    /// The field a key and a declaration token name, or nothing when the token
    /// names no value type or no kind.
    pub fn of_token(key: &str, token: &str) -> Option<Field> {
        // **A list wraps what it holds**, so the prefix comes off first and the
        // rest is read exactly as an ordinary key's token is. That is what lets
        // `list:reference:place` mean what both halves already mean.
        if let Some(element) = token.trim().strip_prefix("list:") {
            return Some(Field {
                list: true,
                ..Field::of_token(key, element)?
            });
        }
        match token.trim().split_once(':') {
            None => Some(Field::new(key, ValueType::of_token(token)?)),
            Some((holds, kind)) => {
                // A kind narrows a reference and nothing else: there is no
                // sense in which a date points at a place, and accepting the
                // token would store a narrowing that never gets read.
                if ValueType::of_token(holds)? != ValueType::Reference {
                    return None;
                }
                Some(Field {
                    points_at: Some(Kinds::of_token(kind)?),
                    ..Field::new(key, ValueType::Reference)
                })
            }
        }
    }
}

/// **A named set of keys.** It arrives complete with its fields: a type with no
/// fields is a name nobody can query by, and a caller should never have to
/// configure one into usefulness.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct DeclaredType {
    pub name: String,
    pub fields: Vec<Field>,
    /// Where this declaration came from. Set by the writer that made it, never
    /// by the caller — see [`Origin`].
    pub origin: Origin,
    /// **A rule every claim's resulting fields must satisfy**, as one saved
    /// expression, refused at the write when they do not (see [`super::must`]).
    /// `None` is no rule, and it is what every type written before this key
    /// existed means.
    pub must: Option<String>,
}

/// **What a caller's own declaration held, under a name the build later
/// shipped and took over.**
///
/// [`guard_replacement`] lets a shipped write land on a declared row — that is
/// not a refusal, so nothing else remembers what it took. This is read beside
/// the refusal a caller meets trying to touch the name again, so the loss is
/// never silent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Displaced {
    pub name: String,
    /// The keys the caller's own declaration named, exactly as declared.
    pub fields: Vec<Field>,
    /// The day the build's write took the name over.
    pub replaced_on: Date,
}

/// A key whose value does not hold what the type said it would.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mistyped {
    pub key: String,
    /// What the type said the key holds.
    pub(crate) declared: ValueType,
    /// The kind the key points at, when it is a reference that names one.
    /// Carried beside `declared` because `reference` alone cannot say what is
    /// wrong with a value that IS a handle — a reader looking at
    /// `pet:santas-little-helper` under a key wanting a place needs the kind to
    /// see the mistake at all.
    pub(crate) points_at: Option<Kinds>,
    /// The values the key is narrowed to, when the declaration names a set.
    /// Carried for the reason `points_at` is: a closed set holds text, so a
    /// reader told the key wants text is looking at a value that IS text and
    /// cannot see the mistake at all.
    pub(crate) one_of: Option<Vec<String>>,
    /// What the record actually carries, so a reader can see the mistake
    /// rather than being told one happened.
    pub value: String,
    /// Whether the key is one this type requires. A bad value in a required
    /// key leaves the type unanswered; a bad value in an optional one is a
    /// mistake worth reporting and does not decide whether the thing is one of
    /// these.
    pub(crate) required: bool,
}

impl Mistyped {
    /// **What the key wanted, as the declaration spells it** — `date`, or
    /// `reference:place`. The same token `declare_type` takes, so a refusal
    /// tells a caller what to write by naming what was asked for.
    pub fn wanted(&self) -> String {
        // **The set, when there is one, and never the value type under it.** A
        // closed set holds text, so naming the value type here would tell a
        // reader that text is the problem while the value in front of them is
        // text — the values are the whole of what the key wants.
        if let Some(values) = &self.one_of {
            return format!("one of {}", values.join(", "));
        }
        // **A period names both of its forms**, because the token alone says
        // nothing a caller can write from.
        if self.declared == ValueType::Period {
            return "a day (YYYY-MM-DD) or an ISO week (YYYY-Www)".to_string();
        }
        match &self.points_at {
            Some(kinds) => format!("{}:{}", self.declared.as_token(), kinds.as_token()),
            None => self.declared.as_token().to_string(),
        }
    }
}

/// **The first and last day a period covers**: a calendar day covers itself, and
/// an ISO week `YYYY-Www` covers Monday to Sunday. `None` when the value is
/// neither. The one reading of the form, so a value a type accepts and a plan
/// that reads its days cannot part.
pub fn period_span(value: &str) -> Option<(jiff::civil::Date, jiff::civil::Date)> {
    if let Ok(day) = value.parse::<jiff::civil::Date>() {
        return Some((day, day));
    }
    // An ISO week is `YYYY-Www`: four digits, `-W`, two digits, and a week the
    // year has. A weekday suffix is not part of the form.
    let (year, week) = value.split_once("-W")?;
    // Digits only: the number parses below take a sign, and `+1` or `-202` is
    // not a digit of a year or a week.
    if year.len() != 4
        || week.len() != 2
        || ![year, week]
            .iter()
            .all(|part| part.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let (year, week) = (year.parse::<i16>().ok()?, week.parse::<i8>().ok()?);
    let monday = jiff::civil::ISOWeekDate::new(year, week, jiff::civil::Weekday::Monday)
        .ok()?
        .date();
    Some((monday, monday.checked_add(jiff::Span::new().days(6)).ok()?))
}

/// **How a record answers a type.**
///
/// A record that carries none of a type's keys is not a match at all, and the
/// absence of this value is how that is said — otherwise every record matches
/// every type and an answer means nothing.
///
/// **What gets asked is usually a THING's fields**, folded from its writes by
/// [`super::folded_fields`], rather than one record's. The matcher takes a flat
/// map and does not know which it was handed, which is what let the unit change
/// without the algorithm changing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// The keys the record carries, in the type's own order.
    pub held: Vec<String>,
    /// The keys it does not, by NAME. A count would leave the caller's next
    /// move — fill them, or ignore them — with nothing to act on.
    ///
    /// **Every declared key it lacks, required or not** — a reader asking what
    /// a thing is missing wants the optional ones too, because that is what
    /// says what could still be written down.
    pub lacking: Vec<String>,
    /// The subset of `lacking` the type REQUIRES. **This is what completeness
    /// is measured against**; the rest is a description of what else there is
    /// room for.
    pub(crate) lacking_required: Vec<String>,
    /// Keys that are there and hold something else — by name, by what the key
    /// wanted and by what is actually in it, so a reader sees the mistake.
    pub mistyped: Vec<Mistyped>,
}

impl Match {
    /// **Every key the type names is there and holds what it was declared to
    /// hold** — the question a READER asks.
    ///
    /// *Which of these ARE deliveries* is this one, and *which of these are
    /// described like a delivery* is the tolerant question beside it, which
    /// keeps a thing and names its gaps. A reader picks; nothing here refuses
    /// anything.
    ///
    /// Holding a key badly is not holding it, so a value that breaks its
    /// declaration leaves the thing short exactly as an absent key does.
    ///
    /// ⚠️ **This is NOT the floor a write is held to** — see
    /// [`Match::meets_the_floor`]. The two questions differ on the optional
    /// keys, and a type a caller declared has no required keys unless the
    /// caller said so: measured by the floor, such a type is answered by
    /// anything carrying one of its keys, and the strict question becomes the
    /// tolerant one.
    pub fn complete(&self) -> bool {
        self.lacking.is_empty() && self.mistyped.is_empty()
    }

    /// **Every REQUIRED key is there and holds what it was declared to hold** —
    /// the question a WRITE is held to (rule 214).
    ///
    /// The required set is the minimum that makes a thing that thing, so this
    /// is what a write may not take away: once a thing meets the floor, a write
    /// that would drop it below is refused. See [`super::guard_fit`].
    ///
    /// **An optional key decides nothing here, held, absent or wrong.** That is
    /// the whole of what optional means: it is welcome, it is never demanded,
    /// and a thing without it is not a thing with something missing. What is in
    /// it when it IS there is a separate question, checked on the write where
    /// the key belongs to a KIND and reported by `mistyped` either way.
    pub fn meets_the_floor(&self) -> bool {
        self.lacking_required.is_empty() && !self.mistyped.iter().any(|m| m.required)
    }
}

impl DeclaredType {
    /// **The declaration a type name stands for**, among `known`.
    ///
    /// The one place a name becomes a declaration, so the verbs and the page of
    /// a view cannot disagree about which names resolve. A store keeps names
    /// trimmed, so the name asked for is trimmed to match. What a caller says
    /// when no name resolves is its own.
    pub fn named<'a>(known: &'a [DeclaredType], wanted: &str) -> Option<&'a DeclaredType> {
        let wanted = wanted.trim();
        known.iter().find(|declared| declared.name == wanted)
    }

    /// The field this type declares under `key`, if it declares one.
    pub fn field(&self, key: &str) -> Option<&Field> {
        let key = key.trim();
        self.fields.iter().find(|f| f.key == key)
    }

    /// A type a caller declared. The ordinary constructor, because a caller is
    /// who declares nearly all of them.
    pub fn new(name: &str, fields: Vec<Field>) -> DeclaredType {
        DeclaredType {
            name: name.trim().to_string(),
            fields,
            origin: Origin::Declared,
            must: None,
        }
    }

    /// The same declaration holding a rule its claims must meet. A blank rule is
    /// no rule.
    pub fn with_must(self, must: &str) -> DeclaredType {
        let must = must.trim();
        DeclaredType {
            must: (!must.is_empty()).then(|| must.to_string()),
            ..self
        }
    }

    /// **A type the software ships**, which a caller cannot replace.
    ///
    /// The only way one is made. Nothing on the served surface reaches this:
    /// the verb builds its declarations with [`DeclaredType::new`], so the
    /// origin follows how the declaration arrived rather than what anybody
    /// asked for.
    pub fn shipped(name: &str, fields: Vec<Field>) -> DeclaredType {
        DeclaredType {
            origin: Origin::Shipped,
            ..DeclaredType::new(name, fields)
        }
    }

    /// The same declaration with every label trimmed — what a store keeps, so
    /// that two stores keep the same thing.
    ///
    /// It is the constructors doing it rather than a second rule: a
    /// declaration built by hand and one built by [`DeclaredType::new`] have to
    /// be one record by the time either is stored, or a key reads back with a
    /// space on it and matches nothing.
    pub fn normalized(&self) -> DeclaredType {
        DeclaredType {
            origin: self.origin,
            must: self.must.clone(),
            ..DeclaredType::new(
                &self.name,
                self.fields
                    .iter()
                    .map(|f| Field {
                        points_at: f.points_at.clone(),
                        folds: f.folds,
                        required: f.required,
                        list: f.list,
                        one_of: f
                            .one_of
                            .as_ref()
                            .map(|values| values.iter().map(|v| v.trim().to_string()).collect()),
                        ..Field::new(&f.key, f.holds)
                    })
                    .collect(),
            )
        }
    }

    /// **Does this record answer to this type, and how well.**
    ///
    /// Structural: the record is never asked what it was declared to be, only
    /// what it carries. `None` means it carries none of these keys.
    pub fn matched_by(&self, record: &BTreeMap<String, String>) -> Option<Match> {
        let mut held = Vec::new();
        let mut lacking = Vec::new();
        let mut lacking_required = Vec::new();
        let mut mistyped = Vec::new();
        for field in &self.fields {
            match record.get(&field.key) {
                Some(value) => {
                    held.push(field.key.clone());
                    if !field.accepts(value) {
                        mistyped.push(Mistyped {
                            key: field.key.clone(),
                            declared: field.holds,
                            points_at: field.points_at.clone(),
                            one_of: field.one_of.clone(),
                            value: value.clone(),
                            required: field.required,
                        });
                    }
                }
                None => {
                    lacking.push(field.key.clone());
                    if field.required {
                        lacking_required.push(field.key.clone());
                    }
                }
            }
        }
        if held.is_empty() {
            return None;
        }
        Some(Match {
            held,
            lacking,
            lacking_required,
            mistyped,
        })
    }
}

/// **Can any value ever satisfy this key**, and when none can, which pair of
/// the key's own properties rules everything out.
///
/// **One question, not a list of the mistakes somebody thought of.** A check
/// that enumerates today's instances fires only on today's instances (rule
/// 106), and a declaration nothing can satisfy is one defect however it is
/// reached. Two properties narrow what may be WRITTEN — what the key holds, and
/// the set when it has one — and the fold decides what the key is READ as. Ask
/// whether those leave anything, and the cases fall out of the question rather
/// than the question being assembled from the cases.
///
/// **What it does NOT ask is how a set is spelled.** A value named twice and a
/// value carrying a comma are refused elsewhere, and neither makes the key
/// unwritable: the first means what it would mean without the repeat, and the
/// second only collides with the list separator.
///
/// **A set with one value the key can hold is satisfiable**, whatever else is
/// in it. The other values are values nobody can write, which is a caller's
/// mistake and not a key nobody can write to — and refusing them would be the
/// enumeration this question replaced.
fn unsatisfiable(field: &Field) -> Option<String> {
    // ① **What may be written.** The set is the whole of what the key takes, so
    // a set holding no value the key's own type accepts leaves nothing — and a
    // set with no values at all is that same emptiness reached sooner.
    if let Some(values) = &field.one_of {
        if values.is_empty() {
            return Some(format!(
                "the key '{}' is narrowed to a set with no values in it, so there is nothing it \
                 could be written with",
                field.key,
            ));
        }
        if !values.iter().any(|value| field.holds.holds(value)) {
            return Some(format!(
                "the key '{}' holds {} and its set names no value that is one",
                field.key,
                field.holds_token(),
            ));
        }
    }
    // ② **What it is read as.** A counter comes back as the total of its
    // writes, so the key has to be able to hold that total — which is any
    // number at all, however few the writes were.
    if field.folds == Fold::Sum {
        if field.one_of.is_some() {
            return Some(format!(
                "the key '{}' is a counter, so it reads back as the total of its writes, and a \
                 total is any number at all — a set names the values it names",
                field.key,
            ));
        }
        if field.holds != ValueType::Number {
            return Some(format!(
                // The whole declared token, narrowing included: a key sent as
                // `reference:place` is refused over what the caller wrote, and
                // `reference` alone would name a half they did not send.
                "the key '{}' is a counter and holds {}, and a total of those is not one",
                field.key,
                field.holds_token(),
            ));
        }
    }
    None
}

/// **The keys that describe a record**, in one place: the shipped type
/// `record-labels` declares each as [`Fold::Describes`], and [`validate_type`]
/// refuses a caller's declaration that names one with any other fold. They stay
/// on their claim whatever a type says, so a rule's star stays on the rule.
pub const DESCRIBING_KEYS: [&str; 6] = [
    "read_from",
    "read_ref",
    "starred",
    "subject",
    "purpose",
    "recorded_by",
];

/// **Is this declaration one a store can keep.**
///
/// A name and its keys are short labels, so a malformed one is refused rather
/// than mangled — the same posture the entity fields take, for the same reason.
///
/// **A type with no fields is refused, and that is rule 94 rather than
/// tidiness**: a type arrives complete with its keys. A name with nothing under
/// it is a type nobody can query by, and it would have to be configured into
/// usefulness before it did anything.
///
/// **A key nothing could ever satisfy is the other thing refused here**, and it
/// is [`unsatisfiable`] that asks it — one question over the properties that
/// narrow a key, rather than a list of the ways a declaration can contradict
/// itself. A counter holding prose, a counter narrowed to a set, and a set
/// holding no value its own key accepts are all answers to it.
///
/// Everything refused here is about the DECLARATION rather than about anything
/// answering it. No record is checked on this path, and nothing here stops a
/// record being found. The write-time check on what a record holds lives at
/// [`super::guard_fit`], where the thing's own fields are in hand.
pub fn validate_type(declared: &DeclaredType) -> Result<(), MemoryError> {
    validate_type_shape(declared)
}

/// **[`validate_type`], and the kinds a reference names asked of one store.** Parsing a
/// reference's kind answers for every kind any store of the process declared; whether
/// THIS store declares it is the store's own set. A declaration that points at a kind
/// the store does not declare is refused before it is written, by whichever route it
/// arrives, so a process serving two stores never lets one store's kind into the
/// other's schema.
pub fn validate_type_in(
    kinds: &crate::memory::kinds::KindSet,
    declared: &DeclaredType,
) -> Result<(), MemoryError> {
    validate_type_shape(declared)?;
    for field in &declared.fields {
        let Some(points_at) = &field.points_at else {
            continue;
        };
        for part in points_at.as_token().split(Kinds::SEPARATOR) {
            if let Err(why) = kinds.standing(part.trim()) {
                return Err(MemoryError::InvalidType(format!(
                    "type '{}', key '{}': {why}",
                    declared.name, field.key
                )));
            }
        }
    }
    Ok(())
}

fn validate_type_shape(declared: &DeclaredType) -> Result<(), MemoryError> {
    label("type name", &declared.name)?;
    // **A rule that does not read is refused here**, so no store holds one a
    // write would have to guess about.
    if let Some(must) = &declared.must {
        crate::memory::must::validate_must(must)?;
    }
    if declared.fields.is_empty() {
        return Err(MemoryError::InvalidType(format!(
            "type '{}' names no keys, and a type is the keys it names",
            declared.name
        )));
    }
    let mut seen: Vec<&str> = Vec::new();
    for field in &declared.fields {
        label("key", &field.key)?;
        // **The same number a written key gets.** A type names keys and a
        // record carries them, and they are one namespace: a type free to name
        // a longer key would declare a floor no record could meet.
        if field.key.chars().count() > crate::memory::MAX_KEY_CHARS {
            return Err(MemoryError::InvalidType(format!(
                "type '{}' names a key of {} characters, and a key may be {}: no record could \
                 carry it",
                declared.name,
                field.key.chars().count(),
                crate::memory::MAX_KEY_CHARS,
            )));
        }
        if seen.contains(&field.key.as_str()) {
            return Err(MemoryError::InvalidType(format!(
                "type '{}' names the key '{}' twice",
                declared.name, field.key
            )));
        }
        // **A describing key keeps its fold** (rule 472): a declaration that names
        // one with any fold but describing would move the key onto the thing,
        // where a rule's star lands on its bot.
        if DESCRIBING_KEYS.contains(&field.key.as_str()) && field.folds != Fold::Describes {
            return Err(MemoryError::InvalidType(format!(
                "type '{}' declares '{}' with a fold of its own, and '{}' is one of the keys that \
                 describe a record: they are fixed and stay on their claim whatever a type says. \
                 The keys are {}. Name a key of your own instead",
                declared.name,
                field.key,
                field.key,
                DESCRIBING_KEYS.join(", ")
            )));
        }
        // **Only the build attaches this behaviour** (rule 360). A caller's type
        // that could make a key stop folding would change every other bot's
        // reads, and a described key no thing can hold is not one to require.
        if field.folds == Fold::Describes {
            if declared.origin != Origin::Shipped {
                return Err(MemoryError::InvalidType(format!(
                    "type '{}' declares '{}' as describing its record, and only the software's \
                     own types attach that: a key a caller declares folds as the newest write, or \
                     as a counter",
                    declared.name, field.key
                )));
            }
            if field.required {
                return Err(MemoryError::InvalidType(format!(
                    "type '{}' requires '{}', which describes its record and so is never held by \
                     a thing: no thing could meet it",
                    declared.name, field.key
                )));
            }
        }
        // **How a set is SPELLED**, which is a different question from whether
        // anything can satisfy the key: a repeated value and a value carrying a
        // comma both leave the key perfectly writable. They are refused because
        // the store should not keep a caller's mistake, and because a comma is
        // what separates the items of a list, so no list of that key could ever
        // spell such a value.
        if let Some(values) = &field.one_of {
            let mut named: Vec<&str> = Vec::new();
            for value in values {
                label("set value", value)?;
                if value.contains(',') {
                    return Err(MemoryError::InvalidType(format!(
                        "type '{}' names '{}' in the set for the key '{}', and a value in a set \
                         may not carry a comma: a comma separates the items of a list, so no list \
                         of this key could spell it",
                        declared.name, value, field.key,
                    )));
                }
                if named.contains(&value.as_str()) {
                    return Err(MemoryError::InvalidType(format!(
                        "type '{}' names '{}' twice in the set for the key '{}'",
                        declared.name, value, field.key,
                    )));
                }
                named.push(value);
            }
        }
        // **And the one question about whether the key can hold anything at
        // all.**
        if let Some(why) = unsatisfiable(field) {
            return Err(MemoryError::InvalidType(format!(
                "type '{}' declares a key nothing could satisfy: {why}",
                declared.name,
            )));
        }
        seen.push(&field.key);
    }
    Ok(())
}

/// **May this declaration be written over what the store already holds under
/// that name.**
///
/// A declaration replaces the one it lands on, whole — that is what a type is.
/// The one thing it may not land on is a type the software ships: those are
/// closed, and a caller can neither extend one, shrink one nor replace one.
/// Changing a shipped type is a code change.
///
/// **It reads the origin rather than a list of names** (rule 106), and it is
/// one function both stores call: a rule each of them re-implemented would be
/// a rule they eventually disagree about, and the disagreement would show up
/// as the real store losing a shipped type the fake kept.
///
/// `held` is what the store has under this name now, or nothing when the name
/// is free.
pub fn guard_replacement(incoming: &DeclaredType, held: Option<Origin>) -> Result<(), MemoryError> {
    if incoming.origin == Origin::Declared && held == Some(Origin::Shipped) {
        return Err(MemoryError::ShippedType {
            name: incoming.name.trim().to_string(),
            // This function has no store to read one back from. A caller
            // meeting this refusal is met again, by the store, with the
            // displaced record attached when one exists.
            displaced: None,
        });
    }
    Ok(())
}

/// **May this declaration be written over the kind the store holds under that
/// token** — the same question [`guard_replacement`] asks of a type, asked of
/// a kind.
///
/// It is one function both stores call, for the reason the type's guard is:
/// a rule each of them re-implemented is a rule they eventually disagree
/// about, and the disagreement would show up as the real store letting a
/// caller take a kind the fake kept closed.
///
/// **A caller extends a kind the software ships by naming the keys to add**
/// (rule 566), and what it adds is planned by [`plan_kind_keys`]. A declaration
/// that names no keys adds nothing, so against a shipped kind it is a try at
/// taking the kind over, and **the refusal names what the caller can do
/// instead**: nothing the caller puts in this call reaches a kind the software
/// owns, and what they can do is declare a type under a name of their own
/// (`declare_type`). No served verb declares a kind, so the refusal does not
/// offer to name keys to add.
///
/// `held` is the origin the store has under this token now, or nothing when
/// the token is free.
pub fn guard_kind_replacement(
    token: &str,
    incoming: Origin,
    held: Option<Origin>,
    names_keys: bool,
) -> Result<(), MemoryError> {
    if incoming == Origin::Declared && held == Some(Origin::Shipped) && !names_keys {
        return Err(MemoryError::InvalidEntity(format!(
            "'{token}' is a kind the software ships, and a caller cannot redeclare one: \
             sending this again will not change the answer, because changing a kind the \
             software owns is a change to the software. Describe your own things with \
             `declare_type` under a name of your own, and that one is yours to reshape"
        )));
    }
    Ok(())
}

/// **One key a kind holds now, and who wrote it.** A store passes the keys it
/// holds by name only, because reading one back whole can need the kinds
/// loaded, and the start that reconciles them runs before they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldKindKey {
    pub key: String,
    pub origin: Origin,
}

/// **One key a kind holds once a declaration lands.** `written` is the field
/// this declaration gives it; none means the key is one the kind holds now and
/// the store keeps its row as it is.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedKindKey {
    pub key: String,
    pub origin: Origin,
    pub written: Option<Field>,
}

/// **The keys a kind holds once a declaration lands**, in the order they are
/// stored, and the keys of a caller's that the software's own took the place of.
#[derive(Debug, Clone, PartialEq)]
pub struct KindKeysPlan {
    pub rows: Vec<PlannedKindKey>,
    /// Keys a caller added that a shipped key of the same name replaced.
    pub replaced_additions: Vec<String>,
}

/// **The keys a kind holds after a declaration, given the keys it holds now.**
///
/// This is the one place that decides it, and both stores call it. The two
/// halves of a shipped kind's keys have different owners: the build's own keys
/// are reconciled at every start, and the keys a caller added are theirs.
///
/// - **A shipped declaration** (the start) replaces the shipped keys with the
///   build's list, so a key the build added appears and a key it dropped goes.
///   A caller's additions stay, in the order they were added, after the
///   build's. **A caller's key that the build now ships under the same name
///   cannot stay**: the build's key wins, because a start never refuses
///   (rule 508), and the key is named in `replaced_additions` for the store to
///   report.
/// - **A declared declaration** replaces the caller's own earlier additions
///   with its list, as declaring a type again replaces the type. **A key that
///   a shipped key already has is refused**, naming it, because two owners of
///   one key would let the next start take it back.
pub fn plan_kind_keys(
    token: &str,
    incoming: Origin,
    fields: &[Field],
    held: &[HeldKindKey],
) -> Result<KindKeysPlan, MemoryError> {
    let named = |key: &str| fields.iter().any(|field| field.key == key);
    let written = |origin: Origin| {
        fields.iter().map(move |field| PlannedKindKey {
            key: field.key.clone(),
            origin,
            written: Some(field.clone()),
        })
    };
    let kept = |row: &HeldKindKey| PlannedKindKey {
        key: row.key.clone(),
        origin: row.origin,
        written: None,
    };
    let mut rows = Vec::new();
    let mut replaced_additions = Vec::new();
    match incoming {
        Origin::Shipped => {
            rows.extend(written(Origin::Shipped));
            for row in held.iter().filter(|row| row.origin == Origin::Declared) {
                if named(&row.key) {
                    replaced_additions.push(row.key.clone());
                } else {
                    rows.push(kept(row));
                }
            }
        }
        Origin::Declared => {
            let shipped: Vec<&HeldKindKey> = held
                .iter()
                .filter(|row| row.origin == Origin::Shipped)
                .collect();
            if let Some(clash) = fields
                .iter()
                .find(|field| shipped.iter().any(|row| row.key == field.key))
            {
                return Err(MemoryError::InvalidEntity(format!(
                    "'{}' is a key the software already gives the kind '{token}', so it is not \
                     one to add: it is the software's to change, and sending this again will \
                     not change the answer. Add a key under another name",
                    clash.key
                )));
            }
            rows.extend(shipped.into_iter().map(kept));
            rows.extend(written(Origin::Declared));
        }
    }
    Ok(KindKeysPlan {
        rows,
        replaced_additions,
    })
}

/// One plain label: a name or a key. Both are stored as one cell and read back
/// as one token, so a control character or a backtick in either is refused at
/// the door.
fn label(what: &str, value: &str) -> Result<(), MemoryError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(MemoryError::InvalidType(format!("{what} is empty")));
    }
    if value.chars().count() > 190 {
        return Err(MemoryError::InvalidType(format!(
            "{what} may be 190 characters and this one is {}",
            value.chars().count()
        )));
    }
    if value.chars().any(|c| c == '`' || c.is_control()) {
        return Err(MemoryError::InvalidType(format!(
            "{what} must be one plain line (no newline, no backtick)"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// **A set of kinds read back is never empty.** `Kinds::first` indexes the first kind, so a
    /// stored declaration that names none must be refused when it is read, not when it is used.
    #[test]
    fn a_set_of_kinds_read_back_is_never_empty() {
        let held = super::Kinds::of_token("place").expect("a shipped kind");
        let json = serde_json::to_string(&held).expect("the set serializes");
        assert_eq!(
            serde_json::from_str::<super::Kinds>(&json).expect("the set reads back"),
            held
        );
        assert!(
            serde_json::from_str::<super::Kinds>("[]").is_err(),
            "an empty set of kinds was read back"
        );
    }

    /// **A delta applied to a list keeps the survivors where they stood and
    /// appends the additions.** An item already held is not added twice, an
    /// item not held is not an error to remove, and a list emptied is an empty
    /// value rather than a missing key. Removals are applied before additions.
    #[test]
    fn a_list_delta_keeps_survivors_in_place_and_appends_additions() {
        let held = Some("work:delta, work:epsilon");
        assert_eq!(
            apply_list_delta(held, &["work:gamma"], &[]),
            "work:delta, work:epsilon, work:gamma"
        );
        assert_eq!(
            apply_list_delta(
                Some("work:delta, work:epsilon, work:gamma"),
                &[],
                &["work:epsilon"]
            ),
            "work:delta, work:gamma"
        );
        assert_eq!(
            apply_list_delta(held, &["work:delta", "work:phi"], &[]),
            "work:delta, work:epsilon, work:phi",
            "an item already held is not added twice"
        );
        assert_eq!(
            apply_list_delta(held, &[], &["work:sigma"]),
            "work:delta, work:epsilon",
            "removing what is not held changes nothing"
        );
        assert_eq!(
            apply_list_delta(held, &["work:gamma"], &["work:delta"]),
            "work:epsilon, work:gamma"
        );
        assert_eq!(
            apply_list_delta(Some("work:delta"), &[], &["work:delta"]),
            ""
        );
        assert_eq!(apply_list_delta(None, &["work:gamma"], &[]), "work:gamma");
        assert_eq!(
            apply_list_delta(Some("  work:delta ,work:epsilon,, "), &["work:phi"], &[]),
            "work:delta, work:epsilon, work:phi",
            "a held value is read apart the way every list is"
        );
    }

    /// **A period is one calendar day or one ISO week, and nothing else.** The
    /// week is `YYYY-Www` with a week that year has: week 53 exists in a year
    /// with 53 weeks and nowhere else.
    #[test]
    fn a_period_holds_a_day_or_an_iso_week_and_no_other_span() {
        for good in [
            "2026-10-19",
            "2026-W43",
            "2026-W01",
            "2026-W53",
            " 2026-W43 ",
        ] {
            assert!(ValueType::Period.holds(good), "{good} is a period");
        }
        for bad in [
            "next week",
            "",
            "2026-10",
            "2026-W00",
            "2026-W54",
            "2027-W53",
            "2026-W5",
            "2026-w43",
            "2026-10-19/2026-10-25",
            "2026-W43-3",
        ] {
            assert!(!ValueType::Period.holds(bad), "{bad} is not a period");
        }
        assert_eq!(ValueType::of_token("period"), Some(ValueType::Period));
        assert_eq!(ValueType::Period.as_token(), "period");
    }

    /// **A period covers its days**: a day covers itself, an ISO week covers
    /// Monday to Sunday, and a week 53 reaches into the next calendar year. What
    /// is neither covers nothing.
    #[test]
    fn a_period_covers_a_day_or_the_monday_to_sunday_of_an_iso_week() {
        let day = |text: &str| text.parse::<jiff::civil::Date>().expect("a day");
        assert_eq!(
            period_span("2026-10-22"),
            Some((day("2026-10-22"), day("2026-10-22")))
        );
        assert_eq!(
            period_span("2026-W43"),
            Some((day("2026-10-19"), day("2026-10-25")))
        );
        assert_eq!(
            period_span("2026-W53"),
            Some((day("2026-12-28"), day("2027-01-03")))
        );
        // The first week of a year is read, beside the forms below that a number
        // parse would also take: a sign is no digit of a year or a week.
        assert_eq!(
            period_span("2026-W01"),
            Some((day("2025-12-29"), day("2026-01-04")))
        );
        for bad in [
            "2026-W54",
            "2026-W00",
            "next week",
            "2026-10",
            "",
            "2026-W+1",
            "+202-W01",
            "-202-W01",
            "2026-W-1",
        ] {
            assert_eq!(period_span(bad), None, "{bad}");
            assert!(!ValueType::Period.holds(bad), "{bad} is not a period");
        }
    }

    use super::*;
    use crate::memory::MAX_KEY_CHARS;

    fn record(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    #[test]
    fn a_type_name_resolves_to_its_declaration_by_the_name_trimmed() {
        let known = vec![booking(), DeclaredType::new("tally", Vec::new())];
        assert_eq!(
            DeclaredType::named(&known, "  tally ").map(|t| t.name.as_str()),
            Some("tally"),
            "the name a caller padded is the name that was declared"
        );
        assert_eq!(
            DeclaredType::named(&known, "booking").map(|t| t.name.as_str()),
            Some("booking"),
            "the control: an exact name resolves, so the padded case is not passing on a lookup \
             that finds everything"
        );
        assert!(
            DeclaredType::named(&known, "tall").is_none(),
            "a name that is only part of a declared one resolves to nothing"
        );
    }

    fn booking() -> DeclaredType {
        DeclaredType::new(
            "booking",
            vec![
                Field::required("starts", ValueType::Date),
                Field::required("seats", ValueType::Number),
                Field::required("venue", ValueType::Reference),
            ],
        )
    }

    /// **The load-bearing one: nobody declared anything on the record.**
    ///
    /// A record is matched by what it carries, so a bag of keys answers a type
    /// it has never heard of. Paired with the negative it rests on — a record
    /// carrying none of the keys is not a match at all — because "it matched"
    /// means nothing if everything matches everything.
    /// **An expression is a value type of its own, stored under a literal
    /// token, and a line that does not read is not what the key was declared to
    /// hold.** The token is written into declared types and nothing outside this
    /// process declares it, so the spelling is pinned here as a literal.
    #[test]
    fn an_expression_key_holds_a_line_that_reads() {
        assert_eq!(ValueType::Expression.as_token(), "expression");
        assert_eq!(
            ValueType::of_token("expression"),
            Some(ValueType::Expression)
        );
        let wanted = Field::new("where", ValueType::Expression);
        assert!(wanted.accepts("status != done && due <= today+7d"));
        assert!(!wanted.accepts("status == done"));
        assert!(!wanted.accepts("   "));
    }

    #[test]
    fn a_record_answers_a_type_it_never_declared() {
        // **This case runs in a booted process.** It parses a handle and asserts
        // about something else, so the set is setup — and setup comes from
        // standing a store up, filled from what that store holds.
        crate::memory::kinds::load_shipped();
        let carried = record(&[
            ("starts", "2026-08-10"),
            ("seats", "4"),
            ("venue", "place:moes"),
        ]);
        let found = booking()
            .matched_by(&carried)
            .expect("a record carrying every key matches");
        assert!(found.complete(), "every key is there: {found:?}");
        assert!(found.lacking.is_empty());
        assert!(found.mistyped.is_empty(), "{found:?}");

        assert_eq!(
            booking().matched_by(&record(&[("mood", "curious")])),
            None,
            "a record sharing no key with a type is not a partial match, it is not a match",
        );
    }

    /// **A partial match comes back, and it names what it lacks.**
    ///
    /// The common case rather than the edge case: a query returning only
    /// complete matches would hide exactly the records worth finding. The names
    /// are the point — a count leaves a caller with nothing to act on.
    #[test]
    fn a_partial_match_is_returned_and_names_the_keys_it_lacks() {
        let found = booking()
            .matched_by(&record(&[("starts", "2026-08-10")]))
            .expect("one key is enough to match");
        assert!(!found.complete(), "it is missing two keys: {found:?}");
        assert_eq!(found.held, vec!["starts"]);
        assert_eq!(
            found.lacking,
            vec!["seats", "venue"],
            "the keys it lacks come back by name: {found:?}",
        );
    }

    /// **A value that does not hold what the key was declared to hold is
    /// FLAGGED and still comes back — and it does not complete the type.**
    ///
    /// Reading is not a gate: the record matches, it is returned, and the bad
    /// value is reported with what was declared and what is actually there, so
    /// a reader can go and fix it.
    ///
    /// **Completeness is the other question.** Holding a key badly is not
    /// holding it, so this record does not answer `booking` whole even though
    /// no key is absent — and `lacking` being empty beside it is the beat that
    /// says so, because it is what a definition reading `lacking` alone would
    /// have gone by.
    #[test]
    fn a_value_that_fails_its_type_is_flagged_and_does_not_complete_the_type() {
        // **This case runs in a booted process.** It parses a handle and asserts
        // about something else, so the set is setup — and setup comes from
        // standing a store up, filled from what that store holds.
        crate::memory::kinds::load_shipped();
        let found = booking()
            .matched_by(&record(&[
                ("starts", "next tuesday"),
                ("seats", "4"),
                ("venue", "place:moes"),
            ]))
            .expect("a record with a bad value still matches");
        assert!(found.lacking.is_empty(), "no key is absent: {found:?}",);
        assert!(
            !found.complete(),
            "…and it still does not fit, because the date slot holds no date: {found:?}",
        );
        assert_eq!(found.mistyped.len(), 1, "{found:?}");
        assert_eq!(found.mistyped[0].key, "starts");
        assert_eq!(found.mistyped[0].declared, ValueType::Date);
        assert_eq!(
            found.mistyped[0].value, "next tuesday",
            "the reader sees the mistake rather than being told one happened",
        );

        // The positive it rests on: the same type, the same keys, good values.
        // Without it this passes on a build where nothing is ever complete.
        assert!(
            booking()
                .matched_by(&record(&[
                    ("starts", "2026-08-10"),
                    ("seats", "4"),
                    ("venue", "place:moes"),
                ]))
                .expect("it carries every key")
                .complete(),
        );
    }

    /// Each value type, both ways in one case: a check that only ever saw the
    /// good value would pass on a build where everything holds everything.
    #[test]
    fn each_value_type_accepts_its_own_and_refuses_the_rest() {
        // **The set is this case's subject, not its setup, and it is pinned on
        // both sides of the set on purpose.** `Reference` decides whether a
        // value is a handle by asking it for its kind, so against an unloaded
        // set it reports a well-formed handle as not a reference — an answer
        // that is wrong rather than absent, which nothing else here would
        // catch.
        for (holds, good, bad) in [
            (ValueType::Number, "4", "four"),
            (ValueType::Boolean, "true", "yes"),
            (ValueType::Date, "2026-08-10", "next tuesday"),
            (ValueType::Reference, "place:moes", "moes"),
        ] {
            assert!(holds.holds(good), "{holds:?} refused {good:?}");
            assert!(!holds.holds(bad), "{holds:?} accepted {bad:?}");
        }
        // Text holds anything, which is the honest answer for prose and the
        // reason it is the one type that can never be mistyped.
        assert!(ValueType::Text.holds("next tuesday"));
    }

    /// **A key declared to hold one of a named set takes those values and no
    /// others.**
    ///
    /// Three beats, and the third is what makes the first two mean anything: a
    /// member is accepted, a non-member is not, and the SAME non-member is
    /// accepted by an unnarrowed text key. Without the third this passes
    /// identically on a build where a closed set refuses everything.
    /// **A closed set narrows a list the same way it narrows one value.**
    ///
    /// The list prefix wraps what a key holds, and a set is on the key, so
    /// every item is measured against it. Paired with a list whose items are
    /// all members, because a build that refused every list would pass the
    /// negative alone.
    /// **A declared reference names the kind it points at, and a handle of
    /// another kind does not hold it.**
    ///
    /// Three beats, because each covers the way the other two pass on a build
    /// that is wrong: the right kind is accepted, the wrong one is not, and a
    /// reference that named no kind still takes any handle. Without the third,
    /// this passes identically on a build that narrowed every reference to one
    /// kind nobody asked for.
    #[test]
    fn fields_accept_members_and_matching_reference_kinds() {
        // **The set is this case's subject, not its setup.** Which kind a
        // handle names is the thing being refused on, and the set is what
        // answers it.
        let outcome = Field::one_of("outcome", ["ran", "skipped", "snoozed"]);
        let list = Field {
            list: true,
            ..outcome.clone()
        };
        let venue = Field::pointing_at("venue", EntityKind::PLACE).needed();
        for (field, value, accepted) in [
            (outcome.clone(), "ran", true),
            (outcome.clone(), "skipped", true),
            (outcome.clone(), "snoozed", true),
            (outcome, "done", false),
            (Field::new("outcome", ValueType::Text), "done", true),
            (list.clone(), "ran, snoozed", true),
            (list, "ran, done", false),
            (venue.clone(), "place:moes", true),
            (venue, "pet:santas-little-helper", false),
            (
                Field::required("venue", ValueType::Reference),
                "pet:santas-little-helper",
                true,
            ),
        ] {
            assert_eq!(field.accepts(value), accepted, "{field:?}: {value}");
        }
    }

    /// **A value outside the set is flagged on a read, and the flag names the
    /// values.**
    ///
    /// Reading refuses nothing, so the record comes back — and a reader that
    /// has to go and fix it needs the allowed values rather than the word
    /// `text`, which is what the key holds underneath and says nothing about
    /// what is wrong.
    #[test]
    fn a_value_outside_the_set_is_flagged_and_names_what_was_allowed() {
        let check_in = DeclaredType::new(
            "check_in",
            vec![Field::one_of("outcome", ["ran", "skipped", "snoozed"]).needed()],
        );
        let found = check_in
            .matched_by(&record(&[("outcome", "done")]))
            .expect("the record carries the key");
        assert!(
            !found.complete(),
            "holding a key badly is not holding it: {found:?}",
        );
        assert_eq!(found.mistyped.len(), 1, "{found:?}");
        let wanted = found.mistyped[0].wanted();
        for value in ["ran", "skipped", "snoozed"] {
            assert!(
                wanted.contains(value),
                "the reader is told what it may write: {wanted:?}",
            );
        }

        // The positive it rests on: a member of the set completes the type.
        assert!(
            check_in
                .matched_by(&record(&[("outcome", "snoozed")]))
                .expect("the record carries the key")
                .complete(),
        );
    }

    /// **A declaration with a set nothing can satisfy is refused, and the
    /// refusal says which mistake it was.**
    ///
    /// Three mistakes with three answers, because a caller comparing its own
    /// input against one generic complaint has to work out which of them it
    /// made. A set with no values is a key nothing can ever be written to; a
    /// value named twice is a caller error the store should not keep; a value
    /// carrying a comma cannot survive the list shape, where a comma is what
    /// separates one item from the next.
    /// **A declaration nothing could ever satisfy is refused, whichever pair of
    /// its own properties rules everything out.**
    ///
    /// One question rather than a list of mistakes: a key is narrowed by what
    /// it HOLDS and by its SET, and what it is READ as is decided by its fold.
    /// The cases below are what falls out of asking whether those leave
    /// anything — they are not the check's structure, and a fifth pair of
    /// properties would be caught by the same question.
    ///
    /// **Each refusal is paired with the declaration it differs from by one
    /// property**, because a case sending only bad declarations passes on a
    /// build that refuses every declaration.
    #[test]
    fn declaration_refusals_and_their_satisfiable_pairs() {
        let rows: [(Field, &[&str]); 11] = [
            (
                Field::one_of("outcome", Vec::<String>::new()),
                &["outcome", "no values"],
            ),
            (
                Field::one_of("outcome", ["ran", "skipped", "ran"]),
                &["outcome", "ran", "twice"],
            ),
            (
                Field::one_of("outcome", ["ran", "did not, quite"]),
                &["outcome", "comma"],
            ),
            (Field::one_of("outcome", ["ran", "skipped", "snoozed"]), &[]),
            (
                Field::one_of("flavour", Vec::<String>::new()),
                &["flavour", "no values"],
            ),
            (
                Field {
                    one_of: Some(vec!["cherry".to_string(), "plain".to_string()]),
                    ..Field::new("flavour", ValueType::Number)
                },
                &["flavour", "number"],
            ),
            (
                Field {
                    one_of: Some(vec!["4".to_string(), "cherry".to_string()]),
                    ..Field::new("flavour", ValueType::Number)
                },
                &[],
            ),
            (
                Field {
                    folds: Fold::Sum,
                    one_of: Some(vec!["1".to_string(), "2".to_string()]),
                    ..Field::new("donuts", ValueType::Number)
                },
                &["donuts", "total"],
            ),
            (Field::summing("donuts"), &[]),
            (
                Field {
                    one_of: Some(vec!["1".to_string(), "2".to_string()]),
                    ..Field::new("donuts", ValueType::Number)
                },
                &[],
            ),
            (
                Field {
                    folds: Fold::Sum,
                    ..Field::new("visits", ValueType::Date)
                },
                &["visits", "date"],
            ),
        ];
        for (field, fragments) in rows {
            let name = if field.key == "outcome" {
                "check_in"
            } else {
                "snacking"
            };
            let result = validate_type(&DeclaredType::new(name, vec![field.clone()]));
            if fragments.is_empty() {
                assert!(result.is_ok(), "{field:?}: {result:?}");
            } else {
                let said = result.expect_err("this declaration is refused").to_string();
                for fragment in fragments {
                    assert!(said.contains(fragment), "{field:?}: {fragment}: {said}");
                }
            }
        }
    }

    fn counter(key: &str) -> Field {
        Field {
            folds: Fold::Sum,
            ..Field::new(key, ValueType::Number)
        }
    }

    /// **A declaration moves a key's fold in either direction, and only then.**
    /// Newest to sum when a type first counts a key some other type, or no type,
    /// had folded by newest; sum to newest when the type that counted it drops
    /// the count or the key; nothing when the fold of every key stays what it was,
    /// which includes a counter that another type also declares.
    #[test]
    fn a_declaration_moves_a_keys_fold_in_either_direction_and_only_then() {
        let kettle_log = DeclaredType::new("kettle-log", vec![counter("visits")]);

        // ── newest to sum ───────────────────────────────────────────────────
        let up = folds_moved_by(&kettle_log, &[]);
        assert_eq!(
            up,
            vec![FoldMove {
                key: "visits".into(),
                from: Fold::Newest,
                to: Fold::Sum
            }]
        );

        // ── sum to newest: the same type redeclared without the count, and
        //    again without the key ─────────────────────────────────────────────
        let held = [kettle_log.clone()];
        let plain = DeclaredType::new("kettle-log", vec![Field::new("visits", ValueType::Number)]);
        assert_eq!(
            folds_moved_by(&plain, &held),
            vec![FoldMove {
                key: "visits".into(),
                from: Fold::Sum,
                to: Fold::Newest
            }]
        );
        let dropped = DeclaredType::new("kettle-log", vec![Field::new("steam", ValueType::Text)]);
        let moved = folds_moved_by(&dropped, &held);
        assert_eq!(moved.len(), 1, "{moved:?}");
        assert_eq!((moved[0].from, moved[0].to), (Fold::Sum, Fold::Newest));

        // ── nothing moves ───────────────────────────────────────────────────
        assert!(
            folds_moved_by(&kettle_log, &held).is_empty(),
            "the same declaration again moves nothing"
        );
        let beside = DeclaredType::new("pot-log", vec![counter("visits")]);
        assert!(
            folds_moved_by(&beside, &held).is_empty(),
            "a key another type already counts folds the same way once this one counts it too"
        );
        assert!(
            folds_moved_by(&plain, &[kettle_log.clone(), beside]).is_empty(),
            "and the count stays while another type still declares it"
        );
        let unrelated = DeclaredType::new("teapot", vec![Field::new("lid", ValueType::Text)]);
        assert!(folds_moved_by(&unrelated, &held).is_empty());
    }

    /// **A wrong-kinded handle is mistyped, and the report names the kind that
    /// was wanted.**
    ///
    /// The value type alone cannot say it: both handles are references, so a
    /// reader told only `reference` sees a key holding a handle and no mistake.
    /// Paired with the whole match it sits on, so it cannot pass by the record
    /// failing to match at all.
    #[test]
    fn a_reference_of_the_wrong_kind_is_reported_with_the_kind_it_wanted() {
        let stay = DeclaredType::new(
            "stay",
            vec![
                Field::pointing_at("venue", EntityKind::PLACE).needed(),
                Field::required("starts", ValueType::Date),
            ],
        );
        let found = stay
            .matched_by(&record(&[
                ("venue", "pet:santas-little-helper"),
                ("starts", "2026-08-10"),
            ]))
            .expect("it carries both keys");
        assert_eq!(found.lacking, Vec::<String>::new(), "{found:?}");
        assert_eq!(found.mistyped.len(), 1, "{found:?}");
        assert_eq!(found.mistyped[0].key, "venue");
        assert_eq!(
            found.mistyped[0].points_at,
            Some(Kinds::one(EntityKind::PLACE)),
            "the reader is told which kind the key wanted, which `reference` \
             alone cannot say: {found:?}",
        );
        assert_eq!(found.mistyped[0].value, "pet:santas-little-helper");
    }

    /// **The declaration is one token, and it round-trips.** A store column
    /// and a served field both carry this spelling, so a narrowing that could
    /// be written and not read back would be a declaration the store forgets.
    ///
    /// The refusals are here beside it because the token is parsed from a
    /// caller's string: a kind on something that is not a reference is a
    /// narrowing nothing would ever read, and an unknown kind is a key that
    /// would accept nothing at all.
    #[test]
    fn a_declaration_survives_the_token_it_is_written_as() {
        // **This case runs in a booted process.** It parses a handle and asserts
        // about something else, so the set is setup — and setup comes from
        // standing a store up, filled from what that store holds.
        crate::memory::kinds::load_shipped();
        // **Required is not in the token and must not be**: it is a property of
        // the key beside what the key holds, kept in its own column, so a
        // fixture claiming it here would be asserting that the token carries
        // something it does not.
        for field in [
            Field::new("starts", ValueType::Date),
            Field::new("venue", ValueType::Reference),
            Field::pointing_at("venue", EntityKind::PLACE),
            Field::listing("came_with", ValueType::Reference),
            Field {
                points_at: Some(Kinds::one(EntityKind::PLACE)),
                ..Field::listing("venues", ValueType::Reference)
            },
            Field::new("away", ValueType::DateRange),
        ] {
            assert_eq!(
                Field::of_token(&field.key, &field.holds_token()).as_ref(),
                Some(&field),
                "{field:?} did not survive '{}'",
                field.holds_token(),
            );
        }
        assert_eq!(
            Field::pointing_at("venue", EntityKind::PLACE)
                .needed()
                .holds_token(),
            "reference:place",
            "the spelling itself, since it is what a caller writes and a column keeps",
        );
        assert_eq!(Field::of_token("venue", "reference:sofa"), None);
        assert_eq!(Field::of_token("starts", "date:place"), None);
    }

    /// **A key belongs to the type that names it, and to nothing else.** Two
    /// types using one key name each mean their own thing by it, which is what
    /// keeps keys out of any global register.
    #[test]
    fn two_types_may_name_one_key_and_mean_their_own_thing() {
        let seats_as_text =
            DeclaredType::new("seating", vec![Field::required("seats", ValueType::Text)]);
        let loose = record(&[("seats", "a few")]);
        assert!(
            seats_as_text
                .matched_by(&loose)
                .expect("it carries the key")
                .mistyped
                .is_empty(),
            "the type that declared it text is satisfied",
        );
        assert_eq!(
            booking()
                .matched_by(&loose)
                .expect("it carries the key")
                .mistyped
                .len(),
            1,
            "and the type that declared it a number says so, about the same record",
        );
    }

    /// **A summing key that points at a kind is refused because a reference is
    /// no number**, and the refusal names the key and the value type as the
    /// caller spelled it.
    ///
    /// **This is not a rule about the combination, and the name says so.** The
    /// two halves of a declaration were built apart — one says which kind a
    /// reference points at, the other says how the key's writes fold — and a
    /// caller can name both on one key. Nothing weighs the pair. What refuses
    /// it is the counter's own rule: a total of anything but a number is not a
    /// total, and a narrowing is only ever set on a reference. Take that one
    /// rule out and this declaration is accepted, which is what the sabotage
    /// behind this case showed.
    ///
    /// The narrowing is what the refusal has to carry: `reference` alone would
    /// leave a caller who wrote `reference:place` looking for a word they did
    /// not send.
    ///
    /// Both halves are declared apart in the same case, because a refusal for
    /// every declaration would pass this on a build that refuses everything.
    #[test]
    fn a_summing_key_that_points_at_a_kind_is_refused_because_a_reference_is_no_number() {
        let refused = validate_type(&DeclaredType::new(
            "snacking",
            vec![Field {
                folds: Fold::Sum,
                ..Field::pointing_at("donuts", EntityKind::PLACE).needed()
            }],
        ))
        .expect_err("a total of handles is not a total");
        let said = refused.to_string();
        assert!(said.contains("donuts"), "the key a caller must fix: {said}");
        assert!(
            said.contains("reference:place"),
            "…and the half that is wrong, spelled as the caller sent it: {said}",
        );

        // The two halves apart, each of which this refusal must not reach.
        validate_type(&DeclaredType::new(
            "stay",
            vec![Field::pointing_at("venue", EntityKind::PLACE).needed()],
        ))
        .expect("a narrowed reference that folds newest is an ordinary key");
        validate_type(&DeclaredType::new(
            "snacking",
            vec![Field::summing("donuts").needed()],
        ))
        .expect("and a counter holding a number is what a counter is");
    }

    /// **A declared key is bounded by the same number a written key is.**
    ///
    /// A type names keys and a record carries them, and they are one
    /// namespace: a type allowed to name a key longer than a record may carry
    /// declares a floor no record can ever meet, and the thing that would
    /// refuse the record is a store error rather than this rule.
    ///
    /// The bound was 190 against a column of 191, which is the store deciding
    /// with one character to spare. [`MAX_KEY_CHARS`] is where the decision
    /// lives now.
    ///
    /// Both ends again, because a limit that refused every key would pass on
    /// the long one alone.
    #[test]
    fn a_declared_key_is_bounded_where_a_written_key_is() {
        let refused = validate_type(&DeclaredType::new(
            "snacking",
            vec![Field::required(
                &"k".repeat(MAX_KEY_CHARS + 1),
                ValueType::Text,
            )],
        ))
        .expect_err("a declared key past the limit names a key no record may carry");
        let said = refused.to_string();
        assert!(
            said.contains(&MAX_KEY_CHARS.to_string()),
            "the refusal must carry the limit a caller has to write under: {said}"
        );

        validate_type(&DeclaredType::new(
            "snacking",
            vec![Field::required(&"k".repeat(MAX_KEY_CHARS), ValueType::Text)],
        ))
        .expect("a key at the limit is one a record may carry, so a type may name it");
    }

    /// 🚨 **A refusal names the way forward.** `label` backs a type name, a
    /// key and a set value — one shared shape, so one case here covers every
    /// caller of it. Named on a TYPE NAME, which answers to no other bound:
    /// [`MAX_KEY_CHARS`] narrows a key specifically, so a name past 190 is
    /// the read of `label`'s own limit and nothing else.
    #[test]
    fn a_type_name_past_the_limit_is_told_the_limit() {
        assert!(
            validate_type(&DeclaredType::new(
                &"n".repeat(190),
                vec![Field::required("key", ValueType::Text)],
            ))
            .is_ok()
        );
        let refused = validate_type(&DeclaredType::new(
            &"n".repeat(191),
            vec![Field::required("key", ValueType::Text)],
        ))
        .expect_err("a type name past the limit is refused");
        let said = refused.to_string();
        assert!(
            said.contains("190"),
            "the refusal must name the limit a caller has to write under: {said}"
        );
    }

    /// **A caller's type cannot give a describing key a fold of its own, and
    /// the shipped type still declares each as describing.** The negative is each
    /// of the six keys under a counter and under the newest-wins fold; the
    /// positives it depends on are the shipped `record-labels` shape and an
    /// ordinary key under a counter.
    #[test]
    fn a_describing_key_keeps_its_fold_against_a_callers_declaration() {
        for key in DESCRIBING_KEYS {
            for field in [Field::summing(key), Field::new(key, ValueType::Text)] {
                let refused = validate_type(&DeclaredType::new("pantry", vec![field]))
                    .expect_err("a caller's fold over a describing key is refused");
                assert!(
                    matches!(&refused, MemoryError::InvalidType(said)
                        if DESCRIBING_KEYS.iter().all(|named| said.contains(named))),
                    "{key}: the refusal is an invalid type that names all six keys: {refused}"
                );
            }
            let shipped = DeclaredType::shipped("record-labels", vec![Field::describing(key)]);
            assert!(
                validate_type(&shipped).is_ok(),
                "{key}: the same key at its describing fold stands"
            );
        }
        let shipped = DeclaredType::shipped(
            "record-labels",
            DESCRIBING_KEYS.into_iter().map(Field::describing).collect(),
        );
        assert!(validate_type(&shipped).is_ok(), "the shipped shape stands");
        let ordinary = DeclaredType::new("pantry", vec![Field::summing("donuts")]);
        assert!(
            validate_type(&ordinary).is_ok(),
            "an ordinary counter stands"
        );
        // A type an older build kept with a describing key stands once it is declared
        // again without the key, and a counter on another key lands beside it.
        let redeclared = DeclaredType::new(
            "legacy-pantry",
            vec![Field::new("donuts", ValueType::Number)],
        );
        assert!(
            validate_type(&redeclared).is_ok(),
            "a stored type redeclared without the key lands"
        );
    }

    /// **The refusal of a redeclared shipped kind names a way the surface has.**
    /// No served verb declares a kind, so the way a caller describes its own
    /// things is `declare_type` under a name of its own; the refusal says so, and
    /// does not name a route to declaring a kind. The paired positive is the same
    /// call naming keys, which is let through.
    #[test]
    fn the_refusal_of_a_shipped_kind_names_declare_type_and_no_kind_declaration() {
        let refused =
            guard_kind_replacement("work", Origin::Declared, Some(Origin::Shipped), false)
                .expect_err("a caller cannot redeclare a shipped kind");
        let said = refused.to_string();
        assert!(said.contains("`declare_type`"), "{said}");
        assert!(!said.contains("declare a kind"), "{said}");
        assert!(!said.contains("keys to add"), "{said}");
        assert!(
            guard_kind_replacement("work", Origin::Declared, Some(Origin::Shipped), true).is_ok(),
            "naming the keys to add is let through"
        );
    }
}

#[cfg(test)]
mod table_tests;
