//! **What was written before**: the writes of one key, one claim, one thing's own row, or one
//! part of a run, all served the same way: the newest part of them, oldest first, with how
//! many there are and the call that reads on.

use std::collections::BTreeMap;

use jojobot_domain::log::claims::Thing;
use jojobot_domain::log::sessions::Entry;
use jojobot_domain::memory::{ClaimWrite, EntitySnapshot, EntityVersion, FieldWrite};
use jojobot_domain::session::history::{ChangeKind, JOURNAL};
use jojobot_domain::session::{mention, told_in_words};
use serde_json::{Map, Value, json};

use super::one::{first_records, records_of};
use super::show::{Row, Show};
use super::*;

/// The list of a block that holds the wordings of a journal, each under its entry.
const ENTRIES: &str = "entries";

/// **The writes behind a thing**, the newest first, and the block they are served in.
#[derive(Clone)]
pub(super) struct Trail {
    block: &'static str,
    list: &'static str,
    /// What the block says beside its writes.
    head: Value,
    pub writes: Vec<Value>,
}

impl Trail {
    pub fn new(
        block: &'static str,
        list: &'static str,
        head: Value,
        mut writes: Vec<Value>,
    ) -> Self {
        writes.reverse();
        Trail {
            block,
            list,
            head,
            writes,
        }
    }

    /// **Puts a part of the writes in the thing**, oldest first. The writes from the one at
    /// `next` on are older, and a read of the thing alone, which `again` asks for, counts
    /// `before` other records in front of them all.
    pub fn put(
        &self,
        thing: &mut Map<String, Value>,
        part: Vec<Value>,
        next: usize,
        before: usize,
        again: &str,
    ) {
        let next = next.min(self.writes.len());
        let (left, offset) = (self.writes.len() - next, before + next);
        let mut block = self.head.clone();
        block["count"] = self.writes.len().into();
        block["shown"] = part.len().into();
        let part = part.into_iter().rev();
        block[self.list] = match self.list {
            ENTRIES => by_entry(part),
            _ => part.collect(),
        };
        if left > 0 {
            block["not_shown"] = json!({
                "count": left,
                "offset": offset,
                "how_to_proceed": format!(
                    "these are older than the ones above: repeat this call with {again}offset: \
                     {offset} to read them"
                ),
            });
        }
        thing.insert(self.block.into(), block);
    }
}

