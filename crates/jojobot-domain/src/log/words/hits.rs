//! **What a found text is served as**, from the moment the question was asked in.

use jiff::Timestamp;

use super::{Key, stems};
use crate::log::claims::{Reads, State as Claims};
use crate::log::mail::Post;
use crate::log::projection::FamilyView;
use crate::log::{ObjectId, RecordId};
use crate::memory::search::excerpt::{self, Match};
use crate::memory::search::{EntityRef, Hit, SearchQuery, SourceStanding};
use crate::memory::{Edge, EdgeShape, EntityId, Fact, FactStatus, MemoryError, mention};
use crate::session::SessionId;

/// Where a text stands among those that answer equally well: pages, claims, things, then what was
/// written at a moment, the oldest first.
pub(super) fn place(view: FamilyView<'_>, key: &Key) -> (u8, Option<Timestamp>, String) {
    let worn = |object: &ObjectId| view.claims.called(object).0;
    match key {
        Key::Thing(object) => (2, None, worn(object)),
        Key::Claim(record) => {
            let address = view
                .claims
                .record(record)
                .map(|held| format!("{}#{}", worn(&held.claim.home), held.claim.label));
            (1, None, address.unwrap_or_default())
        }
        Key::Page(object) => (0, None, worn(object)),
        Key::Letter(id) => {
            let sent = view.mail.letter(id).map(|letter| letter.posted.sent_at);
            (3, sent, id.to_string())
        }
        Key::Beat(run, at) => {
            let run = view.sessions.written(&run.0).ok();
            let entry = run.and_then(|run| run.entries.get(*at));
            (
                3,
                entry.map(|entry| entry.at),
                entry.map(|entry| entry.id.0.clone()).unwrap_or_default(),
            )
        }
    }
}

pub(super) fn hit(
    view: FamilyView<'_>,
    key: &Key,
    query: &SearchQuery,
    terms: &[String],
) -> Result<Option<Hit>, MemoryError> {
    let claims = view.claims;
    let links = |handle: &EntityId| match query.include_links {
        true => claims.edges_drawn_by(handle),
        false => Vec::new(),
    };
    let snippet = |text: &str| excerpt::snippet(text, &matches(text, terms));
    Ok(match key {
        Key::Thing(object) => {
            let handle = claims.called(object);
            let Some(entity) = claims.entity(&handle) else {
                return Ok(None);
            };
            let answers = query.typed().map(|(declared, _)| {
                let fields = Reads::fields_from(claims, &handle)?;
                Ok::<_, MemoryError>(declared.matched_by(&fields).map(Box::new))
            });
            Some(Hit::Entity {
                edges: links(&handle),
                entity,
                doc_id: object.0.clone(),
                answers: answers.transpose()?.flatten(),
            })
        }
        Key::Page(object) => {
            let handle = claims.own_handle(object);
            let page = handle.map(|handle| Reads::page_from(claims, &handle));
            page.transpose()?.flatten().map(|page| Hit::Prose {
                edges: page
                    .entity
                    .as_ref()
                    .map(|entity| links(&entity.id))
                    .unwrap_or_default(),
                snippet: snippet(&page.prose),
                entity: page.entity,
                doc_id: page.doc_id,
                title: page.title,
            })
        }
        Key::Claim(record) => claim_hit(claims, record)?,
        Key::Letter(id) => {
            let post = Post::from(view);
            let message = post.mail.letter(id).and_then(|letter| post.message(letter));
            message.map(|message| Hit::Message {
                snippet: snippet(&message.body),
                message,
            })
        }
        Key::Beat(run, at) => view.sessions.written(&run.0).ok().and_then(|run| {
            let passage = post_shown(claims, &run.entries.get(*at)?.text);
            Some(Hit::Session {
                snippet: snippet(&passage),
                passage,
                session: SessionId(run.card.0.clone()),
                bot: claims.called(&run.bot),
                working_on: Some(post_shown(claims, &run.focus)).filter(|focus| !focus.is_empty()),
            })
        }),
    })
}

fn post_shown(claims: &Claims, text: &str) -> String {
    mention::rendered(&claims.kind_set(), text, claims)
}

/// **A claim**, with what became of the one it was worked out from and the one that took its
/// place.
fn claim_hit(claims: &Claims, record: &RecordId) -> Result<Option<Hit>, MemoryError> {
    let Some(address) = claims.fact(record).map(|fact| fact.address()) else {
        return Ok(None);
    };
    let Some(fact) = Reads::claim_from(claims, &address)? else {
        return Ok(None);
    };
    let home = claims.entity(&fact.home).as_ref().map_or_else(
        || EntityRef::unresolved(fact.home.clone()),
        EntityRef::resolved,
    );
    // A source that is not held is `Unreadable` and never `Stands`: silence vouches for nothing.
    let source = fact.derived_from.as_ref().map(|source| {
        let held = claims.claim_at(&source.to_string());
        match held
            .and_then(|at| claims.record(&at.record))
            .map(|held| held.claim.status)
        {
            Some(FactStatus::Active) => SourceStanding::Stands,
            Some(FactStatus::Archived) => SourceStanding::Archived,
            None => SourceStanding::Unreadable,
        }
    });
    // An active claim was not replaced. Of those that name an archived one, an active one leads.
    let archived = fact.status == FactStatus::Archived;
    let later = if archived {
        claims.built_on(&address)
    } else {
        Default::default()
    };
    let superseded_by = later
        .iter()
        .max_by_key(|later| later.status == FactStatus::Active);
    Ok(Some(Hit::Fact {
        subject: home.clone(),
        home,
        source,
        superseded_by: superseded_by.map(Fact::address),
        fact: Box::new(fact),
    }))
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
