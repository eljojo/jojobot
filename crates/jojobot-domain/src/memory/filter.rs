//! **A filter tree, and an ordering.**
//!
//! A question about what things hold is a tree: leaves test one key, and `All`,
//! `Any` and `Not` combine them. The leaves are the questions a key can be asked:
//! is it there, is it that value, is it not that value, is it one of these, does a
//! list value hold this item, and does it stand in one of the four orderings.
//!
//! **One scope for the whole tree, never one per leaf.** The tree is evaluated
//! against a bag of fields and does not know which bag. Handed what a thing
//! HOLDS (its folded fields) it answers a question about the thing; handed one
//! record's fields it answers a question about that record. A list of key filters that mixes the two
//! scopes, as recall's always could, compiles to two trees: the thing's leaves,
//! and one group of record leaves that one record has to answer. A mixed list
//! then means exactly what it meant.
//!
//! **Licensing.** Declarations license every operator except equality, any-of
//! and exists. `contains` needs a key declared a LIST. An ordering needs a key
//! declared a date or a number. A leaf asking for one of these on a key no
//! declaration licenses is an error that names the declaration which would
//! license it ([`Filter::validate`]), and the evaluator never answers such a leaf
//! with equality: an ordering that quietly became equality would read as an
//! ordering. **When a selection names a kind, that kind's declaration governs.**
//! Without one, a declaration by any type licenses.
//!
//! **Negation.** `!=` asks that the key is held, as a key filter always has. [`Filter::Not`] is the complement over the selected population, so
//! it includes the things that lack the key: `Not(status = done)` keeps a thing
//! with no status, and `status != done` does not.
//!
//! **Not a string parser and not a store push-down.** The tree is built in code.
//! Reading a tree out of an argument, and answering a tree from an index, are
//! other work.

pub mod expression;

use std::borrow::Cow;
use std::collections::BTreeMap;

use super::MemoryError;
use super::types::{DeclaredType, ValueType, list_holds};

#[cfg(any(test, feature = "testing"))]
mod testing;

/// **One filter, or a combination of filters.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filter {
    /// Every one holds. **An empty list holds**: asking nothing is not the same
    /// as asking for a key nobody wrote.
    All(Vec<Filter>),
    /// At least one holds. **An empty list does not hold**: there is nothing for
    /// it to be satisfied by.
    Any(Vec<Filter>),
    /// The inner filter does not hold, over everything the filter is asked of,
    /// including what lacks the key.
    Not(Box<Filter>),
    /// A test of one key.
    Leaf(Leaf),
}

/// **A test of one key's value.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    /// The key, exactly as it is spelled. **`None` asks about the VALUE under
    /// any key at all**: the test holds when some value in the bag passes it.
    pub key: Option<String>,
    /// What is asked of the value.
    pub test: Test,
}

/// **Which of the four orderings.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Smaller than.
    Less,
    /// Smaller than or equal to.
    LessOrEqual,
    /// Larger than.
    Greater,
    /// Larger than or equal to.
    GreaterOrEqual,
}

/// **What a leaf asks of a value.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Test {
    /// The key is carried at all.
    Exists,
    /// The value is that value, whole and trimmed.
    Equals(String),
    /// The key is held and its value is not that value.
    NotEquals(String),
    /// The value is one of these values, each whole and trimmed.
    In(Vec<String>),
    /// The value is a list and holds this item. **Whole items only**: `skills` is
    /// not in `essay.rs, skills.rs`. How the list is read apart is behind
    /// [`list_holds`], and the tree does not know it.
    Contains(String),
    /// The value stands in this order to the one given, a date or a number.
    Order(Op, Orderable),
}

