//! **One question to the words**: who holds them, whom the memory lets in, and the best first.

use std::collections::{BTreeSet, HashMap};

use super::{FORMER, Key, NAME, Text, Words, class, hits, mark_of, name_forms, stems};
use crate::log::ObjectId;
use crate::log::claims::State as Claims;
use crate::log::mail::{Post, Sender};
use crate::log::projection::Memory;
use crate::mailbox::MessageId;
use crate::mailbox::visibility::{MailReader, MessageVisibility};
use crate::memory::search::relevance::{self, Rank};
use crate::memory::search::{DEFAULT_LIMIT, RankedPage, SearchQuery};
use crate::memory::{Entity, EntityId, MemoryError, guard, guard::MatchReason, kinds};

#[cfg(test)]
thread_local! {
    /// How many places the counts of holders went over on this thread.
    pub(in crate::log) static PLACES_COUNTED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// A question, with the things it names found once.
struct Asked<'a> {
    query: &'a SearchQuery,
    view: &'a Memory,
    /// The thing its claims are about. None when it names one that is not there.
    subject: Option<Option<&'a ObjectId>>,
    /// The texts that may draw the edge it names.
    drawing: Option<BTreeSet<u32>>,
}

impl Words {
    /// **The best hits and how many there are**, all from this one moment.
    pub(crate) fn page(
        &self,
        view: &Memory,
        query: &SearchQuery,
    ) -> Result<RankedPage, MemoryError> {
        query.validate()?;
        // A process that loaded no kinds reads no handle, so every text would be missing.
        if kinds::all().is_empty() {
            return Err(MemoryError::KindsNeverLoaded { attempted: None });
        }
        let claims = &view.claims;
        let asked = Asked {
            query,
            view,
            subject: (query.subject.as_ref()).map(|subject| claims.resolve(subject.as_str())),
            drawing: query.edge.as_ref().map(|edge| {
                let target = claims.resolve(edge.object.as_str());
                target
                    .map(|target| self.naming(claims, target))
                    .unwrap_or_default()
            }),
        };
        let terms = terms_of(query.terms().unwrap_or_default());
        let found = self.found(&asked, &terms);
        let pins = self.named_outright(&asked);
        let outside = |pin: &&Key| !found.iter().any(|(_, number)| self.key(*number) == *pin);
        let total = found.len() + pins.iter().filter(outside).count();

        // A thing its name leads with stands in the ranking too.
        let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
        let found = self.best(view, found, limit + pins.len());
        let ranked = found.iter().map(|number| self.key(*number));
        let mut hits = Vec::new();
        for key in pins.iter().chain(ranked.filter(|key| !pins.contains(key))) {
            if hits.len() == limit {
                break;
            }
            hits.extend(hits::hit(view, key, &terms)?);
        }
        Ok(RankedPage { hits, total })
    }

    /// **The score of a text in a search that has no word**: mail first, then the rarity of the
    /// text's class, as in a search for words. A line of a run is last. The score ranks before
    /// the day, so a claim's day does not decide between two classes.
    fn without_words(&self, number: u32) -> f32 {
        let key = self.key(number);
        match key {
            Key::Letter(_) => f32::MAX,
            Key::Beat(..) => 0.0,
            Key::Thing(_) | Key::Page(_) | Key::Claim(_) => self.rarity(self.classes[class(key)]),
        }
    }

    /// **The best few in their order**: the better rank first, and texts of one rank by what they
    /// are. That is asked only of those that rank with the last one kept or above it.
    pub(super) fn best(&self, view: &Memory, mut found: Vec<(Rank, u32)>, most: usize) -> Vec<u32> {
        if (1..found.len()).contains(&most) {
            let (_, (last, _), _) =
                found.select_nth_unstable_by(most - 1, |a, b| relevance::compare(&b.0, &a.0));
            let last = *last;
            found.retain(|(rank, _)| relevance::compare(rank, &last).is_ge());
        }
        let mut placed: Vec<_> = found
            .into_iter()
            .map(|(rank, number)| (rank, hits::place(view, self.key(number)), number))
            .collect();
        placed.sort_unstable_by(|a, b| relevance::compare(&b.0, &a.0).then_with(|| a.1.cmp(&b.1)));
        let best = placed.into_iter().take(most);
        best.map(|(_, _, number)| number).collect()
    }

