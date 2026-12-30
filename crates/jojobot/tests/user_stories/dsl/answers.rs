//! **Whether this build answers the stories' calls as the last release did.**
//!
//! `scripts/compare-release-answers` records the release's stories twice and
//! this build's stories once, on one day, and runs the comparison here. It
//! records a story that differs up to eight more times. At each place this build
//! serves what one of the release's own recordings served there, or it differs. Both sides are made equal where every run differs, and nowhere else:
//! drawn ids, port numbers, clock times and the sizes those move. Ids are
//! numbered in the order they are compared, so an answer that names another
//! thing still differs. Days are not made equal.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Names the directory of the recordings: `release`, `again`, `build` and the
/// release's further ones `again2` to `again9`, with the stories left out named
/// one a line in `left_out`.
const COMPARE: &str = "ANSWERS_COMPARE";

/// The wanted changes, each with its reason.
const WANTED: &str = include_str!("../wanted_answer_changes.json");
/// The list for a comparison with a starting commit, which has the same stories.
const WANTED_FROM_START: &str = include_str!("../wanted_answer_changes_start.json");

/// How far a size may move: ids and clock times are not all one length.
const SIZE_SLACK: u64 = 64;

/// A time shown to the minute may round to the next one.
const MINUTE_SLACK: i64 = 1;

/// The alphabet a drawn handle uses.
const DRAWN: &str = "0123456789abcdefghjkmnpqrstvwxyz";

/// The keys that serve a story's own words as often as a drawn id. A word
/// under one is an id only with its kind's prefix or a digit; an id of letters
/// alone is known when an id key has served it.
const MIXED_KEYS: &[&str] = &["attempted", "key", "query", "to", "value"];

/// The keys a server-drawn id is served under.
const ID_KEYS: &[&str] = &[
    "answered",
    "challenge",
    "code",
    "code_hash",
    "entry",
    "handle",
    "holder",
    "id",
    "ids",
    "in_reply_to",
    "message",
    "message_id",
    "offer_code",
    "on",
    "override_token",
    "resume",
    "run",
    "session",
    "sid",
    "story_entry",
    "superseded_by",
    "supersedes",
    "tick_session",
    "took_over_from",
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
    /// The minute the call was made in, counted from 1970.
    at: Option<i64>,
}

impl Equalizer {
    /// Takes in what the id keys of one call hold, without numbering it. A story may
    /// search for a code before the call that sends it under an id key.
    fn learn(&mut self, exchange: &Value) {
        self.harvest("", &parsed(exchange));
    }

    /// What an item of a list is wherever it stands: its ids number from its own start.
    fn blind(&self, item: &Value) -> String {
        let mut alone = Equalizer {
            drawn: self.drawn.clone(),
            ..Equalizer::default()
        };
        alone.value(item).to_string()
    }

    fn exchange(&mut self, exchange: &Value) -> Value {
        let mut parsed = parsed(exchange);
        self.at = parsed
            .as_object_mut()
            .and_then(|call| call.remove("at"))
            .and_then(|at| at.as_i64())
            .map(|seconds| seconds / 60);
        self.harvest("", &parsed);
        self.value(&parsed)
    }