impl Op {
    /// The word this ordering is spoken as in a refusal. The four an existing
    /// recall can ask keep the words recall already uses.
    fn token(self, holds: ValueType) -> &'static str {
        match (self, holds) {
            (Op::Less, ValueType::Date) => "before",
            (Op::Greater, ValueType::Date) => "after",
            (Op::Less, _) => "less",
            (Op::Greater, _) => "greater",
            (Op::LessOrEqual, _) => "at most",
            (Op::GreaterOrEqual, _) => "at least",
        }
    }

    /// The symbol an expression writes this ordering as.
    fn symbol(self) -> &'static str {
        match self {
            Op::Less => "<",
            Op::LessOrEqual => "<=",
            Op::Greater => ">",
            Op::GreaterOrEqual => ">=",
        }
    }

    /// **The ordering as a refusal names it**: the word a key filter uses and the
    /// symbol an expression uses, so a caller who wrote either recognises it.
    fn said(self, holds: ValueType) -> String {
        format!("'{}' ({})", self.token(holds), self.symbol())
    }

    /// Whether a value that stands in `order` to the one asked about passes.
    fn passes(self, order: std::cmp::Ordering) -> bool {
        match self {
            Op::Less => order.is_lt(),
            Op::LessOrEqual => order.is_le(),
            Op::Greater => order.is_gt(),
            Op::GreaterOrEqual => order.is_ge(),
        }
    }
}

impl Filter {
    /// A leaf asking that the key is carried.
    pub fn exists(key: &str) -> Filter {
        Filter::leaf(Some(key), Test::Exists)
    }

    /// A leaf from its parts.
    pub fn leaf(key: Option<&str>, test: Test) -> Filter {
        Filter::Leaf(Leaf {
            key: key.map(|key| key.trim().to_string()),
            test,
        })
    }

    /// The complement of a filter.
    pub fn negated(inner: Filter) -> Filter {
        Filter::Not(Box::new(inner))
    }

    /// **Does this bag of fields satisfy the filter.** It is handed the thing's
    /// folded fields or one record's, and does not know which.
    pub fn holds(&self, fields: &BTreeMap<String, String>) -> bool {
        self.asked_of(
            &|key| fields.get(key).map(|held| Cow::Borrowed(held.as_str())),
            &|test| fields.values().any(|held| test.passes(held)),
        )
    }

    /// **The same question of a thing whose values are read key by key**, so a pass over
    /// every thing builds no bag. `anywhere` is whether some value it holds passes a test,
    /// whatever key it sits under.
    pub fn asked_of<'a>(
        &self,
        held: &dyn Fn(&str) -> Option<Cow<'a, str>>,
        anywhere: &dyn Fn(&Test) -> bool,
    ) -> bool {
        match self {
            Filter::All(all) => all.iter().all(|one| one.asked_of(held, anywhere)),
            Filter::Any(any) => any.iter().any(|one| one.asked_of(held, anywhere)),
            Filter::Not(inner) => !inner.asked_of(held, anywhere),
            Filter::Leaf(Leaf { key, test }) => match key {
                Some(key) => held(key).is_some_and(|value| test.passes(&value)),
                // The bag is the thing's folded fields or one record's and never its prose, so
                // this answers *held as a value* rather than *written down somewhere*.
                None => anywhere(test),
            },
        }
    }

    /// **The keys the leaves name**, in the order they are met. A leaf that
    /// asks about the value under any key names none.
    pub fn keys(&self) -> Vec<&str> {
        match self {
            Filter::All(children) | Filter::Any(children) => {
                children.iter().flat_map(Filter::keys).collect()
            }
            Filter::Not(inner) => inner.keys(),
            Filter::Leaf(leaf) => leaf.key.as_deref().into_iter().collect(),
        }
    }

    /// **Refuse a filter that cannot be answered as asked, before any read.**
    ///
    /// `kind` is the kind the selection names, when it names one: that kind's
    /// declaration alone governs. With none, a declaration by any type licenses.
    /// A key nobody declared keeps equality, any-of and exists and nothing else,
    /// which is why this refuses rather than answers.
    pub fn validate(
        &self,
        kinds: &super::kinds::KindSet,
        declared: &[DeclaredType],
        kind: Option<&str>,
    ) -> Result<(), MemoryError> {
        match self {
            Filter::All(children) | Filter::Any(children) => children
                .iter()
                .try_for_each(|filter| filter.validate(kinds, declared, kind)),
            Filter::Not(inner) => inner.validate(kinds, declared, kind),
            Filter::Leaf(leaf) => leaf.validate(kinds, declared, kind),
        }
    }
}

