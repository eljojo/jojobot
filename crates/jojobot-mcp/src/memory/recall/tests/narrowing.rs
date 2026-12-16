//! A read that names keys ships those keys and says once what it left out; the flags
//! that narrow a call and the one that does not.

use super::*;

// ---------------------------------------------------------------------------
// A read that names keys ships those keys, and says once what it left out
// ---------------------------------------------------------------------------

/// A project that exists, to be a parent.
async fn project_named(jojobot: &Jojobot, slug: &str) {
    let result = jojobot
        .add_entity(Parameters(AddEntityArgs {
            sid: Some(writing_as(jojobot)),
            ..add_args("project", slug, slug)
        }))
        .await
        .expect("add_entity call ok");
    assert_ne!(
        json_of(&result)["status"],
        "blocked",
        "{}",
        json_of(&result)
    );
}

/// The `ready` view over one project's work, naming the keys it wants.
async fn ready_under(
    jojobot: &Jojobot,
    parent: &str,
    keys: Option<&[&str]>,
    facts: Option<bool>,
) -> serde_json::Value {
    recall_json(
        jojobot,
        RecallArgs {
            view: Some("ready".into()),
            subject: None,
            parent: Some(parent.into()),
            keys: keys.map(|keys| keys.iter().map(|key| key.to_string()).collect()),
            facts,
            sid: Some(writing_as(jojobot)),
            ..recall_args("work:phi")
        },
    )
    .await
}

