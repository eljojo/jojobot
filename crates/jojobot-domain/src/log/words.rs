//! **The words of the memory**: which texts hold a word, and where in them. It is one more index
//! of the one memory, and a question brings it level: the index asks the moment it answers from
//! what changed since the last one it read, and reads those texts again. Nobody tells it.
//!
//! It knows words and places and nothing else. What a question filters by is asked of the memory.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use super::claims::{State as Claims, supply};
use super::mail::{Post, Sender};
use super::projection::Memory;
use super::sessions::Run;
use super::shared_map::changed;
use super::{ObjectId, RecordId, RunId};
use crate::mailbox::{MessageId, box_name};
use crate::memory::{self as memory, EntityId, FactStatus, guard, mention};

mod hits;
mod page;
mod related;
mod stems;

#[cfg(test)]
pub(in crate::log) use page::PLACES_COUNTED;
#[cfg(test)]
mod tests;

/// **One text that a search finds.**
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Key {
    /// A thing by its names.
    Thing(ObjectId),
    Claim(RecordId),
    /// What a thing's page says.
    Page(ObjectId),
    Letter(MessageId),
    /// An entry of a run, by its place.
    Beat(RunId, usize),
}

/// A word of the index, by its number. The hidden words begin with a sign that no word of a
/// text holds.
type Word = usize;
/// One place of a word: the text, and where in it.
type Place = (u32, u32);

/// Where the earlier wordings of a claim begin among its places.
const FORMER: u32 = 1 << 24;

#[derive(Default)]
struct Text {
    /// Its distinct words, to take it out by.
    words: Vec<u32>,
    /// How many words it says now.
    length: u32,
    /// jojobot's own bookkeeping, left out unless asked for.
    bookkeeping: bool,
}

#[derive(Default)]
pub struct Words {
    /// The moment the index is level with.
    level: Memory,
    numbers: HashMap<Key, u32>,
    /// The texts, each at its number. One that was taken out leaves its place unused.
    texts: Vec<(Key, Text)>,
    words: HashMap<String, Word>,
    /// The word of each spelling met so far.
    spelled: HashMap<String, Word>,
    /// Where each word is, in the order of the texts.
    places: Vec<Vec<Place>>,
    length: u64,
    /// How many texts there are of each class, by [`class`].
    classes: [usize; 5],
    /// The claims taken back as never true.
    taken_back: HashSet<RecordId>,
}

/// What the index keeps of one text, as the memory says it.
#[derive(Default)]
struct Read {
    now: String,
    former: String,
    hidden: Vec<String>,
    bookkeeping: bool,
}

/// **The one index, shared by the questions.** The first question after a write brings it level
/// alone, and those that find it level read it side by side.
/// The class of the hit a text is: a thing, its page, a claim, a message or a line of a run.
fn class(key: &Key) -> usize {
    match key {
        Key::Thing(_) => 0,
        Key::Page(_) => 1,
        Key::Claim(_) => 2,
        Key::Letter(_) => 3,
        Key::Beat(..) => 4,
    }
}

#[derive(Default)]
pub struct Index {
    words: RwLock<Words>,
    /// Held by the one that brings it level, so that those who wait for it find it level and do
    /// not each wait for every reader.
    turn: Mutex<()>,
}

impl Index {
    /// The index level with a moment, and how many texts were read for that.
    pub(crate) fn at(&self, view: &Memory) -> (RwLockReadGuard<'_, Words>, usize) {
        let level = || self.words.read().ok().filter(|words| words.is_level(view));
        if let Some(words) = level() {
            return (words, 0);
        }
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(words) = level() {
            return (words, 0);
        }
        let mut words = self.words.write().unwrap_or_else(|failed| {
            // A question that failed left it half read: it is begun again.
            self.words.clear_poison();
            let mut words = failed.into_inner();
            *words = Words::default();
            words
        });
        let again = words.level(view);
        (RwLockWriteGuard::downgrade(words), again)
    }
}

