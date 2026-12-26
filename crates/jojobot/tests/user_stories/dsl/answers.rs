//! **Whether this build answers a story's calls as the last release did.**
//!
//! Both runs are made equal where every run differs, and nowhere else: drawn
//! ids, port numbers, clock times and the sizes those move. Ids are numbered in
//! the order they are compared, so an answer that names another thing still
//! differs.
//! Days are not made equal: both runs are made on one day.
//!
//! The recording step lays this file over the last deployed release, so it may
//! use only the standard library and `serde_json`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

use serde_json::{Value, json};

/// Names the directory of the release's recording, over the one the upgrade
/// fixture holds.
const BASELINE: &str = "ANSWERS_BASELINE";

/// The wanted changes, each with its reason.
const WANTED: &str = include_str!("../wanted_answer_changes.json");

/// How far a size may move: ids and clock times are not all one length.
const SIZE_SLACK: u64 = 64;

/// The alphabet a drawn handle uses.
const DRAWN: &str = "0123456789abcdefghjkmnpqrstvwxyz";

/// The keys a server-drawn id is served under.
const ID_KEYS: &[&str] = &[
    "answered",
    "attempted",
    "challenge",
    "code",
    "code_hash",
    "entry",
    "handle",
    "holder",
    "id",
    "ids",
    "in_reply_to",
    "key",
    "message",
    "message_id",
    "offer_code",
    "on",
    "override_token",
    "query",
    "resume",
    "run",
    "session",
    "sid",
    "superseded_by",
    "supersedes",
    "tick_session",
    "to",
    "took_over_from",
    "value",
    "voucher",
    "wrap_code",
];

/// The names one side's run has drawn, numbered as they were met.
#[derive(Default)]
struct Equalizer {
    /// The words an id key has served, so they are known where prose says them.
    drawn: HashSet<String>,
    ids: HashMap<String, String>,
    times: HashMap<String, String>,
    /// Keys whose list may come in another order.
    any_order: Vec<String>,
}

impl Equalizer {
    fn exchange(&mut self, exchange: &Value) -> Value {
        let parsed = parsed(exchange);
        self.harvest("", &parsed);
        self.value("", &parsed)
    }

    fn harvest(&mut self, key: &str, value: &Value) {
        match value {
            Value::Object(map) => map.iter().for_each(|(k, v)| self.harvest(k, v)),
            Value::Array(items) => items.iter().for_each(|v| self.harvest(key, v)),
            Value::String(text) if ID_KEYS.contains(&key) => {
                let bare = ["session:", "challenge:", "voucher:", "sk-", "wc-", "wh-"]
                    .iter()
                    .fold(text.as_str(), |rest, prefix| {
                        rest.strip_prefix(prefix).unwrap_or(rest)
                    });
                if [6, 8, 12, 16, 26].iter().any(|len| drawn(bare, *len)) {
                    self.drawn.insert(bare.to_string());
                }
            }
            _ => {}
        }
    }

    fn id(&mut self, word: &str) -> String {
        let next = self.ids.len() + 1;
        self.ids
            .entry(word.to_string())
            .or_insert_with(|| format!("<id{next}>"))
            .clone()
    }

