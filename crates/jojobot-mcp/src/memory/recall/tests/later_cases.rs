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
                ..recall_args("person:alpha")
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

/// **An overdue question answers what the whole read and the owed pass answer.**
/// A question that asks what is owed reads only the fields of a thing it will drop.
/// One thing per way that read can go: late, due that day, ahead, never checked in,
/// no schedule, half a schedule, finished, finished by the instance's own word,
/// ended, archived, and one whose fields only its document renders. The answer is
/// held against the selection read whole and narrowed by the same pass.
#[tokio::test]
async fn an_overdue_question_answers_what_the_whole_read_narrowed_answers() {
    use crate::memory::view_run;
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
    a_loop_holding(&jojobot, "lambda", &[]).await;
    served.fields_past_the_guard("rhythm:lambda", &[("advances_from", "due_date")]);
    let late = ("runs_out", "2026-08-04");
    for (handle, keys) in [
        ("work:atlas-root", vec![late, ("status", "next")]),
        ("work:build-the-roof", vec![late, ("status", "done")]),
        ("work:beta-queue", vec![late, ("status", "shipped")]),
        ("thing:battery", vec![late, ("ended", "2026-08-05")]),
        ("thing:canoe", vec![("runs_out", "2026-09-30")]),
        ("work:bart-tent", vec![late, ("status", "next")]),
        ("view:lantern", vec![late, ("where", "status = next")]),
    ] {
        ensure(&jojobot, handle).await;
        served.fields_past_the_guard(handle, &keys);
    }
    jojobot
        .archive_entity(Parameters(ArchiveEntityArgs {
            request_id: None,
            handle: "work:bart-tent".into(),
            reason: "no longer part of the plan".into(),
            restore: None,
            sid: Some(writing_as(&jojobot)),
        }))
        .await
        .expect("archive ok");

    let day = "2026-08-10".parse().expect("a day");
    let mut question = view_run::Question::new(
        jojobot_domain::memory::graph::Selection {
            owed: true,
            ..Default::default()
        },
        jojobot_domain::memory::graph::Include::default(),
        None,
        None,
    );
    question.asks.overdue = Some(day);
    let carriers = attention::shipped();
    let carriers: Vec<&dyn attention::Carrier> =
        carriers.iter().map(std::convert::AsRef::as_ref).collect();
    let instance = [("status_word/shipped".to_string(), "done".to_string())].into();
    let context = view_run::Context {
        carriers: &carriers,
        instance: &instance,
    };

    let answered = view_run::answer(&served.reads, &question, &context)
        .await
        .unwrap_or_else(|_| panic!("the question is answered"));
    let mut whole = view_run::select(&served.reads, &[], &question.query, None)
        .await
        .unwrap_or_else(|_| panic!("the selection is read whole"));
    let read_whole = whole.objects.len();
    let pass = view_run::keep_owed(&mut whole.objects, &carriers, &instance, day, day);
    let owed = answered.narrowed.owed.expect("the owed pass ran");

    // The fixture holds both sides of the pass, or the comparison says nothing.
    let kept: Vec<&str> = whole
        .objects
        .iter()
        .map(|object| object.entity.id.as_str())
        .collect();
    assert_eq!(
        kept,
        [
            "rhythm:lambda",
            "view:lantern",
            "work:atlas-root",
            "rhythm:alpha",
            "rhythm:omega"
        ],
        "half a schedule first, then the oldest due"
    );
    assert!(read_whole > kept.len() + 6, "{read_whole} read whole");
    assert!(
        whole.objects.iter().all(|object| object.ages.is_some()),
        "a kept thing says how old what it holds is"
    );

    assert_eq!(answered.selected.objects, whole.objects);
    assert_eq!(answered.selected.archived_excluded, whole.archived_excluded);
    assert_eq!(answered.selected.merged_excluded, whole.merged_excluded);
    assert_eq!(answered.selected.withheld, whole.withheld);
    assert_eq!(owed.marks, pass.marks);
    assert_eq!(owed.excluded, pass.excluded);
    assert_eq!(owed.excluded_because, pass.excluded_because);
    assert_eq!(owed.by_days, pass.by_days);
    assert_eq!(
        format!("{:?}", owed.unreadable_because),
        format!("{:?}", pass.unreadable_because)
    );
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
            ..recall_args("alpha")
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
/// (rule 130). `work:sigma` depends on `project:atlas`, whose merge chain is
/// damaged. A key history asked of every object a walk out along `depends_on`
/// reaches names `project:atlas` under `unreadable` with `fix_by: person`,
/// whatever else the answer serves.
#[tokio::test]
async fn a_key_history_over_a_walk_that_reaches_damage_names_the_damaged_thing() {
    let (healthy, served) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    work_with(&healthy, "work:sigma", &[("depends_on", "project:atlas")]).await;
    served.damage_the_merge_chain_of("project:atlas");

    let served = recall_json(
        &healthy,
        history_over_a_walk(
            "work:sigma",
            Along {
                shape: None,
                relation: Some("depends_on"),
                direction: "out",
            },
            &healthy,
        ),
    )
    .await;
    let unreadable = served["unreadable"]
        .as_array()
        .unwrap_or_else(|| panic!("the damage is not named: {served}"));
    assert_eq!(unreadable.len(), 1, "{served}");
    assert_eq!(unreadable[0]["handle"], "project:atlas", "{served}");
    assert_eq!(unreadable[0]["fix_by"], "person", "{served}");
}

/// **A walk in names the damaged thing it reaches, as a walk out does** (rule
/// 130). `work:gamma` depends on `work:sigma` and its merge chain is damaged: a
/// key history over the walk in along `depends_on` from `work:sigma` reaches
/// `work:gamma` and names it under `unreadable` with `fix_by: person`, and never
/// leaves it out as though nothing pointed at `work:sigma`.
#[tokio::test]
async fn a_key_history_over_a_walk_in_that_reaches_damage_names_the_damaged_thing() {
    let (healthy, served) = crate::harness::handler_staged();
    work_with(&healthy, "work:sigma", &[]).await;
    work_with(&healthy, "work:gamma", &[("depends_on", "work:sigma")]).await;
    served.damage_the_merge_chain_of("work:gamma");

    let served = recall_json(
        &healthy,
        history_over_a_walk(
            "work:sigma",
            Along {
                shape: None,
                relation: Some("depends_on"),
                direction: "in",
            },
            &healthy,
        ),
    )
    .await;
    let unreadable = served["unreadable"]
        .as_array()
        .unwrap_or_else(|| panic!("the damage is not named: {served}"));
    assert_eq!(unreadable.len(), 1, "{served}");
    assert_eq!(unreadable[0]["handle"], "work:gamma", "{served}");
    assert_eq!(unreadable[0]["fix_by"], "person", "{served}");
}

/// How a walk follows: along an edge shape or along a relation, out or in.
struct Along {
    shape: Option<&'static str>,
    relation: Option<&'static str>,
    direction: &'static str,
}

/// A key history of `status` asked of `subject` and everything one step along
/// `along` reaches.
fn history_over_a_walk(subject: &str, along: Along, jojobot: &Jojobot) -> RecallArgs {
    RecallArgs {
        subject: Some(subject.into()),
        history: Some("status".into()),
        follow: Some(FollowArgs {
            shape: along.shape.map(Into::into),
            relation: along.relation.map(Into::into),
            direction: Some(along.direction.into()),
            depth: Some(1),
            keeping: None,
            fits_type: None,
        }),
        sid: Some(writing_as(jojobot)),
        ..of_nothing()
    }
}

/// The one handle a walk named under `unreadable`, with `fix_by: person`.
fn named_damage(served: &serde_json::Value) -> String {
    let unreadable = served["unreadable"]
        .as_array()
        .unwrap_or_else(|| panic!("the damage is not named: {served}"));
    assert_eq!(unreadable.len(), 1, "{served}");
    assert_eq!(unreadable[0]["fix_by"], "person", "{served}");
    unreadable[0]["handle"].as_str().expect("a handle").into()
}

/// A claim of `subject` that draws an `about` edge at `object`.
async fn about_edge(jojobot: &Jojobot, subject: &str, object: &str) {
    capture_ok(
        jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            shape: Some("about".into()),
            object: Some(object.into()),
            ..capture_args(subject, "is about it")
        },
    )
    .await;
}