    /// Every text the question lets in, with its rank.
    fn found(&self, asked: &Asked<'_>, terms: &[String]) -> Vec<(Rank, u32)> {
        let query = asked.query;
        let mut found: Vec<(Rank, u32)> = Vec::new();
        let mut said = HashMap::new();
        let let_in = |number: u32, places: &[(usize, u64)], score: f32| {
            if asked
                .drawing
                .as_ref()
                .is_some_and(|drawing| !drawing.contains(&number))
            {
                return;
            }
            let (key, text) = &self.texts[number as usize];
            let Some((priority, day)) = self.lets_in(asked, key, text) else {
                return;
            };
            // **Mail in a search that has no word goes newest first.** Its moment is its day,
            // which is later than the day of any claim, so a chosen clock leaves it first.
            let day = match key {
                Key::Letter(id) if terms.is_empty() => sent(asked.view, id),
                _ => day,
            };
            let rank = relevance::rank(priority, places, score, day, query.clock.is_some());
            // Two entries of a run that say the same are one hit.
            if let Key::Beat(run, at) = key
                && let Ok(held) = asked.view.sessions.written(&run.0)
            {
                let twin = *said
                    .entry((run, &held.entries[*at].text))
                    .or_insert(found.len());
                if let Some(held) = found.get_mut(twin) {
                    if relevance::compare(&rank, &held.0).is_gt() {
                        *held = (rank, number);
                    }
                    return;
                }
            }
            found.push((rank, number));
        };
        if terms.is_empty() {
            let mut let_in = let_in;
            match &asked.drawing {
                Some(drawing) => drawing
                    .iter()
                    .for_each(|number| let_in(*number, &[], self.without_words(*number))),
                None => self
                    .numbers
                    .values()
                    .for_each(|number| let_in(*number, &[], self.without_words(*number))),
            }
        } else {
            // A handle is an address: its kind alone would let in every thing of the kind.
            let wanted = if query.names_a_handle() {
                terms.len()
            } else {
                terms.len().div_ceil(2)
            };
            let terms: Vec<_> = terms.iter().map(|term| (term.as_str(), 1.0)).collect();
            // A hit's class counts in its score: the fewer the texts of a class, the more
            // one of them scores, so a thing stands before a claim that mentions its name.
            let weight = self.classes.map(|texts| self.rarity(texts));
            let mut boxes = HashMap::new();
            let mut let_in = let_in;
            self.holding(
                &terms,
                wanted,
                query.include_history,
                |number, places, score| {
                    let key = self.key(number);
                    let mail = match key {
                        Key::Letter(id) => self.for_its_box(asked, id, &mut boxes),
                        _ => 0.0,
                    };
                    let_in(number, places, score + weight[class(key)] + mail);
                },
            );
        }
        found
    }

    /// **What its box adds to the score of a message**: the fewer the messages, the more. It is
    /// added for reading the box, and again, with the rarity of the sender, for having sent the
    /// message. A grader reads every box and no box counts for it.
    ///
    /// Only a message names a box and a sender, so both count for less the fewer of the texts
    /// are messages, as the last release counted a word of a field that few texts have.
    fn for_its_box(
        &self,
        asked: &Asked<'_>,
        id: &MessageId,
        counted: &mut HashMap<(ObjectId, bool), f32>,
    ) -> f32 {
        let Some(reader @ MailReader::Bot { caller, .. }) = asked.query.mail.as_ref() else {
            return 0.0;
        };
        let post = Post::from(asked.view);
        let Some(letter) = post.mail.letter(id) else {
            return 0.0;
        };
        let Some(message) = post.message(letter) else {
            return 0.0;
        };
        // The place of a message in the counts by [`class`].
        let letters = self.classes[class(&Key::Letter(id.clone()))];
        let texts_to_one = self.numbers.len() as f32 / letters.max(1) as f32;
        let among_all = 2.2 / (1.3 + 0.9 * texts_to_one);
        let mut rarity_of = |object: &ObjectId, sent: bool| {
            *counted.entry((object.clone(), sent)).or_insert_with(|| {
                let mark = mark_of(object);
                let naming = self.holders(&mark, false);
                let letters = naming.filter_map(|number| match self.key(number) {
                    Key::Letter(id) => post.mail.letter(id),
                    _ => None,
                });
                let theirs = letters.filter(|letter| match sent {
                    true => matches!(&letter.posted.sender, Sender::Object(by) if by == object),
                    false => letter.posted.recipient == *object,
                });
                among_all * self.rarity(theirs.count())
            })
        };
        let in_box = rarity_of(&letter.posted.recipient, false);
        let mut score = 0.0;
        if reader.reads_all_of(&message.to) {
            score += in_box;
        }
        if let Sender::Object(by) = &letter.posted.sender
            && message.sender == caller.as_str()
        {
            score += rarity_of(by, true) + in_box;
        }
        score
    }