    fn harvest(&mut self, key: &str, value: &Value) {
        match value {
            Value::Object(map) => map.iter().for_each(|(k, v)| self.harvest(k, v)),
            Value::Array(items) => items.iter().for_each(|v| self.harvest(key, v)),
            Value::String(text) if ID_KEYS.contains(&key) || MIXED_KEYS.contains(&key) => {
                let bare = ["session:", "challenge:", "voucher:", "sk-", "wc-", "wh-"]
                    .iter()
                    .fold(text.as_str(), |rest, prefix| {
                        rest.strip_prefix(prefix).unwrap_or(rest)
                    });
                let own_word = MIXED_KEYS.contains(&key)
                    && bare == text
                    && (!bare.chars().any(|c| c.is_ascii_digit())
                        || bare.chars().all(|c| c.is_ascii_digit()));
                if !own_word && [6, 8, 12, 16, 26].iter().any(|len| drawn(bare, *len)) {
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

    fn value(&mut self, value: &Value) -> Value {
        match value {
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| {
                        let (name, mut value) = (self.text(k), self.value(v));
                        if k == "quarantined" {
                            sorted_quarantined(&mut value);
                        }
                        (name, value)
                    })
                    .collect(),
            ),
            Value::Array(items) => Value::Array(items.iter().map(|v| self.value(v)).collect()),
            Value::String(text) => Value::String(self.text(text)),
            other => other.clone(),
        }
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
                // To the minute, two moments of one run are equal by chance, so
                // it reads as its distance from the call.
                if len == "0000-00-00T00:00".len() {
                    let away = self.at.map(|call| minute_of(&text[at..at + len]) - call);
                    out.push_str(&text[copied..at + 11]);
                    match away {
                        Some(away) if away.abs() <= 24 * 60 => {
                            out.push_str(&format!("<t{away:+}m>"));
                        }
                        _ => out.push_str("<t>"),
                    }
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
                // Which moment it is says nothing of how long a lease lasts.
                if let Some(call) = self.at {
                    let away = minute_of(&text[at..at + len]) - call;
                    if away.abs() <= 24 * 60 {
                        out.push_str(&format!("<t{away:+}m>"));
                    }
                }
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

/// `YYYY-MM-DDThh:mm` as minutes counted from 1970.
fn minute_of(shown: &str) -> i64 {
    let part = |from: usize, to: usize| shown[from..to].parse::<i64>().unwrap_or_default();
    let (month, day) = (part(5, 7), part(8, 10));
    let year = part(0, 4) - i64::from(month <= 2);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = year.div_euclid(400) * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year
        - 719_468;
    days * 24 * 60 + part(11, 13) * 60 + part(14, 16)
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

/// A box serves its quarantined ids in the order of the ids, which are drawn, so the
/// order says nothing. They are put in the order of their numbers.
fn sorted_quarantined(quarantined: &mut Value) {
    if let Some(Value::Array(ids)) = quarantined.get_mut("ids") {
        ids.sort_by_key(Value::to_string);
    }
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

/// Puts the search hits and built-on claims that `tied` names in the order of their
/// addresses, in the places they hold. Every other one stays where it is.
fn in_one_order(value: &mut Value, tied: &[String]) {
    match value {
        Value::Object(map) => {
            if let Some(Value::Array(hits)) = map.get_mut("results") {
                order_named(hits, tied);
            }
            if let Some(Value::Array(claims)) = map
                .get_mut("built_on")
                .and_then(|walk| walk.get_mut("claims"))
            {
                order_named(claims, tied);
            }
            map.values_mut().for_each(|value| in_one_order(value, tied));
        }
        Value::Array(items) => items.iter_mut().for_each(|item| in_one_order(item, tied)),
        _ => {}
    }
}

fn order_named(hits: &mut [Value], tied: &[String]) {
    // A claim is named by its address, and a thing's hit by its handle.
    let name = |hit: &Value| {
        let name = hit["address"].as_str().or(hit["id"].as_str());
        name.unwrap_or_default().to_string()
    };
    let named = |hit: &Value| tied.contains(&name(hit));
    let places: Vec<usize> = (0..hits.len()).filter(|&at| named(&hits[at])).collect();
    let mut held: Vec<Value> = places.iter().map(|&at| hits[at].clone()).collect();
    held.sort_by_key(name);
    for (at, hit) in places.into_iter().zip(held) {
        hits[at] = hit;
    }
}

/// **A list's order counts only where the release agrees with itself.** `sides` holds one
/// value from each of the release's `parents` recordings, then the build's. Where two of the
/// release's hold the same items in different orders, the list is put in one order on every
/// side. This runs before the ids are numbered, so they number alike.
fn order_that_counts(mut sides: Vec<(&Equalizer, &mut Value)>, parents: usize) {
    let lists: Vec<Vec<String>> = sides[..parents]
        .iter()
        .filter_map(|(side, value)| {
            let items = value.as_array()?;
            Some(items.iter().map(|item| side.blind(item)).collect())
        })
        .collect();
    let same_items = |a: &Vec<String>, b: &Vec<String>| {
        let [mut a, mut b] = [a.clone(), b.clone()];
        a.sort();
        b.sort();
        a == b
    };
    let free = lists.iter().enumerate().any(|(at, list)| {
        lists[at + 1..]
            .iter()
            .any(|other| list != other && same_items(list, other))
    });
    if free {
        for (side, value) in &mut sides {
            if let Some(items) = value.as_array_mut() {
                items.sort_by_cached_key(|item| side.blind(item));
            }
        }
    }
    // Then the values inside, each beside what stands at its place on the other sides.
    let mut inside: BTreeMap<String, Vec<(usize, &Equalizer, &mut Value)>> = BTreeMap::new();
    for (at, (side, value)) in sides.into_iter().enumerate() {
        match value {
            Value::Object(map) => {
                for (key, value) in map.iter_mut() {
                    inside
                        .entry(key.clone())
                        .or_default()
                        .push((at, side, value));
                }
            }
            Value::Array(items) => {
                for (place, value) in items.iter_mut().enumerate() {
                    let place = place.to_string();
                    inside.entry(place).or_default().push((at, side, value));
                }
            }
            _ => {}
        }
    }
    for held in inside.into_values() {
        let parents = held.iter().filter(|(at, ..)| *at < parents).count();
        let sides = held
            .into_iter()
            .map(|(_, side, value)| (side, value))
            .collect();
        order_that_counts(sides, parents);
    }
}

/// The wanted changes that hold for one story.
struct Allowed {
    /// Text the release served, and what it now serves.
    reworded: Vec<(String, String)>,
    /// Keys whose value is not compared.
    ignored: Vec<String>,
    /// A place, and the one pair of values that is equal there.
    counted: Vec<(String, String, String)>,
    /// The whole story is not compared.
    skipped: bool,
    /// Calls of the story whose answer is not compared.
    unanswered: Vec<usize>,
    /// A call of the story, and the names of search hits in it that tie.
    tied: Vec<(usize, Vec<String>)>,
}

impl Allowed {
    fn read(list: &str, story: &str) -> Allowed {
        let entries: Vec<BTreeMap<String, String>> =
            serde_json::from_str(list).expect("the wanted changes are a list of text entries");
        let mut allowed = Allowed {
            reworded: Vec::new(),
            ignored: Vec::new(),
            counted: Vec::new(),
            skipped: false,
            unanswered: Vec::new(),
            tied: Vec::new(),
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
            if let Some(tied) = has("tied") {
                assert!(has("story").is_some(), "a tie names its story: {entry:?}");
                let call = has("call").expect("a tie names its call");
                allowed.tied.push((
                    call.parse().expect("a call's number"),
                    tied.split(", ").map(String::from).collect(),
                ));
                continue;
            }
            if let Some(at) = has("at") {
                let (was, now) = has("was")
                    .zip(has("now"))
                    .expect("a counted pair names what was and what is");
                allowed.counted.push((at.into(), was.into(), now.into()));
                continue;
            }
            match (has("was"), has("now"), has("allow"), has("key")) {
                (Some(was), Some(now), None, None) if !was.is_empty() => {
                    allowed.reworded.push((was.into(), now.into()));
                }
                (None, None, Some("ignored"), Some(key)) => allowed.ignored.push(key.into()),
                (None, None, Some("ignored"), None) if has("story").is_some() => {
                    match has("call") {
                        Some(call) => allowed
                            .unanswered
                            .push(call.parse().expect("a call's number")),
                        None => allowed.skipped = true,
                    }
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

    /// Every difference, as where it is, what the release served and what this
    /// build serves.
    fn differences(&self, path: &str, key: &str, was: &Value, now: &Value, found: &mut Found) {
        // A key that comes or goes is seen, whatever its value may do.
        if self.ignored.iter().any(|ignored| ignored == key)
            && was != "<absent>"
            && now != "<absent>"
        {
            return;
        }
        let pair = (was.to_string(), now.to_string());
        if self.counted.iter().any(|(at, counted_was, counted_now)| {
            path.ends_with(at.as_str()) && (counted_was, counted_now) == (&pair.0, &pair.1)
        }) {
            return;
        }
        match (was, now) {
            (Value::Object(a), Value::Object(b)) => a
                .keys()
                .chain(b.keys().filter(|k| !a.contains_key(*k)))
                .for_each(|k| {
                    let absent = json!("<absent>");
                    self.differences(
                        &format!("{path}.{k}"),
                        k,
                        a.get(k).unwrap_or(&absent),
                        b.get(k).unwrap_or(&absent),
                        found,
                    );
                }),
            (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
                for (at, (a, b)) in a.iter().zip(b).enumerate() {
                    self.differences(&format!("{path}[{at}]"), key, a, b, found);
                }
            }
            _ if was == now || only_sizes_moved(key, was, now) => {}
            _ => found.push((path.to_string(), said(path, was, now))),
        }
    }
}

/// Each difference's place and what to say of it.
type Found = Vec<(String, String)>;

/// Whether `path` is the unstable place or lies inside it.
fn within(path: &str, place: &str) -> bool {
    path.strip_prefix(place)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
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
            (Piece::Minutes(a), Piece::Minutes(b)) => (a - b).abs() <= MINUTE_SLACK,
            (a, b) => a == b,
        })
}

#[derive(PartialEq, Eq, Debug)]
enum Piece {
    Text(String),
    Size(u64),
    /// How far a shown time is from its call.
    Minutes(i64),
}

/// A text as the words around its sizes, and the sizes.
fn pieces(text: &str) -> Vec<Piece> {
    let estimate = text.starts_with('≈');
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut words = String::new();
    let mut at = 0;
    while at < chars.len() {
        if chars[at..].starts_with(&['<', 't'])
            && let Some(end) = chars[at..].iter().position(|c| *c == '>')
        {
            let inside: String = chars[at + 2..at + end].iter().collect();
            if let Some(away) = inside.strip_suffix('m').and_then(|n| n.parse().ok()) {
                out.push(Piece::Text(std::mem::take(&mut words)));
                out.push(Piece::Minutes(away));
                at += end + 1;
                continue;
            }
        }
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

/// One run of one story: its calls by number.
type Calls = BTreeMap<usize, Value>;

/// What one story's three runs say.
#[derive(Default)]
struct Verdict {
    /// Differences nothing accounts for.
    differs: Vec<String>,
    /// Places where this build serves another of the release's recordings than
    /// the first.
    unstable: Vec<String>,
    /// The stories with a difference nothing accounts for.
    stories: BTreeSet<String>,
    /// The stories both sides hold, and those of them that differ.
    shared: usize,
    unlike: usize,
    /// The first difference of a call, as its story and the call's number.
    astray: Option<(String, String)>,
}

/// From how many shared stories on nearly all of them differing means the two
/// sides do not run the same calls.
const ENOUGH_STORIES: usize = 20;
/// The differences the job log gets, the classes it totals, and how wide a line is.
const SHOWN: usize = 100;
const CLASSES: usize = 50;
const WIDTH: usize = 300;

/// The full list of differences, beside the recordings.
const LIST: &str = "differences.txt";
/// Says to the script that there is nothing to record again.
const OUT_OF_STEP: &str = "out_of_step";

impl Verdict {
    /// What to say alone when nine shared stories in ten differ.
    fn out_of_step(&self) -> Option<String> {
        let (story, call) = self.astray.as_ref()?;
        (self.shared >= ENOUGH_STORIES && self.unlike * 10 >= self.shared * 9)
            .then(|| format!("the two sides are out of step at call {call} of story {story}"))
    }
}

fn cut(line: &str) -> String {
    match line.char_indices().nth(WIDTH) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_string(),
    }
}

/// The tool and the place of one difference, without the story and the values.
fn class(line: &str) -> String {
    let said = line.split_once(", ").map_or(line, |(_, rest)| rest);
    let Some((call, rest)) = said.split_once("): ") else {
        return cut(said);
    };
    let tool = call.split_once('(').map_or(call, |(_, tool)| tool);
    let place = rest.split_once(": ").map_or(rest, |(place, _)| place);
    let mut index = false;
    let place: String = place
        .chars()
        .filter(|c| {
            let digit = index && c.is_ascii_digit();
            index = *c == '[' || digit;
            !digit
        })
        .collect();
    cut(&format!("{tool} {place}"))
}

/// **The differences in a bounded number of lines**: how many of each class, the
/// first of them, and how many more the full list holds.
fn told(differs: &[String]) -> String {
    let mut totals: BTreeMap<String, usize> = BTreeMap::new();
    for line in differs {
        *totals.entry(class(line)).or_default() += 1;
    }
    let mut totals: Vec<(String, usize)> = totals.into_iter().collect();
    totals.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut said = vec![format!("by class, {} classes:", totals.len())];
    said.extend(
        totals
            .iter()
            .take(CLASSES)
            .map(|(class, count)| format!("{count} {class}")),
    );
    if totals.len() > CLASSES {
        said.push(format!("and {} more classes", totals.len() - CLASSES));
    }
    said.extend(differs.iter().take(SHOWN).map(|line| cut(line)));
    if differs.len() > SHOWN {
        said.push(format!(
            "and {} more differences; {LIST} holds them all",
            differs.len() - SHOWN
        ));
    }
    said.join("\n")
}

fn compare_story(allowed: &Allowed, release: &Calls, again: &[&Calls], build: &Calls) -> Verdict {
    let mut verdict = Verdict::default();
    if allowed.skipped {
        return verdict;
    }
    let [mut first, mut now] = [(); 2].map(|()| Equalizer::default());
    let mut others: Vec<Equalizer> = again.iter().map(|_| Equalizer::default()).collect();
    let read = |calls: &Calls| -> Calls {
        calls
            .iter()
            .map(|(number, call)| (*number, parsed(call)))
            .collect()
    };
    let (mut release, mut build) = (read(release), read(build));
    let mut again: Vec<Calls> = again.iter().map(|calls| read(calls)).collect();
    release.values().for_each(|call| first.learn(call));
    build.values().for_each(|call| now.learn(call));
    for (side, calls) in others.iter_mut().zip(&again) {
        calls.values().for_each(|call| side.learn(call));
    }
    let numbers: BTreeSet<usize> = release.keys().chain(build.keys()).copied().collect();
    for number in &numbers {
        let mut sides: Vec<(&Equalizer, &mut Value)> = Vec::new();
        sides.extend(release.get_mut(number).map(|call| (&first, call)));
        sides.extend(
            again
                .iter_mut()
                .zip(&others)
                .filter_map(|(calls, side)| Some((side, calls.get_mut(number)?))),
        );
        let parents = sides.len();
        sides.extend(build.get_mut(number).map(|call| (&now, call)));
        order_that_counts(sides, parents);
        let was = release
            .get(number)
            .map(|call| (call, allowed.reworded(&first.exchange(call))));
        let twins: Vec<Option<Value>> = again
            .iter()
            .zip(&mut others)
            .map(|(calls, side)| {
                let call = calls.get(number)?;
                Some(allowed.reworded(&side.exchange(call)))
            })
            .collect();
        let built = build.get(number).map(|call| now.exchange(call));
        // Each side is made equal whole first, so the ids after it number alike.
        let allowed_for_the_call = |mut call: Value| {
            for (_, tied) in allowed.tied.iter().filter(|(of, _)| of == number) {
                in_one_order(&mut call, tied);
            }
            if allowed.unanswered.contains(number)
                && let Some(call) = call.as_object_mut()
            {
                call.remove("answer");
            }
            call
        };
        let was = was.map(|(recorded, was)| (recorded, allowed_for_the_call(was)));
        let twins: Vec<Option<Value>> = twins
            .into_iter()
            .map(|twin| twin.map(allowed_for_the_call))
            .collect();
        let built = built.map(allowed_for_the_call);
        let call = |recorded: &Value| {
            format!(
                "call {number} ({})",
                recorded["tool"].as_str().unwrap_or("?")
            )
        };
        match (was, built) {
            (Some((recorded, was)), Some(built)) => {
                let others: Vec<Found> = twins
                    .iter()
                    .flatten()
                    .map(|twin| {
                        let mut found = Found::new();
                        allowed.differences("call", "", twin, &built, &mut found);
                        found
                    })
                    .collect();
                let mut found = Found::new();
                allowed.differences("call", "", &was, &built, &mut found);
                for (path, said) in found {
                    let line = format!("{}: {said}", call(recorded));
                    let served = others.iter().any(|other| {
                        !other
                            .iter()
                            .any(|(place, _)| within(&path, place) || within(place, &path))
                    });
                    if served {
                        verdict.unstable.push(line);
                    } else {
                        verdict.differs.push(line);
                    }
                }
            }
            (Some((recorded, _)), None) if twins.iter().all(Option::is_some) => {
                verdict.differs.push(format!(
                    "{}: the release made this call and this build's story does not",
                    call(recorded)
                ))
            }
            (None, Some(built))
                if !twins.iter().flatten().any(|twin| {
                    let mut found = Found::new();
                    allowed.differences("call", "", twin, &built, &mut found);
                    found.is_empty()
                }) =>
            {
                verdict.differs.push(format!(
                    "{}: this build's story makes a call the release's did not",
                    call(&built)
                ))
            }
            _ => verdict.unstable.push(format!(
                "call {number}: the release made it in some recordings only"
            )),
        }
    }
    verdict
}

/// The stories one recording holds, by the file each was written to.
fn stories(directory: &Path) -> BTreeMap<String, Calls> {
    let files = std::fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("no recording at {}: {error}", directory.display()));
    files
        .filter_map(|file| {
            let path = file.expect("a recording file").path();
            let story = path.file_name()?.to_str()?.strip_suffix(".jsonl")?;
            let story = story.replace('.', "::");
            let calls = std::fs::read_to_string(&path)
                .expect("a recording reads")
                .lines()
                .map(|line| {
                    let mut exchange: Value =
                        serde_json::from_str(line).expect("a recorded exchange");
                    let number = exchange["n"].as_u64().expect("a call number") as usize;
                    exchange.as_object_mut().expect("an exchange").remove("n");
                    (number, exchange)
                })
                .collect();
            Some((story, calls))
        })
        .collect()
}

/// Every story of the release and of this build, compared.
fn compare(directory: &Path, list: &str) -> Verdict {
    let [release, again, build] =
        ["release", "again", "build"].map(|side| stories(&directory.join(side)));
    let mut again = vec![again];
    again.extend(
        (2..=9)
            .map(|more| directory.join(format!("again{more}")))
            .filter(|side| side.is_dir())
            .map(|side| stories(&side)),
    );
    let left_out = std::fs::read_to_string(directory.join("left_out")).unwrap_or_default();
    let left_out: HashSet<&str> = left_out.lines().collect();
    let names: BTreeSet<&String> = release.keys().chain(build.keys()).collect();
    let mut verdict = Verdict::default();
    for story in names {
        if left_out.contains(story.as_str()) {
            continue;
        }
        let allowed = Allowed::read(list, story);
        let one = match (release.get(story), build.get(story)) {
            (Some(release), Some(build)) => {
                let again: Vec<&Calls> = again.iter().filter_map(|side| side.get(story)).collect();
                compare_story(&allowed, release, &again, build)
            }
            _ if allowed.skipped => continue,
            (Some(_), None) => Verdict {
                differs: vec!["the release has this story and this build does not".into()],
                ..Verdict::default()
            },
            _ => Verdict {
                differs: vec!["this build has this story and the release does not".into()],
                ..Verdict::default()
            },
        };
        if release.contains_key(story) && build.contains_key(story) {
            verdict.shared += 1;
            verdict.unlike += usize::from(!one.differs.is_empty());
        }
        if !one.differs.is_empty() {
            verdict.stories.insert(story.clone());
        }
        if verdict.astray.is_none()
            && let Some((call, _)) = one
                .differs
                .first()
                .and_then(|line| line.strip_prefix("call "))
                .and_then(|rest| rest.split_once(' '))
        {
            verdict.astray = Some((story.clone(), call.trim_end_matches(':').to_string()));
        }
        let named = |line: String| format!("story {story}, {line}");
        verdict.differs.extend(one.differs.into_iter().map(named));
        verdict.unstable.extend(one.unstable.into_iter().map(named));
    }
    verdict
}

/// The comparison itself, which only `scripts/compare-release-answers` asks for.
#[test]
fn the_release_and_this_build_answer_alike() {
    let Some(directory) = std::env::var_os(COMPARE).map(PathBuf::from) else {
        return;
    };
    let (list, name) = match std::env::var_os("ANSWERS_START") {
        Some(_) => (WANTED_FROM_START, "wanted_answer_changes_start.json"),
        None => (WANTED, "wanted_answer_changes.json"),
    };
    if let Err(said) = judge(&directory, list, name) {
        panic!("{said}");
    }
}

/// **One comparison, and what it says.** `Err` is the text the job log gets.
fn judge(directory: &Path, list: &str, name: &str) -> Result<(), String> {
    let verdict = compare(directory, list);
    let write = |file: &str, text: String| {
        std::fs::write(directory.join(file), text).expect("the comparison writes beside its runs");
    };
    if let Some(said) = verdict.out_of_step() {
        write(OUT_OF_STEP, format!("{said}\n"));
        return Err(said);
    }
    println!(
        "places the release differs from itself: {}",
        verdict.unstable.len()
    );
    let stories: String = verdict.stories.iter().map(|s| format!("{s}\n")).collect();
    write("differs", stories);
    let unstable = verdict
        .unstable
        .iter()
        .map(|line| format!("served as another release recording did: {line}\n"));
    let differing = verdict.differs.iter().map(|line| format!("{line}\n"));
    write(LIST, differing.chain(unstable).collect());
    if verdict.differs.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} differences from the earlier build. A wanted change goes in \
         crates/jojobot/tests/user_stories/{name} with its reason.\n{}",
        verdict.differs.len(),
        told(&verdict.differs)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the comparison says about one call served by both builds, with the
    /// release's two recordings alike.
    fn compared(list: &str, was: Value, now: Value) -> Option<String> {
        let release = Calls::from([(1, was)]);
        let allowed = Allowed::read(list, "alpha::beta");
        let build = Calls::from([(1, now)]);
        compare_story(&allowed, &release, &[&release], &build)
            .differs
            .pop()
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

    /// **A box serves its quarantined ids in the order of the ids**, which are drawn,
    /// so their places differ in every run.
    #[test]
    fn the_order_of_quarantined_ids_is_equal_and_another_id_is_seen() {
        let answer = |sent: [&str; 3], quarantined: [&str; 2]| {
            json!({
                "messages": sent.map(|id| json!({"id": id})),
                "quarantined": {"count": 2, "ids": quarantined},
            })
        };
        let [a, b, c] = ["aaaa1111aaaa1111", "bbbb2222bbbb2222", "cccc3333cccc3333"];
        let [d, e, f] = ["dddd4444dddd4444", "eeee5555eeee5555", "ffff6666ffff6666"];
        let was = answer([a, b, c], [a, b]);
        assert!(!differs(was.clone(), answer([d, e, f], [e, d])));
        assert!(differs(was, answer([d, e, f], [f, d])), "another message");
        assert!(
            differs(
                json!({"ids": [a, b], "id": a}),
                json!({"ids": [e, d], "id": d})
            ),
            "the order of any other list of ids"
        );
    }

    /// **Named hits that tie are compared in one order**, in the call named. Another hit
    /// in their places, other words and any other order stay differences.
    #[test]
    fn named_tied_hits_are_equal_in_any_order_and_nothing_else_is() {
        let list = |story: &str, call: &str| {
            json!([{
                "story": story,
                "call": call,
                "tied": "thing:alpha#f1, thing:beta#f1, thing:gamma#f1",
                "reason": "they tie",
            }])
            .to_string()
        };
        let hits = |order: [&str; 4]| {
            served(json!({
                "results": order.map(|name| json!({"address": format!("thing:{name}#f1")})),
                "total": 4,
            }))
        };
        let was = hits(["alpha", "beta", "gamma", "delta"]);
        let turned = hits(["gamma", "alpha", "beta", "delta"]);
        let named = list("alpha::beta", "1");
        assert_eq!(compared(&named, was.clone(), turned.clone()), None);
        for (now, why) in [
            (
                hits(["gamma", "alpha", "delta", "beta"]),
                "a hit that does not tie",
            ),
            (hits(["gamma", "alpha", "omega", "delta"]), "another hit"),
        ] {
            assert!(compared(&named, was.clone(), now).is_some(), "{why}");
        }
        for elsewhere in [list("alpha::gamma", "1"), list("alpha::beta", "2")] {
            assert!(compared(&elsewhere, was.clone(), turned.clone()).is_some());
        }
    }

    /// **A code of letters alone, searched before a later call sends it as a code**, is
    /// drawn all the same, so the ids met after it number as on the other side.
    #[test]
    fn a_word_an_id_key_holds_later_is_drawn_where_it_is_first_searched() {
        let story = |code: &str, run: &str| {
            Calls::from([
                (1, json!({"args": {"query": code}, "answer": {"run": run}})),
                (2, json!({"args": {"code": code}, "answer": {"run": run}})),
            ])
        };
        let allowed = Allowed::read("[]", "alpha::beta");
        let release = story("qwhjzkvm", "aaaa11");
        let build = story("x7rt9qpm", "bbbb22");
        let found = compare_story(&allowed, &release, &[&release], &build).differs;
        assert_eq!(found, Vec::<String>::new());
    }

    /// **The claims built on one claim tie in the release**, which serves those of
    /// two things in any order. A named pair is compared in one order.
    #[test]
    fn named_built_on_claims_are_equal_in_any_order() {
        let list = json!([{
            "story": "alpha::beta",
            "call": "1",
            "tied": "thing:alpha#f1, thing:beta#f1",
            "reason": "they tie",
        }])
        .to_string();
        let claims = |order: [&str; 2]| {
            served(json!({"built_on": {"claims":
                order.map(|name| json!({"address": format!("thing:{name}#f1")}))}}))
        };
        assert_eq!(
            compared(&list, claims(["alpha", "beta"]), claims(["beta", "alpha"])),
            None
        );
        assert!(
            compared(&list, claims(["alpha", "beta"]), claims(["beta", "gamma"])).is_some(),
            "another claim is a difference"
        );
    }

    /// A hit on a thing carries its handle as `id`, and is named by it in a tie.
    #[test]
    fn tied_hits_on_things_are_named_by_their_handle() {
        let list = json!([{
            "story": "alpha::beta",
            "call": "1",
            "tied": "thing:alpha, thing:beta",
            "reason": "they tie",
        }])
        .to_string();
        let hits = |order: [&str; 2]| {
            served(json!({"results": order.map(|name| json!({"id": format!("thing:{name}")}))}))
        };
        assert_eq!(
            compared(&list, hits(["alpha", "beta"]), hits(["beta", "alpha"])),
            None
        );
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

    /// A time shown to the minute reads as its distance from the call.
    #[test]
    fn a_length_shown_to_the_minute_is_seen() {
        // 2026-03-01T09:00:00Z, and two hours later.
        let call = |at: i64, until: &str| json!({"at": at, "say": format!("yours until 2026-03-01 {until} UTC")});
        let was = call(1_772_355_600, "09:45");
        let same = call(1_772_362_800, "11:45");
        let rounded = call(1_772_362_800, "11:46");
        let longer = call(1_772_362_800, "12:00");
        assert!(compared("[]", was.clone(), same).is_none());
        assert!(compared("[]", was.clone(), rounded).is_none());
        assert!(compared("[]", was, longer).is_some());
    }

    #[test]
    fn a_length_between_two_times_with_seconds_is_seen() {
        let call = |at: i64, from: &str, until: &str| json!({"at": at, "claimed": format!("2026-03-01T{from}Z"), "until": format!("2026-03-01T{until}Z")});
        let was = call(1_772_355_600, "09:00:00", "09:45:00");
        assert!(
            compared(
                "[]",
                was.clone(),
                call(1_772_362_800, "11:00:05", "11:45:05")
            )
            .is_none()
        );
        assert!(compared("[]", was, call(1_772_362_800, "11:00:05", "11:30:05")).is_some());
    }

    #[test]
    fn a_word_under_a_key_that_also_holds_ids_is_seen_when_it_changes() {
        for key in ["value", "key", "attempted", "query", "to"] {
            assert!(
                differs(json!({key: "parent"}), json!({key: "rename"})),
                "{key}"
            );
            assert!(
                !differs(json!({key: "aaaa11"}), json!({key: "bbbb22"})),
                "{key}"
            );
            assert!(
                differs(json!({key: "120000"}), json!({key: "130000"})),
                "{key}"
            );
        }
    }

    /// A drawn id can be letters alone, and the two sides must number it alike.
    #[test]
    fn an_id_of_letters_alone_is_equal() {
        let was = json!({"code": "rynsmbcy", "attempted": "wc-rynsmbcy", "id": "aaaa11"});
        let now = json!({"code": "q41hmc1j", "attempted": "wc-q41hmc1j", "id": "bbbb22"});
        assert!(!differs(was, now));
        let was = json!({"attempted": "wc-rynsmbcy"});
        let now = json!({"attempted": "wc-q41hmc1j"});
        assert!(!differs(was, now));
    }

    #[test]
    fn a_wrap_entry_id_is_equal() {
        assert!(!differs(
            json!({"story_entry": "erzmyr3ptvwt"}),
            json!({"story_entry": "351zg53rvzqh"})
        ));
    }

    #[test]
    fn a_port_is_equal_and_a_change_beside_it_is_seen() {
        let was = json!({"say": "open http://127.0.0.1:40001/box now"});
        assert!(!differs(
            was.clone(),
            json!({"say": "open http://127.0.0.1:512/box now"})
        ));
        assert!(differs(
            was,
            json!({"say": "open http://127.0.0.1:512/mail now"})
        ));
    }

    /// Recordings of forty stories, of which this build answers `unlike` another way,
    /// each in `places` places.
    fn recordings(name: &str, unlike: usize, places: usize) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("jojobot-{name}-{}", std::process::id()));
        let answer = |word: &str| {
            let body: serde_json::Map<String, Value> = (0..places)
                .map(|at| (format!("k{at}"), json!(word.repeat(1_000))))
                .collect();
            let call = json!({"n": 1, "tool": "capture", "answer": served(Value::Object(body))});
            format!("{call}\n")
        };
        for side in ["release", "again", "build"] {
            std::fs::create_dir_all(dir.join(side)).unwrap();
            for story in 0..40 {
                let word = if side == "build" && story < unlike {
                    "mail "
                } else {
                    "box "
                };
                let file = dir.join(side).join(format!("alpha.s{story:02}.jsonl"));
                std::fs::write(file, answer(word)).unwrap();
            }
        }
        dir
    }

    #[test]
    fn many_thousand_differences_say_a_bounded_number_of_lines() {
        let dir = recordings("many", 20, 500);
        let said = judge(&dir, "[]", "list.json").expect_err("the builds differ");
        assert!(said.lines().count() <= 200, "{}", said.lines().count());
        let widest = said.lines().map(|line| line.chars().count()).max();
        assert!(widest <= Some(400), "{widest:?}");
        assert!(
            said.contains("10000") && said.contains("9900"),
            "the total and what was left out are said"
        );
        let full = std::fs::read_to_string(dir.join("differences.txt")).unwrap();
        assert_eq!(full.lines().count(), 10_000);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn two_sides_out_of_step_say_one_line_and_no_list() {
        let dir = recordings("astray", 40, 500);
        let said = judge(&dir, "[]", "list.json").expect_err("the builds differ");
        assert_eq!(
            said,
            "the two sides are out of step at call 1 of story alpha::s00"
        );
        assert!(dir.join("out_of_step").is_file());
        assert!(!dir.join("differences.txt").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_counted_pair_is_equal_at_its_place_only() {
        let list = r#"[{"reason": "r", "at": "status_bar.mail_waiting", "was": "4", "now": "5"}]"#;
        let differs = |was: Value, now: Value| compared(list, served(was), served(now)).is_some();
        let waiting = |count: u64| json!({"status_bar": {"mail_waiting": count}});
        assert!(!differs(waiting(4), waiting(5)));
        assert!(differs(waiting(5), waiting(4)));
        assert!(differs(waiting(4), waiting(6)));
        assert!(differs(waiting(1), waiting(2)));
        assert!(differs(waiting(4), json!({"status_bar": {}})));
        assert!(differs(json!({"ticks": 4}), json!({"ticks": 5})));
    }

    #[test]
    fn an_ignored_key_hides_that_key_only() {
        let list = r#"[{"reason": "r", "key": "calls", "allow": "ignored"}]"#;
        let was = served(json!({"calls": 3, "count": 3}));
        assert!(compared(list, was.clone(), served(json!({"calls": 4, "count": 3}))).is_none());
        assert!(compared(list, was.clone(), served(json!({"calls": 3, "count": 4}))).is_some());
        assert!(compared(list, was, served(json!({"count": 3}))).is_some());
    }

    #[test]
    fn a_skipped_story_is_that_story_only() {
        let (was, now) = (
            served(json!({"say": "box"})),
            served(json!({"say": "mail"})),
        );
        let here = r#"[{"reason": "r", "story": "alpha::beta", "allow": "ignored"}]"#;
        let there = r#"[{"reason": "r", "story": "gamma::beta", "allow": "ignored"}]"#;
        assert!(compared(here, was.clone(), now.clone()).is_none());
        assert!(compared(there, was, now).is_some());
    }

    #[test]
    fn a_left_out_answer_hides_that_answer_only() {
        let run = |one: &str, two: &str, asked: &str| {
            let call = |answer: &str| json!({"args": asked, "answer": answer});
            Calls::from([(1, call(one)), (2, call(two))])
        };
        let list = r#"[{"reason": "r", "story": "alpha::beta", "call": "1", "allow": "ignored"}]"#;
        let allowed = Allowed::read(list, "alpha::beta");
        let was = run("box", "read", "open");
        let differs = |build: &Calls| compare_story(&allowed, &was, &[&was], build).differs.len();
        assert_eq!(differs(&run("mail", "read", "open")), 0);
        assert_eq!(differs(&run("mail", "skip", "open")), 1);
        assert_eq!(differs(&run("box", "read", "shut")), 2);
    }

    #[test]
    fn only_the_place_the_release_differs_from_itself_at_is_not_compared() {
        let run = |first: &str, say: &str| {
            Calls::from([(1, served(json!({"found": [first], "say": say})))])
        };
        let allowed = Allowed::read("[]", "alpha::beta");
        let (one, other) = (run("alpha", "read"), run("beta", "read"));
        let verdict = compare_story(&allowed, &one, &[&other], &run("beta", "read"));
        assert!(verdict.differs.is_empty(), "{:?}", verdict.differs);
        assert_eq!(verdict.unstable.len(), 1);
        let verdict = compare_story(&allowed, &one, &[&other], &run("beta", "skip"));
        assert_eq!(verdict.differs.len(), 1, "{:?}", verdict.differs);
        let verdict = compare_story(&allowed, &one, &[&one], &run("beta", "read"));
        assert_eq!(verdict.differs.len(), 1, "{:?}", verdict.differs);
        let verdict = compare_story(&allowed, &one, &[&one, &other], &run("beta", "read"));
        assert!(verdict.differs.is_empty(), "{:?}", verdict.differs);
        // A third value is one no release recording served.
        let verdict = compare_story(&allowed, &one, &[&other], &run("gamma", "read"));
        assert_eq!(verdict.differs.len(), 1, "{:?}", verdict.differs);
    }

    /// **A list's order counts only where the release's own recordings agree on it.**
    /// Where they hold the same items in two orders, the build may serve a third. The
    /// items, their number and every other list still count.
    #[test]
    fn a_list_the_release_orders_two_ways_is_compared_as_a_set() {
        // Each item carries a drawn id, so the order also decides how ids number.
        let run = |held: [&str; 3], kept: [&str; 2], count: u32| {
            let item = |name: &str| json!({"holder": name, "run": format!("{name}{name}1111")});
            Calls::from([(
                1,
                served(json!({
                    "held": {"items": held.map(item), "count": count},
                    "kept": kept,
                })),
            )])
        };
        let allowed = Allowed::read("[]", "alpha::beta");
        let release = run(["aa", "bb", "cc"], ["dd", "ee"], 3);
        let other = run(["bb", "aa", "cc"], ["dd", "ee"], 3);
        let differs = |again: &Calls, build: Calls| {
            compare_story(&allowed, &release, &[again], &build).differs
        };
        // A recording that holds another item says nothing of the order of these.
        let elsewhere = run(["bb", "aa", "ff"], ["dd", "ee"], 3);
        let build = run(["cc", "aa", "bb"], ["dd", "ee"], 3);
        assert!(!differs(&elsewhere, build).is_empty(), "other items");
        // An order neither recording served: no position of it matches one of them.
        let third = run(["cc", "aa", "bb"], ["dd", "ee"], 3);
        assert_eq!(differs(&other, third.clone()), Vec::<String>::new());
        assert!(
            !differs(&release, third).is_empty(),
            "the release agreed on this order"
        );
        for (build, why) in [
            (run(["cc", "aa", "ff"], ["dd", "ee"], 3), "another item"),
            (run(["cc", "aa", "aa"], ["dd", "ee"], 3), "an item twice"),
            (run(["cc", "aa", "bb"], ["dd", "ee"], 4), "another total"),
            (run(["cc", "aa", "bb"], ["ee", "dd"], 3), "another list"),
        ] {
            assert!(!differs(&other, build).is_empty(), "{why}");
        }
    }

    #[test]
    fn a_call_or_a_story_on_one_side_only_is_a_difference() {
        let call = json!({"tool": "search"});
        let one = Calls::from([(1, call.clone())]);
        let two = Calls::from([(1, call.clone()), (2, call)]);
        let allowed = Allowed::read("[]", "alpha::beta");
        assert_eq!(
            compare_story(&allowed, &two, &[&two], &one).differs.len(),
            1
        );
        assert_eq!(
            compare_story(&allowed, &one, &[&one], &two).differs.len(),
            1
        );

        let directory = std::env::temp_dir().join(format!("answers-{}", std::process::id()));
        for (side, story) in [("release", "old"), ("again", "old"), ("build", "new")] {
            let side = directory.join(side);
            std::fs::create_dir_all(&side).expect("a side");
            std::fs::write(side.join(format!("alpha.{story}.jsonl")), "{\"n\":1}\n")
                .expect("a story");
        }
        assert_eq!(compare(&directory, "[]").differs.len(), 2);
        std::fs::write(directory.join("left_out"), "alpha::old\nalpha::new\n").expect("the list");
        assert!(compare(&directory, "[]").differs.is_empty());
        std::fs::remove_dir_all(directory).expect("the scratch goes");
    }

    #[test]
    #[should_panic(expected = "states its reason")]
    fn a_wanted_change_with_no_reason_is_refused() {
        Allowed::read(r#"[{"was": "box", "now": "mail"}]"#, "alpha::beta");
    }
}
