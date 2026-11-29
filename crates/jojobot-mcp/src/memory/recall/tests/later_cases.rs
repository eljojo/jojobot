//! Recall cases added after the file of recall cases reached its size: the walk over
//! a dependency an older record wrote as its own field, and the cap a page puts on
//! the history of a run. Kept apart so that file holds its size.

use super::*;

#[tokio::test]
async fn records_agree_with_the_subject_all_the_addresses_name() {
    let jojobot = handler();
    for content in ["Alpha keeps bees", "Alpha rides a bicycle"] {
        capture_ok(&jojobot, capture_args("alpha", content)).await;
    }
    for subject in ["person:alpha", "alpha"] {
        let answer = json_of(
            &jojobot
                .recall(Parameters(RecallArgs {
                    subject: Some(subject.into()),
                    ..of_records(&["person:alpha#f1", "person:alpha#f2"])
                }))
                .await
                .expect("records read"),
        );
        assert_eq!(answer["count"], 2, "{subject}: {answer}");
        assert_eq!(answer["records"][0]["content"], "Alpha keeps bees");
        assert_eq!(answer["records"][1]["content"], "Alpha rides a bicycle");
    }
}

#[tokio::test]
async fn records_agree_with_facts_and_details() {
    let jojobot = handler();
    capture_ok(
        &jojobot,
        CaptureArgs {
            details: Some("Alpha tends the hive on Tuesdays".into()),
            ..capture_args("alpha", "Alpha keeps bees")
        },
    )
    .await;
    let answer = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                facts: Some(true),
                details: Some(true),
                ..of_records(&["person:alpha#f1"])
            }))
            .await
            .expect("records read"),
    );
    assert_eq!(
        answer["records"][0]["content"], "Alpha keeps bees",
        "{answer}"
    );
    assert_eq!(
        answer["records"][0]["details"],
        "Alpha tends the hive on Tuesdays"
    );
}

#[tokio::test]
async fn records_agree_with_record_keys_and_keep_only_the_keys_asked_for() {
    let jojobot = handler();
    capture_ok(
        &jojobot,
        CaptureArgs {
            details: Some("Alpha tends the hive on Tuesdays".into()),
            ..capture_args("alpha", "Alpha keeps bees")
        },
    )
    .await;
    let answer = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                record_keys: Some(vec!["details".into()]),
                ..of_records(&["person:alpha#f1"])
            }))
            .await
            .expect("records read"),
    );
    let record = &answer["records"][0];
    assert_eq!(record["address"], "person:alpha#f1", "{answer}");
    assert_eq!(record["details"], "Alpha tends the hive on Tuesdays");
    assert_eq!(record.as_object().expect("one record").len(), 2);
    let omitted = answer["records_narrowed"]["left_out_keys"]
        .as_array()
        .unwrap_or_else(|| panic!("narrowed keys are named: {answer}"));
    assert!(omitted.iter().any(|key| key == "content"), "{answer}");
    assert!(omitted.iter().any(|key| key == "provenance"), "{answer}");
}

#[tokio::test]
async fn records_agree_keeps_missing_reasons_beside_narrowed_records() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "Alpha keeps bees")).await;
    let asked = ["person:alpha#f1", "person:alpha#f999", "not-an-address"];
    let answer = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                record_keys: Some(vec!["content".into()]),
                ..of_records(&asked)
            }))
            .await
            .expect("records read"),
    );
    assert_eq!(answer["count"], 3, "{answer}");
    let records = answer["records"].as_array().expect("the three addresses");
    assert_eq!(records.len(), asked.len(), "{answer}");
    assert_eq!(records[0]["address"], asked[0], "{answer}");
    assert_eq!(records[0]["content"], "Alpha keeps bees", "{answer}");
    assert_eq!(records[0].as_object().unwrap().len(), 2, "{answer}");
    for (record, address) in records[1..].iter().zip(&asked[1..]) {
        assert_eq!(record["address"], *address, "{answer}");
        assert!(
            record["missing"]
                .as_str()
                .is_some_and(|why| !why.is_empty()),
            "{answer}"
        );
        assert_eq!(record.as_object().unwrap().len(), 2, "{answer}");
    }
    let omitted = answer["records_narrowed"]["left_out_keys"]
        .as_array()
        .expect("real record narrowing is reported");
    assert!(!omitted.iter().any(|key| key == "missing"), "{answer}");
}

#[tokio::test]
async fn records_agree_only_when_every_address_belongs_to_the_subject() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "Alpha keeps bees")).await;
    capture_ok(&jojobot, capture_args("beta", "Beta rides a bicycle")).await;
    let answer = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                subject: Some("person:alpha".into()),
                ..of_records(&["person:alpha#f1", "person:beta#f1"])
            }))
            .await
            .expect("refusal answers"),
    );
    assert_eq!(answer["status"], "blocked", "{answer}");
    assert_eq!(answer["wrote"], false);
    assert!(answer.to_string().contains("subject"));
    assert!(answer.get("records").is_none());
}

#[tokio::test]
async fn records_agree_does_not_hide_another_selection_behind_compatible_arguments() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "Alpha keeps bees")).await;
    let answer = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                subject: Some("person:alpha".into()),
                facts: Some(true),
                record_keys: Some(vec!["content".into()]),
                kind: Some("person".into()),
                ..of_records(&["person:alpha#f1"])
            }))
            .await
            .expect("refusal answers"),
    );
    assert_eq!(answer["status"], "blocked", "{answer}");
    assert_eq!(answer["wrote"], false);
    assert!(answer.get("records").is_none());
}