impl Test {
    /// **The test a key filter asks**, from the word it compares by and the value it names:
    /// no word is equality, and equality with no value asks that the key is there.
    pub fn named(word: Option<&str>, wanted: Option<&str>) -> Result<Test, MemoryError> {
        let refused = |words: String| Err(MemoryError::InvalidQuery(words));
        let wanted = wanted.map(str::trim);
        let word = word.map_or("", str::trim);
        let (op, holds) = match word {
            "" | "equals" => {
                return Ok(wanted.map_or(Test::Exists, |wanted| Test::Equals(wanted.into())));
            }
            "before" => (Op::Less, ValueType::Date),
            "after" => (Op::Greater, ValueType::Date),
            "less" => (Op::Less, ValueType::Number),
            "greater" => (Op::Greater, ValueType::Number),
            _ => {
                return refused(format!(
                    "compare must be equals, before, after, less or greater, got '{word}'"
                ));
            }
        };
        let Some(wanted) = wanted else {
            return refused(format!(
                "'{word}' compares against a value and none was given"
            ));
        };
        match Orderable::read(holds, wanted) {
            Some(wanted) => Ok(Test::Order(op, wanted)),
            None => refused(format!(
                "{} asks about {}s and '{wanted}' is not one",
                op.said(holds),
                holds.as_token(),
            )),
        }
    }

    /// Whether one HELD value passes the test. A held value that is no date or number stands in
    /// no order to one. It is not an error: the record is messy.
    pub fn passes(&self, held: &str) -> bool {
        let equal = |one: &str| held.trim() == one.trim();
        match self {
            Test::Exists => true,
            Test::Equals(wanted) => equal(wanted),
            Test::NotEquals(wanted) => !equal(wanted),
            Test::In(wanted) => wanted.iter().any(|one| equal(one)),
            Test::Contains(item) => list_holds(held, item),
            Test::Order(op, wanted) => Orderable::read(wanted.holds(), held)
                .is_some_and(|held| op.passes(held.cmp(wanted))),
        }
    }
}

/// **A value read as what an ordering needs**: a date or a number, and for the order things
/// come back in, words too.
///
/// The one place a held value becomes something to compare, so a comparison and an order
/// cannot come to disagree about which values count (rule 435).
///
/// **It is totally ordered.** A number that is not a number never reads, so two
/// numbers always compare, and `-0` reads as `0` so that they tie, as they do
/// when compared as floats.
#[derive(Debug, Clone, PartialEq)]
pub enum Orderable {
    /// A civil date.
    Date(jiff::civil::Date),
    /// A number, never NaN.
    Number(f64),
    Text(String),
}

impl Orderable {
    /// **The value as `holds` reads it**, or `None` when it is no value of that type.
    pub fn read(holds: ValueType, text: &str) -> Option<Orderable> {
        let text = text.trim();
        match holds {
            ValueType::Date => text.parse().ok().map(Orderable::Date),
            ValueType::Number => text
                .parse::<f64>()
                .ok()
                .filter(|number| !number.is_nan())
                .map(|number| Orderable::Number(if number == 0.0 { 0.0 } else { number })),
            ValueType::Text => Some(Orderable::Text(text.to_string())),
            _ => None,
        }
    }

    /// **The value as an ordering of things places it.** A number with no end
    /// has no place in the order, although a comparison against a bound reads
    /// it: the things holding one sort with those holding nothing.
    pub fn read_to_order(holds: ValueType, text: &str) -> Option<Orderable> {
        Orderable::read(holds, text)
            .filter(|read| !matches!(read, Orderable::Number(number) if !number.is_finite()))
    }

    fn holds(&self) -> ValueType {
        match self {
            Orderable::Date(_) => ValueType::Date,
            Orderable::Number(_) => ValueType::Number,
            Orderable::Text(_) => ValueType::Text,
        }
    }
}

impl Eq for Orderable {}

impl PartialOrd for Orderable {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Orderable {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Orderable::Date(a), Orderable::Date(b)) => a.cmp(b),
            (Orderable::Number(a), Orderable::Number(b)) => a.total_cmp(b),
            (Orderable::Text(a), Orderable::Text(b)) => a.cmp(b),
            // One key is read one way, so a pair never mixes; this only keeps
            // the order total.
            _ => self.holds().as_token().cmp(other.holds().as_token()),
        }
    }
}

