//! **The expression a caller writes to say which things it wants.**
//!
//! One short line over keys, the way a filter on a task board reads:
//! `status != done && owner = bot:gamma`, `due <= today+7d`,
//! `tags contains kitchen`. It reads into the [`Filter`] tree and means exactly
//! what the tree means; this module adds a spelling and no meaning.
//!
//! **Words.** `=`, `!=`, `<`, `<=`, `>`, `>=`, `in (a, b)`, `contains`, a bare
//! key (it is carried), `&&`, `||`, `!` and parentheses. `!` binds tightest,
//! then `&&`, then `||`. There are no wildcards.
//!
//! **An ordering reads dates and numbers.** The operand says which: a date
//! spelled `2026-10-09` or relative to the asker's day, or a number. Whether
//! the key was declared to hold that is the tree's question
//! ([`Filter::validate`]), not this reader's.
//!
//! **A relative date is `today`, `today+3d` or `today-2w`**, whole days and
//! weeks, resolved here against the day it is handed: the text is kept as the
//! caller wrote it and only a read gives it a date. A quoted word is never
//! relative.
//!
//! **A mistake says where it is.** A refusal names the token, its position and
//! the words accepted there.
//!
//! **A view's line may name its inputs as `$name`.** One reader reads such a line, whether it is
//! being checked before any call or asked with the values a call bound ([`Values`]).

use std::collections::BTreeMap;

use jiff::civil::Date;

use super::{Filter, Op, Orderable, Test};
use crate::memory::MemoryError;
use crate::memory::types::ValueType;
use crate::memory::view_inputs::{Bound, input_named};

#[cfg(any(test, feature = "testing"))]
pub mod testing;

/// **How many characters an expression may have.** A real filter is a line;
/// this is far above one. Past it the text is refused before it is read, naming
/// the first character over.
pub const MAX_LENGTH: usize = 4096;

/// **How deep an expression may nest**, counting each `(` and each `!` that
/// stands before a term. A real filter nests a few levels. The tree, its clone,
/// its drop and its evaluation all recurse over this depth, so it is bounded
/// where the tree is made.
pub const MAX_DEPTH: usize = 32;

const NO_INPUTS: &Bound = &BTreeMap::new();

/// Read an expression into a filter tree. `today` is the asker's day, which a
/// relative date is resolved against.
pub fn parse(text: &str, today: Date) -> Result<Filter, MemoryError> {
    let read = read(text, &Values::on(today))?;
    Ok(read.filter.expect("a line with no inputs drops no term"))
}

/// **What the words of a line stand for** when it is read.
pub struct Values<'a> {
    pub today: Date,
    /// **What a call bound a view's inputs to.** A `$name` declared here reads as its value, and a
    /// term that uses an input the call left out is dropped, with the `&&`, `||`, `!` and
    /// parentheses around it closed up. A `$word` nothing declares is a word like any other.
    ///
    /// `None` reads a saved line before any call: every `$name` stands for a value, and which
    /// value, and whether it is the right type for the key, is a call's question.
    pub inputs: Option<&'a Bound>,
    /// The handle a value names another way, as the address of a numbered member does.
    pub handle: &'a dyn Fn(&str) -> Option<String>,
}

impl Values<'_> {
    pub fn on(today: Date) -> Values<'static> {
        Values {
            today,
            inputs: Some(NO_INPUTS),
            handle: &as_written,
        }
    }
}

fn as_written(_: &str) -> Option<String> {
    None
}

/// A line as it was read.
#[derive(Debug)]
pub struct Line {
    /// Nothing when every term was dropped, so there is nothing left to ask.
    pub filter: Option<Filter>,
    /// What the line compares against with `=`, `!=`, `in` and `contains`, where it sits.
    pub values: Vec<ValueWord>,
    /// The inputs the line names, and whether each stands where a key goes: an input stands for a
    /// value, so a name there is never filled.
    pub inputs: Vec<(String, bool)>,
}

/// **A saved line, checked as it will read once a call has bound its inputs.**
pub fn saved(text: &str) -> Result<Line, MemoryError> {
    let values = Values::on(Date::constant(2000, 1, 1));
    read(
        text,
        &Values {
            inputs: None,
            ..values
        },
    )
}