async fn a_location_to_read_in_history(jojobot: &Jojobot) -> String {
    let written = capture_ok(
        jojobot,
        CaptureArgs {
            shape: Some("location".into()),
            object: Some("place:daredevil-gorge".into()),
            ..capture_args("person:alpha", "spends the afternoon at the gorge")
        },
    )
    .await;
    written["address"]
        .as_str()
        .expect("the claim's address")
        .into()
}

async fn read_location_history(jojobot: &Jojobot, address: &str) -> serde_json::Value {
    json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                history_record: Some(address.into()),
                ..of("person:alpha")
            }))
            .await
            .expect("history answers"),
    )
}

/// **A history edge is a writable edge**, with the same public handle an
/// ordinary record serves. Copying it must reach the object it names.
#[tokio::test]
async fn a_record_history_edge_can_be_copied_into_capture() {
    let jojobot = handler();
    let address = a_location_to_read_in_history(&jojobot).await;
    let history = read_location_history(&jojobot, &address).await;
    let edge = &history["objects"][0]["record_history"]["writes"][0]["edge"];
    let copied = json_of(
        &jojobot
            .capture(Parameters(CaptureArgs {
                shape: Some(edge["type"].as_str().expect("shape").into()),
                object: Some(edge["object"].as_str().expect("object").into()),
                ..capture_args("person:alpha", "returns to the same place")
            }))
            .await
            .expect("a copied history edge is accepted"),
    );
    assert_ne!(copied["status"], "blocked", "{copied}");
    assert_eq!(copied["edge"], history["objects"][0]["facts"][0]["edge"]);
    assert_eq!(edge["object"], "place:daredevil-gorge", "{history}");
}