/// **A read that names keys carries, on each row, its handle, name, the keys it
/// asked and what the read computes, and nothing else; the answer says once what
/// every row left out.** The `held` block and the per-row notes were on every row
/// of a narrowed read. **Paired**: the same read asking for the records brings the
/// `held` block back, and a read that names no keys is unchanged.
///
/// **A read that names keys gets those keys and nothing else unless asked.** Each
/// object carries its handle, its name, the keys asked and what the read computes;
/// the identity fields are left out, and the answer says once which. A key named
/// in `keys` comes back. **Paired**: the same read without keys carries the whole
/// of it, and a walk keeps what it reached.
///
/// **A walked object is narrowed like the one that reached it.** The root keeps
/// `connected` because it holds what the walk reached, and each of those carries
/// none of the identity fields either.
#[tokio::test]
async fn narrowing_table_keeps_requested_fields_identity_and_walk_controls() {
    enum Case {
        RequestedFields,
        Identity,
        Walked,
    }
    let cases = [
        (
            Case::RequestedFields,
            &["sigma", "tau", "phi"][..],
            &[
                ("status", "next"),
                ("area", "kitchen"),
                ("note", "keep this"),
            ][..],
        ),
        (Case::Identity, &["sigma", "tau"], &[("status", "next")]),
        (Case::Walked, &[], &[]),
    ];
    for (case, slugs, fields) in cases {
        let jojobot = match &case {
            Case::Walked => handler(),
            Case::RequestedFields | Case::Identity => crate::harness::handler_shipped(),
        };
        if !slugs.is_empty() {
            project_named(&jojobot, "atlas").await;
            for slug in slugs {
                work_under(&jojobot, slug, "project:atlas", fields).await;
            }
        }
        match case {
            Case::RequestedFields => {
                let narrowed =
                    ready_under(&jojobot, "project:atlas", Some(&["status"]), None).await;
                let rows = narrowed["objects"].as_array().expect("objects");
                assert_eq!(rows.len(), 3, "{narrowed}");
                for row in rows {
                    assert!(row.get("held").is_none(), "no held block unasked: {row}");
                    assert!(
                        row.get("fields_left_out").is_none(),
                        "no per-row note: {row}"
                    );
                    assert!(row.get("records").is_none(), "no per-row note: {row}");
                    let kept: Vec<&str> = row["fields"]
                        .as_object()
                        .expect("fields")
                        .keys()
                        .map(String::as_str)
                        .collect();
                    assert_eq!(kept, ["status"], "only the keys asked: {row}");
                    assert_eq!(row["ready"], true, "the computed answer stays: {row}");
                    assert!(row["id"].is_string() && row["name"].is_string(), "{row}");
                }
                assert!(
                    narrowed.get("fields_backing_note").is_none(),
                    "a read that names keys carries no backing note: {narrowed}"
                );
                let said = &narrowed["narrowed"];
                assert!(
                    said.is_object(),
                    "the answer says once what was left out: {narrowed}"
                );
                for left_out in ["fields", "records", "held", "backing"] {
                    assert!(
                        said[left_out].is_string(),
                        "{left_out} is named once: {narrowed}"
                    );
                }
                assert!(
                    said["held"]
                        .as_str()
                        .is_some_and(|how| how.contains("held")),
                    "and names the argument that returns it: {narrowed}"
                );

                // The positive beside it: asked for, the records and the held block return.
                let with_records =
                    ready_under(&jojobot, "project:atlas", Some(&["status"]), Some(true)).await;
                for row in with_records["objects"].as_array().expect("objects") {
                    assert!(
                        row.get("held").is_some(),
                        "facts: true brings held back: {row}"
                    );
                    assert!(row.get("facts").is_some(), "{row}");
                }
                assert!(
                    with_records["narrowed"].get("held").is_none(),
                    "{with_records}"
                );

                // A read that names no keys is what it was.
                let whole = ready_under(&jojobot, "project:atlas", None, None).await;
                for row in whole["objects"].as_array().expect("objects") {
                    assert!(
                        row.get("held").is_some(),
                        "an unnarrowed read ships held: {row}"
                    );
                }
                assert!(whole.get("narrowed").is_none(), "{whole}");
            }
            Case::Identity => {
                let narrowed =
                    ready_under(&jojobot, "project:atlas", Some(&["status"]), None).await;
                let rows = narrowed["objects"].as_array().expect("objects");
                assert_eq!(rows.len(), 2, "{narrowed}");
                for row in rows {
                    for left_out in ENVELOPE.iter().chain(&["connected"]) {
                        assert!(
                            row.get(*left_out).is_none(),
                            "{left_out} is on the object: {row}"
                        );
                    }
                    assert!(row["id"].is_string() && row["name"].is_string(), "{row}");
                    assert_eq!(row["fields"]["status"], "next", "{row}");
                    assert_eq!(row["ready"], true, "the computed answer stays: {row}");
                }
                let said = narrowed["narrowed"]["envelope"]
                    .as_str()
                    .unwrap_or_else(|| panic!("the answer says once what it left out: {narrowed}"));
                for left_out in ENVELOPE.iter().chain(&["connected"]) {
                    assert!(said.contains(left_out), "{left_out} is not named: {said}");
                }

                // A key the caller names comes back, and only that one.
                let named =
                    ready_under(&jojobot, "project:atlas", Some(&["status", "parent"]), None).await;
                for row in named["objects"].as_array().expect("objects") {
                    assert_eq!(row["parent"], "project:atlas", "{row}");
                    assert!(
                        row.get("type").is_none() && row.get("as_of").is_none(),
                        "{row}"
                    );
                }
                let said = named["narrowed"]["envelope"].as_str().expect("named once");
                assert!(
                    !said.contains("parent"),
                    "a returned key is not left out: {said}"
                );

                // The same read without keys carries the whole of it.
                let whole = ready_under(&jojobot, "project:atlas", None, None).await;
                for row in whole["objects"].as_array().expect("objects") {
                    for kept in ENVELOPE.iter().chain(&["connected"]) {
                        assert!(
                            row.get(*kept).is_some(),
                            "{kept} is missing without keys: {row}"
                        );
                    }
                }
                assert!(whole.get("narrowed").is_none(), "{whole}");
            }
            Case::Walked => {
                for (kind, slug, name) in [
                    ("event", "birthday-party", "Birthday Party"),
                    ("person", "ned-flanders", "Ned Flanders"),
                ] {
                    jojobot
                        .add_entity(Parameters(add_args(kind, slug, name)))
                        .await
                        .expect("add_entity ok");
                }
                capture_ok(
                    &jojobot,
                    CaptureArgs {
                        shape: Some("attendance".into()),
                        object: Some("event:birthday-party".into()),
                        sets: Some([("nick".to_string(), "pat".to_string())].into()),
                        ..capture_args("ned-flanders", "coming to the party")
                    },
                )
                .await;

                let walked = recall_json(
                    &jojobot,
                    RecallArgs {
                        subject: Some("event:birthday-party".into()),
                        follow: Some(FollowArgs {
                            shape: Some("attendance".into()),
                            relation: None,
                            direction: Some("in".into()),
                            depth: None,
                            keeping: None,
                            fits_type: None,
                        }),
                        keys: Some(vec!["nick".into()]),
                        facts: None,
                        ..of_nothing()
                    },
                )
                .await;
                let root = &walked["objects"][0];
                let guest = &root["connected"][0];
                assert_eq!(guest["id"], "person:ned-flanders", "{walked}");
                assert_eq!(guest["fields"]["nick"], "pat", "{walked}");
                assert!(
                    guest["via"].is_object(),
                    "how the walk got here stays: {walked}"
                );
                for object in [root, guest] {
                    for left_out in ENVELOPE {
                        assert!(object.get(left_out).is_none(), "{left_out} on {object}");
                    }
                }
                assert!(walked["narrowed"]["envelope"].is_string(), "{walked}");
            }
        }
    }
}

