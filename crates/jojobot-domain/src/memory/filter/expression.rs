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

use jiff::civil::Date;

use super::{Filter, Op, Test};
use crate::memory::MemoryError;
use crate::memory::types::ValueType;

/// **How many characters an expression may have.** A real filter is a line;
/// this is far above one. Past it the text is refused before it is read, naming
/// the first character over.
pub const MAX_LENGTH: usize = 4096;

/// **How deep an expression may nest**, counting each `(` and each `!` that
/// stands before a term. A real filter nests a few levels. The tree, its clone,
/// its drop and its evaluation all recurse over this depth, so it is bounded
/// where the tree is made.
pub const MAX_DEPTH: usize = 32;

/// Read an expression into a filter tree. `today` is the asker's day, which a
/// relative date is resolved against.
pub fn parse(text: &str, today: Date) -> Result<Filter, MemoryError> {
    read(text, today, false).map(|(tree, _)| tree)
}

/// **The values an expression compares keys against**, in the order written, or
/// the refusal the expression earns. A relative date is a value like any other
/// word: it names no thing.
pub fn value_words(text: &str) -> Result<Vec<ValueWord>, MemoryError> {
    // Whether it reads does not depend on the day, so a fixed one is read.
    read(text, Date::constant(2000, 1, 1), false).map(|(_, values)| values)
}

/// **A day as a caller spells it, resolved**: a date written out, or `today` with
/// days or weeks added, against the day it is handed. The one place a day a call
/// sends is read, so it means what the same word means in an expression.
pub fn date_word(word: &str, today: Date) -> Result<String, MemoryError> {
    let reader = Query {
        today,
        values: Vec::new(),
    };
    let token = Token {
        kind: Kind::Word(word.to_string()),
        position: 1,
        end: word.chars().count() + 1,
    };
    match reader.read(word, &token)? {
        Operand::Day(day) => Ok(day),
        Operand::Text(text) if text.parse::<Date>().is_ok() => Ok(text),
        Operand::Text(_) => Err(refused(format!(
            "'{word}' is not a date. Accepted: a date such as 2026-10-09, or today with days or \
             weeks added: today, today+3d, today-2w"
        ))),
    }
}

/// **Whether a word is a number**: one that parses and is finite. The one place
/// that is decided, for an ordering in an expression and for an input a call sends.
pub fn is_a_number(text: &str) -> bool {
    text.parse::<f64>().is_ok_and(f64::is_finite)
}

/// **The inputs a saved expression names where a key goes.** An input stands for a
/// value, so a name there is never filled; a write that finds one refuses it.
/// Key positions are recorded only if the *whole* template reads.
pub fn placeholders_in_key_position(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let parsed = template(text, |words| {
        if let Some(name) = words[0].placeholder() {
            found.push(name.to_string());
        }
        Ok(None)
    });
    parsed.map(|_| found).unwrap_or_default()
}

/// **The inputs a saved expression names**, as `$name` words, in the order
/// written.
pub fn placeholders(text: &str) -> Vec<String> {
    let Ok(tokens) = lex(text) else {
        return Vec::new();
    };
    tokens
        .iter()
        .filter_map(Token::placeholder)
        .map(str::to_string)
        .collect()
}

/// **Whether a saved expression reads, with each `$name` standing for a value.**
/// A view's `where` is written before any call has bound its inputs, so it is
/// checked as it will read once they are: every `$name` is a value, and the rest
/// is the line the reader would take. Which value a name is bound to, and
/// whether it is the right type for the key, is a call's question.
pub fn reads_saved(text: &str) -> Result<(), MemoryError> {
    saved_value_words(text).map(|_| ())
}

/// [`value_words`] of a saved expression, with each `$name` standing for a value.
/// A name is not a handle, so the places returned for it bind nothing.
pub fn saved_value_words(text: &str) -> Result<Vec<ValueWord>, MemoryError> {
    read(text, Date::constant(2000, 1, 1), true).map(|(_, values)| values)
}