    /// A list that may come in any order is sorted before its names are
    /// numbered, so both sides number them alike.
    fn value(&mut self, key: &str, value: &Value) -> Value {
        match value {
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| (self.text(k), self.value(k, v)))
                    .collect(),
            ),
            Value::Array(items) => {
                let mut items: Vec<&Value> = items.iter().collect();
                if self.any_order.iter().any(|any| any == key) {
                    items.sort_by_cached_key(|item| self.without_names(item));
                }
                Value::Array(items.into_iter().map(|v| self.value(key, v)).collect())
            }
            Value::String(text) => Value::String(self.text(text)),
            other => other.clone(),
        }
    }

    /// An item as it reads with no time of day and no name that has no number
    /// yet.
    fn without_names(&self, item: &Value) -> String {
        let mut blank = Equalizer {
            ids: self
                .drawn
                .iter()
                .map(|word| (word.clone(), "<id>".into()))
                .chain(self.ids.clone())
                .collect(),
            ..Equalizer::default()
        };
        let text = blank.value("", item).to_string();
        let mut parts = text.split("<t");
        let mut out = parts.next().unwrap_or_default().to_string();
        for part in parts {
            out.push_str(part.trim_start_matches(|c: char| c.is_ascii_digit()));
        }
        out
    }

    fn text(&mut self, text: &str) -> String {
        let text = self.ports_and_times(text);
        let mut out = String::new();
        let mut rest = text.as_str();
        while !rest.is_empty() {
            let start = rest
                .find(|c: char| c.is_ascii_alphanumeric())
                .unwrap_or(rest.len());
            out.push_str(&rest[..start]);
            rest = &rest[start..];
            let end = rest
                .find(|c: char| !c.is_ascii_alphanumeric())
                .unwrap_or(rest.len());
            let word = &rest[..end];
            rest = &rest[end..];
            if word.is_empty() {
                continue;
            }
            let drawn_where_it_stands = (out.ends_with("Run ") && drawn(word, 6))
                || (out.ends_with("@#") && drawn(word, 6))
                || (out.ends_with("deploy-") && drawn(word, 10))
                || (out.ends_with("sk-") && drawn(word, 26))
                || (out.ends_with("wc-") && drawn(word, 12))
                || digest(word)
                || self.drawn.contains(word);
            if drawn_where_it_stands {
                out.push_str(&self.id(word));
            } else {
                out.push_str(self.ids.get(word).map_or(word, String::as_str));
            }
        }
        sorted_id_lists(&out)
    }

    /// The server's port and the time of day, which differ in every run. The
    /// day stays.
    fn ports_and_times(&mut self, text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = String::new();
        let mut copied = 0;
        let mut at = 0;
        while at < bytes.len() {
            if let Some(rest) = bytes[at..].strip_prefix(b"127.0.0.1:") {
                let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
                out.push_str(&text[copied..at]);
                out.push_str("<addr>");
                at += "127.0.0.1:".len() + digits;
                copied = at;
            } else if let Some(len) = clock_after_a_day(&bytes[at..]) {
                // To the minute, two moments of one run are equal by chance.
                if len == "0000-00-00T00:00".len() {
                    out.push_str(&text[copied..at + 11]);
                    out.push_str("<t>");
                    at += len;
                    copied = at;
                    continue;
                }
                let next = self.times.len() + 1;
                let moment = format!("{} {}", &text[at..at + 10], &text[at + 11..at + len]);
                let number = self
                    .times
                    .entry(moment)
                    .or_insert_with(|| format!("<t{next}>"));
                out.push_str(&text[copied..at + 11]);
                out.push_str(number);
                at += len;
                copied = at;
            } else {
                at += 1;
            }
        }
        out.push_str(&text[copied..]);
        out
    }
}

/// The length of `YYYY-MM-DD hh:mm[:ss[.f]]` at the start of `bytes`, with `T`
/// or a space between.
fn clock_after_a_day(bytes: &[u8]) -> Option<usize> {
    let fits = |at: usize, shape: &[u8]| {
        bytes.get(at..at + shape.len()).is_some_and(|found| {
            found.iter().zip(shape).all(|(b, s)| match s {
                b'0' => b.is_ascii_digit(),
                b'T' => *b == b'T' || *b == b' ',
                other => b == other,
            })
        })
    };
    if !fits(0, b"0000-00-00T00:00") {
        return None;
    }
    let mut len = 16;
    if fits(len, b":00") {
        len += 3;
        if fits(len, b".0") {
            len += 1;
            len += bytes[len..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
        }
    }
    Some(len)
}

fn drawn(word: &str, len: usize) -> bool {
    word.len() == len && word.chars().all(|c| DRAWN.contains(c))
}

/// A token or a hash in hex.
fn digest(word: &str) -> bool {
    word.len() >= 16
        && word.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_alphabetic())
}