/// **The historical pointer follows a rename**, just as the same claim's
/// current edge does; the old handle is not the object's public name today.
#[tokio::test]
async fn a_record_history_edge_names_the_object_under_its_current_handle() {
    let jojobot = handler();
    let address = a_location_to_read_in_history(&jojobot).await;
    let renamed = json_of(
        &jojobot
            .rename_entity(Parameters(RenameEntityArgs {
                request_id: None,
                handle: "place:daredevil-gorge".into(),
                to: "place:shelbyville".into(),
                parent: None,
                recorded_at: None,
                override_token: None,
                override_reason: None,
                sid: Some(writing_as(&jojobot)),
            }))
            .await
            .expect("rename answers"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");
    let history = read_location_history(&jojobot, &address).await;
    let ordinary = &history["objects"][0]["facts"][0]["edge"];
    assert_eq!(ordinary["object"], "place:shelbyville", "{history}");
    assert_eq!(
        history["objects"][0]["record_history"]["writes"][0]["edge"], *ordinary,
        "{history}"
    );
}

/// **Archiving the far end leaves both reads naming the same thing**; a
/// historical pointer does not become an opaque id when the thing is archived.
#[tokio::test]
async fn a_record_history_edge_to_an_archived_object_matches_the_ordinary_edge() {
    let jojobot = handler();
    let address = a_location_to_read_in_history(&jojobot).await;
    let archived = json_of(
        &jojobot
            .archive_entity(Parameters(ArchiveEntityArgs {
                request_id: None,
                handle: "place:daredevil-gorge".into(),
                reason: "no longer visited".into(),
                restore: None,
                sid: Some(writing_as(&jojobot)),
            }))
            .await
            .expect("archive answers"),
    );
    assert_ne!(archived["status"], "blocked", "{archived}");
    let history = read_location_history(&jojobot, &address).await;
    let ordinary = &history["objects"][0]["facts"][0]["edge"];
    assert_eq!(ordinary["object"], "place:daredevil-gorge", "{history}");
    assert_eq!(
        history["objects"][0]["record_history"]["writes"][0]["edge"], *ordinary,
        "{history}"
    );
}

/// **A page of a run's history holds at most `limit` of what `offset` counts**,
/// and reading on reaches each once. The journal of a run is counted in wordings:
/// an entry amended once has two. With a limit of one, each part carries one
/// wording, names the older ones it left out and the offset that reads on, and the
/// two parts together carry both once. **Paired** with the same call that sends no
/// limit, which carries both whole and names nothing left out.
#[tokio::test]
async fn a_limit_caps_a_page_of_a_runs_journal_history_the_way_offset_counts_it() {
    let jojobot = crate::harness::handler();
    let sid = writing_as(&jojobot);
    let receipt = journal_with_focus(&jojobot, &sid, "a short beat", "a small run").await;
    amend_newest(&jojobot, &sid, "a short beat, said again").await;
    let handle = format!(
        "session:{}",
        receipt["session"].as_str().expect("the run it landed in")
    );
    let read = |offset: Option<u32>, limit: Option<u32>| {
        let (jojobot, sid, handle) = (&jojobot, sid.clone(), handle.clone());
        async move {
            json_of(
                &jojobot
                    .recall(Parameters(RecallArgs {
                        sid: Some(sid),
                        history: Some("journal".into()),
                        offset,
                        limit,
                        ..of(&handle)
                    }))
                    .await
                    .expect("recall answers"),
            )
        }
    };
    let revisions = |answer: &serde_json::Value| -> Vec<u64> {
        answer["objects"][0]["history"]["entries"]
            .as_array()
            .map(|entries| {
                entries
                    .iter()
                    .flat_map(|entry| entry["wordings"].as_array().cloned().unwrap_or_default())
                    .map(|wording| wording["revision"].as_u64().expect("a revision"))
                    .collect()
            })
            .unwrap_or_default()
    };

    let whole = read(None, None).await;
    assert_eq!(whole["objects"][0]["history"]["shown"], 2, "{whole}");
    assert!(
        whole["objects"][0]["history"].get("not_shown").is_none(),
        "{whole}"
    );

    let first = read(None, Some(1)).await;
    let history = &first["objects"][0]["history"];
    assert_eq!(history["count"], 2, "{first}");
    assert_eq!(history["shown"], 1, "a page of one: {first}");
    assert_eq!(history["not_shown"]["count"], 1, "{first}");
    let next = history["not_shown"]["offset"].as_u64().expect("an offset");
    assert_eq!(next, 1, "{first}");

    let second = read(Some(next as u32), Some(1)).await;
    let history = &second["objects"][0]["history"];
    assert_eq!(history["shown"], 1, "{second}");
    assert!(history.get("not_shown").is_none(), "{second}");

    let mut reached = revisions(&first);
    reached.extend(revisions(&second));
    reached.sort_unstable();
    let mut every = revisions(&whole);
    every.sort_unstable();
    assert_eq!(reached, every, "each wording once");
    assert_eq!(reached.len(), 2, "{reached:?}");
}

/// **The same cap on the changes of a field of a run.** `focus` changes with each
/// beat that moves it; a limit of one carries one change a page, `not_shown` counts
/// the rest exactly, and reading on reaches every change once.
#[tokio::test]
async fn a_limit_caps_a_page_of_a_runs_field_history_the_way_offset_counts_it() {
    let jojobot = crate::harness::handler();
    let sid = writing_as(&jojobot);
    let receipt = journal_with_focus(&jojobot, &sid, "first beat", "first focus").await;
    journal_with_focus(&jojobot, &sid, "second beat", "second focus").await;
    journal_with_focus(&jojobot, &sid, "third beat", "third focus").await;
    let handle = format!(
        "session:{}",
        receipt["session"].as_str().expect("the run it landed in")
    );
    let read = |offset: Option<u32>, limit: Option<u32>| {
        let (jojobot, sid, handle) = (&jojobot, sid.clone(), handle.clone());
        async move {
            json_of(
                &jojobot
                    .recall(Parameters(RecallArgs {
                        sid: Some(sid),
                        history: Some("focus".into()),
                        offset,
                        limit,
                        ..of(&handle)
                    }))
                    .await
                    .expect("recall answers"),
            )
        }
    };
    let whole = read(None, None).await;
    let total = whole["objects"][0]["history"]["count"]
        .as_u64()
        .expect("a count") as usize;
    assert!(
        total >= 3,
        "the focus changed at least three times: {whole}"
    );
    assert_eq!(whole["objects"][0]["history"]["shown"], total, "{whole}");

    let mut positions: Vec<u64> = Vec::new();
    let mut offset = None;
    let mut parts = 0;
    loop {
        let answer = read(offset, Some(1)).await;
        parts += 1;
        assert!(parts <= total + 1, "the parts never end: {answer}");
        let history = &answer["objects"][0]["history"];
        assert_eq!(history["shown"], 1, "a page of one: {answer}");
        positions.extend(
            history["writes"]
                .as_array()
                .expect("the changes")
                .iter()
                .map(|write| write["position"].as_u64().expect("a position")),
        );
        match history.get("not_shown") {
            Some(left) => {
                let next = left["offset"].as_u64().expect("an offset");
                assert_eq!(
                    left["count"].as_u64(),
                    Some(total as u64 - next),
                    "{answer}"
                );
                offset = Some(next as u32);
            }
            None => break,
        }
    }
    assert_eq!(parts, total, "one change a part");
    positions.sort_unstable();
    positions.dedup();
    assert_eq!(positions.len(), total, "every change once: {positions:?}");
}

/// **Each object carries its own distance when `overdue` is asked beside
/// `unreviewed`.** The owed pass sorts the objects by when they fall due and the
/// review pass sorts them again by when they last changed, so the distances have
/// to follow their objects and not their places. The thing that fell due first
/// was written second here, so the two orders disagree.
#[tokio::test]
async fn overdue_beside_unreviewed_serves_each_object_its_own_distance() {
    let jojobot = crate::harness::handler_shipped();
    let acting = run_on(&jojobot, "2026-03-15").await;
    for (slug, runs_out) in [("zeta", "2026-03-12"), ("epsilon", "2026-03-01")] {
        let made = jojobot
            .add_entity(Parameters(AddEntityArgs {
                sets: Some(
                    [("runs_out".to_string(), runs_out.to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..add_args("thing", slug, slug)
            }))
            .await
            .expect("add ok");
        assert_ne!(json_of(&made)["status"], "blocked", "{}", json_of(&made));
    }

    let answered = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                kind: Some("thing".into()),
                overdue: Some(OverdueArgs { as_of: None }),
                unreviewed: Some(true),
                sid: Some(acting),
                ..of_nothing()
            }))
            .await
            .expect("recall answers"),
    );
    let days = |handle: &str| {
        answered["objects"]
            .as_array()
            .expect("objects")
            .iter()
            .find(|row| row["id"] == handle)
            .map(|row| row["overdue_by_days"].clone())
    };
    assert_eq!(
        handles(&answered),
        ["thing:zeta", "thing:epsilon"],
        "the review pass puts the older change first, which is the order this case needs: {answered}"
    );
    assert_eq!(days("thing:epsilon"), Some(14.into()), "{answered}");
    assert_eq!(days("thing:zeta"), Some(3.into()), "{answered}");
}

/// **Each object carries its own readiness when `ready` is asked beside
/// `unreviewed`.** The readiness pass hands back one verdict per object in the
/// order it found them, and the review pass then sorts the objects by when they
/// last changed, so the verdicts have to follow their objects and not their
/// places. The ready piece was written first here, so the two orders disagree.
#[tokio::test]
async fn the_plan_beside_unreviewed_serves_each_piece_its_own_readiness() {
    let jojobot = crate::harness::handler_shipped();
    let acting = run_on(&jojobot, "2026-03-15").await;
    work_with(&jojobot, "work:zeta", &[("status", "next")]).await;
    work_with(
        &jojobot,
        "work:epsilon",
        &[("status", "next"), ("depends_on", "work:zeta")],
    )
    .await;

    let answered = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                view: Some("plan".into()),
                unreviewed: Some(true),
                sid: Some(acting),
                ..of_nothing()
            }))
            .await
            .expect("recall answers"),
    );
    assert_eq!(
        listed(&answered),
        ["work:zeta", "work:epsilon"],
        "the review pass puts the older change first, which is the order this case needs: {answered}"
    );
    assert_eq!(
        listed_object(&answered, "work:zeta")["ready"],
        true,
        "{answered}"
    );
    assert_eq!(
        listed_object(&answered, "work:epsilon")["ready"],
        false,
        "{answered}"
    );
}

