//! **The history of one thing's own row, as the answer to `recall` renders it.**

use super::*;

/// **The versions of one thing's own row**, oldest first.
///
/// One version carries its place in the order, when it happened and the run that
/// made it (the run's public name, never a key), then each key the row held
/// after that write. A key the row held nothing for is left out, so a version
/// that never had a parent does not say `null`. A version kept before jojobot
/// kept them carries no keys, and the answer says what that means. When a thing
/// folded into this one wrote some of them, each version names that thing.
pub(super) fn entity_history_json(history: &graph::EntityHistory) -> serde_json::Value {
    let versions: Vec<serde_json::Value> = history
        .versions
        .iter()
        .map(|version| {
            let mut rendered = serde_json::json!({
                "nth": version.ordinal,
                "written_at": version.written_at.map(|at| at.to_string()),
            });
            if let Some(fields) = rendered.as_object_mut() {
                if let Some(run) = &version.session {
                    fields.insert("run".into(), run.as_str().into());
                }
                if history.folded_in {
                    fields.insert("thing".into(), version.thing.to_string().into());
                }
                if let Some(held) = &version.snapshot {
                    fields.insert("kind".into(), held.kind.as_str().into());
                    fields.insert("name".into(), held.name.as_str().into());
                    fields.insert("source".into(), held.source.as_str().into());
                    fields.insert("boot".into(), held.boot.as_str().into());
                    fields.insert("aliases".into(), held.aliases.clone().into());
                    fields.insert("prose".into(), held.prose.as_str().into());
                    for (key, value) in [
                        ("crm", held.crm.clone()),
                        ("parent", held.parent.as_ref().map(ToString::to_string)),
                        ("archived_reason", held.archived_reason.clone()),
                        ("archived_at", held.archived_at.clone()),
                        (
                            "merged_into",
                            held.merged_into.as_ref().map(ToString::to_string),
                        ),
                    ] {
                        if let Some(value) = value {
                            fields.insert(key.into(), value.into());
                        }
                    }
                }
            }
            rendered
        })
        .collect();
    let unkept = history
        .versions
        .iter()
        .filter(|version| version.snapshot.is_none())
        .count();
    let mut body = serde_json::json!({
        "entity": history.entity.to_string(),
        "count": history.total,
        "shown": history.versions.len(),
        "versions": versions,
    });
    if let Some(fields) = body.as_object_mut() {
        if unkept > 0 {
            fields.insert(
                "values_not_kept".into(),
                format!(
                    "{unkept} versions were written before jojobot kept what the thing held, so \
                     they say that a write happened and when, and the earlier values are gone"
                )
                .into(),
            );
        }
        if history.elided() > 0 {
            fields.insert(
                "older".into(),
                format!(
                    "{} older versions are not here — ask again with a bigger history_most to \
                     reach them",
                    history.elided()
                )
                .into(),
            );
        }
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
pub(super) fn history_json(history: &graph::KeyHistory) -> serde_json::Value {
    let mut body = serde_json::json!({
        "key": history.key,
        "count": history.total,
        "shown": history.writes.len(),
        "writes": history.writes.iter().map(|write| {
            let mut rendered = serde_json::json!({
                "record": write.fact.to_string(),
                "recorded_at": write.recorded_at.to_string(),
                "status": write.status.as_token(),
                // **Who backed the claim this write arrived in, and how sure
                // anyone was.** A value the user stated and one an assistant
                // worked out are the same string, and a reader that cannot see
                // the difference has to treat both alike.
                "provenance": write.provenance.as_token(),
                "standing": write.standing.as_token(),
            });
            if let Some(stamp) = &write.recorded_by {
                rendered["recorded_by"] = super::wire::recorded_by_json(stamp);
            }
            // **Who made this write and in which run**, as a claim's history names
            // them. Absent for a write an older build appended.
            if let Some(writer) = write.writer.as_ref().and_then(|writer| writer.sender()) {
                rendered["writer"] = writer.into();
            }
            if let Some(run) = &write.run {
                rendered["run"] = run.as_str().into();
            }
            if let Some(fields) = rendered.as_object_mut() {
                match &write.value {
                    Some(value) => fields.insert("value".into(), value.as_str().into()),
                    None => fields.insert("cleared".into(), true.into()),
                };
            }
            rendered
        }).collect::<Vec<_>>(),
    });
    // **A cut says so, and says the way past itself.** A window that quietly
    // dropped the older writes would read as a complete history — the one
    // reading a caller cannot check and would have no reason to doubt.
    if let Some(fields) = body.as_object_mut()
        && history.elided() > 0
    {
        fields.insert(
            "older".into(),
            format!(
                "{} older writes are not here — ask again with a bigger history_most to reach \
                 them",
                history.elided()
            )
            .into(),
        );
    }
    body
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
pub(super) fn record_history_json(
    history: &graph::ClaimHistory,
    details_asked: bool,
) -> serde_json::Value {
    let mut body = serde_json::json!({
        "record": history.record.to_string(),
        "count": history.total,
        "shown": history.writes.len(),
        "writes": history.writes.iter().map(|write| {
            let mut rendered = serde_json::json!({
                "nth": write.ordinal,
                // **When this write happened**, and absent for one kept before
                // the substrate recorded it — never the claim's own moment
                // standing in for it.
                "written_at": write.written_at.map(|at| at.to_string()),
                "content": write.content,
                "recorded_at": write.recorded_at.to_string(),
                // **What this write said about when the thing happened.**
                // Versioned like everything else the write carries, so a claim
                // that gained a day in a later edit reads apart from one that
                // always had it — and a guessed day taken back leaves a trace.
                "happened_at": write.attributes.happened_at.map(|day| day.to_string()),
                "status": write.status.as_token(),
                "provenance": write.provenance.as_token(),
                "standing": write.standing.as_token(),
            });
            if let Some(fields) = rendered.as_object_mut() {
                // **The run that made this write**, by its public name and never a
                // key, as the versions of a thing's own row name it. Absent for a
                // write no run made.
                if let Some(run) = &write.session {
                    fields.insert("run".into(), run.as_str().into());
                }
                // **A write's details are left out of a history unless the call
                // asked**, the way a listing leaves them out; the answer counts them.
                if let (Some(details), true) = (&write.details, details_asked) {
                    fields.insert("details".into(), details.as_str().into());
                }
                if let Some(edge) = &write.edge {
                    fields.insert(
                        "edge".into(),
                        wire::edge_json(edge),
                    );
                }
                if let Some(source) = &write.derived_from {
                    fields.insert("derived_from".into(), source.to_string().into());
                }
                if let Some(day) = &write.attributes.stale_after {
                    fields.insert("stale_after".into(), day.to_string().into());
                }
                // **The receipt this write carried**, so the write that settled
                // a claim says on what, after a reopening took it off the claim.
                if let Some(receipt) = &write.receipt {
                    fields.insert("receipt".into(), super::wire::settling_receipt_json(receipt));
                }
                // **The app that wrote this write**, by the one renderer a fact
                // read uses. Absent for a write no app made.
                if let Some(stamp) = &write.app_stamp {
                    fields.insert("recorded_by".into(), super::wire::recorded_by_json(stamp));
                }
                // **What this write pointed at and stood for.** An empty list is
                // a write that recorded none, and an absent key is a write kept
                // before the store recorded them: the two read apart.
                if let Some(refs) = &write.refs {
                    fields.insert(
                        "refs".into(),
                        refs.iter().map(|named| named.as_str()).collect::<Vec<_>>().into(),
                    );
                }
                if let Some(marked) = &write.stands_for {
                    fields.insert(
                        "stands_for".into(),
                        marked.iter().map(|named| named.to_string()).collect::<Vec<_>>().into(),
                    );
                }
            }
            rendered
        }).collect::<Vec<_>>(),
    });
    // **A cut says so, and says the way past itself** — the same rule the key
    // history keeps.
    if let Some(fields) = body.as_object_mut()
        && history.elided() > 0
    {
        fields.insert(
            "older".into(),
            format!(
                "{} older writes are not here — ask again with a bigger history_most to reach \
                 them",
                history.elided()
            )
            .into(),
        );
    }
    body
}

/// **How many of a record's shown writes carry details this answer leaves out.**
pub(super) fn writes_leaving_details_out(
    history: &graph::ClaimHistory,
    details_asked: bool,
) -> usize {
    if details_asked {
        return 0;
    }
    history
        .writes
        .iter()
        .filter(|write| write.details.is_some())
        .count()
}