/// **A walk out along a key called `parent` names the damaged thing it reaches**
/// (rule 130): `work:sigma` is filed under `project:atlas`, whose merge chain is
/// damaged.
#[tokio::test]
async fn a_key_history_over_a_walk_out_along_parent_names_the_damaged_thing() {
    let (healthy, served) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    child_work(&healthy, "sigma", "project:atlas").await;
    served.damage_the_merge_chain_of("project:atlas");
    let along = Along {
        shape: None,
        relation: Some("parent"),
        direction: "out",
    };

    let served = recall_json(&healthy, history_over_a_walk("work:sigma", along, &healthy)).await;
    assert_eq!(named_damage(&served), "project:atlas", "{served}");
}

/// **A walk in along `parent` names a damaged thing it cannot read**, as a walk out
/// does: `work:sigma` is filed under `project:atlas` and is damaged.
#[tokio::test]
async fn a_key_history_over_a_walk_in_along_parent_names_the_damaged_thing() {
    let (healthy, served) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    child_work(&healthy, "sigma", "project:atlas").await;
    served.damage_the_merge_chain_of("work:sigma");
    let along = Along {
        shape: None,
        relation: Some("parent"),
        direction: "in",
    };

    let served = recall_json(
        &healthy,
        history_over_a_walk("project:atlas", along, &healthy),
    )
    .await;
    assert_eq!(named_damage(&served), "work:sigma", "{served}");
}