/// A loop with only the keys given, made under a thing.
async fn a_loop_holding(jojobot: &Jojobot, handle: &str, keys: &[(&str, &str)]) {
    ensure(jojobot, "thing:kettle").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..add_args("rhythm", handle, handle)
        }))
        .await
        .expect("add ok");
    if keys.is_empty() {
        return;
    }
    capture_ok(
        jojobot,
        CaptureArgs {
            sets: Some(
                keys.iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
            ),
            ..capture_args(&format!("rhythm:{handle}"), "the loop, set up")
        },
    )
    .await;
}

/// **The owed pass marks every object it was asked of, the ones it drops too.**
/// One loop per way a due day reads, asked as of 2026-08-10: late, due that day,
/// a day ahead (dropped, still marked), a cadence never checked in, no schedule
/// at all, and a schedule half written. The kept ones are the owed ones; the marks
/// are all six.
#[tokio::test]
async fn the_owed_pass_marks_every_object_it_was_asked_of_whether_or_not_it_keeps_it() {
    use crate::memory::view_run::{self, DueMark};
    use jojobot_domain::attention;

    let (jojobot, served) = crate::harness::handler_staged();
    a_rhythm(&jojobot, "alpha", "7", "2026-08-01").await;
    a_rhythm(&jojobot, "omega", "7", "2026-08-03").await;
    a_rhythm(&jojobot, "sigma", "90", "2026-08-01").await;
    a_loop_holding(
        &jojobot,
        "kappa",
        &[("cadence_days", "7"), ("advances_from", "due_date")],
    )
    .await;
    a_loop_holding(&jojobot, "theta", &[]).await;
    // A schedule half written: no verb writes it now, so it goes past the guard.
    a_loop_holding(&jojobot, "lambda", &[]).await;
    served.fields_past_the_guard("rhythm:lambda", &[("advances_from", "due_date")]);

    let question = view_run::Question::new(
        jojobot_domain::memory::graph::Selection {
            kind: Some(EntityKind::RHYTHM),
            ..Default::default()
        },
        jojobot_domain::memory::graph::Include::default(),
        None,
        None,
    );
    let mut selected = view_run::select(&served.reads, &[], &question.query, None)
        .await
        .unwrap_or_else(|_| panic!("the rhythms are selected"));
    let carriers = attention::shipped();
    let carriers: Vec<&dyn attention::Carrier> =
        carriers.iter().map(std::convert::AsRef::as_ref).collect();
    let day = "2026-08-10".parse().expect("a day");
    let pass = view_run::keep_owed(
        &mut selected.objects,
        &carriers,
        &std::collections::BTreeMap::new(),
        day,
        day,
    );

    let mark = |handle: &str| -> DueMark {
        *pass
            .marks
            .get(&EntityId(format!("rhythm:{handle}")))
            .unwrap_or_else(|| panic!("rhythm:{handle} has a mark"))
    };
    let on = |day: &str| attention::Due::On(day.parse().expect("a day"));
    assert_eq!(
        pass.marks.len(),
        6,
        "every object is marked: {:?}",
        pass.marks
    );
    assert_eq!(
        (mark("alpha").due, mark("alpha").days_overdue),
        (on("2026-08-08"), Some(2))
    );
    assert_eq!(
        (mark("omega").due, mark("omega").days_overdue),
        (on("2026-08-10"), Some(0))
    );
    assert_eq!(
        (mark("sigma").due, mark("sigma").days_overdue),
        (on("2026-10-30"), Some(-81)),
        "a loop not yet due is dropped from the found and still marked"
    );
    assert_eq!(mark("kappa").due, attention::Due::NotYetOpened);
    assert_eq!(mark("theta").due, attention::Due::Never);
    assert_eq!(mark("lambda").due, attention::Due::Unreadable);
    assert_eq!(mark("lambda").days_overdue, None);

    let mut kept: Vec<_> = selected
        .objects
        .iter()
        .map(|object| object.entity.id.0.clone())
        .collect();
    kept.sort();
    assert_eq!(
        kept,
        ["rhythm:alpha", "rhythm:lambda", "rhythm:omega"],
        "what the pass keeps is unchanged by the marks"
    );
    assert_eq!(pass.excluded, 3);
}

