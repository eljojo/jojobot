//! Recall controls and State-damage witnesses through the served surface.
//! Unreadable data stays distinct from omitted blocks, missing records and finished work.

use super::*;
use crate::harness::with_args;
use serde_json::json;

/// **A recall that filters on a key answers the things that carry it.**
///
/// The case is [`a_field_filtered_recall_answers_the_carriers`], over the fake store.
#[tokio::test]
async fn over_the_fake_a_field_filtered_recall_answers_the_carriers() {
    let store = shared_memory();
    a_field_filtered_recall_answers_the_carriers(
        store.reads.clone(),
        store.writes.clone(),
        store.writer(),
    )
    .await;
}

/// **A cycle reads as blocked on both sides.** Each names the other. The verbs refuse to close a
/// loop of needs, so the loop is the state an older store held, staged past the guard.
#[tokio::test]
async fn a_cycle_is_blocked_on_both_sides() {
    let world = crate::harness::Served::bare_supplying(&crate::provisions());
    let jojobot = Jojobot::new(
        crate::MemoryPorts {
            reads: world.reads.clone(),
            writes: world.writes.clone(),
            counting: world.counting.clone(),
        },
        seeded_registry(),
    );
    work_with(&jojobot, "work:phi", &[("status", "next")]).await;
    work_with(
        &jojobot,
        "work:sigma",
        &[("status", "next"), ("depends_on", "work:phi")],
    )
    .await;
    // The loop closes: phi now needs sigma, as a store the verbs did not write held it.
    world.fields_past_the_guard("work:phi", &[("depends_on", "work:sigma")]);
    let body = ready_view(&jojobot, None).await;
    assert!(listed(&body).is_empty(), "{body}");
    for (holder, other) in [("work:phi", "work:sigma"), ("work:sigma", "work:phi")] {
        let named = ready_view(&jojobot, Some(holder)).await;
        assert_eq!(
            named["objects"][0]["blocked_by"],
            serde_json::json!([{"blocker": "dependency", "handle": other, "why": "unfinished"}]),
            "{named}"
        );
    }
}

/// A view binds a named project input to the project written through the surface.
#[tokio::test]
async fn a_view_binds_a_named_project_handle() {
    let healthy = handler();
    declared_view(
        &healthy,
        "my-board",
        &[
            ("selects", "work"),
            ("inputs", "project: kind project"),
            ("parent", "$project"),
        ],
    )
    .await;
    healthy
        .call("add_entity", add_args("project", "atlas", "Atlas"))
        .await
        .expect("add ok");
    let acting = run_on(&healthy, "2026-03-15").await;

    async fn ask(
        jojobot: &Jojobot,
        acting: &str,
    ) -> Result<crate::answer::compose::Answer, rmcp::ErrorData> {
        jojobot
            .call("recall", with_args(recall_args("work:phi"), json!({"view": "my-board","subject": null,"facts": null,"inputs": {"project": serde_json::json!("project:atlas")},"sid": acting.to_string()})))
            .await
    }
    let answered = json_of(
        &ask(&healthy, &acting)
            .await
            .expect("the healthy handler answers"),
    );
    assert_ne!(
        answered["status"], "blocked",
        "the handle is good: {answered}"
    );
}

