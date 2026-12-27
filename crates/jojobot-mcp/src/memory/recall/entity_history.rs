//! **The history of one thing's own row, as the answer to `recall` renders it.**

use super::*;
use serde_json::{Map, Value, json};

// Unknown write times have always travelled as null. Optional evidence is
// absent when it was never kept. An empty list of links is evidence too.
fn row(mut value: Value) -> Value {
    value
        .as_object_mut()
        .expect("a write")
        .retain(|key, v| key == "written_at" || !v.is_null());
    value
}

fn window(mut body: Value, total: usize, key: &str, rows: Vec<Value>) -> Value {
    let older = total.saturating_sub(rows.len());
    body["count"] = total.into();
    body["shown"] = rows.len().into();
    body[key] = rows.into();
    // **A cut says so, and says the way past itself.** A window that quietly
    // dropped the older writes would read as a complete history — the one
    // reading a caller cannot check and would have no reason to doubt.
    if older > 0 {
        body["older"] = format!(
            "{older} older {key} are not here — ask again with a bigger history_most to reach them"
        )
        .into();
    }
    body
}

/// **The versions of one thing's own row**, oldest first.
///
/// One version carries its place in the order, when it happened and the run that
/// made it (the run's public name, never a key), then each key the row held
/// after that write. A key the row held nothing for is left out, so a version
/// that never had a parent does not say `null`. A version kept before jojobot
/// kept them carries no keys, and the answer says what that means. When a thing
/// folded into this one wrote some of them, each version names that thing.
pub(super) fn entity_history_json(history: &graph::EntityHistory) -> Value {
    let mut unkept = 0;
    let versions = history
        .versions
        .iter()
        .map(|version| {
            let held = version.snapshot.as_ref();
            unkept += usize::from(held.is_none());
            row(json!({
                "nth": version.ordinal,
                "written_at": version.written_at.map(|at| at.to_string()),
                "run": version.session.as_deref(),
                "thing": history.folded_in.then(|| version.thing.to_string()),
                "kind": held.map(|v| &v.kind),
                "name": held.map(|v| &v.name),
                "source": held.map(|v| &v.source),
                "boot": held.map(|v| &v.boot),
                "aliases": held.map(|v| &v.aliases),
                "prose": held.map(|v| &v.prose),
                "crm": held.and_then(|v| v.crm.as_ref()),
                "parent": held.and_then(|v| v.parent.as_ref()).map(ToString::to_string),
                "archived_reason": held.and_then(|v| v.archived_reason.as_ref()),
                "archived_at": held.and_then(|v| v.archived_at.as_ref()),
                "merged_into": held.and_then(|v| v.merged_into.as_ref()).map(ToString::to_string),
            }))
        })
        .collect();
    let mut body = window(
        json!({"entity": history.entity.to_string()}),
        history.total,
        "versions",
        versions,
    );
    if unkept > 0 {
        body["values_not_kept"] = format!(
            "{unkept} versions were written before jojobot kept what the thing held, so \
             they say that a write happened and when, and the earlier values are gone"
        )
        .into();
    }
    body
}

/// **One key's writes on the wire, oldest first, with how many there are.**
///
/// The count is rendered beside them because counting is the question the
/// substrate exists to answer, and a caller that has to length the list to
/// answer it is a caller doing arithmetic jojobot already did.
///
/// A write that took the key off carries `cleared` instead of a value. A null
/// `value` would say the same thing to a reader who already knew the
/// convention, and nothing to one who did not.
pub(super) fn history_json(history: &graph::KeyHistory) -> Value {
    let writes = history
        .writes
        .iter()
        .map(|write| {
            row(json!({
                "record": write.fact.to_string(),
                "recorded_at": write.recorded_at.to_string(),
                "status": write.status.as_token(),
                    // **Who backed the claim this write arrived in, and how sure
                    // anyone was.** A value the user stated and one an assistant
                    // worked out are the same string, and a reader that cannot see
                    // the difference has to treat both alike.
                "provenance": write.provenance.as_token(),
                "standing": write.standing.as_token(),
                "recorded_by": write.recorded_by.as_ref().map(wire::recorded_by_json),
                // **Who made this write and in which run**, as a claim's history names
                // them. Absent for a write an older build appended.
                "writer": write.writer.as_ref().and_then(|writer| writer.sender()),
                "run": write.run.as_deref(),
                "value": write.value,
                "cleared": write.value.is_none().then_some(true),
            }))
        })
        .collect();
    window(json!({"key":history.key}), history.total, "writes", writes)
}