impl Words {
    /// Whether nothing that a text is read from changed since the index was brought level.
    fn is_level(&self, view: &Memory) -> bool {
        let (was, is) = (&self.level.claims, &view.claims);
        was.addresses.ptr_eq(&is.addresses)
            && was.redirects.ptr_eq(&is.redirects)
            && was.objects.ptr_eq(&is.objects)
            && was.records.ptr_eq(&is.records)
            && self.level.mail.letters.ptr_eq(&view.mail.letters)
            && self.level.sessions.runs.ptr_eq(&view.sessions.runs)
    }

    /// **Bring the index level with a moment**: what changed since the last one is read again.
    /// The answer is how many texts that was.
    fn level(&mut self, view: &Memory) -> usize {
        let before = std::mem::replace(&mut self.level, view.clone());
        let mut stale = BTreeSet::new();
        // Another name is another word in every text that names the thing.
        let mut renamed: BTreeSet<ObjectId> = BTreeSet::new();
        renamed.extend(
            changed(&before.claims.addresses, &view.claims.addresses).flat_map(|spelling| {
                let of = |claims: &Claims| claims.addresses.get(spelling).cloned();
                [of(&before.claims), of(&view.claims)].into_iter().flatten()
            }),
        );
        renamed.extend(changed(&before.claims.redirects, &view.claims.redirects).cloned());
        let objects = changed(&before.claims.objects, &view.claims.objects);
        let mut things: BTreeSet<&ObjectId> = objects.collect();
        stale.extend(things.iter().map(|object| Key::Page((*object).clone())));
        for record in changed(&before.claims.records, &view.claims.records) {
            stale.insert(Key::Claim(record.clone()));
            // A thing that the build ships is given a name of its own by a claim.
            let held = view.claims.record(record);
            things.extend(held.map(|held| view.claims.survivor(&held.claim.home)));
        }
        for object in things {
            stale.insert(Key::Thing(object.clone()));
            let labels = |claims: &Claims| {
                let thing = claims.entity(&claims.own_handle(object)?)?;
                Some((thing.name, thing.aliases))
            };
            if labels(&before.claims) != labels(&view.claims) {
                renamed.insert(object.clone());
            }
        }
        for object in &renamed {
            // Whatever was merged into it before is read with the survivor's name too.
            let survivor = view.claims.survivor(object);
            let naming = self.naming(&view.claims, survivor).into_iter();
            stale.extend(naming.map(|number| self.key(number).clone()));
            let homed = view.claims.records_homed_on(survivor);
            stale.extend(homed.into_iter().cloned().map(Key::Claim));
            stale.extend([Key::Thing(object.clone()), Key::Page(object.clone())]);
        }
        let letters = changed(&before.mail.letters, &view.mail.letters);
        stale.extend(letters.cloned().map(Key::Letter));
        for run in changed(&before.sessions.runs, &view.sessions.runs) {
            let was = before.sessions.runs.get(run);
            let is = view.sessions.runs.get(run);
            // Each line is found by its words and the focus of the run. Only a line that
            // says something else is read again, unless the run itself reads otherwise.
            let apart = was
                .zip(is)
                .is_none_or(|(was, is)| was.wrote != is.wrote || was.focus != is.focus);
            let line = |run: Option<&Run>, at: usize| {
                run.and_then(|run| run.entries.get(at))
                    .map(|entry| entry.said.text.clone())
            };
            let lines = |run: Option<&Run>| run.map_or(0, |run| run.entries.len());
            stale.extend(
                (0..lines(was).max(lines(is)))
                    .filter(|at| apart || line(was, *at) != line(is, *at))
                    .map(|at| Key::Beat(run.clone(), at)),
            );
        }
        let mut again = 0;
        for key in stale {
            self.take_out(&key);
            if let Some(read) = self.read(view, &key) {
                self.put_in(key, read);
                again += 1;
            }
        }
        again
    }

    /// The claims that name a thing, by their words, their edge, their refs or a key.
    pub(crate) fn claims_naming(&self, view: &Memory, object: &ObjectId) -> BTreeSet<RecordId> {
        let naming = self.naming(&view.claims, object).into_iter();
        let claims = naming.filter_map(|number| match self.key(number) {
            Key::Claim(record) => Some(record.clone()),
            _ => None,
        });
        claims.collect()
    }