/// **A key's history names the writer and the run of each write.** A capture
/// from a booted bot names both. The write that names neither is the storage
/// contract's case, `a_keys_history_names_the_writer_and_run_of_each_write`.
#[tokio::test]
async fn the_history_of_a_key_names_the_writer_and_the_run() {
    let jojobot = handler();
    let acting = run_on(&jojobot, "2026-03-15").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("donuts_eaten".to_string(), "1".to_string())]
                    .into_iter()
                    .collect(),
            ),
            sid: Some(acting.clone()),
            ..capture_args("alpha", "ate one")
        },
    )
    .await;

    let asked = recall_json(
        &jojobot,
        RecallArgs {
            history: Some("donuts_eaten".into()),
            ..of("alpha")
        },
    )
    .await;
    let writes = &asked["objects"][0]["history"]["writes"];
    assert_eq!(writes[0]["writer"], "bot:otto", "{asked}");
    assert_eq!(
        writes[0]["run"],
        run_name(&jojobot, &acting),
        "the booted capture names its run by the public name: {asked}"
    );
}

/// **A recall over a kind serves every readable thing when one thing's document
/// cannot be read, and names the unreadable one** (rule 130). One damaged record
/// must not blind a bot to the rest, nor to which one is broken. The State holds
/// `work:gamma` under a merge chain a log damaged, so the answer names all three
/// before the damage and the two it can read whole after it.
#[tokio::test]
async fn a_recall_over_a_kind_serves_the_readable_things_and_names_the_unreadable_one() {
    let (healthy, served) = crate::harness::handler_staged();
    let _ = writing_as(&healthy);
    for (slug, status) in [("alpha", "next"), ("gamma", "next"), ("delta", "now")] {
        healthy
            .add_entity(Parameters(AddEntityArgs {
                sets: Some(std::collections::BTreeMap::from([(
                    "status".to_string(),
                    status.to_string(),
                )])),
                ..add_args("work", slug, slug)
            }))
            .await
            .expect("add ok");
    }
    let args = || RecallArgs {
        kind: Some("work".into()),
        ..of_nothing()
    };

    let whole = recall_json(&healthy, args()).await;
    assert_eq!(whole["count"], 3, "{whole}");
    assert!(whole.get("unreadable").is_none(), "{whole}");

    served.damage_the_merge_chain_of("work:gamma");
    let served = recall_json(&healthy, args()).await;
    let mut readable = handles(&served);
    readable.sort();
    assert_eq!(
        readable,
        vec!["work:alpha".to_string(), "work:delta".to_string()],
        "{served}"
    );
    assert_eq!(served["count"], 2, "{served}");
    assert_eq!(
        listed_object(&served, "work:alpha")["fields"]["status"],
        "next",
        "{served}"
    );
    let unreadable = served["unreadable"]
        .as_array()
        .expect("the damage is named");
    assert_eq!(unreadable.len(), 1, "{served}");
    assert_eq!(unreadable[0]["handle"], "work:gamma", "{served}");
    assert_eq!(unreadable[0]["fix_by"], "person", "{served}");
    assert!(
        unreadable[0]["unreadable"]
            .as_str()
            .is_some_and(|why| !why.is_empty()),
        "{served}"
    );
}

/// **Damage names the damaged thing, never the thing the call asked about**
/// (rule 130). A walk from the healthy `work:sigma` reaches its project,
/// `project:atlas`, whose merge chain is damaged, and a key history is asked of
/// every object it reaches: the answer names `project:atlas` under `unreadable`
/// with `fix_by: person`, whatever else the answer serves.
#[tokio::test]
async fn a_key_history_over_a_walk_that_reaches_damage_names_the_damaged_thing() {
    let (healthy, served) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    child_work(&healthy, "sigma", "project:atlas").await;
    served.damage_the_merge_chain_of("project:atlas");

    let served = recall_json(
        &healthy,
        RecallArgs {
            subject: Some("work:sigma".into()),
            history: Some("status".into()),
            follow: Some(FollowArgs {
                shape: None,
                relation: Some("parent".into()),
                direction: None,
                depth: Some(1),
                keeping: None,
                fits_type: None,
            }),
            sid: Some(writing_as(&healthy)),
            ..of_nothing()
        },
    )
    .await;
    let unreadable = served["unreadable"]
        .as_array()
        .unwrap_or_else(|| panic!("the damage is not named: {served}"));
    assert_eq!(unreadable.len(), 1, "{served}");
    assert_eq!(unreadable[0]["handle"], "project:atlas", "{served}");
    assert_eq!(unreadable[0]["fix_by"], "person", "{served}");
}