/// **Whether a declaration licenses `key` to hold what a leaf needs.**
///
/// With no `kind`, any declaration does. With one, the key is asked of that
/// kind: **a declaration named like a kind belongs to that kind**, so one kind's
/// `due` never licenses another's. If the kind declares the key, its word is the
/// answer, even against a type that says otherwise. If it does not, a type under
/// any name that is no kind is vocabulary and licenses any object carrying the
/// key.
pub fn declares(
    kinds: &super::kinds::KindSet,
    declared: &[DeclaredType],
    kind: Option<&str>,
    key: &str,
    accepts: impl Fn(&super::types::Field) -> bool,
) -> bool {
    let Some(kind) = kind else {
        return declared.iter().any(|d| d.field(key).is_some_and(&accepts));
    };
    if let Some(field) = declared
        .iter()
        .find(|d| d.name == kind)
        .and_then(|d| d.field(key))
    {
        return accepts(field);
    }
    declared
        .iter()
        .filter(|d| kinds.standing(&d.name).is_err())
        .any(|d| d.field(key).is_some_and(&accepts))
}

impl Leaf {
    fn validate(
        &self,
        kinds: &super::kinds::KindSet,
        declared: &[DeclaredType],
        kind: Option<&str>,
    ) -> Result<(), MemoryError> {
        let refused = |words: String| Err(MemoryError::InvalidQuery(words));
        let key = match self.key.as_deref() {
            Some(key) if key.trim().is_empty() => {
                return refused("a key filter names no key".into());
            }
            Some(key) => key,
            None => {
                let Test::Order(op, wanted) = &self.test else {
                    return Ok(());
                };
                return refused(format!(
                    "{} needs a key: an ordering is licensed by what that key was declared \
                     to hold, and a filter naming no key has no declaration to read. Name the \
                     key",
                    op.said(wanted.holds()),
                ));
            }
        };
        let (asks, needs, licensed) = match &self.test {
            Test::Contains(_) => (
                "'contains'".to_string(),
                ("list", "list:text"),
                declares(kinds, declared, kind, key, |field| field.list),
            ),
            Test::Order(op, wanted) => {
                let holds = wanted.holds();
                (
                    op.said(holds),
                    (holds.as_token(), holds.as_token()),
                    declares(kinds, declared, kind, key, |field| field.holds == holds),
                )
            }
            _ => return Ok(()),
        };
        if licensed {
            return Ok(());
        }
        refused(format!(
            "{asks} needs a type declaring '{key}' to hold a {}. {}",
            needs.0,
            declare_it(kinds, declared, kind, key, needs.1),
        ))
    }
}

/// **The call that licenses a comparison**, with a caller-owned type name that
/// no kind or existing declaration holds, and what the key holds.
/// A kind-owned field instead requires a comparison its declaration supports.
fn declare_it(
    kinds: &super::kinds::KindSet,
    declared: &[DeclaredType],
    kind: Option<&str>,
    key: &str,
    holds: &str,
) -> String {
    if let Some((kind, field)) = kind.and_then(|kind| {
        declared
            .iter()
            .find(|d| d.name == kind)
            .and_then(|d| d.field(key))
            .map(|field| (kind, field))
    }) {
        return format!(
            "Kind \"{kind}\" owns field key \"{key}\" holding \"{}\". \
             Use a comparison supported by that field; a vocabulary type cannot override it",
            field.holds_token(),
        );
    }
    let stem = format!("{}-fields", kind.unwrap_or("query"));
    let mut name = stem.clone();
    let mut suffix = 2;
    while kinds.standing(&name).is_ok() || declared.iter().any(|d| d.name == name) {
        name = format!("{stem}-{suffix}");
        suffix += 1;
    }
    format!(
        "Declare it with declare_type: name \"{name}\" with a field key \"{key}\" \
         holding \"{holds}\""
    )
}