    /// The texts that name a thing, or one that was folded into it.
    fn naming(&self, claims: &Claims, object: &ObjectId) -> BTreeSet<u32> {
        let worn = claims.folded_into(object).chain([object]);
        let names = worn.flat_map(|one| {
            let spelled = claims.spellings_of(one).map(|name| format!("{MARK}{name}"));
            spelled.chain([mark_of(one)])
        });
        let marked = names.flat_map(|name| self.places_of(&name));
        let keyed = claims.records_naming(object).into_iter();
        let keyed = keyed.filter_map(|record| self.numbers.get(&Key::Claim(record.clone())));
        marked
            .map(|(number, _)| *number)
            .chain(keyed.copied())
            .collect()
    }

    /// One that was taken back as never true is no answer unless asked for.
    fn stands(&self, record: &RecordId, status: FactStatus) -> bool {
        status == FactStatus::Active || !self.taken_back.contains(record)
    }

    fn places_of(&self, word: &str) -> &[Place] {
        self.words.get(word).map_or(&[], |word| &self.places[*word])
    }

    fn key(&self, number: u32) -> &Key {
        &self.texts[number as usize].0
    }

    fn take_out(&mut self, key: &Key) {
        let Some(number) = self.numbers.remove(key) else {
            return;
        };
        let text = std::mem::take(&mut self.texts[number as usize].1);
        self.length -= u64::from(text.length);
        self.classes[class(key)] -= 1;
        for word in text.words {
            let places = &mut self.places[word as usize];
            let from = places.partition_point(|place| place.0 < number);
            let to = places.partition_point(|place| place.0 <= number);
            places.drain(from..to);
        }
    }

    fn put_in(&mut self, key: Key, read: Read) {
        // The newest text has the highest number, so its places go at the end.
        let number = self.texts.len() as u32;
        let mut held = Vec::new();
        let mut length = 0;
        for (text, first) in [(&read.now, 0), (&read.former, FORMER)] {
            for (spelling, at) in stems::spelled(text).zip(first..) {
                held.push((self.spelling(&text[spelling]), at));
                length += u32::from(at < FORMER);
            }
        }
        for word in read.hidden {
            held.push((self.word(word), 0));
        }
        held.sort_unstable();
        held.dedup();
        for (word, at) in &held {
            self.places[*word].push((number, *at));
        }
        held.dedup_by_key(|(word, _)| *word);
        self.length += u64::from(length);
        let text = Text {
            words: held.into_iter().map(|(word, _)| word as u32).collect(),
            length,
            bookkeeping: read.bookkeeping,
        };
        self.classes[class(&key)] += 1;
        self.numbers.insert(key.clone(), number);
        self.texts.push((key, text));
    }

    fn word(&mut self, word: String) -> Word {
        let next = self.places.len();
        let word = *self.words.entry(word).or_insert(next);
        if word == next {
            self.places.push(Vec::new());
        }
        word
    }

    fn spelling(&mut self, spelling: &str) -> Word {
        if let Some(word) = self.spelled.get(spelling) {
            return *word;
        }
        let word = self.word(stems::stem(spelling));
        self.spelled.insert(spelling.to_string(), word);
        word
    }