/// Make `count` pieces of work with long, unlike slugs under one parent.
async fn hostile_children(jojobot: &Jojobot, parent: &str, count: u64) {
    for n in 0..count {
        let slug: String = unlike_slug(n, None).chars().take(64).collect();
        work_under(
            jojobot,
            &slug,
            parent,
            &[("status", "next"), ("note", "keep this")],
        )
        .await;
    }
}

/// **A narrowed read of many long-named things is far smaller than the same read
/// that brings `held` back, and the answer says once what it left out.** Two hundred
/// ready pieces of work with long slugs under one project: each object of a
/// narrowed read carries its handle, name, the key asked and `ready`, so more of
/// them fit under the answer ceiling.
#[tokio::test]
async fn a_narrowed_read_of_many_things_is_smaller_than_one_that_asks_for_held() {
    let jojobot = crate::harness::handler_shipped();
    project_named(&jojobot, "atlas").await;
    hostile_children(&jojobot, "project:atlas", 200).await;

    let args = |held, limit| RecallArgs {
        view: Some("ready".into()),
        subject: None,
        parent: Some("project:atlas".into()),
        keys: Some(vec!["status".into()]),
        facts: None,
        held,
        limit,
        sid: Some(writing_as(&jojobot)),
        ..recall_args("work:phi")
    };
    // Equal prefixes measure the per-row saving; full pages measure capacity.
    let prefix = recall_json(&jojobot, args(None, Some(20))).await;
    let held_prefix = recall_json(&jojobot, args(Some(true), Some(20))).await;
    assert_eq!(listed(&prefix).len(), 20, "{prefix}");
    assert_eq!(listed(&prefix), listed(&held_prefix));
    let (small, big) = (prefix.to_string().len(), held_prefix.to_string().len());
    assert!(small < big, "{small} bytes against {big}");

    let narrowed = recall_json(&jojobot, args(None, None)).await;
    let with_held = recall_json(&jojobot, args(Some(true), None)).await;
    let (small_rows, big_rows) = (
        narrowed["objects"].as_array().expect("objects").len(),
        with_held["objects"].as_array().expect("objects").len(),
    );
    assert!(
        small_rows > big_rows,
        "more objects fit when none carries held: {small_rows} against {big_rows}"
    );
    for row in with_held["objects"].as_array().expect("objects") {
        assert!(
            row.get("held").is_some(),
            "held: true brings it back: {row}"
        );
    }
    assert!(narrowed["narrowed"]["held"].is_string(), "{narrowed}");
    assert!(with_held["narrowed"].get("held").is_none(), "{with_held}");
}

