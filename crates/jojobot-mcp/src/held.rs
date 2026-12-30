//! **What a session holds, and telling it when that changed.**
//!
//! Every answer a session is handed names things: entities, claims, messages. The ledger
//! ([`crate::seen`]) keeps, per session, how each stood when it was served. The next answer is
//! handed over a [`Shelf`]: each thing the session holds is looked at as it stands in the
//! memory the answer was read from, and one that moved since, by a write the session did not
//! make itself, is named under `held_changed`.
//!
//! **A version is one value that moves when the thing is written** ([`Version`]). **What
//! changed is read from the histories**, not kept in the ledger: the claims and the row
//! versions written since, each with the session that made it. That is also how a session's
//! own writes stay silent.
//!
//! **A thing the session holds, unchanged, comes back as its handle alone** ([`collapse`]),
//! and the answer says how many and how to have them whole (`reship`). Nothing is stored: the
//! ledger lives in the process and a restart empties it (a missed notice, and everything
//! shipped whole, never a wrong one).

use super::*;

mod collapse;
#[cfg(any(test, feature = "testing"))]
mod room_harness;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::seen::{Held, Served, Session, Version};
use collapse::Named;
use jiff::Timestamp;
use jojobot_domain::log::claims::{Moment, Thing};
use jojobot_domain::mailbox::MessageId;
use jojobot_domain::memory::{ClaimWrite, FactAddress, FactId};
use serde_json::{Map, Value, json};

/// The key a notice rides under.
pub(crate) const HELD_CHANGED: &str = "held_changed";

/// **The verbs whose answers may collapse**: those that publish `reship`, so a
/// collapsed answer always has a call that returns it whole. A creation is asked about the
/// things these returned.
const OFFERS_RESHIP: [&str; 3] = ["recall", "search", "list_entities"];

/// **What a session holds as a call answers it**, against the memory the answer was read from.
pub(crate) struct Shelf {
    now: Moment,
    session: Session,
    /// How each thing an answer names stands, looked up once.
    stands: Mutex<HashMap<Held, Option<Version>>>,
    /// The held things that moved, and what to tell of one that another session moved.
    news: Vec<(Held, Option<Value>)>,
    bot: String,
    verb: String,
    /// The call asked for whole things.
    reship: bool,
}

/// What a delivered answer leaves the session holding.
#[derive(Clone, Debug, Default)]
pub(crate) struct HeldDelivery {
    pub(crate) charter: Option<Timestamp>,
    pub(crate) holds: HashMap<Held, Served>,
}

/// **The one rule for what is news** (rule 498): the writes after the version a
/// session holds, named by the session that made each, include one the session
/// did not make. Things, claims and messages all ask it, so none of them can
/// answer "my write was the last" for a write that came after another's.
fn another_wrote<'a>(sessions: impl IntoIterator<Item = Option<&'a str>>, me: &str) -> bool {
    sessions.into_iter().any(|session| session != Some(me))
}

/// **The notices as an answer carries them.** A claim on an entity that is named is told by
/// that notice when the notice lists it, and on its own otherwise: an edit made before the
/// version the session holds of the entity is not in the entity's notice.
fn notices_to_send(told: &[(&Held, &Value)]) -> Vec<Value> {
    let listed: HashSet<&str> = told
        .iter()
        .filter(|(what, _)| matches!(what, Held::Entity(_)))
        .flat_map(|(_, notice)| ["claims_new", "claims_edited"].map(|key| notice.get(key)))
        .flatten()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let alone = |what: &Held| !matches!(what, Held::Claim(address) if listed.contains(&**address));
    let told = told.iter().filter(|(what, _)| alone(what));
    told.map(|(_, notice)| (*notice).clone()).collect()
}

/// **How a thing stands in a moment.** None when nothing answers there, which is no change. A
/// message that was set aside is not readable and stands as quarantined.
fn stands(now: &Moment, what: &Held) -> Option<Version> {
    match what {
        Held::Entity(handle) => {
            let handle = EntityId(handle.clone());
            // A run and a week of usage name no stored thing. Asked first, because the refusal
            // for a name that names nothing lists the whole memory to offer the nearest names.
            now.found(&handle)?;
            let held = now.entity_held(&handle).ok()?;
            Some(Version::Entity(held))
        }
        Held::Claim(address) => {
            let held = now.claim_held(&FactAddress::parse(address).ok()?).ok()?;
            Some(Version::Claim(held))
        }
        Held::Message(id) => {
            let mail = &now.view().mail;
            mail.letter(&MessageId(id.clone())).and_then(|letter| {
                let state = mail.state_of(letter);
                let state = state.map(|state| format!("{state:?}").to_lowercase());
                let aside = letter.aside.as_ref().map(|_| "quarantined".to_string());
                Some(Version::Message(state.or(aside)?, letter.steps.len()))
            })
        }
    }
}

