//! **What was written before**: the writes of one key, one claim, one thing's own row, or one
//! part of a run, all served the same way: the newest part of them, oldest first, with how
//! many there are and the call that reads on.

use std::collections::BTreeMap;

use jojobot_domain::log::SessionCardId;
use jojobot_domain::log::claims::Thing;
use jojobot_domain::log::sessions as runs;
use jojobot_domain::memory::{ClaimWrite, EntityVersion, FieldWrite};
use jojobot_domain::session::history::{ChangeKind, JOURNAL};
use jojobot_domain::session::{SessionError, mention, told_in_words};
use serde_json::{Map, Value, json};

use super::show::{Row, Show};
use super::*;

/// The blocks a history is served under, each with the key of its writes.
const HISTORIES: [(&str, &str); 3] = [
    ("history", "writes"),
    ("record_history", "writes"),
    ("entity_history", "versions"),
];

/// A history as a block, with every write there is, oldest first.
fn block(about: &str, named: impl Into<Value>, list: &str, writes: Vec<Value>) -> Value {
    json!({ about: named.into(), "count": writes.len(), "shown": writes.len(), list: writes })
}

impl Show<'_> {
    /// The history the call asked of this thing. One claim's belongs to the thing it is filed on.
    pub(super) fn trail(&self, thing: &Thing<'_>, row: &mut Row) -> Result<(), MemoryError> {
        let is = |name: &EntityId| {
            Ok::<_, MemoryError>(
                self.now
                    .found(name)?
                    .is_some_and(|named| named.object == thing.object),
            )
        };
        match self.trace {
            // One folded into another holds no key, and its survivor's are not its own.
            Some(graph::Trace::Key(key)) if thing.row.merged_into.is_none() => {
                let writes = thing.key_writes(key)?;
                let writes = writes.iter().map(key_write).collect();
                row.put("history", block("key", key.as_str(), "writes", writes));
            }
            Some(graph::Trace::Record(address)) if is(&address.home)? => {
                let writes = Reads::claim_history_from(self.now, address)?;
                let whole = self.args.details == Some(true);
                let left = writes
                    .iter()
                    .filter(|write| write.details.is_some() && !whole)
                    .count();
                if left > 0 {
                    row.left.account.details += left;
                    row.left.account.named.push(address.to_string());
                }
                let writes = writes
                    .iter()
                    .map(|write| claim_write(write, whole))
                    .collect();
                row.put(
                    "record_history",
                    block("record", address.to_string(), "writes", writes),
                );
            }
            Some(graph::Trace::Entity(name)) if is(name)? => {
                let versions = thing.versions()?;
                let folded_in = versions.iter().any(|version| version.thing != thing.row.id);
                let unkept = versions
                    .iter()
                    .filter(|version| version.snapshot.is_none())
                    .count();
                let writes = versions
                    .iter()
                    .map(|version| row_version(version, folded_in))
                    .collect();
                let mut history = block("entity", thing.row.id.as_str(), "versions", writes);
                if unkept > 0 {
                    history["values_not_kept"] = format!(
                        "{unkept} versions were written before jojobot kept what the thing held, so \
                         they say that a write happened and when, and the earlier values are gone"
                    ).into();
                }
                row.put("entity_history", history);
            }
            _ => {}
        }
        Ok(())
    }

    /// The history the call asked of a run: the changes of one field, or the wordings of the
    /// journal entries that were written more than once.
    pub(super) fn run_trail(&self, run: &EntityId, row: &mut Row) -> Result<(), SessionError> {
        let Some(graph::Trace::Key(key)) = self.trace else {
            return Ok(());
        };
        let view = self.now.view();
        let run = runs::session_by_card(view.sessions, &SessionCardId(run.slug().into()))?;
        let mut writes = Vec::new();
        if key == JOURNAL {
            for entry in &run.entries {
                let wordings = runs::journal_history(view.sessions, &run.run, &entry.id)?;
                let of = wordings.len();
                writes.extend(wordings.into_iter().filter(|_| of > 1).map(|wording| {
                    let mut said = json!({
                        "entry": entry.id.as_str(),
                        "of": of,
                        "revision": wording.revision,
                        "text": mention::rendered_in(view.claims, &wording.text),
                        "written_at": wording.written_at.to_string(),
                    });
                    if let Some(touched) = wording.touched {
                        said["touched"] = touched.to_string().into();
                    }
                    (wording.written_at, said)
                }));
            }
            writes.sort_by_key(|(at, _)| *at);
        } else {
            let changes = runs::session_history(view.sessions, &run.run)?;
            let of_key = |kind: &ChangeKind| kind.field() == key;
            for change in changes
                .iter()
                .filter(|change| change.changed.as_ref().is_some_and(of_key))
            {
                let mut said = json!({
                    "position": change.ordinal, "change": change.changed.map(ChangeKind::as_token),
                });
                match (&change.value, change.changed) {
                    (Some(value), Some(ChangeKind::CharterTold)) => {
                        said["value"] = told_in_words(value).into()
                    }
                    (Some(value), _) => said["value"] = value.as_str().into(),
                    (None, Some(ChangeKind::Key)) => said["changed"] = true.into(),
                    (None, _) => said["cleared"] = true.into(),
                }
                if let Some(at) = change.written_at {
                    said["written_at"] = at.to_string().into();
                }
                writes.push((change.written_at.unwrap_or_default(), said));
            }
        }
        let writes = writes.into_iter().map(|(_, said)| said).collect();
        row.put("history", block("key", key.as_str(), "writes", writes));
        Ok(())
    }
}