/// **The answer-level note says only what is true of the answer.** A read that
/// names keys of a thing with no record on it does not say records were left
/// out; with a record that holds no field it does, and still does not say who
/// backs a value, because there is none; with a field it says all of it.
#[tokio::test]
async fn the_narrowed_note_says_only_what_is_true_of_the_answer() {
    let jojobot = handler();
    jojobot
        .add_entity(Parameters(add_args("person", "homer", "Homer")))
        .await
        .expect("add_entity ok");
    let narrowed = |jojobot: &Jojobot| {
        let asked = RecallArgs {
            keys: Some(vec!["nick".into()]),
            facts: None,
            ..recall_args("person:homer")
        };
        let jojobot = jojobot.clone();
        async move { recall_json(&jojobot, asked).await["narrowed"].clone() }
    };

    // Nothing recorded on the thing: no records, no values, nothing left out.
    let empty = narrowed(&jojobot).await;
    assert_eq!(empty["keys"][0], "nick", "{empty}");
    assert!(empty["held"].is_string(), "{empty}");
    for claim in ["records", "backing", "fields", "left_out_keys"] {
        assert!(
            empty.get(claim).is_none(),
            "{claim} claimed of nothing: {empty}"
        );
    }

    // A record that holds no field: the record is left out, no value is unbacked.
    capture_ok(&jojobot, capture_args("person:homer", "likes donuts")).await;
    let record_only = narrowed(&jojobot).await;
    assert!(record_only["records"].is_string(), "{record_only}");
    for claim in ["backing", "fields", "left_out_keys"] {
        assert!(
            record_only.get(claim).is_none(),
            "{claim} claimed with no field: {record_only}"
        );
    }

    // A field the read did not ask for: all of it is true.
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("mood".to_string(), "calm".to_string())].into()),
            ..capture_args("person:homer", "was calm today")
        },
    )
    .await;
    let with_field = narrowed(&jojobot).await;
    for claim in ["records", "backing", "fields", "held"] {
        assert!(with_field[claim].is_string(), "{claim}: {with_field}");
    }
    assert_eq!(with_field["left_out_keys"][0], "mood", "{with_field}");
}

/// The identity fields an object carries beside its handle and name.
const ENVELOPE: [&str; 8] = [
    "alternateName",
    "archived",
    "boot",
    "crm",
    "source",
    "type",
    "parent",
    "as_of",
];

/// **`as_of` comes back under `keys` only when a key names it.** The served text
/// for `keys` says an object carries `as_of` except when the read names keys and
/// none of them is `as_of`; `fields_as_of` is a separate answer.
#[tokio::test]
async fn a_narrowed_read_carries_as_of_only_when_a_key_names_it() {
    let jojobot = crate::harness::handler_shipped();
    project_named(&jojobot, "atlas").await;
    work_under(&jojobot, "sigma", "project:atlas", &[("status", "next")]).await;

    let without = ready_under(&jojobot, "project:atlas", Some(&["status"]), None).await;
    let named = ready_under(&jojobot, "project:atlas", Some(&["status", "as_of"]), None).await;
    let row = |answer: &serde_json::Value| answer["objects"][0].clone();
    assert!(
        row(&named).get("as_of").is_some_and(|day| day.is_string()),
        "a named as_of comes back: {named}"
    );
    assert!(row(&without).get("as_of").is_none(), "{without}");
}