/// **Whether a held thing's own part moved since the version `was`.** Only such a thing can be
/// news. One that moved only around keeps its version, so it is served whole the next time.
fn own_part_moved(now: &Moment, what: &Held, was: &Version) -> Option<bool> {
    Some(match (what, was) {
        (Held::Entity(handle), Version::Entity(was)) => {
            now.entity_own(&EntityId(handle.clone())).ok()? != was.own
        }
        (Held::Claim(address), Version::Claim(was)) => {
            now.claim_own(&FactAddress::parse(address).ok()?).ok()?
                != (was.writes, was.status.as_str())
        }
        _ => true,
    })
}

/// **What another session did to a held thing since the version `was`**, or None when every
/// write since was `me`'s.
fn news_of(now: &Moment, what: &Held, was: &Version, stands: &Version, me: &str) -> Option<Value> {
    match (what, was, stands) {
        (Held::Entity(handle), Version::Entity(was), _) => {
            let thing = now.found(&EntityId(handle.clone()))?;
            let writes = now.wordings_of(&EntityId(handle.clone())).ok()?;
            entity_news(&thing, &writes, handle, was.own, me)
        }
        (Held::Claim(address), Version::Claim(was), Version::Claim(stands)) => {
            let chain = now.wordings_at(&FactAddress::parse(address).ok()?).ok()?;
            let since = chain.iter().skip(was.writes);
            let what = ["archived", "edited"][usize::from(stands.status == "active")];
            another_wrote(since.map(|write| write.session.as_deref()), me)
                .then(|| json!({"address": address, "claim": what}))
        }
        (Held::Message(id), Version::Message(_, held), Version::Message(state, _)) => {
            let letter = now.view().mail.letter(&MessageId(id.clone()));
            let since = letter
                .iter()
                .flat_map(|letter| letter.steps.iter().skip(*held));
            another_wrote(since.map(|step| step.session.as_deref()), me)
                .then(|| json!({"message": id, "state": state}))
        }
        _ => None,
    }
}

/// The writes other sessions made to an entity since `since`.
fn entity_news(
    thing: &Thing<'_>,
    claims: &HashMap<FactId, Vec<ClaimWrite>>,
    handle: &str,
    since: Option<Timestamp>,
    me: &str,
) -> Option<Value> {
    let after = |at: Option<Timestamp>| at.is_some_and(|at| since.is_none_or(|since| at > since));
    let mut notice = Map::from_iter([("handle".to_string(), handle.into())]);
    let (mut new, mut edited): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    for (fact, writes) in claims {
        let since = writes.iter().filter(|write| after(write.written_at));
        if another_wrote(since.map(|write| write.session.as_deref()), me) {
            let made = writes.first().is_some_and(|first| after(first.written_at));
            let list = if made { &mut new } else { &mut edited };
            list.push(format!("{handle}#{}", fact.0));
        }
    }
    if !new.is_empty() || !edited.is_empty() {
        let ages = thing.ages().keys;
        let keys = ages.iter().filter(|(_, at)| after(Some(**at)));
        let keys: Vec<_> = keys.map(|(key, _)| key.clone()).collect();
        for (key, mut list) in [
            ("claims_new", new),
            ("claims_edited", edited),
            ("fields", keys),
        ] {
            if !list.is_empty() {
                list.sort();
                notice.insert(key.into(), list.into());
            }
        }
    }
    let mut versions = thing.versions();
    versions.sort_by_key(|version| version.ordinal);
    for pair in versions.windows(2) {
        let [before, version] = pair else { continue };
        let (Some(was), Some(now)) = (&before.snapshot, &version.snapshot) else {
            continue;
        };
        if !after(version.written_at) || version.session.as_deref() == Some(me) {
            continue;
        }
        if now.name != was.name {
            notice.insert("name".into(), now.name.clone().into());
        }
        let archived = now.archived_at.is_some();
        let moved = [
            ("archived", archived && was.archived_at.is_none()),
            ("restored", !archived && was.archived_at.is_some()),
            ("page", now.prose != was.prose),
            ("moved", now.parent != was.parent),
            ("aliases", now.aliases != was.aliases),
        ];
        let moved = moved.into_iter().filter(|(_, moved)| *moved);
        notice.extend(moved.map(|(key, _)| (key.to_string(), true.into())));
    }
    (notice.len() > 1).then(|| notice.into())
}

impl Shelf {
    fn offers_reship(&self) -> bool {
        OFFERS_RESHIP.contains(&self.verb.as_str())
    }

    /// **A search tells only of its own hits**: what moved on a thing it found or on its
    /// parent. The rest waits for the next answer.
    fn tells(&self, what: &Held, found: &HashSet<String>) -> bool {
        let thing = what.name().split('#').next();
        self.verb != "search" || thing.is_some_and(|thing| found.contains(thing))
    }

    fn stands(&self, what: &Held) -> Option<Version> {
        let mut known = self.stands.lock().expect("what stands");
        let looked = known.entry(what.clone());
        looked.or_insert_with(|| stands(&self.now, what)).clone()
    }

    /// Whether a thing stands other than at `was`, in what is around it too.
    pub(crate) fn moved_since(&self, what: &Held, was: &Version) -> bool {
        self.stands(what).is_some_and(|stands| stands != *was)
    }