/// **A walk that reaches a damaged thing names it, with no key history asked**
/// (rule 130). The walk reads every thing to find where it goes; the damaged
/// project's record cannot be read and the project is not in the answer, so only
/// what the walk could not read, kept apart from the answer, can name it.
#[tokio::test]
async fn a_walk_that_reaches_a_damaged_thing_names_it_as_unreadable() {
    let (healthy, served) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    child_work(&healthy, "sigma", "project:atlas").await;
    served.damage_the_merge_chain_of("project:atlas");

    let served = recall_json(
        &healthy,
        RecallArgs {
            subject: Some("work:sigma".into()),
            follow: Some(FollowArgs {
                shape: None,
                relation: Some("parent".into()),
                direction: None,
                depth: Some(1),
                keeping: None,
                fits_type: None,
            }),
            sid: Some(writing_as(&healthy)),
            ..of_nothing()
        },
    )
    .await;
    let unreadable = served["unreadable"]
        .as_array()
        .unwrap_or_else(|| panic!("the damage is not named: {served}"));
    assert_eq!(unreadable.len(), 1, "{served}");
    assert_eq!(unreadable[0]["handle"], "project:atlas", "{served}");
    assert_eq!(unreadable[0]["fix_by"], "person", "{served}");
}

/// **A walk names only the damaged things its answer points at** (rule 130). It
/// reads every thing to find where it goes, so a damaged thing the question never
/// reached is read too; the answer has nothing to say of it, and naming it would
/// tell a caller of damage that is no part of what they asked.
#[tokio::test]
async fn a_walk_does_not_name_a_damaged_thing_its_answer_never_points_at() {
    let (healthy, served) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    child_work(&healthy, "sigma", "project:atlas").await;
    child_work(&healthy, "omega", "project:atlas").await;
    served.damage_the_merge_chain_of("work:omega");

    let served = recall_json(
        &healthy,
        RecallArgs {
            subject: Some("work:sigma".into()),
            follow: Some(FollowArgs {
                shape: None,
                relation: Some("parent".into()),
                direction: None,
                depth: Some(1),
                keeping: None,
                fits_type: None,
            }),
            sid: Some(writing_as(&healthy)),
            ..of_nothing()
        },
    )
    .await;
    assert!(
        served.get("unreadable").is_none_or(|named| named.is_null()),
        "a damaged sibling the answer does not point at was named: {served}"
    );
}

/// **A damaged thing the answer serves as its subject is named once.** The walk
/// reads it and its read fails, the answer takes it out and names it, and the naming
/// of what the answer points at does not name it again.
#[tokio::test]
async fn a_damaged_subject_is_named_once() {
    let (healthy, served) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    child_work(&healthy, "sigma", "project:atlas").await;
    served.damage_the_merge_chain_of("project:atlas");

    let served = recall_json(
        &healthy,
        RecallArgs {
            subject: Some("project:atlas".into()),
            follow: Some(FollowArgs {
                shape: None,
                relation: Some("parent".into()),
                direction: None,
                depth: Some(1),
                keeping: None,
                fits_type: None,
            }),
            sid: Some(writing_as(&healthy)),
            ..of_nothing()
        },
    )
    .await;
    let unreadable = served["unreadable"]
        .as_array()
        .unwrap_or_else(|| panic!("the damage is not named: {served}"));
    assert_eq!(unreadable.len(), 1, "{served}");
    assert_eq!(unreadable[0]["handle"], "project:atlas", "{served}");
}

/// **A walk in does not name a damaged tree child** (rule 130). A walk in along `parent`
/// follows the key of that name on records, and a child filed under the subject by the
/// tree is not reached, so it could not have been in the answer. Children are named for a
/// recall with a parent, and only there.
#[tokio::test]
async fn a_walk_in_does_not_name_a_damaged_tree_child_of_the_subject() {
    let (healthy, served) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    child_work(&healthy, "sigma", "project:atlas").await;
    served.damage_the_merge_chain_of("work:sigma");

    let served = recall_json(
        &healthy,
        RecallArgs {
            subject: Some("project:atlas".into()),
            follow: Some(FollowArgs {
                shape: None,
                relation: Some("parent".into()),
                direction: Some("in".into()),
                depth: Some(1),
                keeping: None,
                fits_type: None,
            }),
            sid: Some(writing_as(&healthy)),
            ..of_nothing()
        },
    )
    .await;
    assert!(
        served.get("unreadable").is_none_or(|named| named.is_null()),
        "a damaged tree child no walk in reaches was named: {served}"
    );
}

/// **A recall of the things under a parent names a damaged one once.** The call
/// reaches the children, so a child it cannot read is named and not left out.
#[tokio::test]
async fn a_recall_of_the_children_names_a_damaged_child_once() {
    let (healthy, served) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    child_work(&healthy, "sigma", "project:atlas").await;
    child_work(&healthy, "tau", "project:atlas").await;
    served.damage_the_merge_chain_of("work:sigma");

    let served = recall_json(
        &healthy,
        RecallArgs {
            parent: Some("project:atlas".into()),
            sid: Some(writing_as(&healthy)),
            ..of_nothing()
        },
    )
    .await;
    let unreadable = served["unreadable"]
        .as_array()
        .unwrap_or_else(|| panic!("the damaged child is not named: {served}"));
    assert_eq!(unreadable.len(), 1, "{served}");
    assert_eq!(unreadable[0]["handle"], "work:sigma", "{served}");
}