impl Show<'_> {
    /// The history the call asked of this thing. One claim's belongs to the thing it is filed on.
    pub(super) fn trail(&self, thing: &Thing<'_>, row: &mut Row) -> Option<Trail> {
        let found = |name: &EntityId| self.now.found(name).map(|named| named.object);
        let is = |name: &EntityId| found(name).as_ref() == Some(&thing.object);
        match &self.query.history {
            // One folded into another holds no key, and its survivor's are not its own.
            Some(graph::Trace::Key(key)) if thing.row.merged_into.is_none() => {
                let writes = thing.key_writes(key);
                let writes = writes.iter().map(key_write).collect();
                Some(Trail::new(
                    "history",
                    "writes",
                    json!({ "key": key }),
                    writes,
                ))
            }
            Some(graph::Trace::Record(address)) if is(&address.home) => {
                let writes = self.now.wordings_at(address).ok()?;
                let whole = self.args.details == Some(true);
                let hidden = writes.iter().filter(|w| w.details.is_some() && !whole);
                row.left.account.details += hidden.count();
                let writes = writes.iter().map(|w| claim_write(w, whole)).collect();
                // A caller may hold the address under a former handle.
                let head = json!({ "record": self.now.address_now(address).to_string() });
                Some(Trail::new("record_history", "writes", head, writes))
            }
            Some(graph::Trace::Entity(name)) if is(name) => {
                let versions = thing.versions();
                let folded_in = versions.iter().any(|version| version.thing != thing.row.id);
                let unkept = versions.iter().filter(|v| v.snapshot.is_none()).count();
                let head = json!({
                    "entity": thing.row.id.as_str(),
                    "values_not_kept": (unkept > 0).then(|| format!(
                        "{unkept} versions were written before jojobot kept what the thing held, so \
                         they say that a write happened and when, and the earlier values are gone"
                    )),
                });
                let versions = versions.iter().map(|v| row_version(v, folded_in)).collect();
                Some(Trail::new("entity_history", "versions", head, versions))
            }
            _ => None,
        }
    }

    /// The history the call asked of a run: the changes of one field, or the wordings of the
    /// journal entries that were written more than once, or that hold a wording other than
    /// their own text.
    pub(super) fn run_trail(&self, run: &EntityId) -> Option<Trail> {
        let Some(graph::Trace::Key(key)) = &self.query.history else {
            return None;
        };
        let head = json!({ "key": key });
        let view = self.now.view();
        let run = view.sessions.run(run.slug()).expect("the run was selected");
        if key == JOURNAL {
            let mut writes = Vec::new();
            let has_more = |entry: &&Entry| !entry.before.is_empty() || entry.worded.is_some();
            for entry in run.entries.iter().filter(has_more) {
                writes.extend(entry.wordings().map(|wording| {
                    let said = json!({
                        "entry": entry.id.as_str(),
                        "of": entry.before.len() + 1,
                        "revision": wording.revision,
                        "text": mention::rendered_in(&view.claims, &wording.text),
                        "touched": wording.touched.map(|touched| touched.to_string()),
                        "written_at": wording.written_at.to_string(),
                    });
                    (wording.written_at, said)
                }));
            }
            writes.sort_by_key(|(at, _)| *at);
            let writes = writes.into_iter().map(|(_, said)| said).collect();
            return Some(Trail::new("history", ENTRIES, head, writes));
        }
        let changes = run.changes.iter().filter_map(|change| {
            let kind = change.changed.filter(|kind| kind.field() == key)?;
            let value = change.value.as_deref().map(|value| match kind {
                ChangeKind::CharterTold => told_in_words(value),
                _ => value.to_string(),
            });
            let (gone, is_key) = (value.is_none(), kind == ChangeKind::Key);
            Some(json!({
                "position": change.ordinal,
                "change": kind.as_token(),
                "value": value,
                "changed": (gone && is_key).then_some(true),
                "cleared": (gone && !is_key).then_some(true),
                "written_at": change.written_at.map(|at| at.to_string()),
            }))
        });
        Some(Trail::new("history", "writes", head, changes.collect()))
    }

    /// Puts the newest writes in a thing that comes beside others.
    pub(super) fn beside(&self, row: &mut Row) {
        if row.trail.is_some() {
            let (of, cut) = self.beside_in_parts(row);
            row.out = cut(of);
        }
    }

    /// **The parts of a thing that comes beside others**: how many there are, its records and
    /// then the newest writes behind it, and the thing with only the first so many of them.
    pub(super) fn beside_in_parts(
        &self,
        row: &Row,
    ) -> (usize, impl Fn(usize) -> Map<String, Value> + use<>) {
        let (thing, trail, records) = (row.out.clone(), row.trail.clone(), records_of(&row.out));
        let id = thing["id"].as_str().unwrap_or_default().to_string();
        let writes = |trail: &Trail| trail.writes.len().min(self.part());
        let of = records + trail.as_ref().map_or(0, writes);
        let before = records + trail.as_ref().map_or(0, |_| self.leads(&id));
        let cut = move |room: usize| {
            let mut part = first_records(&thing, room);
            if let Some(trail) = &trail {
                let next = room.saturating_sub(records);
                let writes = trail.writes.iter().take(next).cloned().collect();
                let again = format!("subject: {id} and ");
                trail.put(&mut part, writes, next, before, &again);
            }
            part
        };
        (of, cut)
    }

    /// How many decisions a read of this thing alone puts in front of it.
    pub(super) fn leads(&self, id: &str) -> usize {
        let thing = self.now.found(&EntityId(id.into()));
        let decisions = thing.iter().flat_map(|thing| thing.decisions());
        let stands = |lead: &Thing<'_>| lead.row.archived.is_none();
        decisions.filter(stands).count()
    }
}