/// A bracketed list of drawn names is ordered by the names themselves, so it is
/// ordered by their numbers here.
fn sorted_id_lists(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find("(<id") {
        let Some(close) = rest[open..].find(')') else {
            break;
        };
        let inside = &rest[open + 1..open + close];
        let mut items: Vec<&str> = inside.split(", ").collect();
        if items
            .iter()
            .all(|i| i.starts_with("<id") && i.ends_with('>'))
        {
            items.sort_unstable();
        }
        out.push_str(&rest[..=open]);
        out.push_str(&items.join(", "));
        out.push(')');
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

/// A tool's answer is JSON inside a string.
fn parsed(value: &Value) -> Value {
    match value {
        Value::String(text) if text.starts_with(['{', '[']) => serde_json::from_str::<Value>(text)
            .map_or_else(|_| value.clone(), |inner| parsed(&inner)),
        Value::Object(map) => {
            Value::Object(map.iter().map(|(k, v)| (k.clone(), parsed(v))).collect())
        }
        Value::Array(items) => Value::Array(items.iter().map(parsed).collect()),
        other => other.clone(),
    }
}

/// The wanted changes that hold for one story.
struct Allowed {
    /// Text the release served, and what it now serves.
    reworded: Vec<(String, String)>,
    /// Keys whose value is not compared.
    ignored: Vec<String>,
    /// Keys whose list may come in another order.
    any_order: Vec<String>,
    /// The whole story is not compared.
    skipped: bool,
}

impl Allowed {
    fn read(list: &str, story: &str) -> Allowed {
        let entries: Vec<BTreeMap<String, String>> =
            serde_json::from_str(list).expect("the wanted changes are a list of text entries");
        let mut allowed = Allowed {
            reworded: Vec::new(),
            ignored: Vec::new(),
            any_order: Vec::new(),
            skipped: false,
        };
        for entry in entries {
            let has = |key: &str| entry.get(key).map(String::as_str);
            assert!(
                has("reason").is_some_and(|reason| !reason.trim().is_empty()),
                "a wanted change states its reason: {entry:?}"
            );
            if has("story").is_some_and(|named| named != story) {
                continue;
            }
            match (has("was"), has("now"), has("allow"), has("key")) {
                (Some(was), Some(now), None, None) if !was.is_empty() => {
                    allowed.reworded.push((was.into(), now.into()));
                }
                (None, None, Some("ignored"), Some(key)) => allowed.ignored.push(key.into()),
                (None, None, Some("any-order"), Some(key)) => allowed.any_order.push(key.into()),
                (None, None, Some("ignored"), None) if has("story").is_some() => {
                    allowed.skipped = true;
                }
                _ => panic!("a wanted change that says nothing this comparison reads: {entry:?}"),
            }
        }
        allowed
    }

    fn reworded(&self, value: &Value) -> Value {
        match value {
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), self.reworded(v)))
                    .collect(),
            ),
            Value::Array(items) => Value::Array(items.iter().map(|v| self.reworded(v)).collect()),
            Value::String(text) => Value::String(
                self.reworded
                    .iter()
                    .fold(text.clone(), |text, (was, now)| text.replace(was, now)),
            ),
            other => other.clone(),
        }
    }

    /// The first difference, as where it is, what the release served and what
    /// this build serves.
    fn difference(&self, path: &str, key: &str, was: &Value, now: &Value) -> Option<String> {
        if self.ignored.iter().any(|ignored| ignored == key) {
            return None;
        }
        match (was, now) {
            (Value::Object(a), Value::Object(b)) => a
                .keys()
                .chain(b.keys().filter(|k| !a.contains_key(*k)))
                .find_map(|k| {
                    let absent = json!("<absent>");
                    self.difference(
                        &format!("{path}.{k}"),
                        k,
                        a.get(k).unwrap_or(&absent),
                        b.get(k).unwrap_or(&absent),
                    )
                }),
            (Value::Array(a), Value::Array(b)) if a.len() == b.len() => a
                .iter()
                .zip(b)
                .enumerate()
                .find_map(|(at, (a, b))| self.difference(&format!("{path}[{at}]"), key, a, b)),
            _ if was == now || only_sizes_moved(key, was, now) => None,
            _ => Some(said(path, was, now)),
        }
    }
}

/// The difference, cut to the stretch around where the two texts part.
fn said(path: &str, was: &Value, now: &Value) -> String {
    let (was, now) = (was.to_string(), now.to_string());
    let same = was
        .chars()
        .zip(now.chars())
        .take_while(|(a, b)| a == b)
        .count();
    let around = |text: &str| -> String {
        text.chars()
            .skip(same.saturating_sub(80))
            .take(200)
            .collect()
    };
    format!(
        "{path}: the release served `{}` and this build serves `{}`",
        around(&was),
        around(&now)
    )
}