/// **A walk out along an edge names the damaged thing it reaches** (rule 130):
/// a claim of `work:sigma` is about `project:atlas`, whose merge chain is damaged.
#[tokio::test]
async fn a_key_history_over_a_walk_out_along_an_edge_names_the_damaged_thing() {
    let (healthy, served) = crate::harness::handler_staged();
    crate::memory::testing::ensure(&healthy, "project:atlas").await;
    work_with(&healthy, "work:sigma", &[]).await;
    about_edge(&healthy, "work:sigma", "project:atlas").await;
    served.damage_the_merge_chain_of("project:atlas");
    let along = Along {
        shape: Some("about"),
        relation: None,
        direction: "out",
    };

    let served = recall_json(&healthy, history_over_a_walk("work:sigma", along, &healthy)).await;
    assert_eq!(named_damage(&served), "project:atlas", "{served}");
}

/// **A walk in along an edge names the damaged thing that may draw it**: a claim of
/// `work:gamma`, whose merge chain is damaged, may be about `work:sigma`.
#[tokio::test]
async fn a_key_history_over_a_walk_in_along_an_edge_names_the_damaged_thing() {
    let (healthy, served) = crate::harness::handler_staged();
    work_with(&healthy, "work:sigma", &[]).await;
    work_with(&healthy, "work:gamma", &[]).await;
    about_edge(&healthy, "work:gamma", "work:sigma").await;
    served.damage_the_merge_chain_of("work:gamma");
    let along = Along {
        shape: Some("about"),
        relation: None,
        direction: "in",
    };

    let served = recall_json(&healthy, history_over_a_walk("work:sigma", along, &healthy)).await;
    assert_eq!(named_damage(&served), "work:gamma", "{served}");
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

/// **A view made with no keys is a view**, so the lookup finds it, and a name that no
/// view has is refused.
#[tokio::test]
async fn a_view_with_no_keys_is_found_and_an_unknown_name_is_refused() {
    let handler = handler();
    handler
        .add_entity(Parameters(add_args("view", "view:alpha", "Alpha")))
        .await
        .expect("add ok");
    let day = jiff::civil::date(2026, 11, 22);
    let found = handler.asked_by_name("alpha", of_nothing(), day).await;
    assert!(found.is_ok(), "the view is found");
    let unknown = handler.asked_by_name("beta", of_nothing(), day).await;
    assert!(matches!(unknown, Err(ViewStop::Said(_))), "no view has it");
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
        memory.mail.clone(),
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
    assert!(ask().is_ok(), "the control: nothing is damaged yet");

    served.damage_the_merge_chain_of("work:gamma");
    let refused = ask().expect_err("a damaged thing in the kind is named");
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

/// **A key filter serves the things it can read and names the damaged one** (rule 130),
/// though the State cannot say whether that one holds the value. The control is the same
/// read before the damage, which names none.
#[tokio::test]
async fn a_recall_by_a_key_serves_the_readable_and_names_the_damaged_thing() {
    let (jojobot, served) = crate::harness::handler_staged();
    for handle in ["work:alpha", "work:gamma"] {
        work_with(&jojobot, handle, &[("status", "next")]).await;
    }
    ensure(&jojobot, "thing:teapot").await;
    let ask = |kind: Option<&str>, wanted: &str| {
        let by_key = KeyFilterArgs {
            key: Some("status".into()),
            value: Some(wanted.into()),
            compare: None,
            scope: None,
        };
        let asked = RecallArgs {
            kind: kind.map(str::to_string),
            fields: Some(vec![by_key]),
            ..of_nothing()
        };
        let jojobot = &jojobot;
        async move { recall_json(jojobot, asked).await }
    };
    let whole = ask(None, "next").await;
    assert_eq!(listed(&whole), ["work:alpha", "work:gamma"], "{whole}");
    assert!(whole["unreadable"].is_null(), "{whole}");

    served.damage_the_merge_chain_of("work:gamma");
    for (kind, wanted, readable) in [
        (None, "next", &["work:alpha"][..]),
        (Some("work"), "next", &["work:alpha"]),
        (None, "done", &[]),
    ] {
        let partial = ask(kind, wanted).await;
        assert_eq!(listed(&partial), readable, "{partial}");
        assert_eq!(
            partial["unreadable"][0]["handle"], "work:gamma",
            "{partial}"
        );
    }
    let elsewhere = ask(Some("thing"), "next").await;
    assert!(
        elsewhere["unreadable"].is_null(),
        "a thing of another kind could not have been in it: {elsewhere}"
    );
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