/// **A saved expression with its inputs filled in.** A `$name` the view declared
/// becomes the value the call bound it to, and every term that uses an input the
/// call left out is dropped, with the `&&`, `||`, `!` and parentheses around it
/// closed up. Nothing is left to ask when every term was dropped.
///
/// **A `$word` the call bound nothing for is a word**, so a line with no inputs
/// reads as it always did. A line this cannot read the shape of is handed back as
/// written, and the reader that parses it next says what is wrong with it.
pub fn with_inputs(
    text: &str,
    bound: &crate::memory::view_inputs::Bound,
) -> Result<Option<String>, MemoryError> {
    if bound.is_empty() || text.chars().count() > MAX_LENGTH {
        return Ok(Some(text.to_string()));
    }
    template(text, |words| filled_term(words, bound)).unwrap_or_else(|| Ok(Some(text.to_string())))
}

/// One term, with each `$name` in it replaced; nothing when it uses an input that
/// was left out.
fn filled_term(
    words: &[Token],
    bound: &crate::memory::view_inputs::Bound,
) -> Result<Option<String>, MemoryError> {
    let mut line = String::new();
    let mut previous: Option<&Kind> = None;
    for (at, word) in words.iter().enumerate() {
        let name = word.placeholder().filter(|_| at != 0);
        let spelled = match name.and_then(|name| bound.get(name)) {
            // Declared and left out: the term goes.
            Some(None) => return Ok(None),
            Some(Some(value)) => as_a_value(&value.text)?,
            // Not declared: a word like any other.
            None => word.spelled(),
        };
        let tight = matches!(word.kind, Kind::Comma | Kind::Close)
            || matches!(previous, Some(Kind::Open) | None);
        if !tight {
            line.push(' ');
        }
        line.push_str(&spelled);
        previous = Some(&word.kind);
    }
    Ok(Some(line))
}

/// A bound value as one value of an expression: a word as it is, or in quotes when
/// it holds a character that would end the word.
fn as_a_value(text: &str) -> Result<String, MemoryError> {
    if text.contains('"') {
        return Err(refused(
            "an input cannot hold a double quote, which is how an expression ends a quoted value",
        ));
    }
    if text.is_empty() || text.chars().any(ends_a_word) {
        return Ok(format!("\"{text}\""));
    }
    Ok(text.to_string())
}

fn read(text: &str, today: Date, saved: bool) -> Result<(Filter, Vec<ValueWord>), MemoryError> {
    // **Checked before anything is read**, so text a caller makes huge costs
    // one count and no tokens.
    if text.chars().count() > MAX_LENGTH {
        return Err(refused(format!(
            "the expression does not parse: it is longer than {MAX_LENGTH} characters, and the \
             first character over the limit is at position {}. Write a shorter line",
            MAX_LENGTH + 1
        )));
    }
    let mut tokens = lex(text)?;
    // Stand in for a declared value without moving the character offsets that
    // mentions bind to. A quoted dollar word stays literal.
    if saved {
        for token in &mut tokens {
            if token.placeholder().is_some() {
                token.kind = Kind::Word("0".repeat(token.end - token.position));
            }
        }
    }
    if tokens.is_empty() {
        return Err(refused(
            "the expression is empty. Write what the things must hold, for example \
             `status != done`",
        ));
    }
    let mut reader = Reader {
        tokens: &tokens,
        at: 0,
        depth: 0,
        output: Query {
            today,
            values: Vec::new(),
        },
    };
    Ok((reader.complete()?, reader.output.values))
}

fn refused(words: impl Into<String>) -> MemoryError {
    MemoryError::InvalidQuery(words.into())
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
    Open,
    Close,
    Comma,
    Not,
    And,
    Or,
    Equals,
    NotEquals,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    /// A word, as written.
    Word(String),
    /// A word in double quotes, without them.
    Quoted(String),
}

impl Token {
    fn placeholder(&self) -> Option<&str> {
        let Kind::Word(word) = &self.kind else {
            return None;
        };
        word.strip_prefix('$')
            .filter(|name| crate::memory::view_inputs::is_a_name(name))
    }