/// **A walk in along an edge shape does not name a damaged child that is no
/// link of that shape** (rule 130). The child is a child by its parent, which a walk
/// along a shape never reaches, so it could not have been in the answer.
#[tokio::test]
async fn a_walk_in_along_a_shape_does_not_name_a_damaged_child_it_cannot_reach() {
    let (healthy, served) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    child_work(&healthy, "sigma", "project:atlas").await;
    served.damage_the_merge_chain_of("work:sigma");

    let served = recall_json(
        &healthy,
        RecallArgs {
            subject: Some("project:atlas".into()),
            follow: Some(FollowArgs {
                shape: Some("membership".into()),
                relation: None,
                direction: Some("in".into()),
                depth: Some(1),
                keeping: None,
                fits_type: None,
            }),
            sid: Some(writing_as(&healthy)),
            ..of_nothing()
        },
    )
    .await;
    assert!(
        served.get("unreadable").is_none_or(|named| named.is_null()),
        "a damaged child no membership edge reaches was named: {served}"
    );
}

/// **A recall of the things under a parent does not name a damaged child of another
/// kind than the one it asks for.** The kind filter would have left it out.
#[tokio::test]
async fn a_recall_under_a_parent_does_not_name_a_damaged_child_of_another_kind() {
    let (healthy, served) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    child_work(&healthy, "sigma", "project:atlas").await;
    served.damage_the_merge_chain_of("work:sigma");

    let served = recall_json(
        &healthy,
        RecallArgs {
            parent: Some("project:atlas".into()),
            kind: Some("project".into()),
            sid: Some(writing_as(&healthy)),
            ..of_nothing()
        },
    )
    .await;
    assert!(
        served.get("unreadable").is_none_or(|named| named.is_null()),
        "a damaged child the kind filter leaves out was named: {served}"
    );
}

/// **A read of a view that fails stops the lookup and is never "no such view"** (rule 130).
/// The lookup reads the view first; that read fails, and the stop says so instead of
/// offering the views that exist.
#[tokio::test]
async fn a_view_that_cannot_be_read_stops_the_lookup_and_is_not_no_such_view() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    // The first read of the lookup is the view itself: the gate declines that one.
    let calls = Arc::new(AtomicUsize::new(0));
    let declining = blind.with_reads(jojobot_domain::log::claims::Reads::new(
        healthy
            .reads
            .claims_lender()
            .expect("the fake lends a State"),
        Arc::new(move || match calls.fetch_add(1, Ordering::SeqCst) {
            0 => Err(MemoryError::Store("the view cannot be read".into())),
            _ => Ok(()),
        }),
    ));

    let stopped = declining
        .asked_by_name("alpha", of_nothing(), jiff::civil::date(2026, 11, 22))
        .await;
    assert!(
        matches!(stopped, Err(ViewStop::Outage(MemoryError::Store(_)))),
        "a view that could not be read was not stopped as a failed read"
    );
}