/// A narrowed list read and the lists view keep both lists while leaving their linked
/// blocks out. A whole read of the same list serves its entries and linked-work progress.
#[tokio::test]
async fn a_list_read_that_leaves_linked_blocks_out_keeps_both_lists() {
    let healthy = crate::harness::handler_shipped();
    a_list_of_three_linked_works(&healthy, None).await;
    // A plan, so the read has a plan block to leave out as well.
    a_plan(&healthy, "list:homer-chores", "Homer's chores", "2026-W43").await;

    let named = recall_json(
        &healthy,
        with_args(of_nothing(), json!({"kind": "list","keys": ["name"]})),
    )
    .await;
    let names: Vec<&str> = named["objects"]
        .as_array()
        .unwrap_or_else(|| panic!("objects: {named}"))
        .iter()
        .filter_map(|object| object["name"].as_str())
        .collect();
    assert!(
        names.contains(&"Errands") && names.contains(&"Homer's chores"),
        "every list's name: {named}"
    );
    // **The blocks it did not read are still named as left out**: the
    // entries, the progress of the list that links work, and the plan.
    let left_out: Vec<&str> = named["narrowed"]["left_out_keys"]
        .as_array()
        .unwrap_or_else(|| panic!("the read says what it left out: {named}"))
        .iter()
        .filter_map(|key| key.as_str())
        .collect();
    for block in ["entries", "progress", "plan"] {
        assert!(left_out.contains(&block), "{block} is left out: {named}");
    }

    let viewed = recall_json(&healthy, with_args(of_nothing(), json!({"view": "lists"}))).await;
    assert_eq!(
        viewed["objects"].as_array().map(Vec::len),
        Some(2),
        "both lists: {viewed}"
    );

    let whole = recall_json(
        &healthy,
        with_args(recall_args("list:errands"), json!({"facts": false})),
    )
    .await;
    let object = listed_object(&whole, "list:errands");
    assert_eq!(object["progress"]["reads"], "2 of 3 done", "{whole}");
    assert!(
        object["entries"]
            .as_array()
            .is_some_and(|entries| !entries.is_empty()),
        "the whole read serves its entries: {whole}"
    );
}

/// A list counts the finished work it links, including the unfinished piece.
#[tokio::test]
async fn a_list_counts_the_finished_work_it_links() {
    let healthy = handler();
    a_list_of_three_linked_works(&healthy, None).await;

    let whole = progress_of_errands(&healthy)
        .await
        .expect("the healthy handler answers");
    assert_eq!(whole["reads"], "2 of 3 done", "{whole}");
}

/// A linked dependency does not remove an unfinished piece from the progress count.
#[tokio::test]
async fn a_list_counts_finished_work_beside_a_linked_dependency() {
    let healthy = handler();
    a_list_of_three_linked_works(&healthy, Some("work:sigma")).await;

    let whole = progress_of_errands(&healthy)
        .await
        .expect("the healthy handler answers");
    assert_eq!(whole["reads"], "2 of 3 done", "{whole}");
}

/// **A tick on an entry that links work names that work in its receipt**, again after the
/// entry was opened again.
#[tokio::test]
async fn a_tick_names_the_work_its_entry_links() {
    let (healthy, _) = crate::harness::handler_staged();
    a_list_of_three_linked_works(&healthy, Some("work:sigma")).await;
    let entries =
        recall_json(&healthy, recall_args("list:errands")).await["objects"][0]["entries"].clone();
    let delta = entries
        .as_array()
        .and_then(|all| all.iter().find(|entry| entry["text"] == "work:delta"))
        .and_then(|entry| entry["address"].as_str())
        .expect("the entry linking work:delta")
        .to_string();
    let tick = |address: &str, act: &str| {
        with_args(
            capture_args("list:errands", "done it"),
            json!({"provenance": "testimony","tick": {"entry": address,"act": act}}),
        )
    };

    // A tick that changes nothing is refused, so the healthy handler opens the
    // entry again and ticks it: the same entry, the same work, a reader that works.
    capture_ok(&healthy, tick(&delta, "done")).await;
    capture_ok(&healthy, tick(&delta, "undone")).await;
    let other = json_of(
        &healthy
            .call("capture", tick(&delta, "done"))
            .await
            .expect("capture ok"),
    );
    assert_eq!(other["ticked"]["linked"]["handle"], "work:delta", "{other}");
}

