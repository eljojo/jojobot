//! **What a session was shown, kept in this process and consulted once.**
//!
//! The near-miss guard compares a creation with the STORE, so it can never see
//! that the thing a model is about to create sits beside one its own search
//! returned a few calls ago, when the two share no spelling the guard reads.
//! This remembers, per session, which things the read verbs returned, and lets
//! a creation that landed ask one question about one of them: *is this the same
//! thing?*
//!
//! **It surfaces and never decides** (rule 246). Nothing is refused, no answer
//! of any read changes, and the question rides the receipt of the creation that
//! raised it, once per thing shown (rule 252).
//!
//! **Nothing is stored.** The ledger lives in the process, keyed by the session
//! handle the registry already shares across connections. A restart empties it
//! and the next creation simply gets no question: a missed note, never a wrong
//! one.

use std::collections::{HashMap, HashSet, VecDeque};

use jojobot_domain::memory::words::words;
use jojobot_domain::memory::{EntityKind, likeness};

/// **How many things one session remembers having been shown.** The oldest
/// shown goes first. Real sittings were shown a median of 7 distinct things and
/// at most 42 over a whole run, so this holds every one of them with room.
pub(crate) const MAX_SHOWN_PER_SESSION: usize = 200;

/// **How many sessions the ledger holds at once.** The session that has gone
/// longest without a new thing shown goes first.
pub(crate) const MAX_SESSIONS: usize = 512;

/// One entity a read returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) handle: String,
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) aliases: Vec<String>,
    /// The handle this thing sits under, as the read served it. `None` for a
    /// root, and for a read that carried no `parent` key.
    pub(crate) parent: Option<String>,
}

/// **What a session holds, by what names it.** An entity by its handle, a claim
/// by its address, a message by its id.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "room-harness", derive(serde::Serialize, serde::Deserialize))]
pub(crate) enum Held {
    Entity(String),
    Claim(String),
    Message(String),
}

/// **How a held thing stood when it was served**, to be compared with how it
/// stands now. Each is the one value that moves when the thing is written.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "room-harness", derive(serde::Serialize, serde::Deserialize))]
pub(crate) enum Version {
    /// A document was served, but a concurrent write prevented proving its version.
    /// It remains tracked and cannot collapse.
    EntityStale,
    /// `own` is the moment the store took in the newest write about the thing:
    /// its fields, its records of any status and its own row. `None` for a thing
    /// nobody has written to. `around` is the newest such moment of anything the
    /// thing's served text is worked out from, which `own` never counts: a
    /// renamed thing its field names, the work its list's entries link, the things
    /// that point at it. `None` when it is worked out from nothing written.
    Entity {
        own: Option<jiff::Timestamp>,
        around: Option<jiff::Timestamp>,
        /// How many things stand directly under it, and how many stand anywhere
        /// under it: the counts a read of a parent carries, which moving a child
        /// changes with no write to the parent.
        children: (usize, usize),
    },
    /// How many times the claim was written, and its status. `source` is the same
    /// of the claim it was derived from, which it reads the standing of. `around`
    /// is the newest moment of anything the claim names in its served words, note,
    /// edge, refs and field values: a target renamed since is served under its new
    /// name with no write to the claim. `None` when the claim names nothing.
    Claim {
        writes: usize,
        status: String,
        source: Option<(usize, String)>,
        around: Option<jiff::Timestamp>,
    },
    /// The state the message was in.
    Message(String),
}

/// **How many things one session holds the version of.** Entities, claims and
/// messages share it, the oldest served going first. Claims make a sitting hold
/// several times what it holds in entities, so this is twice the number of
/// entities one session remembers having been shown.
pub(crate) const MAX_HELD_PER_SESSION: usize = 2 * MAX_SHOWN_PER_SESSION;

/// What a creation is asked about: the thing shown, how long ago, and the words
/// the two share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Noticed {
    pub(crate) handle: String,
    pub(crate) name: String,
    pub(crate) calls_ago: u64,
    pub(crate) words: Vec<String>,
}

