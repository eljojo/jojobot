//! **The answer of an app's read**: the things it may read, each as its handle, name, kind and
//! what it holds, and never the text a bot is served.

use std::collections::BTreeMap;

use jojobot_domain::log::claims::{Moment, Thing};
use jojobot_domain::memory::graph::GraphQuery;
use jojobot_domain::memory::readiness::Blocker;
use jojobot_domain::memory::{Damaged, MemoryError};
use serde_json::{Value, json};

/// What an app's read served.
pub struct RecalledView {
    pub objects: Vec<Value>,
    /// What stops each piece of work, beside its object, when the call asked what is ready.
    pub blockers: Vec<Option<Vec<Blocker>>>,
    /// How many things the page left out.
    pub left_out: usize,
    /// How many pieces of work the ready question left out.
    pub ready_left_out: usize,
    /// The things that could not be read, each with why.
    pub unreadable: Damaged,
}

impl RecalledView {
    /// At most `limit` of the things the question keeps, each with the keys the call named.
    pub fn of(
        now: &Moment,
        query: &GraphQuery,
        backed: bool,
        limit: usize,
    ) -> Result<RecalledView, MemoryError> {
        query.sound(now)?;
        let select = &query.select;
        let named = select
            .subject
            .as_ref()
            .map(|name| now.thing(name))
            .transpose()?;
        let mut picked = match &named {
            Some(thing) => now.just(thing),
            None => now.pick(select)?,
        };
        let object = named.as_ref().map(|thing| &thing.object);
        let dropped = now.pass(&mut picked, &query.passes, object)?;
        let mut view = RecalledView {
            objects: Vec::new(),
            blockers: Vec::new(),
            left_out: picked.things.len().saturating_sub(limit),
            ready_left_out: dropped.not_ready,
            unreadable: picked.unreadable,
        };
        for object in picked.things.iter().take(limit) {
            let thing = now.one_of(object)?;
            let holds = thing.fields()?;
            let stops = query.passes.ready.map(|_| thing.blockers(&holds));
            view.blockers.push(stops.transpose()?);
            view.objects.push(served(
                &thing,
                holds,
                query.include.keys.as_deref(),
                backed,
            )?);
        }
        Ok(view)
    }
}

fn served(
    thing: &Thing<'_>,
    mut holds: BTreeMap<String, String>,
    keys: Option<&[String]>,
    backed: bool,
) -> Result<Value, MemoryError> {
    let kept = |key: &String| keys.is_none_or(|keys| keys.contains(key));
    holds.retain(|key, _| kept(key));
    let mut served = json!({
        "handle": thing.row.id.as_str(),
        "name": thing.row.name,
        "kind": thing.row.kind.as_token(),
        "fields": holds,
    });
    if backed {
        let ages = thing.ages();
        let backing = thing.backing()?.into_iter().filter(|(key, _)| kept(key));
        served["fields_backing"] = backing
            .map(|(key, from)| {
                let mut entry = json!({
                    "claim": from.fact.as_str(),
                    "provenance": from.provenance.as_token(),
                    "standing": from.standing.as_token(),
                });
                if let Some(at) = ages.keys.get(&key) {
                    entry["written_at"] = at.to_string().into();
                }
                (key, entry)
            })
            .collect();
    }
    Ok(served)
}