/// **A size that moved by the length of an id or a clock time.** Only a key that
/// holds a size, a count the prose states in characters or tokens, or a run of
/// one repeated character a story filled to a measured length.
fn only_sizes_moved(key: &str, was: &Value, now: &Value) -> bool {
    let size_key = [
        "characters",
        "floor",
        "over",
        "over_budget",
        "charter_bytes",
        "bytes_after",
    ]
    .contains(&key)
        || key.starts_with("served_");
    let number = |v: &Value| v.as_u64().or_else(|| v.as_str()?.parse().ok());
    if size_key && let (Some(a), Some(b)) = (number(was), number(now)) {
        return a.abs_diff(b) <= SIZE_SLACK;
    }
    let (Some(was), Some(now)) = (was.as_str(), now.as_str()) else {
        return false;
    };
    let (a, b) = (pieces(was), pieces(now));
    a.len() == b.len()
        && a.iter().zip(&b).all(|(a, b)| match (a, b) {
            (Piece::Size(a), Piece::Size(b)) => a.abs_diff(*b) <= SIZE_SLACK,
            (a, b) => a == b,
        })
}

#[derive(PartialEq, Eq, Debug)]
enum Piece {
    Text(String),
    Size(u64),
}

/// A text as the words around its sizes, and the sizes.
fn pieces(text: &str) -> Vec<Piece> {
    let estimate = text.starts_with('≈');
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut words = String::new();
    let mut at = 0;
    while at < chars.len() {
        let same = chars[at..].iter().take_while(|c| **c == chars[at]).count();
        if same >= 40 {
            words.push(chars[at]);
            out.push(Piece::Text(std::mem::take(&mut words)));
            out.push(Piece::Size(same as u64));
            at += same;
            continue;
        }
        let digits = chars[at..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count();
        if digits > 0 {
            let number: String = chars[at..at + digits].iter().collect();
            let after: String = chars[at + digits..].iter().take(11).collect();
            let size = estimate
                || (digits >= 3
                    && (after.starts_with(" characters") || words.ends_with("carry by ")));
            match number.parse() {
                Ok(n) if size => {
                    out.push(Piece::Text(std::mem::take(&mut words)));
                    out.push(Piece::Size(n));
                }
                _ => words.push_str(&number),
            }
            at += digits;
            continue;
        }
        words.push(chars[at]);
        at += 1;
    }
    out.push(Piece::Text(words));
    out
}

/// One story's two runs, side by side.
struct Story {
    release: BTreeMap<usize, Value>,
    was: Equalizer,
    now: Equalizer,
    allowed: Allowed,
}

impl Story {
    fn new(release: BTreeMap<usize, Value>, allowed: Allowed) -> Story {
        let side = || Equalizer {
            any_order: allowed.any_order.clone(),
            ..Equalizer::default()
        };
        Story {
            release,
            was: side(),
            now: side(),
            allowed,
        }
    }

    fn differs(&mut self, number: usize, exchange: &Value) -> Option<String> {
        if self.allowed.skipped {
            return None;
        }
        let Some(recorded) = self.release.get(&number) else {
            return Some("the release's run of this story did not make this call".into());
        };
        let was = self.allowed.reworded(&self.was.exchange(recorded));
        let now = self.now.exchange(exchange);
        self.allowed.difference("call", "", &was, &now)
    }
}

/// The stories met so far. `None` is a story the release does not have.
static STORIES: LazyLock<Mutex<HashMap<String, Option<Story>>>> = LazyLock::new(Default::default);

/// The release's recording, when this run is given one.
fn baseline() -> Option<PathBuf> {
    let named = std::env::var_os(BASELINE).map(PathBuf::from).or_else(|| {
        std::env::var_os("UPGRADE_FIXTURE_DIR").map(|dir| PathBuf::from(dir).join("answers"))
    })?;
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(named);
    assert!(
        directory.is_dir(),
        "no recording of the release's answers at {}",
        directory.display()
    );
    Some(directory)
}

fn recorded(directory: &std::path::Path, story: &str) -> Option<Story> {
    let file = directory.join(file_of(story));
    let Ok(lines) = std::fs::read_to_string(&file) else {
        eprintln!("answers: the release has no story {story}: nothing to compare");
        return None;
    };
    let release = lines
        .lines()
        .map(|line| {
            let mut exchange: Value = serde_json::from_str(line).expect("a recorded exchange");
            let number = exchange["n"].as_u64().expect("a call number") as usize;
            exchange.as_object_mut().expect("an exchange").remove("n");
            (number, exchange)
        })
        .collect();
    Some(Story::new(release, Allowed::read(WANTED, story)))
}

/// The file one story's exchanges are written to.
pub fn file_of(story: &str) -> String {
    format!("{}.jsonl", story.replace("::", "."))
}

/// Fail the story when this call, or its answer, is not the release's.
pub fn check(story: &str, number: usize, tool: &str, exchange: &Value) {
    let Some(directory) = baseline() else { return };
    let difference = STORIES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry(story.to_string())
        .or_insert_with(|| recorded(&directory, story))
        .as_mut()
        .and_then(|held| held.differs(number, exchange));
    if let Some(difference) = difference {
        panic!(
            "story {story}, call {number} ({tool}) does not answer as the last release did. \
             {difference}. A wanted change goes in \
             crates/jojobot/tests/user_stories/wanted_answer_changes.json with its reason."
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the comparison says about one call served by both builds.
    fn compared(list: &str, was: Value, now: Value) -> Option<String> {
        let release = BTreeMap::from([(1, was)]);
        let mut story = Story::new(release, Allowed::read(list, "alpha::beta"));
        story.differs(1, &now)
    }

    /// An answer as a tool serves it: JSON inside a text block.
    fn served(body: Value) -> Value {
        json!({"content": [{"type": "text", "text": body.to_string()}]})
    }

    fn differs(was: Value, now: Value) -> bool {
        compared("[]", served(was), served(now)).is_some()
    }

    #[test]
    fn a_changed_word_is_seen_and_said() {
        let said = compared(
            "[]",
            served(json!({"how_to_proceed": "read the box"})),
            served(json!({"how_to_proceed": "read the mail"})),
        )
        .expect("a changed word is a difference");
        assert!(said.contains("how_to_proceed"), "{said}");
        assert!(said.contains("box") && said.contains("mail"), "{said}");
    }

    #[test]
    fn drawn_ids_are_equal_and_a_change_beside_them_is_seen() {
        let was = json!({"run": "aaaa11", "note": "Your run is aaaa11.", "session": "cccc11"});
        let now = json!({"run": "bbbb22", "note": "Your run is bbbb22.", "session": "dddd22"});
        assert!(!differs(was.clone(), now.clone()));
        let mut changed = now.clone();
        changed["note"] = json!("Your run was bbbb22.");
        assert!(differs(was.clone(), changed), "a word beside an id");
        let mut other = now;
        other["note"] = json!("Your run is dddd22.");
        assert!(differs(was, other), "the id of another run");
    }

    #[test]
    fn a_token_in_prose_is_equal_and_a_change_beside_it_is_seen() {
        let was = json!({"say": "send override_token: \"702e6e291136c4b3\" again"});
        let now = json!({"say": "send override_token: \"429759d99050f64b\" again"});
        assert!(!differs(was.clone(), now));
        assert!(differs(
            was,
            json!({"say": "send override_token: \"429759d99050f64b\" twice"})
        ));
    }

    #[test]
    fn times_of_day_are_equal_and_days_are_not() {
        let was = json!({"at": "2026-03-01T09:00:00.5Z", "say": "until 2026-03-01 11:00 UTC"});
        let now = json!({"at": "2026-03-01T17:30:01Z", "say": "until 2026-03-01 19:30 UTC"});
        assert!(!differs(was.clone(), now));
        assert!(differs(
            was,
            json!({"at": "2026-03-02T09:00:00.5Z", "say": "until 2026-03-01 11:00 UTC"})
        ));
    }

    #[test]
    fn two_moments_that_were_one_are_seen_apart() {
        let was = json!({"made": "2026-03-01T09:00:00Z", "written": "2026-03-01T09:00:00Z"});
        let now = json!({"made": "2026-03-01T10:00:00Z", "written": "2026-03-01T10:00:01Z"});
        assert!(differs(was, now));
    }

    #[test]
    fn a_size_may_move_by_a_few_characters_and_no_further() {
        let was = json!({"characters": 27041, "count": 4, "say": "cut at 27041 characters"});
        let near = json!({"characters": 27038, "count": 4, "say": "cut at 27038 characters"});
        assert!(!differs(was.clone(), near.clone()));
        for (key, far) in [
            ("characters", json!(27141)),
            ("count", json!(5)),
            ("say", json!("cut at 27141 characters")),
            ("say", json!("cut at 27038 letters")),
        ] {
            let mut changed = near.clone();
            changed[key] = far;
            assert!(differs(was.clone(), changed), "{key}");
        }
    }

    #[test]
    fn a_wanted_rewording_is_let_through_in_its_story_only() {
        let (was, now) = (
            served(json!({"say": "read the box"})),
            served(json!({"say": "read the mail"})),
        );
        let here = r#"[{"reason": "r", "story": "alpha::beta", "was": "box", "now": "mail"}]"#;
        let there = r#"[{"reason": "r", "story": "gamma::beta", "was": "box", "now": "mail"}]"#;
        assert!(compared(here, was.clone(), now.clone()).is_none());
        assert!(compared(there, was, now).is_some());
    }

    #[test]
    fn a_list_in_any_order_still_holds_the_same_items() {
        let list = r#"[{"reason": "r", "key": "results", "allow": "any-order"}]"#;
        let was = served(json!({"results": ["alpha", "beta"], "other": ["alpha", "beta"]}));
        let turned = served(json!({"results": ["beta", "alpha"], "other": ["alpha", "beta"]}));
        let swapped = served(json!({"results": ["beta", "gamma"], "other": ["alpha", "beta"]}));
        let other = served(json!({"results": ["alpha", "beta"], "other": ["beta", "alpha"]}));
        assert!(compared(list, was.clone(), turned).is_none());
        assert!(compared(list, was.clone(), swapped).is_some());
        assert!(compared(list, was, other).is_some());
    }

    /// The names inside a reordered list are numbered in the sorted order, so
    /// moving an item does not move its number.
    #[test]
    fn a_reordered_list_keeps_the_names_inside_it_equal() {
        let list = r#"[{"reason": "r", "key": "objects", "allow": "any-order"}]"#;
        let item = |sid: &str, at: &str, state: &str| json!({"sid": sid, "at": format!("2026-03-01T{at}Z"), "state": state});
        let was = served(json!({"objects": [
            item("aaaa11", "09:00:00", "active"),
            item("cccc11", "09:00:01", "wrapped"),
        ]}));
        let now = served(json!({"objects": [
            item("dddd22", "10:00:01", "wrapped"),
            item("bbbb22", "10:00:00", "active"),
        ]}));
        assert!(compared(list, was.clone(), now).is_none());
        let changed = served(json!({"objects": [
            item("dddd22", "10:00:01", "abandoned"),
            item("bbbb22", "10:00:00", "active"),
        ]}));
        assert!(compared(list, was, changed).is_some());
    }

    /// A name numbered earlier in the story keeps its number as a sort key, so
    /// a reordered list of nothing but names is sorted alike on both sides.
    #[test]
    fn a_reordered_list_of_known_names_is_equal() {
        let list = r#"[{"reason": "r", "key": "ids", "allow": "any-order"}]"#;
        let was = served(json!({
            "box": [{"id": "aaaa11"}, {"id": "cccc11"}, {"id": "eeee11"}],
            "ids": ["aaaa11", "cccc11"],
        }));
        let held = json!([{"id": "bbbb22"}, {"id": "dddd22"}, {"id": "ffff22"}]);
        let turned = served(json!({"box": held, "ids": ["dddd22", "bbbb22"]}));
        assert!(compared(list, was.clone(), turned).is_none());
        let other = served(json!({"box": held, "ids": ["ffff22", "bbbb22"]}));
        assert!(compared(list, was, other).is_some());
    }

    /// Two times given to the minute can be equal by chance in one run and not
    /// in the other.
    #[test]
    fn a_time_given_to_the_minute_is_not_numbered() {
        let was = json!({"a": "until 2026-03-01 11:00 UTC", "b": "until 2026-03-01 11:00 UTC"});
        let now = json!({"a": "until 2026-03-01 12:00 UTC", "b": "until 2026-03-01 12:01 UTC"});
        assert!(!differs(was.clone(), now));
        assert!(differs(
            was,
            json!({"a": "until 2026-03-01 12:00 UTC", "b": "until 2026-03-02 12:00 UTC"})
        ));
    }

    #[test]
    #[should_panic(expected = "states its reason")]
    fn a_wanted_change_with_no_reason_is_refused() {
        Allowed::read(r#"[{"was": "box", "now": "mail"}]"#, "alpha::beta");
    }

    #[test]
    fn a_call_the_release_did_not_make_is_a_difference() {
        let mut story = Story::new(BTreeMap::new(), Allowed::read("[]", "alpha::beta"));
        assert!(story.differs(1, &json!({})).is_some());
    }
}