    /// The token as the caller wrote it, for a refusal to quote.
    fn spelled(&self) -> String {
        match &self.kind {
            Kind::Open => "(".into(),
            Kind::Close => ")".into(),
            Kind::Comma => ",".into(),
            Kind::Not => "!".into(),
            Kind::And => "&&".into(),
            Kind::Or => "||".into(),
            Kind::Equals => "=".into(),
            Kind::NotEquals => "!=".into(),
            Kind::Less => "<".into(),
            Kind::LessOrEqual => "<=".into(),
            Kind::Greater => ">".into(),
            Kind::GreaterOrEqual => ">=".into(),
            Kind::Word(word) => word.clone(),
            Kind::Quoted(word) => format!("\"{word}\""),
        }
    }
}

/// Whether a character ends a word.
fn ends_a_word(c: char) -> bool {
    c.is_whitespace() || "()!=<>&|\",".contains(c)
}

fn lex(text: &str) -> Result<Vec<Token>, MemoryError> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let position = i + 1;
        let next = chars.get(i + 1).copied();
        let (kind, width) = match (c, next) {
            (c, _) if c.is_whitespace() => {
                i += 1;
                continue;
            }
            ('(', _) => (Kind::Open, 1),
            (')', _) => (Kind::Close, 1),
            (',', _) => (Kind::Comma, 1),
            ('&', Some('&')) => (Kind::And, 2),
            ('|', Some('|')) => (Kind::Or, 2),
            ('!', Some('=')) => (Kind::NotEquals, 2),
            ('!', _) => (Kind::Not, 1),
            ('<', Some('=')) => (Kind::LessOrEqual, 2),
            ('<', _) => (Kind::Less, 1),
            ('>', Some('=')) => (Kind::GreaterOrEqual, 2),
            ('>', _) => (Kind::Greater, 1),
            ('=', _) => (Kind::Equals, 1),
            ('&', _) => {
                return Err(refused(format!(
                    "the expression does not parse: '&' at position {position} is not a word. \
                     Accepted: '&&' for and"
                )));
            }
            ('|', _) => {
                return Err(refused(format!(
                    "the expression does not parse: '|' at position {position} is not a word. \
                     Accepted: '||' for or"
                )));
            }
            ('"', _) => {
                let Some(close) = chars[i + 1..].iter().position(|c| *c == '"') else {
                    return Err(refused(format!(
                        "the expression does not parse: the quote at position {position} is \
                         never closed. A quoted value ends with a second '\"'"
                    )));
                };
                let word: String = chars[i + 1..i + 1 + close].iter().collect();
                (Kind::Quoted(word), close + 2)
            }
            _ => {
                let width = chars[i..]
                    .iter()
                    .position(|c| ends_a_word(*c))
                    .unwrap_or(chars.len() - i);
                (Kind::Word(chars[i..i + width].iter().collect()), width)
            }
        };
        tokens.push(Token {
            kind,
            position,
            end: position + width,
        });
        i += width;
    }
    Ok(tokens)
}

/// Only an ordinary read interprets days and records the positions of values.
/// A template binds the original tokens, even for a comparison whose operand
/// won't be a day or a number until the caller supplies it.
trait ReadAs {
    type Part;
    type Value;
    fn join(parts: Vec<Self::Part>, all: bool) -> Self::Part;
    fn wrap(inner: Self::Part, negated: bool) -> Self::Part;
    fn value(&mut self, token: &Token) -> Result<Self::Value, MemoryError>;
    fn term(
        &mut self,
        words: &[Token],
        test: Predicate<'_, Self::Value>,
    ) -> Result<Self::Part, MemoryError>;
}

// A single term. Queries resolve each value as soon as the reader reaches
// it (including inside a list), so the earliest bad date still wins. Templates
// only need its boundaries and use () for each value, without copying text.
enum Predicate<'a, V> {
    Exists,
    Equals(V),
    NotEquals(V),
    In(Vec<V>),
    Contains(V),
    Order(Op, &'a Token),
}

struct Query {
    today: Date,
    /// The values the expression compares against with `=`, `!=`, `in` and
    /// `contains`, where they sit.
    values: Vec<ValueWord>,
}

impl ReadAs for Query {
    type Part = Filter;
    type Value = String;

    fn join(mut parts: Vec<Filter>, all: bool) -> Filter {
        if parts.len() == 1 {
            parts.remove(0)
        } else if all {
            Filter::All(parts)
        } else {
            Filter::Any(parts)
        }
    }