pub fn read(text: &str, values: &Values<'_>) -> Result<Line, MemoryError> {
    // **Checked before anything is read**, so text a caller makes huge costs
    // one count and no tokens.
    if text.chars().count() > MAX_LENGTH {
        return Err(unread(format!(
            "it is longer than {MAX_LENGTH} characters, and the first character over the limit is \
             at position {}. Write a shorter line",
            MAX_LENGTH + 1
        )));
    }
    let chars: Vec<char> = text.chars().collect();
    let tokens = lex(&chars)?;
    if tokens.is_empty() {
        return Err(MemoryError::InvalidQuery(
            "the expression is empty. Write what the things must hold, for example \
             `status != done`"
                .into(),
        ));
    }
    let mut reader = Reader {
        chars: &chars,
        tokens: &tokens,
        at: 0,
        depth: 0,
        with: values,
        line: Line {
            filter: None,
            values: Vec::new(),
            inputs: Vec::new(),
        },
    };
    reader.line.filter = reader.or()?;
    match tokens.get(reader.at) {
        None => Ok(reader.line),
        Some(token) => Err(reader.unexpected(token, "&&, ||, ')' or the end")),
    }
}

/// **A day as a caller spells it, resolved**: a date written out, or `today` with
/// days or weeks added, against the day it is handed. The one place a day a call
/// sends is read, so it means what the same word means in an expression.
pub fn day_named(word: &str, today: Date) -> Result<Date, MemoryError> {
    with_days_added(word.trim(), today, 1)?
        .parse()
        .map_err(|_| {
            MemoryError::InvalidQuery(format!(
                "'{word}' is not a date. Accepted: a date such as 2026-10-09, or today with days or \
                 weeks added: today, today+3d, today-2w"
            ))
        })
}

/// A word, with a relative date turned into the day it names.
fn with_days_added(word: &str, today: Date, position: usize) -> Result<String, MemoryError> {
    let rest = match word.strip_prefix("today") {
        Some("") => return Ok(today.to_string()),
        Some(rest) if rest.starts_with(['+', '-']) => rest,
        // A word that only starts like it, such as `todays`.
        _ => return Ok(word.to_string()),
    };
    // **Fallible at each step**: the count may not be one, the span holds a bounded number of
    // days, and a date a span reaches may be past the calendar. Each is no relative date, never a
    // panic.
    let count = |unit| rest.strip_suffix(unit)?[1..].parse::<u32>().ok();
    let days = count('d').map(i64::from);
    let days = days.or_else(|| count('w').map(|weeks| i64::from(weeks) * 7));
    let moved = days.and_then(|days| {
        let sign = if rest.starts_with('-') { -1 } else { 1 };
        let span = jiff::Span::new().try_days(sign * days).ok()?;
        today.checked_add(span).ok()
    });
    moved.map(|day| day.to_string()).ok_or_else(|| {
        unread(format!(
            "'{word}' at position {position} is not a relative date. Accepted: today, today+3d, \
             today-2w (whole days 'd' and weeks 'w')"
        ))
    })
}

fn unread(why: String) -> MemoryError {
    MemoryError::InvalidQuery(format!("the expression does not parse: {why}"))
}

/// One token and the character it starts at, counted from 1.
#[derive(Debug, Clone, PartialEq)]
struct Token {
    kind: Kind,
    position: usize,
    /// One past the last character, counted from 1 like `position`.
    end: usize,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Sign(&'static str),
    /// A word, as written.
    Word(String),
    /// A word in double quotes, without them.
    Quoted(String),
}

/// The longer of two that start alike comes first.
const SIGNS: [&str; 12] = [
    "&&", "||", "!=", "<=", ">=", "!", "<", ">", "=", "(", ")", ",",
];

/// Whether a character ends a word.
fn ends_a_word(c: char) -> bool {
    c.is_whitespace() || "()!=<>&|\",".contains(c)
}

fn lex(chars: &[char]) -> Result<Vec<Token>, MemoryError> {
    let mut tokens = Vec::new();
    let mut at = 0;
    while let Some(first) = chars.get(at).copied() {
        if first.is_whitespace() {
            at += 1;
            continue;
        }
        let (rest, position) = (&chars[at..], at + 1);
        let starts_with = |sign: &str| sign.chars().eq(rest.iter().copied().take(sign.len()));
        let (kind, width) = match (SIGNS.into_iter().find(|sign| starts_with(sign)), first) {
            (Some(sign), _) => (Kind::Sign(sign), sign.len()),
            (None, '&' | '|') => {
                let means = if first == '&' { "and" } else { "or" };
                return Err(unread(format!(
                    "'{first}' at position {position} is not a word. Accepted: '{first}{first}' \
                     for {means}"
                )));
            }
            (None, '"') => {
                let Some(close) = rest[1..].iter().position(|c| *c == '"') else {
                    return Err(unread(format!(
                        "the quote at position {position} is never closed. A quoted value ends \
                         with a second '\"'"
                    )));
                };
                (Kind::Quoted(rest[1..=close].iter().collect()), close + 2)
            }
            (None, _) => {
                let width = rest.iter().position(|c| ends_a_word(*c));
                let width = width.unwrap_or(rest.len());
                (Kind::Word(rest[..width].iter().collect()), width)
            }
        };
        at += width;
        tokens.push(Token {
            kind,
            position,
            end: at + 1,
        });
    }
    Ok(tokens)
}

/// **A value an expression compares a key against, and where it sits.** What a
/// saved expression binds a handle in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueWord {
    /// The first character of the value, counted from 0. A quoted value starts
    /// after its quote.
    pub start: usize,
    /// One past the last character.
    pub end: usize,
    /// The value as written.
    pub text: String,
}