    /// Hands over each text that holds enough of the words, where, and how much it counts for. A
    /// word comes with its weight in the question.
    pub(super) fn holding(
        &self,
        terms: &[(&str, f32)],
        wanted: usize,
        former: bool,
        mut hand: impl FnMut(u32, &[(usize, u64)], f32),
    ) {
        let mean = self.length as f32 / self.numbers.len().max(1) as f32;
        let mut lists: Vec<_> = terms
            .iter()
            .map(|(term, weight)| {
                let rarity = self.rarity(self.holders(term, former).count());
                (self.places_of(term), weight * rarity)
            })
            .collect();
        let mut places = Vec::new();
        // The lists stand in the order of the texts, so the lowest head is the next text.
        while let Some(number) = lists
            .iter()
            .filter_map(|(list, _)| Some(list.first()?.0))
            .min()
        {
            places.clear();
            let (mut held, mut score) = (0, 0.0);
            let long = self.texts[number as usize].1.length as f32 / mean;
            for (at, (list, rarity)) in lists.iter_mut().enumerate() {
                let here = list.iter().take_while(|place| place.0 == number).count();
                let (here, rest) = list.split_at(here);
                *list = rest;
                let before = places.len();
                let shown = here.iter().filter(|place| former || place.1 < FORMER);
                places.extend(shown.map(|place| (at, u64::from(place.1))));
                let times = (places.len() - before) as f32;
                held += usize::from(times > 0.0);
                score += *rarity * times * 2.2 / (times + 1.2 * (0.25 + 0.75 * long));
            }
            if held >= wanted.max(1) {
                places.sort_unstable_by_key(|(_, place)| *place);
                hand(number, &places, score);
            }
        }
    }

    /// The texts that hold a word, each once. The places of a text stand together, and what it
    /// says now stands before what it said.
    pub(super) fn holders(&self, word: &str, former: bool) -> impl Iterator<Item = u32> {
        let texts = self.places_of(word).chunk_by(|a, b| a.0 == b.0);
        #[cfg(test)]
        let texts = texts.inspect(|places| PLACES_COUNTED.set(PLACES_COUNTED.get() + places.len()));
        texts
            .filter(move |places| former || places[0].1 < FORMER)
            .map(|places| places[0].0)
    }

    pub(super) fn rarity(&self, held: usize) -> f32 {
        let (texts, held) = (self.numbers.len() as f32, held as f32);
        (1.0 + (texts - held + 0.5) / (held + 0.5)).ln()
    }