    fn wrap(inner: Filter, negated: bool) -> Filter {
        if negated {
            Filter::negated(inner)
        } else {
            inner
        }
    }

    fn value(&mut self, token: &Token) -> Result<String, MemoryError> {
        let (text, quote) = match &token.kind {
            Kind::Word(word) => (word, 0),
            Kind::Quoted(word) => (word, 1),
            _ => unreachable!("the grammar requires a value"),
        };
        self.values.push(ValueWord {
            start: token.position - 1 + quote,
            end: token.end - 1 - quote,
            text: text.clone(),
        });
        if quote == 1 {
            return Ok(text.trim().to_string());
        }
        match self.read(text, token)? {
            Operand::Text(text) | Operand::Day(text) => Ok(text),
        }
    }

    fn term(
        &mut self,
        words: &[Token],
        test: Predicate<'_, Self::Value>,
    ) -> Result<Filter, MemoryError> {
        let test = match test {
            Predicate::Exists => Test::Exists,
            Predicate::Equals(v) => Test::Equals(v),
            Predicate::NotEquals(v) => Test::NotEquals(v),
            Predicate::In(v) => Test::In(v),
            Predicate::Contains(v) => Test::Contains(v),
            Predicate::Order(op, token) => self.operand(op, token)?,
        };
        let Kind::Word(key) = &words[0].kind else {
            unreachable!("a term starts with its key")
        };
        Ok(Filter::leaf(Some(key), test))
    }
}

type Line = Result<Option<String>, MemoryError>;

// A binding error waits for the complete grammar. If a later term is broken,
// the caller needs the original line for the refusal, just as with no inputs.
struct Template<F>(F);

impl<F: FnMut(&[Token]) -> Line> ReadAs for Template<F> {
    type Part = Line;
    type Value = ();

    fn join(mut parts: Vec<Line>, all: bool) -> Line {
        if parts.len() == 1 {
            return parts.remove(0);
        }
        let mut kept = Vec::new();
        for part in parts {
            kept.extend(part?);
        }
        Ok((!kept.is_empty()).then(|| kept.join(if all { " && " } else { " || " })))
    }

    fn wrap(inner: Line, negated: bool) -> Line {
        Ok(inner?.map(|s| {
            if negated {
                format!("!{s}")
            } else {
                format!("({s})")
            }
        }))
    }

    fn value(&mut self, _: &Token) -> Result<(), MemoryError> {
        Ok(())
    }

    fn term(&mut self, words: &[Token], _: Predicate<'_, ()>) -> Result<Line, MemoryError> {
        Ok((self.0)(words))
    }
}

fn template(text: &str, term: impl FnMut(&[Token]) -> Line) -> Option<Line> {
    // Template depth includes the leaf. Query depth counts only '(' and '!'.
    let mut reader = Reader {
        tokens: &lex(text).ok()?,
        at: 0,
        depth: 1,
        output: Template(term),
    };
    reader.complete().ok()
}

struct Reader<'a, B> {
    tokens: &'a [Token],
    at: usize,
    /// How many `(` and `!` the term being read stands inside. See [`MAX_DEPTH`].
    depth: usize,
    output: B,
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

/// What a word was read as.
enum Operand {
    /// A value to compare as written.
    Text(String),
    /// A day, resolved from a relative one.
    Day(String),
}