impl Show<'_> {
    /// Keeps the newest writes of a thing that comes beside others, names the call that reads
    /// the rest, and answers with the ones kept, newest first.
    pub(super) fn newest_writes(&self, id: &EntityId, row: &mut Row) -> Vec<Value> {
        let Some((_, mut writes)) = take_writes(&mut row.out) else {
            return Vec::new();
        };
        writes.truncate(self.part());
        let before = self.before_the_writes(id, &row.out);
        put_newest(&mut row.out, writes.clone(), before);
        writes
    }

    /// What a read of a thing alone counts before it comes to the writes: the decisions in front
    /// of it, and the records its row carries.
    pub(super) fn before_the_writes(&self, id: &EntityId, row: &Map<String, Value>) -> usize {
        let thing = self.now.found(id).ok().flatten();
        let decisions = thing.iter().flat_map(|thing| thing.decisions());
        let leads = decisions.filter(|lead| lead.row.archived.is_none() && lead.sound().is_ok());
        let records = super::one::RECORDS
            .iter()
            .filter_map(|key| row.get(*key)?.as_array());
        leads.count() + records.map(Vec::len).sum::<usize>()
    }
}

/// Puts these writes in the row of a thing that comes beside others, and says how a read of it
/// alone goes on after them.
pub(super) fn put_newest(row: &mut Map<String, Value>, writes: Vec<Value>, before: usize) {
    let all = HISTORIES
        .iter()
        .find_map(|(block, _)| row.get(*block)?["count"].as_u64());
    let left = (all.unwrap_or_default() as usize).saturating_sub(writes.len());
    let again = format!("subject: {} and ", row["id"].as_str().unwrap_or_default());
    let offset = before + writes.len();
    put_writes(row, writes, (left > 0).then(|| older(left, offset, &again)));
}

/// The block that names the writes a history left out, and the call that reads them.
pub(super) fn older(count: usize, offset: usize, again: &str) -> Value {
    json!({
        "count": count,
        "offset": offset,
        "how_to_proceed": format!(
            "these are older than the ones above: repeat this call with {again}offset: {offset} to read them"
        ),
    })
}

/// Takes the writes out of the history of a row, newest first, and says which block they fill.
pub(super) fn take_writes(row: &mut Map<String, Value>) -> Option<(&'static str, Vec<Value>)> {
    HISTORIES.into_iter().find_map(|(block, list)| {
        let mut writes = std::mem::take(row.get_mut(block)?.get_mut(list)?.as_array_mut()?);
        writes.reverse();
        Some((block, writes))
    })
}

/// Puts a part of the writes back, oldest first, with what is older and the way to it.
pub(super) fn put_writes(
    row: &mut Map<String, Value>,
    newest_first: Vec<Value>,
    older: Option<Value>,
) {
    let Some((block, list)) = HISTORIES
        .into_iter()
        .find(|(block, _)| row.contains_key(*block))
    else {
        return;
    };
    let Some(history) = row.get_mut(block).and_then(Value::as_object_mut) else {
        return;
    };
    let writes: Vec<_> = newest_first.into_iter().rev().collect();
    history.insert("shown".into(), writes.len().into());
    if history.get("key").is_some_and(|key| key == JOURNAL)
        && writes.iter().all(|w| w["of"].is_u64())
    {
        history.remove(list);
        history.insert("entries".into(), by_entry(writes));
    } else {
        history.insert(list.into(), writes.into());
    }
    match older {
        Some(older) => drop(history.insert("not_shown".into(), older)),
        None => drop(history.remove("not_shown")),
    }
}