#[derive(Debug, Default)]
struct Session {
    /// Calls this session has made, counted as answers it was handed.
    calls: u64,
    /// What it was shown, oldest first, each with the call it was last shown on.
    shown: VecDeque<(Shown, u64)>,
    /// Things it has already been asked about. **Once per thing shown**: a
    /// second creation beside the same thing is not asked again.
    asked: HashSet<String>,
    /// What it holds and how each stood when it was served, oldest first.
    held: VecDeque<(Held, Version)>,
    /// **Which text of each held thing it was served**, as fingerprints of the
    /// object it received. A version says the thing has not moved; this says
    /// whether a later answer carries text the session never received.
    shapes: HashMap<Held, Shape>,
    #[cfg(any(test, feature = "testing"))]
    values: HashMap<Held, PartValues>,
}

/// The fingerprints of the texts served of one object (see `held::collapse`).
pub(crate) type Shape = std::collections::BTreeSet<u64>;

/// All test-only received value variants, keyed by the production part tokens.
#[cfg(any(test, feature = "testing"))]
pub(crate) type PartValues =
    std::collections::BTreeMap<u64, (String, std::collections::BTreeSet<u64>)>;

/// **The whole ledger.**
#[derive(Debug, Default)]
pub(crate) struct Ledger {
    sessions: HashMap<String, Session>,
    /// Sessions by when something was last shown to them, oldest first.
    order: VecDeque<String>,
}

impl Ledger {
    /// Whether the ledger holds anything for this session.
    #[cfg(test)]
    pub(crate) fn knows(&self, sid: &str) -> bool {
        self.sessions.contains_key(sid)
    }

    /// Count one call this session made.
    pub(crate) fn tick(&mut self, sid: &str) {
        if let Some(session) = self.sessions.get_mut(sid) {
            session.calls += 1;
        }
    }

    /// Remember what a read returned.
    pub(crate) fn record(&mut self, sid: &str, returned: Vec<Shown>) {
        if returned.is_empty() {
            return;
        }
        if !self.sessions.contains_key(sid) {
            self.sessions.insert(sid.to_string(), Session::default());
        }
        self.order.retain(|held| held != sid);
        self.order.push_back(sid.to_string());
        while self.order.len() > MAX_SESSIONS {
            if let Some(oldest) = self.order.pop_front() {
                self.sessions.remove(&oldest);
            }
        }
        let Some(session) = self.sessions.get_mut(sid) else {
            return;
        };
        for entity in returned {
            session
                .shown
                .retain(|(held, _)| held.handle != entity.handle);
            session.shown.push_back((entity, session.calls));
        }
        while session.shown.len() > MAX_SHOWN_PER_SESSION {
            session.shown.pop_front();
        }
    }

    /// **Remember how things stood when a session was served them.** A thing
    /// served again takes its newest version and the back of the line. The
    /// oldest go first past [`MAX_HELD_PER_SESSION`].
    pub(crate) fn hold(&mut self, sid: &str, served: Vec<(Held, Version)>) {
        if served.is_empty() {
            return;
        }
        if !self.sessions.contains_key(sid) {
            self.sessions.insert(sid.to_string(), Session::default());
        }
        self.order.retain(|held| held != sid);
        self.order.push_back(sid.to_string());
        while self.order.len() > MAX_SESSIONS {
            if let Some(oldest) = self.order.pop_front() {
                self.sessions.remove(&oldest);
            }
        }
        let Some(session) = self.sessions.get_mut(sid) else {
            return;
        };
        for (what, version) in served {
            session.held.retain(|(held, _)| *held != what);
            session.held.push_back((what, version));
        }
        while session.held.len() > MAX_HELD_PER_SESSION {
            if let Some((evicted, _)) = session.held.pop_front() {
                session.shapes.remove(&evicted);
                #[cfg(any(test, feature = "testing"))]
                session.values.remove(&evicted);
            }
        }
    }

    /// **Remember which text of a thing the session was served.** Meaningful only
    /// beside [`Ledger::hold`] of the same thing: a shape of a thing the session
    /// does not hold is dropped.
    pub(crate) fn hold_shapes(&mut self, sid: &str, shapes: Vec<(Held, Shape)>) {
        let Some(session) = self.sessions.get_mut(sid) else {
            return;
        };
        for (what, shape) in shapes {
            if session.held.iter().any(|(held, _)| *held == what) {
                session.shapes.insert(what, shape);
            }
        }
    }