impl<'a, B: ReadAs> Reader<'a, B> {
    fn complete(&mut self) -> Result<B::Part, MemoryError> {
        let result = self.or()?;
        match self.peek() {
            None => Ok(result),
            Some(token) => Err(self.unexpected(token, "&&, ||, ')' or the end")),
        }
    }

    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.at)
    }

    fn take(&mut self) -> Option<&'a Token> {
        let token = self.peek();
        if token.is_some() {
            self.at += 1;
        }
        token
    }

    /// The refusal for a token that is not accepted here.
    fn unexpected(&self, token: &Token, accepted: &str) -> MemoryError {
        refused(format!(
            "the expression does not parse: '{}' at position {} is not accepted here. \
             Accepted: {accepted}",
            token.spelled(),
            token.position,
        ))
    }

    /// The refusal for an expression that ended where it could not.
    fn ended(&self, accepted: &str) -> MemoryError {
        refused(format!(
            "the expression does not parse: it ends before the term is finished. \
             Accepted at the end: {accepted}"
        ))
    }

    /// **Step one level in**, refusing at the token that passes [`MAX_DEPTH`].
    /// Every level is a recursion here and in everything that later walks the
    /// tree, so the bound is taken where the tree is made.
    fn enter(&mut self, token: &Token) -> Result<(), MemoryError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(refused(format!(
                "the expression does not parse: '{}' at position {} nests deeper than \
                 {MAX_DEPTH} levels. Write a flatter line",
                token.spelled(),
                token.position,
            )));
        }
        Ok(())
    }

    fn or(&mut self) -> Result<B::Part, MemoryError> {
        let mut branches = vec![self.and()?];
        while self.peek().is_some_and(|t| t.kind == Kind::Or) {
            self.at += 1;
            branches.push(self.and()?);
        }
        Ok(B::join(branches, false))
    }

    fn and(&mut self) -> Result<B::Part, MemoryError> {
        let mut parts = vec![self.unary()?];
        while self.peek().is_some_and(|t| t.kind == Kind::And) {
            self.at += 1;
            parts.push(self.unary()?);
        }
        Ok(B::join(parts, true))
    }

    fn unary(&mut self) -> Result<B::Part, MemoryError> {
        let start = "a key, '!' or '('";
        let Some(token) = self.take() else {
            return Err(self.ended(start));
        };
        match &token.kind {
            Kind::Not => {
                self.enter(token)?;
                let inner = self.unary()?;
                self.depth -= 1;
                Ok(B::wrap(inner, true))
            }
            Kind::Open => {
                self.enter(token)?;
                let inner = self.or()?;
                self.depth -= 1;
                match self.take() {
                    Some(Token {
                        kind: Kind::Close, ..
                    }) => Ok(B::wrap(inner, false)),
                    Some(other) => Err(self.unexpected(other, "&&, || or ')'")),
                    None => Err(self.ended("')' to close the '(' that opened the group")),
                }
            }
            Kind::Word(_) => {
                let start = self.at - 1;
                let test = self.test()?;
                self.output.term(&self.tokens[start..self.at], test)
            }
            _ => Err(self.unexpected(token, start)),
        }
    }

    fn test(&mut self) -> Result<Predicate<'a, B::Value>, MemoryError> {
        let after_a_key = "=, !=, <, <=, >, >=, in, contains, &&, ||, ')' or the end";
        let Some(token) = self.peek() else {
            return Ok(Predicate::Exists);
        };
        if matches!(token.kind, Kind::And | Kind::Or | Kind::Close) {
            return Ok(Predicate::Exists);
        }
        self.at += 1;
        let op = match &token.kind {
            Kind::Equals => return Ok(Predicate::Equals(self.value()?)),
            Kind::NotEquals => return Ok(Predicate::NotEquals(self.value()?)),
            Kind::Word(word) if word == "in" => return Ok(Predicate::In(self.list()?)),
            Kind::Word(word) if word == "contains" => {
                return Ok(Predicate::Contains(self.value()?));
            }
            Kind::Less => Op::Less,
            Kind::LessOrEqual => Op::LessOrEqual,
            Kind::Greater => Op::Greater,
            Kind::GreaterOrEqual => Op::GreaterOrEqual,
            _ => return Err(self.unexpected(token, after_a_key)),
        };
        let accepted = "a date, a number, or today with days or weeks added";
        let operand = self.take().ok_or_else(|| self.ended(accepted))?;
        match operand.kind {
            Kind::Word(_) | Kind::Quoted(_) => Ok(Predicate::Order(op, operand)),
            _ => Err(self.unexpected(operand, accepted)),
        }
    }

    /// A value for an equality, an any-of or a `contains`.
    fn value(&mut self) -> Result<B::Value, MemoryError> {
        let accepted = "a value: a word, or words in double quotes";
        let Some(token) = self.take() else {
            return Err(self.ended(accepted));
        };
        match &token.kind {
            Kind::Word(_) | Kind::Quoted(_) => self.output.value(token),
            // **A second `=` is the usual slip**: the word for equality in other
            // languages is `==`, and here it is one `=`.
            Kind::Equals => Err(refused(format!(
                "the expression does not parse: '=' at position {} follows an '=', and \
                 equality is written with one: status = done, not status == done",
                token.position,
            ))),
            _ => Err(self.unexpected(token, accepted)),
        }
    }

    /// The `(a, b, c)` after `in`.
    fn list(&mut self) -> Result<Vec<B::Value>, MemoryError> {
        match self.take() {
            Some(Token {
                kind: Kind::Open, ..
            }) => {}
            Some(other) => return Err(self.unexpected(other, "'(' to open the list")),
            None => return Err(self.ended("'(' to open the list")),
        }
        let mut items = vec![self.value()?];
        loop {
            match self.take() {
                Some(Token {
                    kind: Kind::Comma, ..
                }) => items.push(self.value()?),
                Some(Token {
                    kind: Kind::Close, ..
                }) => return Ok(items),
                Some(other) => return Err(self.unexpected(other, "',' or ')'")),
                None => return Err(self.ended("',' or ')' to close the list")),
            }
        }
    }
}

