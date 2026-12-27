//! **What a question about the graph finds**, for the cases that read a store through it: the
//! picks and the steps of [`Moment`](crate::log::claims::Moment), put together with nothing
//! shown.

use std::collections::{BTreeMap, BTreeSet};

use crate::log::ObjectId;
use crate::log::claims::{Moment, Picked, Reached, Reads, Thing};
use crate::memory::graph::{Follow, GraphQuery, Via, check_declared, lists};
use crate::memory::types::Match;
use crate::memory::{Entity, Fact, MemoryError};

/// A thing found, and the things one hop further.
#[derive(Debug, Clone)]
pub struct Object {
    pub entity: Entity,
    pub via: Option<Via>,
    pub fields: BTreeMap<String, String>,
    pub facts: Vec<Fact>,
    pub facts_held: usize,
    pub prose: Option<String>,
    pub connected: Vec<Object>,
    /// Whether it leads to something the walk did not follow.
    pub unwalked: bool,
    /// How it answers the type the question names.
    pub answers: Option<Match>,
}

/// The things a question keeps, and what it left out.
#[derive(Debug, Default)]
pub struct Selected {
    pub objects: Vec<Object>,
    pub picked: Picked,
}

pub async fn walk(reads: &Reads, query: &GraphQuery) -> Result<Selected, MemoryError> {
    walked(&reads.moment(jiff::Timestamp::now(), None)?, query)
}

/// [`walk`] over a moment a case holds.
pub fn walked(now: &Moment, query: &GraphQuery) -> Result<Selected, MemoryError> {
    query.validate()?;
    check_declared(&now.kind_set(), query, now.declared())?;
    if let Some(follow) = &query.follow {
        now.know_the_walk(follow)?;
    }
    let (picked, roots) = match &query.select.subject {
        Some(name) => (Picked::default(), vec![now.thing(name)?]),
        None => {
            let picked = now.pick(&query.select)?;
            let roots = picked
                .things
                .iter()
                .map(|object| now.one_of(object))
                .collect::<Result<_, _>>()?;
            (picked, roots)
        }
    };
    let found = |thing: Thing<'_>| {
        let mut met = BTreeSet::from([thing.object.clone()]);
        object(now, query, thing, None, 0, &mut met)
    };
    Ok(Selected {
        objects: roots.into_iter().map(found).collect::<Result<_, _>>()?,
        picked,
    })
}

fn object(
    now: &Moment,
    query: &GraphQuery,
    thing: Thing<'_>,
    via: Option<Via>,
    hops: usize,
    met: &mut BTreeSet<ObjectId>,
) -> Result<Object, MemoryError> {
    let claims = thing.claims()?;
    let keeps = |claim: &&Fact| match query.follow.as_ref().filter(|_| hops > 0) {
        Some(follow) => follow.keeps(claim),
        None => query.select.keeps(claim),
    };
    let kept: Vec<_> = claims.iter().filter(keeps).collect();
    let (mut connected, mut unwalked) = (Vec::new(), false);
    if let Some(follow) = &query.follow {
        (connected, unwalked) = steps(now, query, follow, &thing, &kept, hops, met)?;
    }
    let listed = kept
        .into_iter()
        .filter(|claim| lists(query.include.status, claim));
    let fields = thing.fields()?;
    let asked = query.select.answers_type.as_ref();
    Ok(Object {
        answers: asked.and_then(|declared| declared.matched_by(&fields)),
        fields,
        facts: listed.filter(|_| query.include.facts).cloned().collect(),
        facts_held: claims.len(),
        prose: query.include.prose.then(|| thing.prose()).transpose()?,
        entity: thing.row,
        via,
        connected,
        unwalked,
    })
}

fn steps(
    now: &Moment,
    query: &GraphQuery,
    follow: &Follow,
    from: &Thing<'_>,
    kept: &[&Fact],
    hops: usize,
    met: &mut BTreeSet<ObjectId>,
) -> Result<(Vec<Object>, bool), MemoryError> {
    let (mut connected, mut unwalked) = (Vec::new(), false);
    for (via, thing) in from.neighbours(kept, follow, &mut BTreeMap::new())? {
        let follows = hops < follow.depth && matches!(thing.kept_by(follow)?, Reached::Kept);
        if follows && met.insert(thing.object.clone()) {
            connected.push(object(now, query, thing, Some(via), hops + 1, met)?);
        } else {
            unwalked = true;
        }
    }
    Ok((connected, unwalked))
}