/// Ready and plan views answer with no instance record and with a declared status map.
#[tokio::test]
async fn ready_and_plan_views_accept_absent_and_mapped_instance_words() {
    let healthy = crate::harness::handler_shipped();
    let _ = writing_as(&healthy);
    healthy
        .call("add_entity", add_args("project", "project:atlas", "Atlas"))
        .await
        .expect("add ok");
    healthy
        .call(
            "add_entity",
            with_args(
                add_args("work", "gamma", "gamma"),
                json!({"sets": {"status": "next"},"parent": "project:atlas"}),
            ),
        )
        .await
        .expect("add ok");
    healthy
        .call(
            "add_entity",
            with_args(
                add_args("list", "errands", "errands"),
                json!({"sets": {"covers": "2026-10-20"}}),
            ),
        )
        .await
        .expect("add ok");

    let ready = |jojobot: Jojobot| async move {
        jojobot
            .call(
                "recall",
                with_args(
                    recall_args("work:phi"),
                    json!({"view": "ready","subject": null,"facts": null}),
                ),
            )
            .await
            .map(|answered| json_of(&answered))
    };
    let plan = |jojobot: Jojobot| async move {
        jojobot
            .call(
                "recall",
                with_args(recall_args("list:errands"), json!({"facts": false})),
            )
            .await
            .map(|answered| json_of(&answered))
    };

    // The healthy handler answers each whole.
    let whole = ready(healthy.clone())
        .await
        .expect("the healthy handler answers");
    assert_eq!(listed(&whole), vec!["work:gamma".to_string()], "{whole}");
    let whole = plan(healthy.clone())
        .await
        .expect("the healthy handler answers");
    assert!(!whole["objects"][0]["plan"].is_null(), "{whole}");

    // An instance that maps a word answers the same, from the same record.
    healthy
        .call("add_entity", add_args("topic", "instance", "Instance"))
        .await
        .expect("add ok");
    capture_ok(
        &healthy,
        with_args(capture_args("topic:instance", "maps queued to next"), json!({"sets": {(format!("{}queued", jojobot_domain::memory::kinds::STATUS_WORD)): "next"},"provenance": "testimony"})),
    )
    .await;
    let mapped = ready(healthy.clone())
        .await
        .expect("the mapped instance answers");
    assert_eq!(listed(&mapped), vec!["work:gamma".to_string()], "{mapped}");
}

impl Jojobot {
    /// The plan of one day, over the memory as it stands.
    fn plan_on(&self, day: jiff::civil::Date) -> serde_json::Value {
        let now = self.reads.moment(self.clock().now(), None);
        crate::memory::list_plan::plan_of(&now, &day.to_string(), (day, day))
    }
}

/// A period plan carries the start of the period it was asked for.
#[tokio::test]
async fn a_period_plan_names_its_start() {
    let healthy = crate::harness::handler_shipped();
    let _ = writing_as(&healthy);
    let day = jiff::civil::date(2026, 10, 20);
    let plan = healthy.plan_on(day);
    assert_eq!(plan["from"], "2026-10-20", "{plan}");
}

/// **A section of a plan holds a bounded number of items and says how many it
/// left out and where to read all of it; a section that fits says nothing.**
#[tokio::test]
async fn a_plan_section_over_its_room_counts_what_it_left_out() {
    let healthy = crate::harness::handler_shipped();
    let _ = writing_as(&healthy);
    healthy
        .call("add_entity", add_args("project", "project:atlas", "Atlas"))
        .await
        .expect("add ok");
    for at in 0..27 {
        healthy
            .call("add_entity", with_args(add_args("work", &format!("chore-{at:02}"), &format!("chore {at}")), json!({"sets": {"status": "next", "runs_out": "2026-10-20"},"parent": "project:atlas"})))
            .await
            .expect("add ok");
    }
    let day = jiff::civil::date(2026, 10, 20);
    let plan = healthy.plan_on(day);
    assert_eq!(plan["due"].as_array().map(Vec::len), Some(25), "{plan}");
    assert_eq!(plan["due_left_out"]["count"], 2, "{plan}");
    assert!(
        plan["due_left_out"]["how_to_read"].is_string()
            && plan["due_left_out"].get("offset").is_none(),
        "a section names the call that reads it, not an offset: {plan}"
    );
    assert!(plan.get("overdue_left_out").is_none(), "{plan}");
}

/// Field backing serves the recorded instant of the claim that set the key.
#[tokio::test]
async fn field_backing_serves_the_instant_of_its_setting() {
    let memory = shared_memory();
    let healthy = handler_on(&memory);
    let sid = writing_as(&healthy);
    capture_ok(
        &healthy,
        with_args(
            capture_args("person:alpha", "the rent"),
            json!({"sid": sid.clone(),"sets": {"rent": "900"}}),
        ),
    )
    .await;
    let ask = || {
        with_args(
            recall_args("person:alpha"),
            json!({"sid": sid.clone(),"backing": true,"facts": null}),
        )
    };

    let read = healthy.call("recall", ask()).await.expect("it answers");
    assert!(
        json_of(&read)["objects"][0]["fields_backing"]["rent"]["written_at"].is_string(),
        "the instant is served while ages are readable: {read:?}"
    );
}