impl Query {
    /// The operand of an ordering, and whether it is a date or a number.
    fn operand(&self, op: Op, token: &Token) -> Result<Test, MemoryError> {
        let accepted = "a date, a number, or today with days or weeks added";
        // **A value in quotes is literal text**, so an ordering cannot read it as a
        // date or a number, `today` included. Said apart from the generic refusal
        // because the quotes are what the caller meant as a safety.
        if let Kind::Quoted(word) = &token.kind {
            return Err(refused(format!(
                "the expression does not parse: a value in quotes is literal text, so \
                 \"{word}\" at position {} is not a date or a number. Write it without the \
                 quotes. Accepted: {accepted}",
                token.position,
            )));
        }
        let Kind::Word(word) = &token.kind else {
            unreachable!("the grammar requires a word or a quoted value");
        };
        match self.read(word, token)? {
            Operand::Day(day) => Ok(Test::Order(op, ValueType::Date, day)),
            Operand::Text(text) if text.parse::<Date>().is_ok() => {
                Ok(Test::Order(op, ValueType::Date, text))
            }
            Operand::Text(text) if is_a_number(&text) => {
                Ok(Test::Order(op, ValueType::Number, text))
            }
            Operand::Text(_) => Err(refused(format!(
                "the expression does not parse: '{}' compares dates and numbers, and '{word}' \
                 at position {} is neither. Accepted: {accepted}",
                op.symbol(),
                token.position,
            ))),
        }
    }

    /// A word, with a relative date turned into the day it names.
    fn read(&self, word: &str, token: &Token) -> Result<Operand, MemoryError> {
        let Some(rest) = word.strip_prefix("today") else {
            return Ok(Operand::Text(word.to_string()));
        };
        if rest.is_empty() {
            return Ok(Operand::Day(self.today.to_string()));
        }
        let sign: i64 = match rest.chars().next() {
            Some('+') => 1,
            Some('-') => -1,
            // A word that only starts like it, such as `todays`.
            _ => return Ok(Operand::Text(word.to_string())),
        };
        // The unit is the LAST CHARACTER, so the split is taken on a character
        // boundary: a byte split lands inside a wide character and panics.
        let digits = &rest[1..];
        let unit_at = digits.char_indices().next_back().map_or(0, |(at, _)| at);
        let (count, unit) = digits.split_at(unit_at);
        let days = match (count.parse::<u32>(), unit) {
            (Ok(count), "d") => Some(i64::from(count)),
            (Ok(count), "w") => Some(i64::from(count) * 7),
            _ => None,
        };
        // **Fallible at both steps**: the span holds a bounded number of days, and
        // a date a span reaches may be past the calendar. Either is no relative
        // date, never a panic.
        let moved = days.and_then(|days| {
            let span = jiff::Span::new().try_days(sign * days).ok()?;
            self.today.checked_add(span).ok()
        });
        match moved {
            Some(day) => Ok(Operand::Day(day.to_string())),
            None => Err(refused(format!(
                "the expression does not parse: '{word}' at position {} is not a relative \
                 date. Accepted: today, today+3d, today-2w (whole days 'd' and weeks 'w')",
                token.position,
            ))),
        }
    }
}
#[cfg(test)]
mod tests;
