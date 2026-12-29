//! **What each session was served, kept in this process.**
//!
//! Of every entity, claim and message an answer named: how it stood, which parts of it the
//! answer carried, and when a read last showed it. The next answer is made against that
//! ([`crate::held`]), and a creation that landed asks it one question: is this the thing the
//! session was just shown? The near-miss guard compares a creation with the store, so it never
//! sees that it stands beside something the session's own search returned a few calls ago.
//!
//! **It surfaces and never decides** (rules 246, 252): nothing is refused, and the question
//! rides the receipt of the creation once per thing shown. **Nothing is stored.** A restart
//! empties the ledger, and then a note is missed and a thing is served whole, never a wrong one.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::Hash;

use jojobot_domain::log::claims::{ClaimHeld, EntityHeld};
use jojobot_domain::memory::words::words;
use jojobot_domain::memory::{Entity, likeness};

/// **How many things one session holds.** The oldest served goes first. Real sittings were
/// shown a median of 7 distinct things and at most 42, and their claims come on top.
pub(crate) const MAX_HELD_PER_SESSION: usize = 400;

/// How many sessions the ledger holds. The one that has gone longest without an answer that
/// named something goes first.
pub(crate) const MAX_SESSIONS: usize = 512;

/// **What a session holds, by what names it.** An entity by its handle, a claim
/// by its address, a message by its id.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(
    any(test, feature = "testing"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub(crate) enum Held {
    Entity(String),
    Claim(String),
    Message(String),
}

impl Held {
    pub(crate) fn name(&self) -> &str {
        let (Held::Entity(name) | Held::Claim(name) | Held::Message(name)) = self;
        name
    }
}

/// **How a held thing stood when it was served**, to be compared with how it
/// stands now.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    any(test, feature = "testing"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub(crate) enum Version {
    Entity(EntityHeld),
    Claim(ClaimHeld),
    /// The state the message was in, and how many steps it had taken.
    Message(String, usize),
}

/// **One thing as a session was last served it.**
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Served {
    pub(crate) version: Version,
    /// The parts of it the session was served at this version (see `held::collapse`). None when
    /// it moved since and the session was told so and not served it.
    pub(crate) parts: Option<Shape>,
    /// The call of the session that a read verb last showed it on.
    pub(crate) shown_on: Option<u64>,
    /// Where it stands in the order things were served.
    pub(crate) at: usize,
}

/// The fingerprints of the values served of one thing.
pub(crate) type Shape = BTreeSet<u64>;

#[derive(Debug, Default, Clone)]
pub(crate) struct Session {
    /// Calls this session has made, counted as answers it was handed.
    pub(crate) calls: u64,
    pub(crate) held: HashMap<Held, Served>,
    /// Things it has already been asked about, so a second creation beside one is not asked
    /// again.
    asked: HashSet<String>,
    last: usize,
}

/// **The whole ledger.**
#[derive(Debug, Default)]
pub(crate) struct Ledger {
    sessions: HashMap<String, Session>,
    /// Counts what was served, over all sessions.
    clock: usize,
}

/// Drops the oldest until `most` are left.
fn keep_newest<K: Clone + Eq + Hash, V>(
    held: &mut HashMap<K, V>,
    most: usize,
    at: fn(&V) -> usize,
) {
    while held.len() > most {
        let oldest = held.iter().min_by_key(|(_, held)| at(held));
        let oldest = oldest.map(|(key, _)| key.clone()).expect("more than none");
        held.remove(&oldest);
    }
}

impl Ledger {
    /// Count one call this session made.
    pub(crate) fn tick(&mut self, sid: &str) {
        if let Some(session) = self.sessions.get_mut(sid) {
            session.calls += 1;
        }
    }

    /// What a session holds. Nothing for a session the ledger does not know.
    pub(crate) fn session(&self, sid: &str) -> Session {
        self.sessions.get(sid).cloned().unwrap_or_default()
    }

    /// Remember how things stood when a session was served them.
    ///
    /// **A full ledger drops the oldest thing that nothing moved.** One that `moved` counts as
    /// touched and takes a new place, so a change is not missed. When all moved, the oldest go.
    pub(crate) fn hold(
        &mut self,
        sid: &str,
        served: HashMap<Held, Served>,
        moved: impl Fn(&Held, &Served) -> bool,
    ) {
        if served.is_empty() {
            return;
        }
        let session = self.sessions.entry(sid.to_string()).or_default();
        let new = served.keys();
        let new = new.filter(|what| !session.held.contains_key(*what));
        let mut over = (session.held.len() + new.count()).saturating_sub(MAX_HELD_PER_SESSION);
        if over > 0 {
            let old = session.held.iter();
            let old = old.filter(|(what, _)| !served.contains_key(*what));
            let mut old: Vec<_> = old.map(|(what, held)| (held.at, what.clone())).collect();
            old.sort_unstable_by_key(|(at, _)| *at);
            for (_, what) in old {
                if over == 0 {
                    break;
                }
                let held = session.held.get_mut(&what).expect("a held thing");
                if moved(&what, held) {
                    held.at = self.clock;
                    self.clock += 1;
                } else {
                    session.held.remove(&what);
                    over -= 1;
                }
            }
        }
        let count = served.len();
        let placed = served.into_iter().map(|(what, served)| {
            let at = self.clock + served.at;
            (what, Served { at, ..served })
        });
        session.held.extend(placed);
        self.clock += count;
        session.last = self.clock;
        keep_newest(&mut session.held, MAX_HELD_PER_SESSION, |served| served.at);
        keep_newest(&mut self.sessions, MAX_SESSIONS, |session| session.last);
    }

