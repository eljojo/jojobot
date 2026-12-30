//! **What a found text is served as**, from the moment the question was asked in.

use jiff::Timestamp;

use super::{Key, stems};
use crate::log::claims::State as Claims;
use crate::log::mail::Post;
use crate::log::projection::Memory;
use crate::log::{ObjectId, RecordId};
use crate::memory::search::excerpt::{self, Match};
use crate::memory::search::{Found, Hit, SearchQuery};
use crate::memory::{Edge, EdgeShape, MemoryError, mention};
use crate::session::SessionId;

/// Where a text stands among those that answer equally well: things, claims, pages, then what was
/// written at a moment, the oldest first. The claims of one thing stand in the order of their
/// numbers, so `f2` comes before `f10`.
pub(super) fn place(view: &Memory, key: &Key) -> (u8, Option<Timestamp>, String, Option<u64>) {
    let worn = |object: &ObjectId| view.claims.called(object).0;
    match key {
        Key::Thing(object) => (0, None, worn(object), None),
        Key::Claim(record) => {
            let held = view.claims.record(record);
            let home = held.map(|held| worn(&held.claim.home));
            let number = held.and_then(|held| held.claim.label.strip_prefix('f')?.parse().ok());
            (1, None, home.unwrap_or_default(), number)
        }
        Key::Page(object) => (2, None, worn(object), None),
        Key::Letter(id) => {
            let sent = view.mail.letter(id).map(|letter| letter.posted.sent_at);
            (3, sent, id.to_string(), None)
        }
        Key::Beat(run, at) => {
            let run = view.sessions.written(&run.0).ok();
            let entry = run.and_then(|run| run.entries.get(*at));
            (
                3,
                entry.map(|entry| entry.at),
                entry.map(|entry| entry.id.0.clone()).unwrap_or_default(),
                None,
            )
        }
    }
}

/// **What a text is served as.** None for one that no read serves.
pub(super) fn hit(view: &Memory, key: &Key, terms: &[String]) -> Result<Option<Hit>, MemoryError> {
    let claims = &view.claims;
    let shown = |text: &str| mention::rendered(&claims.kind_set(), text, claims);
    let (found, text) = match key {
        Key::Thing(object) => match claims.entity(&claims.called(object)) {
            Some(thing) => (Found::Thing(thing), String::new()),
            None => return Ok(None),
        },
        Key::Page(object) => {
            let handle = claims.own_handle(object);
            let page = handle.and_then(|handle| claims.page_of(&handle, false));
            let Some((thing, text)) = page.and_then(|page| Some((page.entity?, page.prose))) else {
                return Ok(None);
            };
            (Found::Page(thing), text)
        }
        Key::Claim(record) => {
            let address = claims.fact(record).map(|claim| claim.address());
            let claim = address.and_then(|address| claims.claim_served_at(&address));
            let Some(claim) = claim else {
                return Ok(None);
            };
            let said = [Some(&claim.content), claim.details.as_ref()];
            let said: Vec<_> = said.into_iter().flatten().map(String::as_str).collect();
            let said = said.join("\n\n");
            (Found::Claim(Box::new(claim)), said)
        }
        Key::Letter(id) => {
            let post = Post::from(view);
            let letter = post.mail.letter(id);
            let Some(message) = letter.and_then(|letter| post.message(letter)) else {
                return Ok(None);
            };
            let body = message.body.clone();
            (Found::Letter(message), body)
        }
        Key::Beat(run, at) => {
            let run = view.sessions.written(&run.0).ok();
            let Some((run, entry)) = run.and_then(|run| Some((run, run.entries.get(*at)?))) else {
                return Ok(None);
            };
            let beat = Found::Beat {
                run: SessionId(run.card.0.clone()),
                bot: claims.called(&run.bot),
                working_on: Some(shown(&run.focus)).filter(|focus| !focus.is_empty()),
            };
            (beat, shown(&entry.text))
        }
    };
    let passage = excerpt::snippet(&text, &matches(&text, terms));
    Ok(Some(Hit { found, passage }))
}

/// Whether a claim draws the edge a question names: its own, or a link in one of its fields. What
/// a link in a field means was not recorded, so it is a connection.
pub(super) fn draws(claims: &Claims, record: &RecordId, query: &SearchQuery) -> bool {
    let (Some(asked), Some(fact)) = (&query.edge, claims.fact(record)) else {
        return false;
    };
    let linked = fact
        .linked()
        .into_iter()
        .map(|to| Edge::new(EdgeShape::Connection, to));
    fact.edge.iter().cloned().chain(linked).any(|edge| {
        edge.object == asked.object && asked.shape.is_none_or(|shape| shape == edge.shape)
    })
}

/// Where the words of a question stand in a text.
pub(super) fn matches(text: &str, terms: &[String]) -> Vec<Match> {
    stems::of(text)
        .filter_map(|(word, at)| {
            let term = terms.iter().position(|term| *term == word)?;
            Some(Match {
                term,
                start: at.start,
                end: at.end,
            })
        })
        .collect()
}