    /// **What a text says**, or none for one that no search finds.
    fn read(&mut self, view: &Memory, key: &Key) -> Option<Read> {
        let claims = &view.claims;
        let mut hidden = Vec::new();
        let mut shown = |text: &str| {
            hidden.extend(named_in(text));
            mention::in_words(text, claims)
        };
        Some(match key {
            Key::Thing(object) => {
                // An archived thing is out of the browse, and its claims are not.
                let thing = claims.entity(&claims.own_handle(object)?)?;
                let named = thing.browsable().then(|| thing.labels().join(" "))?;
                let names = std::iter::once(thing.id.as_str()).chain(thing.labels());
                let hidden = names
                    .flat_map(name_forms)
                    .map(|form| format!("{NAME}{form}"));
                Read {
                    now: format!("{} {named} {}", thing.id, thing.kind),
                    hidden: hidden.collect(),
                    ..Read::default()
                }
            }
            Key::Page(object) => {
                let body = claims.objects.get(object)?;
                let own = body.metadata.get("prose").map_or("", String::as_str);
                let page = shown(&claims.layered_prose(object, own));
                if page.trim().is_empty() {
                    return None;
                }
                // A merge leaves the page with the thing it was written on.
                let named = claims.row_worn_by(object)?.name;
                let now = format!("{named} {page}");
                Read {
                    now,
                    hidden,
                    ..Read::default()
                }
            }
            Key::Claim(record) => {
                let held = claims.record(record)?;
                // No read serves the build's own records, nor a claim that a merge left behind.
                let home = &held.claim.home;
                if supply::is_defaults(record) || claims.survivor(home) != home {
                    return None;
                }
                let fact = claims.fact(record)?;
                if let Some(target) = fact.retracts().and_then(|at| claims.claim_at(at)) {
                    self.taken_back.insert(target.record);
                }
                // A section of a document carries its own words only.
                let home = claims.entity(&fact.subject)?;
                let named = match memory::entries::is_placed(&fact) {
                    true => String::new(),
                    false => home.labels().join(" "),
                };
                let details = shown(fact.details.as_deref().unwrap_or_default());
                let now = format!(
                    "{} {details} {} {named}",
                    shown(&fact.content),
                    fact.subject
                );
                let earlier = held
                    .history
                    .iter()
                    .take(held.history.len().saturating_sub(1));
                let former = earlier.map(|write| shown(&write.body(&held.claim).content));
                let former = former.collect::<Vec<_>>().join(" ");
                let drawn = held.claim.edge.iter().map(|(_, object)| object);
                hidden.extend(drawn.chain(&held.claim.refs).map(mark_of));
                let own = |key: &str| fact.fields.contains_key(key);
                let bookkeeping =
                    own(memory::review::REVIEW_MARK) || own(memory::RELEASE_NOTES_TOLD);
                Read {
                    now,
                    former,
                    hidden,
                    bookkeeping,
                }
            }
            Key::Letter(id) => {
                let post = Post::from(view);
                let message = post.message(post.mail.letter(id)?)?;
                // What a person is sent is read by nobody who asks here.
                if message.to.kind() != Some(memory::EntityKind::BOT) {
                    return None;
                }
                let letter = &post.mail.letter(id)?.posted;
                let (body, subject) = (shown(&letter.body), letter.subject.as_deref());
                let subject = shown(subject.unwrap_or_default());
                // It is found by the names of who sent it and who has it, as they are now.
                hidden.push(mark_of(&letter.recipient));
                if let Sender::Object(sender) = &letter.sender {
                    hidden.push(mark_of(sender));
                }
                let now = format!(
                    "{subject} {body} {} {}",
                    message.sender,
                    box_name(&message.to)
                );
                Read {
                    now,
                    hidden,
                    ..Read::default()
                }
            }
            Key::Beat(run, at) => {
                let run = view.sessions.written(&run.0).ok()?;
                let now = format!(
                    "{} {}",
                    shown(&run.entries.get(*at)?.text),
                    shown(&run.focus)
                );
                Read {
                    now,
                    hidden,
                    ..Read::default()
                }
            }
        })
    }
}

/// The hidden word of a text that names a thing.
const MARK: char = '@';
/// The hidden word of a thing for each form of its names.
const NAME: char = '=';

/// The names a text gives a thing by, stored or as they were typed.
fn named_in(text: &str) -> impl Iterator<Item = String> {
    let in_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':');
    text.split('@').skip(1).filter_map(move |after| {
        let (stored, name) = match after.strip_prefix('#') {
            Some(id) => (true, id),
            None => (false, after),
        };
        let name = name.split(|c| !in_name(c)).next()?;
        let name = name.trim_end_matches(|c| c == ':' || !stored && matches!(c, '-' | '_'));
        (!name.is_empty()).then(|| format!("{MARK}{name}"))
    })
}

fn mark_of(object: &ObjectId) -> String {
    format!("{MARK}{}", object.0)
}

/// **The forms two names are compared in**, as the write guard compares them: the words as
/// written, the slug of a handle, the folded name and the handle that name would be given.
fn name_forms(name: &str) -> impl Iterator<Item = String> + use<> {
    let folded = guard::normalize_name(name);
    let slug = EntityId(name.to_string()).slug().to_string();
    let forms = [name.to_string(), slug, guard::slugify(&folded), folded];
    forms.into_iter().filter(|form| !form.is_empty())
}