/// The wordings of a journal under the entry each belongs to.
fn by_entry(wordings: Vec<Value>) -> Value {
    let mut entries: Vec<Value> = Vec::new();
    let mut places = BTreeMap::new();
    for mut wording in wordings {
        let held = wording.as_object_mut().expect("a wording");
        let (entry, of) = (held.remove("entry").unwrap_or_default(), held.remove("of"));
        let place = *places.entry(entry.to_string()).or_insert_with(|| {
            entries.push(json!({ "entry": entry, "count": of, "wordings": [] }));
            entries.len() - 1
        });
        entries[place]["wordings"]
            .as_array_mut()
            .expect("wordings")
            .push(wording);
    }
    entries.into()
}

/// One write of a key: the value it left, or that it took the key off, and who made it.
fn key_write(write: &FieldWrite) -> Value {
    let mut said = json!({
        "record": write.fact.to_string(),
        "recorded_at": write.recorded_at.to_string(),
        "status": write.status.as_token(),
        "provenance": write.provenance.as_token(),
        "standing": write.standing.as_token(),
    });
    match &write.value {
        Some(value) => said["value"] = value.as_str().into(),
        None => said["cleared"] = true.into(),
    }
    if let Some(stamp) = &write.recorded_by {
        said["recorded_by"] = wire::recorded_by_json(stamp);
    }
    if let Some(writer) = write.writer.as_ref().and_then(|writer| writer.sender()) {
        said["writer"] = writer.into();
    }
    if let Some(run) = &write.run {
        said["run"] = run.as_str().into();
    }
    said
}

/// **One write of a claim: all the claim said then**, and when that write happened, which is not
/// when the claim entered the store. A write kept before moments were kept says none. An empty
/// list of `refs` is a write that recorded none; an absent one was kept before they were.
fn claim_write(write: &ClaimWrite, whole: bool) -> Value {
    let mut said = json!({
        "nth": write.ordinal,
        "written_at": write.written_at.map(|at| at.to_string()),
        "content": write.content,
        "recorded_at": write.recorded_at.to_string(),
        "status": write.status.as_token(),
        "provenance": write.provenance.as_token(),
        "standing": write.standing.as_token(),
    });
    wire::put_attributes(&mut said, &write.attributes, &["happened_at"]);
    for (key, held) in [
        ("run", write.session.as_ref().map(|run| run.as_str().into())),
        (
            "details",
            write
                .details
                .as_ref()
                .filter(|_| whole)
                .map(|details| details.as_str().into()),
        ),
        ("edge", write.edge.as_ref().map(wire::edge_json)),
        (
            "derived_from",
            write
                .derived_from
                .as_ref()
                .map(|source| source.to_string().into()),
        ),
        (
            "receipt",
            write.receipt.as_ref().map(wire::settling_receipt_json),
        ),
        (
            "recorded_by",
            write.app_stamp.as_ref().map(wire::recorded_by_json),
        ),
        (
            "refs",
            write
                .refs
                .as_ref()
                .map(|refs| refs.iter().map(|named| named.as_str()).collect()),
        ),
        (
            "stands_for",
            write
                .stands_for
                .as_ref()
                .map(|marked| marked.iter().map(ToString::to_string).collect()),
        ),
    ] {
        if let Some(held) = held {
            said[key] = held;
        }
    }
    said
}

/// One version of a thing's own row: every key it held after that write, and the thing that
/// wrote it when one folded into this one wrote some.
fn row_version(version: &EntityVersion, folded_in: bool) -> Value {
    let mut said = json!({
        "nth": version.ordinal, "written_at": version.written_at.map(|at| at.to_string()),
    });
    if let Some(held) = &version.snapshot {
        said = json!({
            "nth": version.ordinal,
            "written_at": version.written_at.map(|at| at.to_string()),
            "kind": held.kind,
            "name": held.name,
            "source": held.source,
            "boot": held.boot,
            "aliases": held.aliases,
            "prose": held.prose,
            "crm": held.crm,
            "parent": held.parent.as_ref().map(ToString::to_string),
            "archived_reason": held.archived_reason,
            "archived_at": held.archived_at,
            "merged_into": held.merged_into.as_ref().map(ToString::to_string),
        });
    }
    if let Some(run) = &version.session {
        said["run"] = run.as_str().into();
    }
    if folded_in {
        said["thing"] = version.thing.to_string().into();
    }
    said
}