/// **An ordering: a key and a direction.**
///
/// A key declared to hold a date or a number orders as one, so `2` comes before
/// `10`. **Any other key orders as text**, so `10` comes before `2`. Things that
/// do not hold the key come last in either direction, and so do things whose
/// value is not what the key was declared to hold: neither has a place in the
/// order. **Ties keep the order the items came in**, which is the order recall
/// uses today.
///
/// **It is applied to the whole selected population before any cut**, so a page
/// of an answer is a page of the order and never an order of a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    /// The key the things are ordered by.
    pub key: String,
    /// Largest first, where it is otherwise smallest first.
    pub descending: bool,
}

/// **What an ordering did, for the answer to say.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ordered {
    /// **The ordering read the key as text although a held value would have
    /// parsed as a number or a date.** The key was not declared one or the other,
    /// so `10` sorts before `2`, and the answer owes the caller one line saying
    /// so. False when the key was declared text (the author said text), and
    /// false when no held value looks like a number or a date, so a key holding
    /// only words is ordered as text with no note.
    pub read_as_text_though_it_looks_otherwise: bool,
}

impl Order {
    /// **An ordering from the words a caller sends**: a key, and `ascending` or
    /// `descending` (`asc` and `desc` too). No direction is ascending.
    pub fn asked(key: &str, direction: Option<&str>) -> Result<Order, MemoryError> {
        let key = key.trim().to_string();
        if key.is_empty() {
            return Err(MemoryError::InvalidQuery(
                "an order names no key. Name the key the things are ordered by".into(),
            ));
        }
        let descending = match direction.map_or("", str::trim) {
            "" | "ascending" | "asc" => false,
            "descending" | "desc" => true,
            other => {
                return Err(MemoryError::InvalidQuery(format!(
                    "an order runs ascending or descending, and '{other}' is neither. Leave the \
                     direction out for ascending"
                )));
            }
        };
        Ok(Order { key, descending })
    }

    /// **An ordering written as one line**, `due` or `due descending`, the way a
    /// view holds it: the key, and a direction word when the last word is one.
    pub fn in_words(words: &str) -> Result<Order, MemoryError> {
        match words.trim().rsplit_once(char::is_whitespace) {
            Some((key, direction @ ("asc" | "ascending" | "desc" | "descending"))) => {
                Order::asked(key, Some(direction))
            }
            _ => Order::asked(words, None),
        }
    }

    /// **Put the items in order**, each beside the value it holds under the key. `kind` is the
    /// kind the selection names, as for [`Filter::validate`].
    ///
    /// The declarations say whether the key is read as a date, a number or, for a key they call
    /// neither, text. A key two types declare as a date and as a number is text: no one reading
    /// is the declared one.
    pub fn sort<T>(
        &self,
        items: &mut [(Option<String>, T)],
        kinds: &super::kinds::KindSet,
        declared: &[DeclaredType],
        kind: Option<&str>,
    ) -> Ordered {
        use ValueType::{Date, Number, Text};
        let says = |holds| {
            declares(kinds, declared, kind, &self.key, |field| {
                field.holds == holds
            })
        };
        let read_as = match (says(Date), says(Number)) {
            (true, false) => Date,
            (false, true) => Number,
            _ => Text,
        };
        let read = |held: &Option<String>, holds| {
            let held = held.as_deref()?;
            Orderable::read_to_order(holds, held)
        };
        let looks_otherwise = read_as == Text
            && !says(Text)
            && (items.iter())
                .any(|(held, _)| read(held, Number).is_some() || read(held, Date).is_some());
        #[cfg(test)]
        crate::log::claims::State::note_recall_sort(items.len());
        // Both are stable, so ties keep the order the items came in, and what holds no value
        // comes last in either direction.
        if self.descending {
            items.sort_by_cached_key(|(held, _)| {
                let value = read(held, read_as);
                (value.is_none(), std::cmp::Reverse(value))
            });
        } else {
            items.sort_by_cached_key(|(held, _)| {
                let value = read(held, read_as);
                (value.is_none(), value)
            });
        }
        Ordered {
            read_as_text_though_it_looks_otherwise: looks_otherwise,
        }
    }
}

#[cfg(test)]
mod tests;