    /// The texts of each held thing the session was served.
    pub(crate) fn shapes_by(&self, sid: &str) -> HashMap<Held, Shape> {
        self.sessions
            .get(sid)
            .map(|session| session.shapes.clone())
            .unwrap_or_default()
    }

    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn hold_values(&mut self, sid: &str, values: Vec<(Held, PartValues)>) {
        let Some(session) = self.sessions.get_mut(sid) else {
            return;
        };
        for (what, values) in values {
            if session.held.iter().any(|(held, _)| *held == what) {
                session.values.insert(what, values);
            }
        }
    }

    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn values_by(&self, sid: &str) -> HashMap<Held, PartValues> {
        self.sessions
            .get(sid)
            .map(|session| session.values.clone())
            .unwrap_or_default()
    }

    /// What a session holds, oldest first. Nothing for a session the ledger does
    /// not know.
    pub(crate) fn held_by(&self, sid: &str) -> Vec<(Held, Version)> {
        self.sessions
            .get(sid)
            .map(|session| session.held.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// **Forget a handle that was merged away, in every session.** The handle
    /// answers as a status now and is no thing to ask about, and a merge
    /// suggested for it would come back already done.
    pub(crate) fn forget(&mut self, handle: &str) {
        for session in self.sessions.values_mut() {
            session.shown.retain(|(held, _)| held.handle != handle);
            session
                .held
                .retain(|(held, _)| *held != Held::Entity(handle.to_string()));
            session.shapes.remove(&Held::Entity(handle.to_string()));
            #[cfg(any(test, feature = "testing"))]
            session.values.remove(&Held::Entity(handle.to_string()));
        }
    }

    /// **Forget one session whole: what it was shown, what it was asked about,
    /// and how many calls it made.** The next read it makes starts the ledger
    /// again as for a session never seen. Another session's entries stay.
    pub(crate) fn forget_session(&mut self, sid: &str) {
        self.sessions.remove(sid);
        self.order.retain(|held| held != sid);
    }

    /// **Ask, once, about the thing this creation sits beside.**
    ///
    /// The thing must be of the same kind, must have been shown to this session
    /// by a read, and must share [`likeness::SHARED_WORDS_NEEDED`] rare words with
    /// the creation. Of the things that qualify, the one sharing the most words is
    /// asked about, the most recently shown breaking a tie. A thing this session
    /// was already asked about is passed over, so the question is never repeated.
    ///
    /// **A word counts only when `is_rare` says so.** The caller answers it from
    /// the store's own counts for the kind ([`jojobot_domain::memory::words::Rarity`]),
    /// the one rule `sharing_a_word` applies too, so a word that many things of
    /// the kind carry never makes a creation look like a repeat.
    ///
    /// **A word the parent itself gives is not shared between two things under
    /// that parent.** Every handle under a project begins with the project's
    /// slug, so two things side by side would share it by construction. For a
    /// shown thing with the same parent as the creation, the words of that
    /// parent's slug come out of both word sets before they are compared.
    /// A thing under another parent, or none, is compared whole.
    pub(crate) fn consult(
        &mut self,
        sid: &str,
        created: &Creation,
        is_rare: &dyn Fn(&str) -> bool,
    ) -> Option<Noticed> {
        let Creation {
            handle,
            kind,
            name,
            aliases,
            parent,
        } = *created;
        let session = self.sessions.get_mut(sid)?;
        let slug = handle.split_once(':').map_or(handle, |(_, slug)| slug);
        let mut incoming = words(name);
        incoming.extend(words(slug));
        incoming.extend(aliases.iter().flat_map(|alias| words(alias)));
        let parents_words = parent.map(|p| words(p.split_once(':').map_or(p, |(_, slug)| slug)));

        let mut best: Option<(usize, usize, &Shown, Vec<String>)> = None;
        for (at, (shown, _)) in session.shown.iter().enumerate() {
            if shown.kind != kind || session.asked.contains(&shown.handle) {
                continue;
            }
            let mut theirs = words(&shown.name);
            theirs.extend(words(shown.handle.split_once(':').map_or("", |(_, s)| s)));
            theirs.extend(shown.aliases.iter().flat_map(|alias| words(alias)));
            // Equal parents, both present: the parent's words are the parent's.
            let own_parent_words = match (&parents_words, &shown.parent) {
                (Some(words), Some(held)) if Some(held.as_str()) == parent => Some(words),
                _ => None,
            };
            let shared: Vec<&String> = incoming
                .intersection(&theirs)
                .filter(|word| own_parent_words.is_none_or(|parents| !parents.contains(*word)))
                .filter(|word| is_rare(word))
                .collect();
            // **The bar is the creation-time name screen's**: one shared word is a
            // family name or a category, and asking about it trains a bot to skip hints.
            if shared.len() < likeness::SHARED_WORDS_NEEDED {
                continue;
            }
            let better = match &best {
                None => true,
                Some((count, seen_at, _, _)) => (shared.len(), at) > (*count, *seen_at),
            };
            if better {
                best = Some((
                    shared.len(),
                    at,
                    shown,
                    shared.iter().map(|word| (*word).clone()).collect(),
                ));
            }
        }
        let (_, at, shown, words) = best?;
        let calls_ago = session.calls.saturating_sub(session.shown[at].1);
        let noticed = Noticed {
            handle: shown.handle.clone(),
            name: shown.name.clone(),
            calls_ago,
            words,
        };
        session.asked.insert(noticed.handle.clone());
        Some(noticed)
    }
}

/// **The thing a creation made**, as the question compares it with what the
/// session was shown.
#[derive(Clone, Copy)]
pub(crate) struct Creation<'a> {
    pub(crate) handle: &'a str,
    pub(crate) kind: &'a str,
    pub(crate) name: &'a str,
    pub(crate) aliases: &'a [String],
    pub(crate) parent: Option<&'a str>,
}

impl Noticed {
    /// **The question, in the words the receipt carries.** It names the thing
    /// shown and how long ago, the words the two share, the verb that folds one
    /// into the other, and what the archive verb would leave behind. It asks;
    /// nothing was refused.
    pub(crate) fn question(&self, created: &str) -> String {
        format!(
            "This session was shown {} ({}) {} ago, and {created} shares the words {} with it. \
             If they are the same thing, merge_entities folds one into the other. \
             archive_entity would leave its claims where they are.",
            self.handle,
            self.name,
            crate::answer::counted(self.calls_ago as usize, "call", "calls"),
            self.words
                .iter()
                .map(|word| format!("'{word}'"))
                .collect::<Vec<_>>()
                .join(" and "),
        )
    }
}

/// **The handle an object names itself by, when the object is an entity**: an
/// `id` that is a handle of a kind this build knows, beside a `name`. A merged-away
/// handle answers as a status naming its survivor; it is no thing, so it has none.
pub(crate) fn entity_handle_of(
    fields: &serde_json::Map<String, serde_json::Value>,
) -> Option<&str> {
    let handle = fields.get("id").and_then(serde_json::Value::as_str)?;
    let (kind, slug) = handle.split_once(':')?;
    (EntityKind::ALL.iter().any(|known| known.as_token() == kind)
        && !slug.is_empty()
        && !slug.contains('#')
        && fields
            .get("name")
            .and_then(serde_json::Value::as_str)
            .is_some()
        && fields.get("status").and_then(serde_json::Value::as_str) != Some("merged"))
    .then_some(handle)
}

/// **Every entity a read answer returned**, read off the body before it is sent.
///
/// An entity is an object with an `id` that is a handle of a kind this build
/// knows, wherever it sits: a hit's `entity`, a fact hit's `about` and `home`,
/// a recall's objects and the things they are connected to. Anything else with
/// an `id` — a message, a claim address — is not a handle and is passed over.
pub(crate) fn entities_in(body: &serde_json::Value) -> Vec<Shown> {
    fn walk(value: &serde_json::Value, out: &mut Vec<Shown>) {
        match value {
            serde_json::Value::Object(fields) => {
                if let Some(handle) = entity_handle_of(fields)
                    && let Some((kind, _)) = handle.split_once(':')
                    && let Some(name) = fields.get("name").and_then(serde_json::Value::as_str)
                {
                    out.push(Shown {
                        handle: handle.to_string(),
                        kind: kind.to_string(),
                        name: name.to_string(),
                        // **Every name the thing answers to**: the aliases a
                        // caller wrote and the names of what was folded into it.
                        aliases: ["alternateName", "foldedNames"]
                            .iter()
                            .filter_map(|key| fields.get(*key))
                            .filter_map(serde_json::Value::as_array)
                            .flatten()
                            .filter_map(serde_json::Value::as_str)
                            .map(str::to_string)
                            .collect(),
                        parent: fields
                            .get("parent")
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_string),
                    });
                }
                for held in fields.values() {
                    walk(held, out);
                }
            }
            serde_json::Value::Array(items) => items.iter().for_each(|item| walk(item, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(body, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(handle: &str, name: &str) -> Shown {
        Shown {
            handle: handle.into(),
            kind: "place".into(),
            name: name.into(),
            aliases: Vec::new(),
            parent: None,
        }
    }

    fn work(handle: &str, name: &str, parent: Option<&str>) -> Shown {
        Shown {
            handle: handle.into(),
            kind: "work".into(),
            name: name.into(),
            aliases: Vec::new(),
            parent: parent.map(str::to_string),
        }
    }

    /// **Words are four letters or more and never a bare number.**
    #[test]
    fn a_word_is_four_letters_or_more_and_never_a_bare_number() {
        let found = words("The Old Mill 2026 Road 12b");
        assert_eq!(
            found.into_iter().collect::<Vec<_>>(),
            vec!["mill".to_string(), "road".to_string()],
            "short words and bare numbers are not words two things share",
        );
    }

    /// **Of the things that share the most words, the one asked about is the one
    /// shown most recently.** The ranking by count is the case below.
    #[test]
    fn the_thing_sharing_the_most_words_is_the_one_asked_about() {
        let mut ledger = Ledger::default();
        ledger.record("s2", vec![place("place:contract-atlas", "Quiet Wharf")]);
        ledger.record("s2", vec![place("place:bet", "Quiet Wharf")]);
        let noticed = ledger
            .consult(
                "s2",
                &Creation {
                    handle: "place:wharf-road",
                    kind: "place",
                    name: "Quiet Wharf Road",
                    aliases: &[],
                    parent: None,
                },
                &|_| true,
            )
            .expect("a thing shared a word");
        assert_eq!(noticed.handle, "place:bet", "{noticed:?}");
    }

    /// **More shared words beat a more recent showing.** Both things share the bar
    /// of two words with the creation; the one sharing three was shown first and the
    /// one sharing two was shown last, and the first is asked about.
    #[test]
    fn more_shared_words_beat_a_more_recently_shown_thing() {
        let mut ledger = Ledger::default();
        ledger.record(
            "s1",
            vec![place(
                "place:contract-atlas",
                "Old Evergreen Terrace Bridge",
            )],
        );
        ledger.record("s1", vec![place("place:bet", "Evergreen Terrace Park")]);
        let noticed = ledger
            .consult(
                "s1",
                &Creation {
                    handle: "place:springfield-mall",
                    kind: "place",
                    name: "Evergreen Terrace Bridge",
                    aliases: &[],
                    parent: None,
                },
                &|_| true,
            )
            .expect("a thing shared words with the creation");
        assert_eq!(noticed.handle, "place:contract-atlas", "{noticed:?}");
        assert_eq!(noticed.words.len(), 3, "{noticed:?}");
    }

    /// **Forgetting a session empties what it was shown and what it was asked
    /// about, and touches no other session.** The thing a forgotten session is
    /// shown again is asked about again, because the question it had spent went
    /// with the session.
    #[test]
    fn a_forgotten_session_is_asked_afresh_and_another_is_untouched() {
        let consult = |ledger: &mut Ledger, sid: &str| {
            ledger.consult(
                sid,
                &Creation {
                    handle: "place:wharf-road",
                    kind: "place",
                    name: "Wonder Wharf Road",
                    aliases: &[],
                    parent: None,
                },
                &|_| true,
            )
        };
        let mut ledger = Ledger::default();
        for sid in ["s1", "s2"] {
            ledger.record(sid, vec![place("place:wonder-wharf", "Wonder Wharf")]);
            assert!(
                consult(&mut ledger, sid).is_some(),
                "{sid} was shown a place sharing a word"
            );
        }

        ledger.forget_session("s1");
        assert!(!ledger.knows("s1"), "the forgotten session is not held");
        assert!(
            consult(&mut ledger, "s1").is_none(),
            "what it was shown went with it"
        );
        assert!(ledger.knows("s2"), "another session is still held");

        // Shown the same place again, it is asked about it again.
        ledger.record("s1", vec![place("place:wonder-wharf", "Wonder Wharf")]);
        assert!(
            consult(&mut ledger, "s1").is_some(),
            "the question it had spent went with the session"
        );
        // …while the session that was not forgotten had already spent its own.
        assert!(
            consult(&mut ledger, "s2").is_none(),
            "another session's spent question stays spent"
        );
    }

    /// **A session remembers at most `MAX_SHOWN_PER_SESSION` things, newest
    /// kept.** The thing shown first goes when the cap is passed; a thing shown
    /// again is moved to the newest end rather than counted twice.
    #[test]
    fn a_session_keeps_the_newest_things_it_was_shown() {
        let handle = |n: usize| format!("place:{n}");
        let mut ledger = Ledger::default();
        let many: Vec<Shown> = (0..MAX_SHOWN_PER_SESSION + 5)
            .map(|n| place(&handle(n), &format!("Wharf {n}")))
            .collect();
        ledger.record("s1", many);
        ledger.record("s1", vec![place(&handle(7), "Wharf 7")]);
        let session = ledger.sessions.get("s1").expect("the session is held");
        assert_eq!(session.shown.len(), MAX_SHOWN_PER_SESSION, "the cap held");
        let handles: Vec<&str> = session
            .shown
            .iter()
            .map(|(s, _)| s.handle.as_str())
            .collect();
        assert!(
            !handles.contains(&handle(0).as_str()),
            "the oldest was kept"
        );
        assert_eq!(
            handles.last(),
            Some(&handle(7).as_str()),
            "a thing shown again is newest"
        );
        assert_eq!(
            handles.iter().filter(|h| **h == handle(7)).count(),
            1,
            "a thing shown twice was held twice",
        );
    }

    /// **The ledger holds at most `MAX_SESSIONS` sessions, the one that went
    /// longest without a new thing shown going first.**
    #[test]
    fn the_session_quiet_the_longest_is_forgotten_first() {
        let mut ledger = Ledger::default();
        for n in 0..=MAX_SESSIONS {
            ledger.record(
                &format!("s{n}"),
                vec![place("place:wharf-road", "Wharf Road")],
            );
        }
        assert_eq!(ledger.sessions.len(), MAX_SESSIONS, "the cap held");
        assert!(
            !ledger.sessions.contains_key("s0"),
            "the oldest session was kept"
        );
        assert!(
            ledger.sessions.contains_key(&format!("s{MAX_SESSIONS}")),
            "the newest session was dropped",
        );
    }

    /// **An id that is not a handle is not a thing shown**: a claim's address
    /// and a message's id carry an `id` or an address and are passed over.
    #[test]
    fn only_a_handle_with_a_name_is_a_thing_shown() {
        let body = serde_json::json!({
            "results": [
                {"id": "place:wonder-wharf", "name": "Wonder Wharf", "alternateName": ["The Wharf"]},
                {"id": "place:contract-atlas#f3", "name": "a claim address"},
                {"id": "fxjy1w", "name": "a message"},
                {"id": "mystery:thing", "name": "an unknown kind"},
                {"id": "place:bet"},
            ]
        });
        let found = entities_in(&body);
        assert_eq!(
            found,
            vec![Shown {
                handle: "place:wonder-wharf".into(),
                kind: "place".into(),
                name: "Wonder Wharf".into(),
                aliases: vec!["The Wharf".into()],
                parent: None,
            }],
        );
    }

    /// **A word only the parent gives is not a word two siblings share.** Under a
    /// project every handle begins with the project's own slug, so two things
    /// beside each other would be asked about on that word alone. The question
    /// stays for a word the parent does not give, in the case that follows.
    #[test]
    fn a_word_only_the_parent_gives_is_not_a_word_two_siblings_share() {
        let mut ledger = Ledger::default();
        ledger.record(
            "s1",
            vec![work(
                "work:atlas-x-donut-stand",
                "X Donut Stand",
                Some("project:atlas"),
            )],
        );
        let asked = ledger.consult(
            "s1",
            &Creation {
                handle: "work:atlas-kwik-e-mart",
                kind: "work",
                name: "Kwik E Mart",
                aliases: &[],
                parent: Some("project:atlas"),
            },
            &|_| true,
        );
        assert_eq!(
            asked, None,
            "the parent's own word was read as a shared one"
        );

        // The same thing is still there to be asked about: a sibling that shares
        // a word the parent does not give is asked, so the case above did not
        // pass by the ledger being empty or the thing having been spent.
        let asked = ledger
            .consult(
                "s1",
                &Creation {
                    handle: "work:atlas-donut-stand-two",
                    kind: "work",
                    name: "Donut Stand Two",
                    aliases: &[],
                    parent: Some("project:atlas"),
                },
                &|_| true,
            )
            .expect("a sibling that shares a word the parent does not give is asked about");
        assert_eq!(asked.handle, "work:atlas-x-donut-stand");
        assert_eq!(
            asked.words,
            ["donut", "stand"],
            "the words shared are not the parent's"
        );
    }

    /// **Two siblings that share a word the parent does not give are asked
    /// about, and the question names that word.** Paired with the case above:
    /// a rule that dropped every word under a parent would pass that one and
    /// fail this one.
    #[test]
    fn siblings_sharing_a_word_the_parent_does_not_give_are_asked_about_it() {
        let mut ledger = Ledger::default();
        ledger.record(
            "s1",
            vec![work(
                "work:atlas-x-donut-stand",
                "X Donut Stand",
                Some("project:atlas"),
            )],
        );
        let asked = ledger
            .consult(
                "s1",
                &Creation {
                    handle: "work:atlas-donut-stand-two",
                    kind: "work",
                    name: "Donut Stand Two",
                    aliases: &[],
                    parent: Some("project:atlas"),
                },
                &|_| true,
            )
            .expect("two siblings sharing leaf and preview are asked about");
        assert_eq!(asked.handle, "work:atlas-x-donut-stand");
        assert_eq!(asked.words, ["donut", "stand"], "{asked:?}");
    }

    /// **A thing under another parent, or under none, shares the word with the
    /// creation, and is asked about it.** The same word in two places that have
    /// nothing in common is evidence; under one parent it is the parent's.
    #[test]
    fn a_thing_under_another_parent_or_none_still_shares_the_word() {
        let shown = |parent: Option<&str>| {
            let mut ledger = Ledger::default();
            ledger.record(
                "s1",
                vec![work("work:atlas-x-donut-stand", "X Donut Mart", parent)],
            );
            ledger
        };
        let created = |ledger: &mut Ledger, parent: Option<&str>| {
            ledger.consult(
                "s1",
                &Creation {
                    handle: "work:atlas-kwik-e-mart",
                    kind: "work",
                    name: "Kwik E Mart",
                    aliases: &[],
                    parent,
                },
                &|_| true,
            )
        };
        // The shown thing is under another parent.
        let asked = created(&mut shown(Some("project:the-shed")), Some("project:atlas"))
            .expect("another parent: asked");
        assert_eq!(asked.words, ["atlas", "mart"]);
        // The creation is under none.
        let asked = created(&mut shown(Some("project:atlas")), None).expect("no parent: asked");
        assert_eq!(asked.words, ["atlas", "mart"]);
        // The shown thing is under none.
        let asked =
            created(&mut shown(None), Some("project:atlas")).expect("shown under none: asked");
        assert_eq!(asked.words, ["atlas", "mart"]);
    }

    /// **The parent is read off the shape a read answer actually carries.** The
    /// body is what `entity_json` emits, which every read verb serves its
    /// entities through, not a shape written here to fit the reader.
    #[test]
    fn the_parent_is_read_from_what_a_read_serves() {
        let entity = |id: &str, parent: Option<&str>| jojobot_domain::memory::Entity {
            folded_names: Vec::new(),
            id: jojobot_domain::memory::EntityId(id.into()),
            kind: EntityKind::WORK,
            name: "Atlas Thing".into(),
            aliases: Vec::new(),
            source: "the roster".into(),
            crm: None,
            parent: parent.map(|p| jojobot_domain::memory::EntityId(p.into())),
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        };
        let body = serde_json::json!({
            "entities": [
                crate::memory::wire::entity_json(&entity("work:atlas-child", Some("project:atlas"))),
                crate::memory::wire::entity_json(&entity("work:atlas-root", None)),
            ]
        });
        let found = entities_in(&body);
        let parent_of = |handle: &str| {
            found
                .iter()
                .find(|shown| shown.handle == handle)
                .unwrap_or_else(|| panic!("{handle} was not read: {found:?}"))
                .parent
                .clone()
        };
        assert_eq!(
            parent_of("work:atlas-child").as_deref(),
            Some("project:atlas")
        );
        assert_eq!(parent_of("work:atlas-root"), None);
    }

    /// **A creation that resembles a name only a merge gave the shown survivor is
    /// asked about.** The survivor is read off what a read serves, which lists the
    /// names of what was folded into it as `foldedNames` and not among its
    /// `alternateName`; both are the names the thing answers to. **Paired** with
    /// the same survivor read without those names, which is not asked about, so
    /// the question comes from the folded name and not from anything else.
    #[test]
    fn a_creation_resembling_a_folded_name_of_a_shown_survivor_is_asked_about() {
        let survivor = |folded: &[&str]| jojobot_domain::memory::Entity {
            folded_names: folded.iter().map(|name| name.to_string()).collect(),
            id: jojobot_domain::memory::EntityId("place:wonder-wharf".into()),
            kind: EntityKind::PLACE,
            name: "Wonder Wharf".into(),
            aliases: vec!["The Wharf".into()],
            source: "the roster".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        };
        let consult = |entity: &jojobot_domain::memory::Entity| {
            let body = serde_json::json!({
                "entities": [crate::memory::wire::entity_json(entity)]
            });
            let mut ledger = Ledger::default();
            ledger.record("s1", entities_in(&body));
            ledger.consult(
                "s1",
                &Creation {
                    handle: &format!("place:{}", "driftwood-pier"),
                    kind: "place",
                    name: "Driftwood Wharf",
                    aliases: &[],
                    parent: None,
                },
                &|_| true,
            )
        };
        let asked = consult(&survivor(&["Old Driftwood"]))
            .expect("a creation sharing a word with a folded name is asked about");
        assert_eq!(asked.handle, "place:wonder-wharf");
        assert_eq!(asked.words, ["driftwood", "wharf"]);
        assert_eq!(
            consult(&survivor(&[])),
            None,
            "without the folded name only 'wharf' is shared"
        );
    }

    /// **One shared rare word asks nothing; two ask, and a word the store calls
    /// common does not count towards the two.** The bar is the one the creation-time
    /// name screen uses, `SHARED_WORDS_NEEDED`.
    #[test]
    fn a_single_shared_rare_word_asks_nothing() {
        let consult = |name: &str, handle: &str, rare: &dyn Fn(&str) -> bool| {
            let mut ledger = Ledger::default();
            ledger.record(
                "s1",
                vec![place("place:wonder-wharf", "Old Driftwood Wharf")],
            );
            ledger.consult(
                "s1",
                &Creation {
                    handle,
                    kind: "place",
                    name,
                    aliases: &[],
                    parent: None,
                },
                rare,
            )
        };
        assert_eq!(
            consult("Driftwood Bridge", "place:springfield-mall", &|_| true),
            None,
            "one shared rare word is a family name or a category, not a repeat"
        );
        let asked = consult("Driftwood Wharf Annex", "place:springfield-mall", &|_| true)
            .expect("two shared rare words still ask");
        assert_eq!(asked.handle, "place:wonder-wharf", "{asked:?}");
        assert_eq!(
            consult(
                "Driftwood Wharf Annex",
                "place:springfield-mall",
                &|word| word != "wharf"
            ),
            None,
            "a word the store calls common does not count towards the two"
        );
    }
}