/// **`unreviewed` and `near` each narrow a call on their own; `overdue` does
/// not, it filters what a kind, parent or view already chose.** The served text
/// for a call that narrows nothing lists the first two and leaves `overdue` out.
/// Paired: `overdue` beside a kind is a question.
#[tokio::test]
async fn unreviewed_and_near_narrow_a_call_alone_and_overdue_does_not() {
    let jojobot = crate::harness::handler_shipped();
    let sid = writing_as(&jojobot);
    let blocked = |answered: &serde_json::Value| answered["status"] == "blocked";
    let ask = |args: RecallArgs| {
        let jojobot = &jojobot;
        async move { recall_json(jojobot, args).await }
    };
    let unreviewed = ask(RecallArgs {
        unreviewed: Some(true),
        ..bare_recall(&sid)
    })
    .await;
    assert!(!blocked(&unreviewed), "unreviewed alone: {unreviewed}");
    let near = ask(RecallArgs {
        near: Some(NearArgs {
            day: Some("2027-06-04".into()),
            within_days: Some(7),
            clock: None,
        }),
        ..bare_recall(&sid)
    })
    .await;
    assert!(!blocked(&near), "near alone: {near}");
    let overdue_alone = ask(RecallArgs {
        overdue: Some(OverdueArgs { as_of: None }),
        ..bare_recall(&sid)
    })
    .await;
    assert!(blocked(&overdue_alone), "overdue alone: {overdue_alone}");
    let beside_a_kind = ask(RecallArgs {
        kind: Some("rhythm".into()),
        overdue: Some(OverdueArgs { as_of: None }),
        ..bare_recall(&sid)
    })
    .await;
    assert!(
        !blocked(&beside_a_kind),
        "overdue beside a kind: {beside_a_kind}"
    );
}

/// **A named subject comes back past the filters on its records, but not past
/// `overdue`**: the served text says the two questions that keep only some
/// objects apply to a named subject too. A person owes nothing, so asking
/// whether it is overdue drops it; the same call without `overdue` returns it.
#[tokio::test]
async fn a_named_subject_is_dropped_by_overdue_and_kept_without_it() {
    let jojobot = crate::harness::handler_shipped();
    let sid = writing_as(&jojobot);
    jojobot
        .add_entity(Parameters(add_args(
            "person",
            "ned-flanders",
            "Ned Flanders",
        )))
        .await
        .expect("add ok");
    let ask = |overdue: Option<OverdueArgs>| {
        let jojobot = &jojobot;
        let sid = sid.clone();
        async move {
            handles(
                &recall_json(
                    jojobot,
                    RecallArgs {
                        subject: Some("person:ned-flanders".into()),
                        overdue,
                        sid: Some(sid),
                        ..of_nothing()
                    },
                )
                .await,
            )
        }
    };
    assert_eq!(ask(None).await, vec!["person:ned-flanders".to_string()]);
    assert!(ask(Some(OverdueArgs { as_of: None })).await.is_empty());
}

#[tokio::test]
async fn backing_follows_the_latest_write_in_both_provenance_orders() {
    let jojobot = handler();
    for (key, order) in [
        ("shoulder_width", ["inference", "testimony"]),
        ("sleeve_length", ["testimony", "inference"]),
    ] {
        for (at, provenance) in order.into_iter().enumerate() {
            capture_ok(
                &jojobot,
                CaptureArgs {
                    provenance: Some(provenance.into()),
                    sets: Some([(key.into(), ["narrow", "wide"][at].into())].into()),
                    ..capture_args("alpha", "measured")
                },
            )
            .await;
        }
        let backed = recall_json(
            &jojobot,
            RecallArgs {
                backing: Some(true),
                ..recall_args("person:alpha")
            },
        )
        .await;
        let object = &backed["objects"][0];
        assert_eq!(object["fields"][key], "wide", "{backed}");
        assert_eq!(
            object["fields_backing"][key]["provenance"], order[1],
            "{backed}"
        );
    }
    let plain = recall_json(&jojobot, recall_args("person:alpha")).await;
    assert!(
        plain["objects"][0].get("fields_backing").is_none(),
        "{plain}"
    );
}