/// **A walk in along `parent` follows the KEY called parent on records, and not the tree**
/// (rule 130 for what it may name). `parent` is declared a reference key on vouchers, so
/// the relation is accepted, and it reaches records whose `parent` field points at the
/// subject. A child filed under the subject by the tree is not reached, so a call that
/// asks for what points at the subject along it does not ask for the tree children.
#[tokio::test]
async fn a_walk_in_along_parent_follows_the_key_and_not_the_tree() {
    let healthy = handler();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    child_work(&healthy, "sigma", "project:atlas").await;
    let served = recall_json(
        &healthy,
        RecallArgs {
            subject: Some("project:atlas".into()),
            follow: Some(FollowArgs {
                shape: None,
                relation: Some("parent".into()),
                direction: Some("in".into()),
                depth: Some(1),
                keeping: None,
                fits_type: None,
            }),
            sid: Some(writing_as(&healthy)),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        served["objects"][0]["connected"],
        serde_json::json!([]),
        "{served}"
    );
}

/// **An outage names its thing as one to retry; damage names it as one a person
/// repairs.** The same list carries both, and an outage heals itself.
#[test]
fn an_unreadable_thing_is_told_by_what_failed_to_read_it() {
    let thing = EntityId("role:kappa".into());
    let named = unreadable_things_json(&[
        (
            thing.clone(),
            MemoryError::Store("the heartbeat home could not be read".into()),
        ),
        (
            thing,
            MemoryError::StoredDamage {
                what: "merge events lead back to where they began".into(),
                things: Vec::new(),
            },
        ),
    ]);
    assert_eq!(named[0]["fix_by"], "retry", "{named}");
    assert_eq!(named[1]["fix_by"], "person", "{named}");
}

/// **A key history asked of a damaged thing names that thing under `unreadable`**
/// (rule 130), with `fix_by: person`: the reader that met the damage names the
/// things in the loop, and the answer carries nothing else it could have taken for
/// the thing asked about.
#[tokio::test]
async fn a_key_history_of_a_damaged_thing_names_it_as_unreadable() {
    let (healthy, served) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    served.damage_the_merge_chain_of("project:atlas");

    let served = recall_json(
        &healthy,
        RecallArgs {
            subject: Some("project:atlas".into()),
            history: Some("status".into()),
            sid: Some(writing_as(&healthy)),
            ..of_nothing()
        },
    )
    .await;
    let unreadable = served["unreadable"]
        .as_array()
        .unwrap_or_else(|| panic!("the damage is not named: {served}"));
    assert_eq!(unreadable.len(), 1, "{served}");
    assert_eq!(unreadable[0]["handle"], "project:atlas", "{served}");
    assert_eq!(unreadable[0]["fix_by"], "person", "{served}");
}

/// 🚨 **A roots question beside a key filter the index decides still asks whether
/// each parent stands.** The filter keeps the work whose status is `now`, so the
/// index hands the walk those candidates and no others; a standing project that
/// holds no status is not among them, and its child is not a root for that. The
/// positive is in the same answer: the work with no parent is.
#[tokio::test]
async fn roots_beside_an_indexed_filter_find_a_parent_outside_the_candidates() {
    // Judge PORT: roots_beside_an_indexed_filter_find_a_parent_outside_the_candidates.
    use jojobot_adapters::search::Retrieval;
    use jojobot_domain::memory::{NewEntity, NewFact};

    let memory = crate::harness::Served::plain();
    let indexed = memory.indexed().await;
    let jojobot = Jojobot::new(
        memory.ports(),
        Arc::new(Retrieval::new(indexed.index(), vec![indexed.clone()])),
        Arc::new(InMemoryMailboxes::knowing_any_owner()),
        Arc::new(InMemorySessions::new()),
        Arc::new(InMemoryTeachings::new()),
        seeded_registry(),
    );
    let day = jiff::civil::date(2026, 10, 1);
    for (handle, name, parent, status) in [
        ("project:atlas", "Atlas", None, None),
        ("work:beta", "Beta", Some("project:atlas"), Some("now")),
        ("work:gamma", "Gamma", None, Some("now")),
    ] {
        let mut new = NewEntity::new(EntityId(handle.into()), name, "user-named");
        new.parent = parent.map(|p| EntityId(p.into()));
        let added = memory.writes.add_entity(new).await;
        assert!(
            matches!(added, Ok(jojobot_domain::memory::Guarded::Written(_))),
            "{added:?}"
        );
        if let Some(status) = status {
            let mut note = jojobot_domain::memory::testing::contract::state(NewFact {
                fields: [("status".to_string(), status.to_string())].into(),
                ..NewFact::about(EntityId(handle.into()), "where it stands", day)
            });
            note.sets = note.fields.keys().cloned().collect();
            let written = memory.writes.capture(note).await;
            assert!(
                matches!(written, Ok(jojobot_domain::memory::Guarded::Written(_))),
                "{written:?}"
            );
        }
    }

    let answer = recall_json(
        &jojobot,
        RecallArgs {
            roots: Some(true),
            kind: Some("work".into()),
            fields: Some(vec![KeyFilterArgs {
                key: Some("status".into()),
                value: Some("now".into()),
                compare: None,
                scope: Some("thing".into()),
            }]),
            ..of_nothing()
        },
    )
    .await;
    let ids: Vec<&str> = answer["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .map(|o| o["id"].as_str().expect("id"))
        .collect();
    assert_eq!(
        ids,
        ["work:gamma"],
        "the child of a standing project outside the candidates is not a root: {answer}"
    );
}

/// **A key filter over a kind that holds a thing on a merge loop is answered as damage naming
/// that thing** (rule 130), not as a read the State declines for a cause that is not true. The
/// readable things of the kind are asked beside it and answer.
/// Sabotage: answer the filter with a store error that names no thing.
#[tokio::test]
async fn a_key_filter_over_a_kind_with_a_damaged_thing_answers_the_damage_naming_it() {
    let (healthy, served) = crate::harness::handler_staged();
    for slug in ["alpha", "gamma"] {
        crate::memory::testing::ensure(&healthy, &format!("work:{slug}")).await;
    }
    let ask = || {
        served.reads.keys_holding(
            "status",
            &jojobot_domain::memory::filter::Test::Exists,
            Some(jojobot_domain::memory::EntityKind::WORK),
        )
    };
    assert!(ask().await.is_ok(), "the control: nothing is damaged yet");

    served.damage_the_merge_chain_of("work:gamma");
    let refused = ask()
        .await
        .expect_err("a damaged thing in the kind is named");
    match refused {
        jojobot_domain::memory::MemoryError::StoredDamage { things, what } => {
            assert_eq!(
                things,
                [jojobot_domain::memory::EntityId("work:gamma".into())],
                "{what}"
            );
        }
        other => panic!("the damage is answered as damage: {other:?}"),
    }
}

/// A parent's filtered listing names a child it cannot read (rule 130).
#[tokio::test]
async fn a_status_filtered_parent_listing_names_its_unreadable_child() {
    let (healthy, staged) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    child_work(&healthy, "sigma", "project:atlas").await;
    capture_ok(
        &healthy,
        CaptureArgs {
            sets: Some([("status".into(), "next".into())].into()),
            ..capture_args("work:sigma", "ready for the next step")
        },
    )
    .await;
    let args = || RecallArgs {
        parent: Some("project:atlas".into()),
        fields: Some(vec![KeyFilterArgs {
            key: Some("status".into()),
            value: Some("next".into()),
            compare: None,
            scope: Some("thing".into()),
        }]),
        sid: Some(writing_as(&healthy)),
        ..of_nothing()
    };
    let before = recall_json(&healthy, args()).await;
    assert_eq!(before["count"], 1, "{before}");
    assert_eq!(before["objects"][0]["id"], "work:sigma", "{before}");
    staged.damage_the_merge_chain_of("work:sigma");
    let after = recall_json(&healthy, args()).await;
    assert_eq!(after["count"], 0, "{after}");
    let unreadable = after["unreadable"].as_array().expect("the child is named");
    assert_eq!(unreadable.len(), 1, "{after}");
    assert_eq!(unreadable[0]["handle"], "work:sigma", "{after}");
}
