//! **Fit key and run histories into the answer.**

use super::graph;

/// **Cut each run's history under the answer ceiling, newest kept, and name
/// what it left out** (rule 466). A part keeps the newest records it carries
/// that fit with the rest of its object, never cutting a record, and always
/// keeps one, so reading on always moves. A single record larger than the
/// ceiling still comes back whole.
///
/// `paged` is the `offset` the caller sent when the call named a run alone: the
/// block that names what was left out then says to repeat the call with the
/// next offset. In a call that selected several objects `offset` counts objects,
/// so the block names the call that reads the run alone.
pub(super) fn fit_run_histories(
    body: &mut serde_json::Value,
    traced: &str,
    paged: Option<usize>,
    measure: &dyn Fn(&serde_json::Value) -> usize,
) {
    use serde_json::Value;
    let Some(objects) = body.get_mut("objects").and_then(Value::as_array_mut) else {
        return;
    };
    let mut objects = std::mem::take(objects);
    let room = jojobot_domain::text::ANSWER_CEILING
        .saturating_sub(crate::answer::widest_not_shown("objects"));
    let what = if traced == jojobot_domain::session::history::JOURNAL {
        "wordings"
    } else {
        "changes"
    };
    for object in &mut objects {
        let Some(history) = object.get_mut("history") else {
            continue;
        };
        let mut skeleton = history.take();
        let total = skeleton["count"].as_u64().unwrap_or_default() as usize;
        let id = object["id"].as_str().unwrap_or_default();
        // Rank once by instant (not timestamp spelling). A cut may split an
        // entry, but must never reorder entries or their surviving wordings.
        let mut rows = Vec::new();
        if let Some(groups) = skeleton.get_mut("entries").and_then(Value::as_array_mut) {
            for (group, entry) in groups.iter_mut().enumerate() {
                for row in entry["wordings"]
                    .as_array_mut()
                    .expect("journal wordings")
                    .drain(..)
                {
                    rows.push((rows.len(), group, row));
                }
            }
        } else if let Some(writes) = skeleton.get_mut("writes").and_then(Value::as_array_mut) {
            for row in writes.drain(..) {
                rows.push((rows.len(), 0, row));
            }
        }
        rows.sort_by_cached_key(|(index, _, row)| {
            let at = row["written_at"]
                .as_str()
                .and_then(|s| s.parse::<jiff::Timestamp>().ok());
            std::cmp::Reverse((at, *index))
        });
        let render = |n: usize| {
            let mut history = skeleton.clone();
            let mut selected: Vec<_> = rows[..n].iter().collect();
            selected.sort_unstable_by_key(|row| row.0);
            if let Some(groups) = history.get_mut("entries").and_then(Value::as_array_mut) {
                for (_, group, row) in selected {
                    groups[*group]["wordings"]
                        .as_array_mut()
                        .unwrap()
                        .push(row.clone());
                }
                groups.retain(|entry| {
                    entry["wordings"]
                        .as_array()
                        .is_some_and(|words| !words.is_empty())
                });
            } else {
                history["writes"] = selected.into_iter().map(|row| row.2.clone()).collect();
            }
            history["shown"] = n.into();
            let next = paged.unwrap_or_default() + n;
            if next < total {
                let mut note = crate::answer::not_shown(total - next, next, what);
                if paged.is_none() {
                    note["how_to_proceed"] = format!(
                        "these {what} are older than the ones above: recall subject: {id} with history: {traced} and offset: {n} reads them"
                    ).into();
                }
                history["not_shown"] = note;
            }
            history
        };
        object["history"] = super::fit_rows(rows.len(), 1, render, |candidate| {
            let mut row = object.clone();
            row["history"] = candidate.clone();
            let mut trial = body.clone();
            trial["objects"] = Value::Array(vec![row]);
            measure(&trial) <= room
        });
    }
    body["objects"] = objects.into();
}

/// **One run's history on the wire.** A field comes back as the changes it went
/// through, oldest first, each with its place in the run's order, what kind of
/// change it was, when the store made the record and what was kept of it. A
/// change that kept no value says what it was instead: a cleared field is
/// `cleared`, and a key that changed is `changed` and never carries the key. The
/// journal comes back as the wordings of each entry that was written more than
/// once, with how many wordings the entry has in all. `count` is how many records
/// there are and `shown` how many this part carries; what the part left out is
/// named by [`fit_run_histories`].
pub(super) fn run_history_json(history: &graph::RunHistory) -> serde_json::Value {
    use jojobot_domain::session::history::ChangeKind;
    match history {
        graph::RunHistory::Field {
            field,
            changes,
            total,
            ..
        } => serde_json::json!({
            "key": field,
            "count": total,
            "shown": changes.len(),
            "writes": changes.iter().map(|change| {
                let mut rendered = serde_json::json!({
                    "position": change.ordinal,
                    "change": change.changed.map(ChangeKind::as_token),
                });
                if let Some(fields) = rendered.as_object_mut() {
                    if let Some(at) = change.written_at {
                        fields.insert("written_at".into(), at.to_string().into());
                    }
                    match (&change.value, change.changed) {
                        (Some(value), Some(ChangeKind::CharterTold)) => {
                            fields.insert(
                                "value".into(),
                                jojobot_domain::session::told_in_words(value).into(),
                            );
                        }
                        (Some(value), _) => {
                            fields.insert("value".into(), value.as_str().into());
                        }
                        (None, Some(ChangeKind::Key)) => {
                            fields.insert("changed".into(), true.into());
                        }
                        (None, _) => {
                            fields.insert("cleared".into(), true.into());
                        }
                    }
                }
                rendered
            }).collect::<Vec<_>>(),
        }),
        graph::RunHistory::Journal { entries, total, .. } => serde_json::json!({
            "key": jojobot_domain::session::history::JOURNAL,
            "count": total,
            "shown": history.shown(),
            "entries": entries.iter().map(|(entry, held, wordings)| serde_json::json!({
                "entry": entry.as_str(),
                "count": held,
                "wordings": wordings.iter().map(|wording| {
                    let mut rendered = serde_json::json!({
                        "revision": wording.revision,
                        "text": wording.text,
                        "written_at": wording.written_at.to_string(),
                    });
                    if let (Some(fields), Some(touched)) = (rendered.as_object_mut(), wording.touched) {
                        fields.insert("touched".into(), touched.to_string().into());
                    }
                    rendered
                }).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        }),
    }
}