    /// How long a thing is once the session is handed it.
    pub(crate) fn handed_len(&self, thing: &Value) -> usize {
        let mut thing = thing.clone();
        self.shorten(&mut thing);
        crate::answer::served_len(&thing)
    }

    /// The thing as the session was served it, when it has not moved since.
    fn unchanged(&self, what: &Held) -> Option<&Served> {
        let was = self.session.held.get(what)?;
        (self.stands(what)? == was.version).then_some(was)
    }

    /// What the session holds of a thing from here on: what it was served before, unless the
    /// thing moved since.
    fn hold<'a>(
        &self,
        holds: &'a mut HashMap<Held, Served>,
        what: &Held,
    ) -> Option<&'a mut Served> {
        if !holds.contains_key(what) {
            let (version, at) = (self.stands(what)?, holds.len());
            let was = self.session.held.get(what);
            let same = was.filter(|was| was.version == version);
            let held = Served {
                version,
                parts: same.and_then(|was| was.parts.clone()),
                shown_on: was.and_then(|was| was.shown_on),
                at,
            };
            holds.insert(what.clone(), held);
        }
        holds.get_mut(what)
    }

    /// **Hand an answer over**: what the session holds unchanged comes as its handle, and what
    /// moved since it was served is told, unless this answer shows it.
    pub(crate) fn hand(&self, answer: &mut Value) -> HeldDelivery {
        let handed = self.shorten(answer);
        if !handed.hidden.is_empty() {
            answer[collapse::COLLAPSED] = collapse::said(handed.hidden.len());
        }

        let mut holds = HashMap::new();
        for Named { what, parts, whole } in handed.named {
            if let Some(held) = self.hold(&mut holds, &what) {
                held.parts.get_or_insert_default().extend(parts);
                // The things these verbs return are what a creation is asked about later.
                if whole && self.offers_reship() {
                    held.shown_on = Some(self.session.calls);
                }
            }
        }

        let things = holds.keys().filter_map(|what| match what {
            Held::Entity(id) => self.now.path_of(&EntityId(id.clone())),
            _ => None,
        });
        let found = things.flat_map(|path| path.into_iter().rev().take(2));
        let found: HashSet<String> = found.map(|id| id.0).collect();
        let mut told = Vec::new();
        for (what, notice) in &self.news {
            if !holds.contains_key(what) && self.tells(what, &found) {
                self.hold(&mut holds, what);
                told.extend(notice.as_ref().map(|notice| (what, notice)));
            }
        }
        let notices = notices_to_send(&told);
        if !notices.is_empty() {
            answer[HELD_CHANGED] = notices.into();
        }
        let things = answer["objects"].as_array();
        let shown = things.is_some_and(|things| charter_is_shown(things, &self.bot));
        HeldDelivery {
            charter: shown.then(|| self.now.at()),
            holds,
        }
    }
}

/// **How much of an answer is still free** while its rows are read, each at its size once the
/// session is handed it. What ships of them is chosen later.
pub(crate) struct Room<'a> {
    left: usize,
    shelf: Option<&'a Shelf>,
}

impl<'a> Room<'a> {
    pub(crate) fn new(shelf: Option<&'a Shelf>) -> Self {
        let left = jojobot_domain::text::ANSWER_CEILING;
        Room { left, shelf }
    }

    /// Takes the room of a row, and says whether there may be more after it.
    pub(crate) fn takes(&mut self, row: &Value) -> bool {
        let size = match self.shelf {
            Some(shelf) => shelf.handed_len(row),
            None => crate::answer::served_len(row),
        };
        let left = self.left.checked_sub(size);
        self.left = left.unwrap_or(0);
        left.is_some()
    }
}

/// Whether a bot's charter is among these things.
pub(crate) fn charter_is_shown(things: &[Value], bot: &str) -> bool {
    let shows = |thing: &Value| thing["charter_elided"] == false || thing["prose"].is_string();
    things
        .iter()
        .any(|thing| thing["id"] == bot && shows(thing))
}

impl Jojobot {
    /// The shelf of the session that calls, against one moment of the memory.
    pub(crate) fn shelf(
        &self,
        caller: &Caller,
        verb: &str,
        reship: bool,
        now: Moment,
    ) -> Arc<Shelf> {
        let me = caller.sid.as_str();
        let mut shelf = Shelf {
            now,
            session: self.registry.seen().session(me),
            stands: Mutex::default(),
            news: Vec::new(),
            bot: caller.bot.as_str().to_string(),
            verb: verb.to_string(),
            reship,
        };
        let mut held: Vec<_> = shelf.session.held.iter().collect();
        held.sort_by_key(|(_, served)| served.at);
        let news = held.into_iter().filter_map(|(what, served)| {
            own_part_moved(&shelf.now, what, &served.version)?.then_some(())?;
            let stands = shelf
                .stands(what)
                .filter(|stands| *stands != served.version)?;
            let news = news_of(&shelf.now, what, &served.version, &stands, me);
            let news = news.filter(|_| self.may_be_told(&shelf.now, &caller.bot, what));
            Some((what.clone(), news))
        });
        shelf.news = news.collect();
        Arc::new(shelf)
    }
}

#[cfg(test)]
mod tests;