/// A part of the line, or nothing when every term in it was dropped.
type Part<T> = Result<Option<T>, MemoryError>;

struct Reader<'a> {
    chars: &'a [char],
    tokens: &'a [Token],
    at: usize,
    /// How many `(` and `!` the term being read stands inside. See [`MAX_DEPTH`].
    depth: usize,
    with: &'a Values<'a>,
    line: Line,
}

impl<'a> Reader<'a> {
    /// The next token, or the refusal of a line that ends where `accepted` was due.
    fn take(&mut self, accepted: &str) -> Result<&'a Token, MemoryError> {
        let token = self.tokens.get(self.at).ok_or_else(|| {
            unread(format!(
                "it ends before the term is finished. Accepted at the end: {accepted}"
            ))
        })?;
        self.at += 1;
        Ok(token)
    }

    /// Whether this sign comes next, which steps over it.
    fn meets(&mut self, sign: &'static str) -> bool {
        let next = self.tokens.get(self.at);
        let met = next.is_some_and(|token| token.kind == Kind::Sign(sign));
        self.at += usize::from(met);
        met
    }

    /// The token as the caller wrote it, for a refusal to quote.
    fn written(&self, token: &Token) -> String {
        self.chars[token.position - 1..token.end - 1]
            .iter()
            .collect()
    }

    /// The refusal for a token that is not accepted here.
    fn unexpected(&self, token: &Token, accepted: &str) -> MemoryError {
        unread(format!(
            "'{}' at position {} is not accepted here. Accepted: {accepted}",
            self.written(token),
            token.position,
        ))
    }

    fn joined(
        &mut self,
        sign: &'static str,
        one: fn(&mut Self) -> Part<Filter>,
        join: fn(Vec<Filter>) -> Filter,
    ) -> Part<Filter> {
        let mut parts: Vec<Filter> = one(self)?.into_iter().collect();
        while self.meets(sign) {
            parts.extend(one(self)?);
        }
        Ok(match parts.len() {
            0 | 1 => parts.pop(),
            _ => Some(join(parts)),
        })
    }

    fn or(&mut self) -> Part<Filter> {
        self.joined("||", Self::and, Filter::Any)
    }

    fn and(&mut self) -> Part<Filter> {
        self.joined("&&", Self::unary, Filter::All)
    }

    fn unary(&mut self) -> Part<Filter> {
        let accepted = "a key, '!' or '('";
        let token = self.take(accepted)?;
        match &token.kind {
            Kind::Sign(sign @ ("!" | "(")) => {
                // Every level is a recursion here and in everything that later walks the
                // tree, so the bound is taken where the tree is made.
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return Err(unread(format!(
                        "'{sign}' at position {} nests deeper than {MAX_DEPTH} levels. Write a \
                         flatter line",
                        token.position,
                    )));
                }
                let inner = if *sign == "!" {
                    self.unary()?.map(Filter::negated)
                } else {
                    let inner = self.or()?;
                    let close = self.take("')' to close the '(' that opened the group")?;
                    if close.kind != Kind::Sign(")") {
                        return Err(self.unexpected(close, "&&, || or ')'"));
                    }
                    inner
                };
                self.depth -= 1;
                Ok(inner)
            }
            Kind::Word(key) => {
                let input = input_named(key).map(|name| (name.to_string(), true));
                self.line.inputs.extend(input);
                Ok(self.test()?.map(|test| Filter::leaf(Some(key), test)))
            }
            _ => Err(self.unexpected(token, accepted)),
        }
    }

    /// What the term asks of its key, up to where the term ends.
    fn test(&mut self) -> Part<Test> {
        let ends = |token: &Token| matches!(token.kind, Kind::Sign("&&" | "||" | ")"));
        let Some(token) = self.tokens.get(self.at).filter(|token| !ends(token)) else {
            return Ok(Some(Test::Exists));
        };
        self.at += 1;
        match &token.kind {
            Kind::Sign("=") => Ok(self.value()?.map(Test::Equals)),
            Kind::Sign("!=") => Ok(self.value()?.map(Test::NotEquals)),
            Kind::Sign("<") => self.ordering(Op::Less),
            Kind::Sign("<=") => self.ordering(Op::LessOrEqual),
            Kind::Sign(">") => self.ordering(Op::Greater),
            Kind::Sign(">=") => self.ordering(Op::GreaterOrEqual),
            Kind::Word(word) if word == "contains" => Ok(self.value()?.map(Test::Contains)),
            Kind::Word(word) if word == "in" => Ok(self.list()?.map(Test::In)),
            _ => Err(self.unexpected(
                token,
                "=, !=, <, <=, >, >=, in, contains, &&, ||, ')' or the end",
            )),
        }
    }

    /// The `(a, b, c)` after `in`.
    fn list(&mut self) -> Part<Vec<String>> {
        let accepted = "'(' to open the list";
        let open = self.take(accepted)?;
        if open.kind != Kind::Sign("(") {
            return Err(self.unexpected(open, accepted));
        }
        let mut items = vec![self.value()?];
        loop {
            let token = self.take("',' or ')' to close the list")?;
            match token.kind {
                Kind::Sign(",") => items.push(self.value()?),
                Kind::Sign(")") => return Ok(items.into_iter().collect()),
                _ => return Err(self.unexpected(token, "',' or ')'")),
            }
        }
    }

    /// The words a value token stands for, and whether they are literal text: a value in quotes,
    /// or a bound one that no word could hold. Nothing for an input the call left out.
    fn words(&mut self, token: &Token, accepted: &str) -> Part<(String, bool)> {
        let word = match &token.kind {
            Kind::Sign(_) => return Err(self.unexpected(token, accepted)),
            Kind::Quoted(text) => return Ok(Some((text.clone(), true))),
            Kind::Word(word) => word,
        };
        let Some(name) = input_named(word) else {
            return Ok(Some((word.clone(), false)));
        };
        self.line.inputs.push((name.to_string(), false));
        let Some(bound) = self.with.inputs else {
            // A number, which every test takes.
            return Ok(Some(("0".into(), false)));
        };
        Ok(match bound.get(name) {
            None => Some((word.clone(), false)),
            Some(sent) => sent.clone().map(|text| {
                let literal = text.is_empty() || text.chars().any(ends_a_word);
                (text, literal)
            }),
        })
    }

    /// A value for an equality, an any-of or a `contains`.
    fn value(&mut self) -> Part<String> {
        let accepted = "a value: a word, or words in double quotes";
        let token = self.take(accepted)?;
        if token.kind == Kind::Sign("=") {
            // **A second `=` is the usual slip**: the word for equality in other
            // languages is `==`, and here it is one `=`.
            return Err(unread(format!(
                "'=' at position {} follows an '=', and equality is written with one: status = \
                 done, not status == done",
                token.position,
            )));
        }
        let Some((text, literal)) = self.words(token, accepted)? else {
            return Ok(None);
        };
        let quote = usize::from(matches!(token.kind, Kind::Quoted(_)));
        self.line.values.push(ValueWord {
            start: token.position - 1 + quote,
            end: token.end - 1 - quote,
            text: text.clone(),
        });
        let text = (self.with.handle)(text.trim()).unwrap_or(text);
        if literal {
            return Ok(Some(text.trim().to_string()));
        }
        with_days_added(&text, self.with.today, token.position).map(Some)
    }

    /// The operand of an ordering, and whether it is a date or a number.
    fn ordering(&mut self, op: Op) -> Part<Test> {
        let accepted = "a date, a number, or today with days or weeks added";
        let token = self.take(accepted)?;
        let position = token.position;
        let Some((word, literal)) = self.words(token, accepted)? else {
            return Ok(None);
        };
        // **A value in quotes is literal text**, so an ordering cannot read it as a
        // date or a number, `today` included. Said apart from the generic refusal
        // because the quotes are what the caller meant as a safety.
        if literal {
            return Err(unread(format!(
                "a value in quotes is literal text, so \"{word}\" at position {position} is not a \
                 date or a number. Write it without the quotes. Accepted: {accepted}",
            )));
        }
        let text = with_days_added(&word, self.with.today, position)?;
        let read = |holds| Orderable::read_to_order(holds, &text);
        let wanted = read(ValueType::Date).or_else(|| read(ValueType::Number));
        match wanted {
            Some(wanted) => Ok(Some(Test::Order(op, wanted))),
            None => Err(unread(format!(
                "'{}' compares dates and numbers, and '{word}' at position {position} is neither. \
                 Accepted: {accepted}",
                op.symbol(),
            ))),
        }
    }
}

#[cfg(test)]
mod tests;
