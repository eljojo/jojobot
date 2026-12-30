//! Recall cases added after the file of recall cases reached its size: the walk over
//! a dependency an older record wrote as its own field, and the cap a page puts on
//! the history of a run. Kept apart so that file holds its size.

use super::*;
use crate::harness::with_args;
use serde_json::json;

#[tokio::test]
async fn records_agree_with_the_subject_all_the_addresses_name() {
    let jojobot = handler();
    for content in ["Alpha keeps bees", "Alpha rides a bicycle"] {
        capture_ok(&jojobot, capture_args("alpha", content)).await;
    }
    for subject in ["person:alpha", "alpha"] {
        let answer = json_of(
            &jojobot
                .call(
                    "recall",
                    with_args(
                        of_records(&["person:alpha#f1", "person:alpha#f2"]),
                        json!({"subject": subject}),
                    ),
                )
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
        with_args(
            capture_args("alpha", "Alpha keeps bees"),
            json!({"details": "Alpha tends the hive on Tuesdays"}),
        ),
    )
    .await;
    let answer = json_of(
        &jojobot
            .call(
                "recall",
                with_args(
                    of_records(&["person:alpha#f1"]),
                    json!({"facts": true,"details": true}),
                ),
            )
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
        with_args(
            capture_args("alpha", "Alpha keeps bees"),
            json!({"details": "Alpha tends the hive on Tuesdays"}),
        ),
    )
    .await;
    let answer = json_of(
        &jojobot
            .call(
                "recall",
                with_args(
                    of_records(&["person:alpha#f1"]),
                    json!({"record_keys": ["details"]}),
                ),
            )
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
            .call(
                "recall",
                with_args(of_records(&asked), json!({"record_keys": ["content"]})),
            )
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
            .call(
                "recall",
                with_args(
                    of_records(&["person:alpha#f1", "person:beta#f1"]),
                    json!({"subject": "person:alpha"}),
                ),
            )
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
            .call("recall", with_args(of_records(&["person:alpha#f1"]), json!({"subject": "person:alpha","facts": true,"record_keys": ["content"],"kind": "person"})))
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
        with_args(
            capture_args("person:alpha", "spends the afternoon at the gorge"),
            json!({"shape": "location","object": "place:daredevil-gorge"}),
        ),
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
            .call(
                "recall",
                with_args(
                    recall_args("person:alpha"),
                    json!({"history_record": address}),
                ),
            )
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
    let copied = with_stored_claim(&jojobot, json_of(
        &jojobot
            .call("capture", with_args(capture_args("person:alpha", "returns to the same place"), json!({"shape": edge["type"].as_str().expect("shape"),"object": edge["object"].as_str().expect("object")})))
            .await
            .expect("a copied history edge is accepted"),
    ));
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
            .call("rename_entity", json!({"handle": "place:daredevil-gorge","to": "place:shelbyville","sid": writing_as(&jojobot)}))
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
            .call("archive_entity", json!({"handle": "place:daredevil-gorge","reason": "no longer visited","sid": writing_as(&jojobot)}))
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
            .call(
                "add_entity",
                with_args(
                    add_args("thing", slug, slug),
                    json!({"sets": {"runs_out": runs_out.to_string()}}),
                ),
            )
            .await
            .expect("add ok");
        assert_ne!(json_of(&made)["status"], "blocked", "{}", json_of(&made));
    }

    let answered = json_of(
        &jojobot
            .call(
                "recall",
                with_args(
                    of_nothing(),
                    json!({"kind": "thing","overdue": {},"unreviewed": true,"sid": acting}),
                ),
            )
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
            .call(
                "recall",
                with_args(
                    of_nothing(),
                    json!({"view": "plan","unreviewed": true,"sid": acting}),
                ),
            )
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
        .call(
            "add_entity",
            with_args(
                add_args("rhythm", handle, handle),
                json!({"parent": "thing:kettle"}),
            ),
        )
        .await
        .expect("add ok");
    if keys.is_empty() {
        return;
    }
    capture_ok(
        jojobot,
        with_args(
            capture_args(&format!("rhythm:{handle}"), "the loop, set up"),
            json!({"sets": (keys.iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect::<std::collections::BTreeMap<_, _>>())}),
        ),
    )
    .await;
}

/// What is owed on 2026-08-10 of what a selection matches, by handle, and how many it drops.
fn owed_among(
    served: &crate::harness::Served,
    select: &jojobot_domain::memory::graph::Selection,
) -> (Vec<String>, usize) {
    let now = served.reads.moment(jiff::Timestamp::now(), None);
    let mut picked = now.pick(select).expect("the things are selected");
    let day = "2026-08-10".parse().expect("a day");
    let passes = jojobot_domain::log::claims::Passes {
        owed_on: Some(day),
        ..Default::default()
    };
    let dropped = now.pass(&mut picked, &passes, None);
    let handle = |object| now.standing(object).expect("a kept thing").row.id.0;
    let dropped = dropped
        .owes_nothing
        .values()
        .flat_map(|kinds| kinds.values())
        .sum();
    (picked.things.iter().map(handle).collect(), dropped)
}

/// **Each way a due day reads.** One loop for each, asked as of 2026-08-10: late, due that
/// day, a day ahead, a cadence never checked in, no schedule at all, and a schedule half
/// written. The first two and the last are owed.
#[tokio::test]
async fn what_is_owed_is_what_fell_due_and_what_cannot_say() {
    use jojobot_domain::attention::{Due, Owes};

    let (jojobot, served) = crate::harness::handler_staged();
    a_rhythm(&jojobot, "alpha", "7", "2026-08-01").await;
    a_rhythm(&jojobot, "omega", "7", "2026-08-03").await;
    a_rhythm(&jojobot, "sigma", "90", "2026-08-01").await;
    let unopened = [("cadence_days", "7"), ("advances_from", "due_date")];
    a_loop_holding(&jojobot, "kappa", &unopened).await;
    a_loop_holding(&jojobot, "theta", &[]).await;
    // A schedule half written: no verb writes it now, so it goes past the guard.
    a_loop_holding(&jojobot, "lambda", &[]).await;
    served.fields_past_the_guard("rhythm:lambda", &[("advances_from", "due_date")]);

    let now = served.reads.moment(jiff::Timestamp::now(), None);
    let on = |day: &str| Due::On(day.parse().expect("a day"));
    for (handle, due) in [
        ("alpha", on("2026-08-08")),
        ("omega", on("2026-08-10")),
        ("sigma", on("2026-10-30")),
        ("kappa", Due::NotYetOpened),
        ("theta", Due::Never),
        ("lambda", Due::Unreadable),
    ] {
        let rhythm = now
            .thing(&EntityId(format!("rhythm:{handle}")))
            .expect("the loop");
        let owes = rhythm.owes(&rhythm.fields());
        assert!(
            matches!(owes, Owes::Due(found) if found == due),
            "{handle}: {owes:?}"
        );
    }
    let rhythms = jojobot_domain::memory::graph::Selection {
        kind: Some(EntityKind::RHYTHM),
        ..Default::default()
    };
    let (kept, dropped) = owed_among(&served, &rhythms);
    assert_eq!(kept, ["rhythm:lambda", "rhythm:alpha", "rhythm:omega"]);
    assert_eq!(dropped, 3);
}

/// **What is owed among everything**: a thing with a day that came, unless it is finished,
/// finished by the operator's own word, ended or archived. Half a schedule comes first, then
/// the oldest due.
#[tokio::test]
async fn what_is_owed_among_everything_leaves_out_what_is_finished_ended_or_archived() {
    let (jojobot, served) = crate::harness::handler_staged();
    a_rhythm(&jojobot, "alpha", "7", "2026-08-01").await;
    a_rhythm(&jojobot, "omega", "7", "2026-08-03").await;
    a_rhythm(&jojobot, "sigma", "90", "2026-08-01").await;
    a_loop_holding(&jojobot, "lambda", &[]).await;
    served.fields_past_the_guard("rhythm:lambda", &[("advances_from", "due_date")]);
    let late = ("runs_out", "2026-08-04");
    for (handle, keys) in [
        ("topic:instance", vec![("status_word/shipped", "done")]),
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
    let archived = json!({"handle": "work:bart-tent", "reason": "no longer part of the plan",
                          "sid": writing_as(&jojobot)});
    jojobot
        .call("archive_entity", archived)
        .await
        .expect("archive ok");

    let (kept, dropped) = owed_among(&served, &Default::default());
    assert_eq!(
        kept,
        [
            "rhythm:lambda",
            "view:lantern",
            "work:atlas-root",
            "rhythm:alpha",
            "rhythm:omega"
        ]
    );
    assert!(dropped >= 5, "{dropped}");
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
        with_args(
            capture_args("alpha", "ate one"),
            json!({"sets": {"donuts_eaten": "1"},"sid": acting.clone()}),
        ),
    )
    .await;

    let asked = recall_json(
        &jojobot,
        with_args(recall_args("alpha"), json!({"history": "donuts_eaten"})),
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

/// **A damaged thing is in every read that asks for it, as itself, with the line that says
/// so**: a listing of its kind, a key it holds, a walk that reaches it and the history of a
/// key. No other thing carries the line.
#[tokio::test]
async fn a_damaged_thing_is_in_every_read_as_itself_and_says_so() {
    let (jojobot, served) = crate::harness::handler_staged();
    work_with(&jojobot, "work:alpha", &[("status", "next")]).await;
    let gamma = [("status", "next"), ("depends_on", "work:alpha")];
    work_with(&jojobot, "work:gamma", &gamma).await;
    served.damage_the_merge_chain_of("work:gamma");
    let ask = async |args| recall_json(&jojobot, with_args(of_nothing(), args)).await;

    let by_key = json!({"fields": [{"key": "status", "value": "next"}]});
    for args in [json!({"kind": "work"}), by_key] {
        let found = ask(args).await;
        let mut read = listed(&found);
        read.sort();
        assert_eq!(read, ["work:alpha", "work:gamma"], "{found}");
        let line = |handle| &listed_object(&found, handle)["fields"]["merge_loop"];
        assert!(line("work:gamma").is_string(), "{found}");
        assert!(line("work:alpha").is_null(), "{found}");
    }
    let along = json!({"relation": "depends_on", "direction": "in", "depth": 1});
    let walked = ask(json!({"subject": "work:alpha", "follow": along})).await;
    let reached = &walked["objects"][0]["connected"][0];
    assert_eq!(reached["id"], "work:gamma", "{walked}");
    let traced = ask(json!({"subject": "work:gamma", "history": "status"})).await;
    let writes = &traced["objects"][0]["history"]["writes"];
    assert_eq!(writes.as_array().map(Vec::len), Some(1), "{traced}");
}

/// **A view made with no keys is a view**, so the lookup finds it, and a name that no
/// view has is refused.
#[tokio::test]
async fn a_view_with_no_keys_is_found_and_an_unknown_name_is_refused() {
    let handler = handler();
    handler
        .call("add_entity", add_args("view", "view:alpha", "Alpha"))
        .await
        .expect("add ok");
    let query = |view| with_args(by_view(view), json!({"kind": "view"}));
    let found = recall_json(&handler, query("alpha")).await;
    assert_eq!(listed_object(&found, "view:alpha")["id"], "view:alpha");
    let unknown = blocked(
        &handler
            .call("recall", query("beta"))
            .await
            .expect("a refusal"),
    );
    assert_eq!(unknown["refusal_code"], "NoSuchView", "{unknown}");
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
        with_args(of_nothing(), json!({"subject": "project:atlas","follow": {"relation": "parent","direction": "in","depth": 1},"sid": writing_as(&healthy)})),
    )
    .await;
    assert_eq!(
        served["objects"][0]["connected"],
        serde_json::json!([]),
        "{served}"
    );
}

/// 🚨 **A roots question beside a key filter the index decides still asks whether
/// each parent stands.** The filter keeps the work whose status is `now`, so the
/// index hands the walk those candidates and no others; a standing project that
/// holds no status is not among them, and its child is not a root for that. The
/// positive is in the same answer: the work with no parent is.
#[tokio::test]
async fn roots_beside_an_indexed_filter_find_a_parent_outside_the_candidates() {
    use jojobot_domain::memory::NewEntity;

    let memory = crate::harness::Served::plain();
    let jojobot = crate::harness::handler_on(&memory);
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
            let mut note = jojobot_domain::memory::testing::contract::state(
                build_new_fact(EntityId(handle.into()), "where it stands", day)
                    .with_fields([("status".to_string(), status.to_string())].into()),
            );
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
        with_args(of_nothing(), json!({"roots": true,"kind": "work","fields": [{"key": "status","value": "now","scope": "thing"}]})),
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

/// **A list of decisions serves a damaged one as any other**: it is there while it stands, and
/// left out and counted once it is archived.
#[tokio::test]
async fn a_list_of_decisions_serves_a_damaged_one_as_any_other() {
    for archived in [false, true] {
        let (jojobot, served) = crate::harness::handler_staged();
        ensure(&jojobot, "decision:alpha").await;
        ensure(&jojobot, "decision:gamma").await;
        if archived {
            served
                .writes
                .archive_entity(&EntityId("decision:gamma".into()), "struck out", None)
                .await
                .expect("the decision is archived");
        }
        served.damage_the_merge_chain_of("decision:gamma");

        let answer = recall_json(
            &jojobot,
            with_args(of_nothing(), json!({"kind": "decision"})),
        )
        .await;

        let mut read = listed(&answer);
        read.sort();
        let standing: &[&str] = match archived {
            false => &["decision:alpha", "decision:gamma"],
            true => &["decision:alpha"],
        };
        assert_eq!(read, standing, "archived {archived}: {answer}");
        assert_eq!(answer["archived_excluded"], u8::from(archived), "{answer}");
    }
}

#[tokio::test]
async fn related_counts_memory_texts_before_and_after_search() {
    use crate::mailboxes::testing::{mailbox_handler, owning, send};
    use crate::session::testing::journal_entry;

    let handler = mailbox_handler();
    let sender = owning(&handler, "bart").await;
    owning(&handler, "lisa").await;
    for subject in ["work:alpha", "work:beta", "work:gamma"] {
        capture_ok(&handler, capture_args(subject, "weathervane")).await;
    }
    send(&handler, "lisa", "bart", "weathervane").await;
    journal_entry(&handler, &sender, "weathervane").await;

    let recall = json!({"subject": "work:alpha", "sid": sender, "reship": true});
    let before = recall_json(&handler, recall.clone()).await;
    let searched = json_of(
        &handler
            .call(
                "search",
                json!({"query": "weathervane", "include_mail": true, "limit": 10, "sid": sender}),
            )
            .await
            .expect("search answers"),
    );
    let after = recall_json(&handler, recall).await;

    let hits = searched["results"].as_array().expect("search returns hits");
    for kind in ["message", "session"] {
        assert!(hits.iter().any(|hit| hit["hit"] == kind), "{searched}");
    }
    for answer in [&before, &after] {
        let nearby = answer["related"]
            .as_array()
            .unwrap_or_else(|| panic!("three memory texts share a rare word: {answer}"));
        for handle in ["work:beta", "work:gamma"] {
            assert!(
                nearby.iter().any(|thing| thing["id"] == handle),
                "{handle} is related: {answer}"
            );
        }
    }
}

/// **The subject is checked against every address that parses, past the page too.** The
/// refusal names the first home that differs, and it comes before the refusal of another
/// argument.
#[tokio::test]
async fn records_name_the_first_other_home_wherever_the_page_is() {
    let jojobot = handler();
    let asked = [
        "not-an-address",
        "person:alpha#f1",
        "person:beta#f1",
        "person:gamma#f1",
    ];
    let answer = recall_json(
        &jojobot,
        with_args(
            of_records(&asked),
            json!({"subject": "person:alpha","offset": 50,"kind": "person"}),
        ),
    )
    .await;
    assert_eq!(answer["status"], "blocked", "{answer}");
    let text = answer.to_string();
    assert!(text.contains("person:beta"), "{answer}");
    assert!(!text.contains("person:gamma"), "{answer}");
    assert!(!text.contains("kind"), "{answer}");
}

/// **Two arguments that do not belong beside `records` are refused one at a time, in a
/// fixed order**, and the ticks arguments carry their own advice.
#[tokio::test]
async fn records_refuse_the_earlier_of_two_other_arguments() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "Alpha keeps bees")).await;
    for (sent, named, not_named) in [
        (json!({"held": true,"kind": "person"}), "kind", "held"),
        (
            json!({"counted": true,"status": "active"}),
            "status",
            "counted",
        ),
        (json!({"ticks": true,"limit": 1}), "limit", "ticks"),
        (
            json!({"held": true,"ticks_offset": 0}),
            "ticks_offset",
            "held",
        ),
    ] {
        let answer = recall_json(
            &jojobot,
            with_args(of_records(&["person:alpha#f1"]), sent.clone()),
        )
        .await;
        assert_eq!(answer["status"], "blocked", "{sent}: {answer}");
        let text = answer.to_string();
        assert!(text.contains(named), "{sent}: {answer}");
        assert!(!text.contains(not_named), "{sent}: {answer}");
        assert_eq!(
            text.contains("disagrees"),
            named != "ticks_offset",
            "{sent}: {answer}"
        );
    }
}

/// **An argument sent as `false` is sent, and one sent as `null` is not.**
#[tokio::test]
async fn records_count_false_as_sent_and_null_as_left_out() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "Alpha keeps bees")).await;
    for name in ["held", "counted", "roots", "unreviewed", "prose"] {
        let mut sent = of_records(&["person:alpha#f1"]);
        sent[name] = json!(false);
        let answer = recall_json(&jojobot, sent.clone()).await;
        assert_eq!(answer["status"], "blocked", "{name}: {answer}");
        assert!(answer.to_string().contains(name), "{name}: {answer}");

        sent[name] = json!(null);
        let answer = recall_json(&jojobot, sent).await;
        assert_eq!(answer["count"], 1, "{name}: {answer}");
    }
}