/// **An instance that maps `shipped` to done and `doing` to now**, written
/// through `healthy`.
async fn an_instance_mapping_shipped_and_doing(healthy: &Jojobot) {
    let _ = writing_as(healthy);
    healthy
        .call("add_entity", add_args("topic", "instance", "Instance"))
        .await
        .expect("add ok");
    capture_ok(
        healthy,
        with_args(capture_args("topic:instance", "maps shipped to done and doing to now"), json!({"sets": {(format!("{}shipped", jojobot_domain::memory::kinds::STATUS_WORD)): "done", (format!("{}doing", jojobot_domain::memory::kinds::STATUS_WORD)): "now"},"provenance": "testimony"})),
    )
    .await;
}

/// A capture that sets one status on a piece of work, through `jojobot`.
async fn set_status(jojobot: &Jojobot, work: &str, word: &str) -> serde_json::Value {
    capture_ok(
        jojobot,
        with_args(
            capture_args(work, "moves the status"),
            json!({"sets": {"status": word.to_string()}}),
        ),
    )
    .await
}

/// An edit of the claim at `address` that sets the status to `word`, through `jojobot`.
async fn edited_status(jojobot: &Jojobot, address: &str, word: &str) -> serde_json::Value {
    json_of(
        &jojobot
            .call(
                "update_fact",
                with_args(
                    update_args(address),
                    json!({"sets": {"status": word.to_string()}}),
                ),
            )
            .await
            .expect("update_fact call ok"),
    )
}

/// An edit of the thing `work` that sets the status to `word`, through `jojobot`.
async fn relabelled_status(jojobot: &Jojobot, work: &str, word: &str) -> serde_json::Value {
    let args: serde_json::Value = serde_json::from_value(serde_json::json!({
        "handle": work,
        "sets": {"status": word},
        "sid": crate::harness::TEST_SID,
    }))
    .expect("the arguments of update_entity");
    json_of(
        &jojobot
            .call("update_entity", args)
            .await
            .expect("update_entity call ok"),
    )
}

/// **A word the instance maps finishes work over a damaged record of the words**, on every verb
/// that sets a status: the record reads as itself.
/// Sabotage: judge a word of a damaged record as an unmapped one (the day stays).
#[tokio::test]
async fn a_word_of_a_damaged_instance_record_finishes_work_on_every_verb() {
    let (healthy, world) = crate::harness::handler_staged();
    an_instance_mapping_shipped_and_doing(&healthy).await;
    // The edit of a claim.
    work_with(&healthy, "work:delta", &[("decide_by", "2031-11-01")]).await;
    let delta = set_status(&healthy, "work:delta", "next").await["address"]
        .as_str()
        .expect("the claim has an address")
        .to_string();
    world.damage_the_merge_chain_of("topic:instance");
    edited_status(&healthy, &delta, "shipped").await;
    assert!(fields_of(&healthy, "work:delta").await["due_on"].is_null());
    // The edit of a thing.
    work_with(&healthy, "work:omega", &[("decide_by", "2031-11-01")]).await;
    relabelled_status(&healthy, "work:omega", "shipped").await;
    assert!(fields_of(&healthy, "work:omega").await["due_on"].is_null());
    // A new claim, and a new thing.
    let made = json!({"sets": {"decide_by": "2031-11-01", "status": "shipped"}});
    work_with(&healthy, "work:gamma", &[("decide_by", "2031-11-01")]).await;
    set_status(&healthy, "work:gamma", "shipped").await;
    assert!(fields_of(&healthy, "work:gamma").await["due_on"].is_null());
    let made = healthy
        .call(
            "add_entity",
            with_args(add_args("work", "tau", "tau"), made),
        )
        .await
        .expect("add ok");
    assert_ne!(json_of(&made)["status"], "blocked", "{made:?}");
    let held = fields_of(&healthy, "work:tau").await;
    assert_eq!(held["status"], "shipped", "{held}");
    assert!(held["due_on"].is_null(), "{held}");
}