/// **One claim's writes on the wire, oldest first, with how many there are.**
///
/// Each write carries the whole of what the claim said then, its place in the
/// order, and **when it happened** — which is not when the claim first entered
/// the store. A claim taken in last April and corrected in September has one
/// first-recorded moment and two writes months apart.
///
/// A write kept before the substrate recorded a moment carries none, and it is
/// absent rather than filled from the claim: a copied moment would report that
/// year of corrections as one instant.
pub(super) fn put_record_history(
    fields: &mut Map<String, Value>,
    history: &graph::ClaimHistory,
    details_asked: bool,
    omitted: &mut wire::Omissions,
) {
    // How many of the shown writes have details this answer leaves out.
    let mut withheld = 0;
    let writes = history.writes.iter().map(|write| {
                // **A write's details are left out of a history unless the call
                // asked**, the way a listing leaves them out; the answer counts them.
        withheld += usize::from(!details_asked && write.details.is_some());
        let mut rendered = row(json!({
            "nth": write.ordinal,
                // **When this write happened**, and absent for one kept before
                // the substrate recorded it — never the claim's own moment
                // standing in for it.
            "written_at": write.written_at.map(|at| at.to_string()),
            "content": write.content,
            "recorded_at": write.recorded_at.to_string(),
            "status": write.status.as_token(),
            "provenance": write.provenance.as_token(),
            "standing": write.standing.as_token(),
                // **The run that made this write**, by its public name and never a
                // key, as the versions of a thing's own row name it. Absent for a
                // write no run made.
            "run": write.session.as_deref(),
            "details": write.details.as_ref().filter(|_| details_asked),
            "edge": write.edge.as_ref().map(wire::edge_json),
            "derived_from": write.derived_from.as_ref().map(ToString::to_string),
                // **The receipt this write carried**, so the write that settled
                // a claim says on what, after a reopening took it off the claim.
            "receipt": write.receipt.as_ref().map(wire::settling_receipt_json),
                // **The app that wrote this write**, by the one renderer a fact
                // read uses. Absent for a write no app made.
            "recorded_by": write.app_stamp.as_ref().map(wire::recorded_by_json),
                // **What this write pointed at and stood for.** An empty list is
                // a write that recorded none, and an absent key is a write kept
                // before the store recorded them: the two read apart.
            "refs": write.refs.as_ref().map(|refs| refs.iter().map(|r| r.as_str()).collect::<Vec<_>>()),
            "stands_for": write.stands_for.as_ref().map(|refs| refs.iter().map(ToString::to_string).collect::<Vec<_>>()),
        }));
            // **What this write said about when the thing happened, and how long
            // it stays good.** Versioned like everything else the write carries, so
            // a claim that gained a day in a later edit reads apart from one that
            // always had it — and a guessed day taken back leaves a trace.
        wire::put_attributes(&mut rendered, &write.attributes, &["happened_at"]);
        rendered
    }).collect();
    // **A cut says so, and says the way past itself** — the same rule the key
    // history keeps.
    let key = json!({"record":history.record.to_string()});
    fields.insert(
        "record_history".into(),
        window(key, history.total, "writes", writes),
    );
    if withheld > 0 {
        // A history with hidden wordings supplies this root's count. The
        // addresses still describe the listing, as on an ordinary recall.
        omitted.details = withheld;
    }
}