/// **What a narrowed read says it left out is what the served records held.** The first
/// record has details and the second does not. A read from the second names no `details`,
/// and a key no record holds is taken as asked.
#[tokio::test]
async fn records_name_the_keys_left_out_of_the_served_page_alone() {
    let jojobot = handler();
    capture_ok(
        &jojobot,
        with_args(
            capture_args("alpha", "Alpha keeps bees"),
            json!({"details": "Alpha tends the hive on Tuesdays"}),
        ),
    )
    .await;
    capture_ok(&jojobot, capture_args("alpha", "Alpha rides a bicycle")).await;
    let asked = of_records(&["person:alpha#f1", "person:alpha#f2"]);
    let narrowed = json!({"record_keys": ["content", "nonsense"],"reship": true});

    let mut left_out = Vec::new();
    for offset in [0, 1] {
        let answer = recall_json(
            &jojobot,
            with_args(
                with_args(asked.clone(), narrowed.clone()),
                json!({"offset": offset}),
            ),
        )
        .await;
        assert_eq!(answer["count"], 2 - offset, "{answer}");
        let keys = answer["records_narrowed"]["left_out_keys"]
            .as_array()
            .unwrap_or_else(|| panic!("narrowed keys are named: {answer}"));
        left_out.push(keys.iter().any(|key| key == "details"));
    }
    assert_eq!(left_out, [true, false]);
}