    /// **Whether the question lets a text in**, with what kind of an answer it is and its day.
    fn lets_in(&self, asked: &Asked<'_>, key: &Key, text: &Text) -> Option<(u64, u64)> {
        let (query, claims) = (asked.query, &asked.view.claims);
        let of_kind = |object: &ObjectId| {
            let kind = || claims.own_handle(object).and_then(|handle| handle.kind());
            query.kind.is_none() || kind() == query.kind
        };
        let claims_only = query.is_fact_scoped();
        let texts_only = !claims_only && query.typed.is_none();
        let ok = match key {
            Key::Thing(object) => !claims_only && of_kind(object) && answers(claims, object, query),
            Key::Page(object) => texts_only && of_kind(object),
            Key::Letter(id) => {
                let post = Post::from(asked.view);
                let reader = query.mail.as_ref();
                let reader = reader.filter(|_| texts_only && query.kind.is_none())?;
                // A message that was set aside is served to nobody.
                let letter = post.mail.letter(id)?;
                post.message(letter)?;
                post.seen_by(reader, letter) == MessageVisibility::Readable
            }
            Key::Beat(run, _) => {
                let run = asked.view.sessions.written(&run.0).ok()?;
                let own = query.asked_by.as_ref() == Some(&claims.called(&run.bot));
                let ok = own && texts_only && query.kind.is_none();
                return ok.then_some((relevance::SESSION, 0));
            }
            Key::Claim(record) => {
                let claim = &claims.record(record)?.claim;
                let home = || claims.survivor(&claim.home);
                let ok = query.typed.is_none()
                    && match query.status {
                        Some(status) => claim.status == status,
                        None => self.stands(record, claim.status),
                    }
                    && (query.include_review_marks || !text.bookkeeping)
                    && query
                        .provenance
                        .is_none_or(|asked| claim.provenance == asked)
                    && query.standing.is_none_or(|asked| claim.standing == asked)
                    && asked.subject.is_none_or(|subject| subject == Some(home()))
                    && (query.kind.is_none() || of_kind(home()))
                    && (query.edge.is_none() || hits::draws(claims, record, query));
                let day =
                    relevance::day(claim.recorded_at, claim.attributes.happened_at, query.clock);
                let kind = relevance::claim_priority(claim.status, claim.derived_from.is_some());
                return ok.then_some((kind, day));
            }
        };
        ok.then_some((relevance::CURRENT, 0))
    }

    /// **The things the question names outright**, strongest first, by the write guard's own
    /// rule, so "the same name" means one thing here. A name with a slip in it names nothing.
    fn named_outright(&self, asked: &Asked<'_>) -> Vec<Key> {
        let (query, claims) = (asked.query, &asked.view.claims);
        let Some(text) = query.terms().filter(|_| !query.is_fact_scoped()) else {
            return Vec::new();
        };
        let holders =
            name_forms(text).flat_map(|form| self.places_of(&format!("{NAME}{form}")).iter());
        let wearers: BTreeSet<_> = holders.map(|(number, _)| self.key(*number)).collect();
        let rows: Vec<Entity> = wearers
            .into_iter()
            .filter_map(|key| match key {
                Key::Thing(object) if answers(claims, object, query) => {
                    claims.entity(&claims.own_handle(object)?)
                }
                _ => None,
            })
            .collect();
        let same = |reason: &MatchReason| {
            use MatchReason::{ExactHandle, SameName, SameNameOtherKind};
            matches!(reason, ExactHandle | SameName | SameNameOtherKind)
        };
        guard::screen(&EntityId(text.to_string()), &[text], &rows)
            .into_iter()
            .filter(|found| same(&found.reason) && query.kind.is_none_or(|kind| kind == found.kind))
            .filter_map(|found| {
                claims
                    .resolve(found.handle.as_str())
                    .cloned()
                    .map(Key::Thing)
            })
            .collect()
    }
}

/// When a message was sent, as a rank's day.
fn sent(view: &Memory, id: &MessageId) -> u64 {
    let letter = view.mail.letter(id);
    letter.map_or(0, |letter| {
        u64::try_from(letter.posted.sent_at.as_microsecond()).unwrap_or(0)
    })
}

/// The words of a question, each once.
pub(super) fn terms_of(text: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for (word, _) in stems::of(text) {
        if !terms.contains(&word) {
            terms.push(word);
        }
    }
    terms
}

/// Whether what a thing holds answers the type the question names, when it names one.
fn answers(claims: &Claims, object: &ObjectId, query: &SearchQuery) -> bool {
    let Some((declared, whole)) = &query.typed else {
        return true;
    };
    let handle = claims.own_handle(object);
    let fields = handle.and_then(|handle| claims.fields_of(&handle).ok());
    let found = fields.and_then(|fields| declared.matched_by(&fields));
    found.is_some_and(|found| !whole || found.complete())
}