/// The wordings of a journal under the entry each belongs to.
fn by_entry(wordings: impl Iterator<Item = Value>) -> Value {
    let mut entries: Vec<Value> = Vec::new();
    let mut places = BTreeMap::new();
    for mut wording in wordings {
        let held = wording.as_object_mut().expect("a wording");
        let (entry, of) = (held.remove("entry").unwrap_or_default(), held.remove("of"));
        let place = *places.entry(entry.to_string()).or_insert_with(|| {
            entries.push(json!({ "entry": entry, "count": of, "wordings": [] }));
            entries.len() - 1
        });
        let wordings = entries[place]["wordings"].as_array_mut();
        wordings.expect("wordings").push(wording);
    }
    entries.into()
}

/// One write of a key: the value it left, or that it took the key off, and who made it.
fn key_write(write: &FieldWrite) -> Value {
    let writer = write.writer.as_ref().and_then(|writer| writer.sender());
    json!({
        "record": write.fact.to_string(),
        "recorded_at": write.recorded_at.to_string(),
        "status": write.status.as_token(),
        "provenance": write.provenance.as_token(),
        "standing": write.standing.as_token(),
        "value": write.value,
        "cleared": write.value.is_none().then_some(true),
        "recorded_by": write.recorded_by.as_ref().map(wire::recorded_by_json),
        "writer": writer,
        "run": write.run,
    })
}

/// **One write of a claim: all the claim said then**, and when that write happened, which is not
/// when the claim entered the store. A write kept before moments were kept says none. An empty
/// list of `refs` is a write that recorded none; an absent one was kept before they were.
fn claim_write(write: &ClaimWrite, whole: bool) -> Value {
    let marked = write.stands_for.as_ref();
    let mut said = json!({
        "nth": write.ordinal,
        "written_at": write.written_at.map(|at| at.to_string()),
        "content": write.content,
        "recorded_at": write.recorded_at.to_string(),
        "status": write.status.as_token(),
        "provenance": write.provenance.as_token(),
        "standing": write.standing.as_token(),
        "run": write.session,
        "details": write.details.as_ref().filter(|_| whole),
        "edge": write.edge.as_ref().map(wire::edge_json),
        "derived_from": write.derived_from.as_ref().map(ToString::to_string),
        "receipt": write.receipt.as_ref().map(wire::settling_receipt_json),
        "recorded_by": write.app_stamp.as_ref().map(wire::recorded_by_json),
        "refs": write.refs,
        "stands_for": marked.map(|of| of.iter().map(ToString::to_string).collect::<Vec<_>>()),
    });
    wire::put_attributes(&mut said, &write.attributes, &[]);
    said
}

/// One version of a thing's own row: every key it held after that write, and the thing that
/// wrote it when one folded into this one wrote some.
fn row_version(version: &EntityVersion, folded_in: bool) -> Value {
    let held = |held: &EntitySnapshot| {
        json!({
            "kind": held.kind,
            "name": held.name,
            "source": held.source,
            "boot": held.boot,
            "aliases": held.aliases,
            "prose": held.prose,
            "crm": held.crm,
            "parent": held.parent,
            "archived_reason": held.archived_reason,
            "archived_at": held.archived_at,
            "merged_into": held.merged_into,
        })
    };
    let mut said = version.snapshot.as_ref().map_or(json!({}), held);
    said["nth"] = version.ordinal.into();
    said["written_at"] = json!(version.written_at.map(|at| at.to_string()));
    said["run"] = json!(version.session);
    said["thing"] = json!(folded_in.then(|| version.thing.as_str()));
    said
}
