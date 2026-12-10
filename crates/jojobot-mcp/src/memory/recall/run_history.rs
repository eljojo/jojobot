//! **Cutting the history of a run under the answer ceiling.**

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
    use jojobot_domain::text::ANSWER_CEILING;
    let Some(objects) = body
        .get_mut("objects")
        .and_then(|objects| objects.as_array_mut())
    else {
        return;
    };
    let mut objects = std::mem::take(objects);
    let reserve = crate::answer::widest_not_shown("objects");
    let skip = paged.unwrap_or(0);
    let what = if traced == jojobot_domain::session::history::JOURNAL {
        "wordings"
    } else {
        "changes"
    };
    for object in &mut objects {
        let Some(history) = object.get("history").cloned() else {
            continue;
        };
        let id = object["id"].as_str().unwrap_or_default().to_string();
        let count = history["count"].as_u64().unwrap_or(0) as usize;
        let mut records: Vec<(Option<usize>, serde_json::Value)> = Vec::new();
        let mut skeleton = history;
        if let Some(entries) = skeleton
            .get_mut("entries")
            .and_then(|entries| entries.as_array_mut())
        {
            for (at, entry) in entries.iter_mut().enumerate() {
                for wording in entry
                    .get_mut("wordings")
                    .and_then(|wordings| wordings.as_array_mut())
                    .map(std::mem::take)
                    .unwrap_or_default()
                {
                    records.push((Some(at), wording));
                }
            }
        } else if let Some(writes) = skeleton
            .get_mut("writes")
            .and_then(|writes| writes.as_array_mut())
        {
            records.extend(
                std::mem::take(writes)
                    .into_iter()
                    .map(|write| (None, write)),
            );
        }
        let pointer = |left: usize, next: usize| match paged {
            Some(_) => crate::answer::not_shown(left, next, what),
            None => serde_json::json!({
                "count": left, "offset": next,
                "how_to_proceed": format!(
                    "these {what} are older than the ones above: recall subject: {id} with history: {traced} and offset: {next} reads them"
                ),
            }),
        };
        // Newest first, by instant: a zero fraction sorts after a nonzero one
        // as text, but is the earlier of the two. Run order breaks only a tie.
        let mut newest_first: Vec<_> = (0..records.len()).collect();
        newest_first.sort_by(|a, b| {
            let written = |at: &usize| {
                records[*at].1["written_at"]
                    .as_str()
                    .and_then(|moment| moment.parse::<jiff::Timestamp>().ok())
            };
            written(b).cmp(&written(a)).then(b.cmp(a))
        });
        let render = |kept_at: &std::collections::BTreeSet<usize>| {
            let mut history = skeleton.clone();
            for (at, (entry, record)) in records.iter().enumerate() {
                if !kept_at.contains(&at) {
                    continue;
                }
                match entry {
                    Some(at) => history["entries"][*at]["wordings"]
                        .as_array_mut()
                        .expect("wordings")
                        .push(record.clone()),
                    None => history["writes"]
                        .as_array_mut()
                        .expect("writes")
                        .push(record.clone()),
                }
            }
            if let Some(entries) = history
                .get_mut("entries")
                .and_then(|entries| entries.as_array_mut())
            {
                entries.retain(|entry| {
                    entry["wordings"]
                        .as_array()
                        .is_some_and(|wordings| !wordings.is_empty())
                });
            }
            let kept = kept_at.len();
            history["shown"] = kept.into();
            let left = count.saturating_sub(skip + kept);
            if left > 0 {
                history["not_shown"] = pointer(left, skip + kept);
            } else {
                history
                    .as_object_mut()
                    .expect("a history")
                    .remove("not_shown");
            }
            let mut object = object.clone();
            object["history"] = history;
            object
        };
        let fits = |kept: &std::collections::BTreeSet<usize>| {
            let mut trial = body.clone();
            trial["objects"] = serde_json::json!([render(kept)]);
            measure(&trial) + reserve <= ANSWER_CEILING
        };
        let whole = (0..records.len()).collect();
        let kept = if fits(&whole) {
            whole
        } else {
            let mut kept = std::collections::BTreeSet::new();
            for at in newest_first {
                let mut trial = kept.clone();
                trial.insert(at);
                if kept.is_empty() || fits(&trial) {
                    kept = trial;
                } else {
                    break;
                }
            }
            kept
        };
        *object = render(&kept);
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