    /// **Forget a handle that was merged away, in every session.** It is no thing to ask about
    /// now, and a merge suggested for it would come back already done.
    pub(crate) fn forget(&mut self, handle: &str) {
        for session in self.sessions.values_mut() {
            session.held.remove(&Held::Entity(handle.to_string()));
        }
    }

    /// **Forget one session whole.** Its next read starts the ledger again as for a session
    /// never seen.
    pub(crate) fn forget_session(&mut self, sid: &str) {
        self.sessions.remove(sid);
    }

    /// **Which of `others` a read showed this session that the thing it `made` may repeat**, how
    /// many calls ago, and the words the two share. Asked once per thing shown.
    ///
    /// Two rare words shared are the bar, as at the creation-time name screen: one is a family
    /// name or a category, and asking about it trains a bot to skip hints. A word many things of
    /// the kind carry is not rare, which the caller answers from the store's own counts. The
    /// words of a parent both stand under are not shared either: every handle under a project
    /// begins with the project's slug. Of the things that qualify, the one that shares the most
    /// words is asked about, and the latest shown of those.
    pub(crate) fn beside<'a>(
        &mut self,
        sid: &str,
        made: &Entity,
        others: &'a [Entity],
        is_rare: impl Fn(&str) -> bool,
    ) -> Option<(&'a Entity, u64, Vec<String>)> {
        let session = self.sessions.get_mut(sid)?;
        let said = |thing: &Entity| {
            let names = thing.aliases.iter().chain(&thing.folded_names);
            let names = names.map(String::as_str);
            let names = names.chain([thing.name.as_str(), thing.id.slug()]);
            names.flat_map(words).collect::<BTreeSet<String>>()
        };
        let new = said(made);
        let of_the_parent = made.parent.as_ref().map(|parent| words(parent.slug()));
        let alike = others.iter().filter_map(|other| {
            let held = session.held.get(&Held::Entity(other.id.to_string()))?;
            let shown_on = held.shown_on?;
            let theirs = of_the_parent
                .as_ref()
                .filter(|_| made.parent == other.parent);
            let own = |word: &&String| theirs.is_none_or(|parents| !parents.contains(*word));
            let words = said(other);
            let shared = new.intersection(&words).filter(own);
            let shared: Vec<_> = shared.filter(|word| is_rare(word)).cloned().collect();
            let asked = session.asked.contains(other.id.as_str());
            (!asked && shared.len() >= likeness::SHARED_WORDS_NEEDED).then_some((
                (shared.len(), shown_on, held.at),
                shown_on,
                other,
                shared,
            ))
        });
        let (_, shown_on, other, shared) = alike.max_by_key(|(rank, ..)| *rank)?;
        session.asked.insert(other.id.to_string());
        Some((other, session.calls.saturating_sub(shown_on), shared))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jojobot_domain::memory::EntityId;

    fn thing(handle: &str, name: &str, parent: Option<&str>) -> Entity {
        let id = EntityId(handle.into());
        Entity {
            kind: id.kind().expect("a kind"),
            id,
            name: name.into(),
            parent: parent.map(|parent| EntityId(parent.into())),
            source: "user-named".into(),
            aliases: Vec::new(),
            folded_names: Vec::new(),
            crm: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        }
    }

    /// A read showed the session these things, one after the other.
    fn show(ledger: &mut Ledger, sid: &str, things: &[Entity]) {
        ledger.tick(sid);
        let calls = ledger.session(sid).calls;
        let shown = |(at, thing): (usize, &Entity)| {
            let served = Served {
                version: Version::Message("new".into(), 0),
                parts: None,
                shown_on: Some(calls),
                at,
            };
            (Held::Entity(thing.id.to_string()), served)
        };
        let holds = things.iter().enumerate().map(shown).collect();
        ledger.hold(sid, holds, |_, _| false);
    }

    /// What the session is asked about when it makes a thing: the handle and the shared words.
    fn asked(ledger: &mut Ledger, made: &Entity, others: &[Entity]) -> Option<(String, String)> {
        let beside = ledger.beside("s1", made, others, |_| true);
        beside.map(|(other, _, shared)| (other.id.to_string(), shared.join(" ")))
    }

    fn about(handle: &str, words: &str) -> Option<(String, String)> {
        Some((handle.into(), words.into()))
    }

    /// **The most shared words first, and of those the last shown.**
    #[test]
    fn the_thing_that_shares_the_most_words_is_asked_about_and_then_the_last_shown() {
        let made = thing("place:springfield", "Evergreen Terrace Bridge", None);
        let three = thing("place:capital-city", "Old Evergreen Terrace Bridge", None);
        let two = thing("place:quahog", "Evergreen Terrace Park", None);
        let later = thing("place:leftorium", "Evergreen Terrace Hall", None);
        let things = [three, two, later];
        let mut ledger = Ledger::default();
        for thing in &things {
            show(&mut ledger, "s1", std::slice::from_ref(thing));
        }
        let mut ask = || asked(&mut ledger, &made, &things);
        assert_eq!(
            ask(),
            about("place:capital-city", "bridge evergreen terrace")
        );
        assert_eq!(ask(), about("place:leftorium", "evergreen terrace"));
        assert_eq!(ask(), about("place:quahog", "evergreen terrace"));
        assert_eq!(ask(), None, "each is asked about once");
    }

    /// **Two rare words are the bar**, of the names, the aliases and the names folded into the
    /// thing. A thing the session was never shown is not asked about.
    #[test]
    fn two_rare_words_of_any_name_ask_and_one_does_not() {
        let made = thing("place:springfield", "Wonder Wharf", None);
        let one = thing("place:capital-city", "Wharf Road", None);
        let mut alias = thing("place:drunken-clam", "The Pier", None);
        alias.aliases = vec!["Wonder Wharf".into()];
        let mut folded = thing("place:quahog", "The Quay", None);
        folded.folded_names = vec!["Old Wonder Wharf".into()];
        for (shown, words) in [
            (&one, None),
            (&alias, Some("wharf wonder")),
            (&folded, Some("wharf wonder")),
        ] {
            let mut ledger = Ledger::default();
            let others = std::slice::from_ref(shown);
            assert_eq!(asked(&mut ledger, &made, others), None, "never shown");
            show(&mut ledger, "s1", others);
            let wanted = words.and_then(|words| about(shown.id.as_str(), words));
            assert_eq!(asked(&mut ledger, &made, others), wanted);
        }
        let mut ledger = Ledger::default();
        show(&mut ledger, "s1", std::slice::from_ref(&alias));
        let rare = |word: &str| word != "wharf";
        assert!(ledger.beside("s1", &made, &[alias], rare).is_none());
    }

    /// **A word both have from the parent they share is not shared**, as every handle under a
    /// project begins with the project's.
    #[test]
    fn a_word_of_the_parent_two_siblings_share_does_not_count() {
        let shown = |parent| thing("work:atlas-x-donut-stand", "X Donut Mart", parent);
        let made = |parent| thing("work:atlas-kwik-e-mart", "Kwik E Mart", parent);
        let atlas = Some("project:atlas");
        for (theirs, own, asks) in [
            (atlas, atlas, false),
            (Some("project:the-shed"), atlas, true),
            (None, atlas, true),
            (atlas, None, true),
        ] {
            let mut ledger = Ledger::default();
            let others = [shown(theirs)];
            show(&mut ledger, "s1", &others);
            let found = asked(&mut ledger, &made(own), &others);
            assert_eq!(found.is_some(), asks, "{theirs:?} {own:?}");
        }
    }

    /// **A session that is forgotten starts again**, with what it was asked, and no other does.
    /// A handle that was merged away is forgotten by all.
    #[test]
    fn a_forgotten_session_is_asked_afresh() {
        let made = thing("place:springfield", "Wonder Wharf Road", None);
        let things = [thing("place:wonder-wharf", "Wonder Wharf", None)];
        let mut ledger = Ledger::default();
        show(&mut ledger, "s1", &things);
        show(&mut ledger, "s2", &things);
        assert!(asked(&mut ledger, &made, &things).is_some());
        ledger.forget_session("s1");
        assert_eq!(asked(&mut ledger, &made, &things), None);
        assert_eq!(ledger.session("s2").held.len(), 1);
        show(&mut ledger, "s1", &things);
        assert!(asked(&mut ledger, &made, &things).is_some());
        ledger.forget("place:wonder-wharf");
        assert!(ledger.session("s1").held.is_empty());
        assert!(ledger.session("s2").held.is_empty());
    }

    /// **The oldest goes first**, of the things a session holds and of the sessions.
    #[test]
    fn the_ledger_keeps_the_newest_things_and_sessions() {
        let thing = |n: usize| thing(&format!("thing:contract-series-{n}"), "Wharf", None);
        let many: Vec<_> = (0..MAX_HELD_PER_SESSION + 5).map(thing).collect();
        let mut ledger = Ledger::default();
        show(&mut ledger, "s1", &many[..7]);
        show(&mut ledger, "s1", &many[..1]);
        show(&mut ledger, "s1", &many[7..]);
        let held = ledger.session("s1").held;
        assert_eq!(held.len(), MAX_HELD_PER_SESSION);
        let holds =
            |n: usize| held.contains_key(&Held::Entity(format!("thing:contract-series-{n}")));
        assert!(holds(0), "it was shown again");
        assert!(!holds(1) && !holds(5) && holds(6));

        for n in 0..MAX_SESSIONS {
            show(&mut ledger, &format!("more{n}"), &many[..1]);
        }
        assert_eq!(ledger.sessions.len(), MAX_SESSIONS);
        assert!(!ledger.sessions.contains_key("s1"));
    }
}
