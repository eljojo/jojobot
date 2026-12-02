//! **Cases that hold a read of the State to a fault**, through the served surface: a read
//! that fails for one thing answers an outage naming it, and never a shorter or a finished
//! answer. The handlers are two over one world, the second reading through a `Reads` that
//! fails the one read (`Down`).

use super::*;

/// **A recall that filters on a key reads only the things that carry it.**
///
/// Thirty things, a handful carrying `owner`. A key filter asked of the thing is
/// a lookup in the index, so the walk reads the records of the carriers and of
/// no other thing; before it, any field filter read every thing's records and
/// threw most away. The answer is the one the full read gave: the carriers that
/// pass, in the same objects. A filter asked of one record still reads
/// everyone, because the index holds what a thing holds and not what its
/// records say.
#[tokio::test]
async fn over_the_fake_a_field_filtered_recall_reads_only_the_things_carrying_the_key() {
    let store = shared_memory();
    a_field_filtered_recall_asks_for_the_carriers(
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
            sessions: world.sessions.clone(),
            counting: world.counting.clone(),
        },
        Arc::new(SpySearch::default()),
        world.mail.clone(),
        Arc::new(InMemorySessions::new()),
        Arc::new(InMemoryTeachings::new()),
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

/// **A store that cannot be read is an outage, never "that names nothing"**
/// (rule 130): a view bound by a handle reads the entity index to resolve it,
/// and a failed read used to leave the index empty, so a handle that exists was
/// refused as a miss and told to change. Two handlers over ONE store, the second
/// unable to read the entity index. The healthy one binds the same handle and
/// answers, so the outage is the second one's and the handle was good.
#[tokio::test]
async fn a_view_bound_by_a_handle_answers_an_outage_when_the_entity_index_cannot_be_read() {
    let (healthy, blind) = healthy_and_down(Down::EntityIndex);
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
        .add_entity(Parameters(add_args("project", "atlas", "Atlas")))
        .await
        .expect("add ok");
    let acting = run_on(&healthy, "2026-03-15").await;

    async fn ask(
        jojobot: &Jojobot,
        acting: &str,
    ) -> Result<rmcp::model::CallToolResult, rmcp::ErrorData> {
        jojobot
            .recall(Parameters(RecallArgs {
                view: Some("my-board".into()),
                subject: None,
                facts: None,
                inputs: Some([("project".to_string(), serde_json::json!("project:atlas"))].into()),
                sid: Some(acting.to_string()),
                ..recall_args("work:phi")
            }))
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

    let outage = ask(&blind, &acting)
        .await
        .expect_err("a failed read is an error, not an answer about the caller's handle");
    assert_eq!(
        outage.code,
        rmcp::model::ErrorCode::INTERNAL_ERROR,
        "{outage:?}"
    );
}

/// **A read fails only for a block it asked for** (rule 130). The same store, a
/// handler unable to read one linked piece's fields: a read of the lists that
/// names only `name`, and the view that lists lists, answer every list, because
/// neither asks for the entries, the progress or the plan. The read of that
/// list with no keys still fails, because it asks for all three.
#[tokio::test]
async fn a_list_read_that_leaves_the_linked_blocks_out_answers_when_the_linked_work_cannot_be_read()
{
    let (healthy, blind) = healthy_and_down_shipped(Down::FieldsOf("work:gamma"));
    a_list_of_three_linked_works(&healthy, None).await;
    // A plan, so the read has a plan block to leave out as well.
    a_plan(&healthy, "list:homer-chores", "Homer's chores", "2026-W43").await;

    let named = recall_json(
        &blind,
        RecallArgs {
            kind: Some("list".into()),
            keys: Some(vec!["name".into()]),
            ..of_nothing()
        },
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

    let viewed = recall_json(
        &blind,
        RecallArgs {
            view: Some("lists".into()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        viewed["objects"].as_array().map(Vec::len),
        Some(2),
        "both lists: {viewed}"
    );

    let whole = blind
        .recall(Parameters(RecallArgs {
            facts: Some(false),
            ..recall_args("list:errands")
        }))
        .await
        .expect_err("a read that asks for the linked blocks still fails");
    assert_eq!(
        whole.code,
        rmcp::model::ErrorCode::INTERNAL_ERROR,
        "{whole:?}"
    );
}

/// **The same holds when the listing of the work kind cannot be read**, which is
/// the other read a linked piece of work is found by.
#[tokio::test]
async fn a_list_whose_work_listing_cannot_be_read_answers_an_outage() {
    let (healthy, blind) = healthy_and_down(Down::ListingKind("work"));
    a_list_of_three_linked_works(&healthy, None).await;

    let whole = progress_of_errands(&healthy)
        .await
        .expect("the healthy handler answers");
    assert_eq!(whole["reads"], "2 of 3 done", "{whole}");
    progress_of_errands(&blind)
        .await
        .expect_err("a failed listing is an error, not a list with no linked work");
}

/// **And when the work a linked piece depends on cannot be read**, which is what
/// its verdict is worked out from. A verdict that cannot be worked out is not a
/// piece of work with no state.
#[tokio::test]
async fn a_list_whose_linked_works_verdicts_cannot_be_worked_out_answers_an_outage() {
    let (healthy, blind) = healthy_and_down(Down::FieldsOf("work:sigma"));
    a_list_of_three_linked_works(&healthy, Some("work:sigma")).await;

    let whole = progress_of_errands(&healthy)
        .await
        .expect("the healthy handler answers");
    assert_eq!(whole["reads"], "2 of 3 done", "{whole}");
    progress_of_errands(&blind)
        .await
        .expect_err("a failed verdict read is an error, not a list with no linked work");
}

/// **A tick that landed is answered as landed when the linked work cannot be
/// read afterwards** (rule 130): the receipt leaves `linked` off and does not
/// fail the write. The healthy handler's receipt carries it.
#[tokio::test]
async fn a_tick_that_landed_is_answered_when_the_linked_work_cannot_be_read() {
    let (healthy, blind) = healthy_and_down(Down::FieldsOf("work:gamma"));
    a_list_of_three_linked_works(&healthy, None).await;
    let entries =
        recall_json(&healthy, recall_args("list:errands")).await["objects"][0]["entries"].clone();
    let gamma = entries
        .as_array()
        .and_then(|all| all.iter().find(|entry| entry["text"] == "work:gamma"))
        .and_then(|entry| entry["address"].as_str())
        .expect("the entry linking work:gamma")
        .to_string();
    let tick = |address: &str, act: &str| CaptureArgs {
        provenance: Some("testimony".into()),
        tick: Some(crate::memory::capture::TickArg {
            entry: address.into(),
            act: act.into(),
        }),
        ..capture_args("list:errands", "done it")
    };

    let landed = json_of(
        &blind
            .capture(Parameters(tick(&gamma, "done")))
            .await
            .expect("capture ok"),
    );
    assert_ne!(landed["status"], "blocked", "{landed}");
    assert_eq!(landed["ticked"]["act"], "done", "{landed}");
    assert!(
        landed["ticked"]["linked"].is_null(),
        "the work could not be read, so the receipt names none: {landed}"
    );
    assert!(
        landed["ticked"]["linked_unread"].is_string(),
        "the receipt says the linked work could not be read: {landed}"
    );

    // A tick that changes nothing is refused, so the healthy handler opens the
    // entry again and ticks it: the same entry, the same work, a reader that works.
    capture_ok(&healthy, tick(&gamma, "undone")).await;
    let other = json_of(
        &healthy
            .capture(Parameters(tick(&gamma, "done")))
            .await
            .expect("capture ok"),
    );
    assert_eq!(other["ticked"]["linked"]["handle"], "work:gamma", "{other}");
    assert!(
        other["ticked"]["linked_unread"].is_null(),
        "a linked read that worked says nothing is unread: {other}"
    );
}

/// **A read of the instance's record that fails is an outage in every answer
/// that maps the operator's status words** (rule 130), never an instance that
/// mapped nothing. The `ready` view and the plan a list carries each
/// ask the record; with it unreadable each answers a store failure that says to
/// retry, and the same question on the healthy handler answers whole in the same
/// case, so an empty answer cannot pass. A record nobody wrote is absence, and
/// the healthy handler (which holds none) answers.
#[tokio::test]
async fn an_instance_record_that_cannot_be_read_is_an_outage_where_status_words_are_mapped() {
    let (healthy, blind) = healthy_and_down_shipped(Down::FieldsOf("topic:instance"));
    let _ = writing_as(&healthy);
    healthy
        .add_entity(Parameters(add_args("project", "project:atlas", "Atlas")))
        .await
        .expect("add ok");
    healthy
        .add_entity(Parameters(AddEntityArgs {
            sets: Some(std::collections::BTreeMap::from([(
                "status".to_string(),
                "next".to_string(),
            )])),
            parent: Some("project:atlas".into()),
            ..add_args("work", "gamma", "gamma")
        }))
        .await
        .expect("add ok");
    healthy
        .add_entity(Parameters(AddEntityArgs {
            sets: Some(std::collections::BTreeMap::from([(
                "covers".to_string(),
                "2026-10-20".to_string(),
            )])),
            ..add_args("list", "errands", "errands")
        }))
        .await
        .expect("add ok");

    let ready = |jojobot: Jojobot| async move {
        jojobot
            .recall(Parameters(RecallArgs {
                view: Some("ready".into()),
                subject: None,
                facts: None,
                ..recall_args("work:phi")
            }))
            .await
            .map(|answered| json_of(&answered))
    };
    let plan = |jojobot: Jojobot| async move {
        jojobot
            .recall(Parameters(RecallArgs {
                facts: Some(false),
                ..recall_args("list:errands")
            }))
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
        .add_entity(Parameters(add_args("topic", "instance", "Instance")))
        .await
        .expect("add ok");
    capture_ok(
        &healthy,
        CaptureArgs {
            sets: Some(std::collections::BTreeMap::from([(
                format!("{}queued", jojobot_domain::memory::kinds::STATUS_WORD),
                "next".to_string(),
            )])),
            provenance: Some("testimony".into()),
            ..capture_args("topic:instance", "maps queued to next")
        },
    )
    .await;
    let mapped = ready(healthy.clone())
        .await
        .expect("the mapped instance answers");
    assert_eq!(listed(&mapped), vec!["work:gamma".to_string()], "{mapped}");

    for (name, outage) in [
        ("ready", ready(blind.clone()).await),
        ("plan", plan(blind.clone()).await),
    ] {
        let error = outage.expect_err(name);
        assert_eq!(
            error.code,
            rmcp::model::ErrorCode::INTERNAL_ERROR,
            "{name}: {error:?}"
        );
    }
}

/// **A plan that cannot be worked out is an error, not a plan left out** (rule
/// 130). The period block of a list is asked for by the list covering a period;
/// when the record of the operator's status words behind it cannot be read, the
/// block is an error to its caller, who declines the read. The healthy handler
/// answers the same period whole in the same case.
#[tokio::test]
async fn a_plan_that_cannot_be_worked_out_is_an_error_not_a_missing_plan() {
    let (healthy, blind) = healthy_and_down_shipped(Down::FieldsOf("topic:instance"));
    let _ = writing_as(&healthy);
    let day = jiff::civil::date(2026, 10, 20);
    let plan = healthy
        .plan_of_period("2026-10-20", day, day)
        .await
        .expect("the healthy handler works the plan out");
    assert_eq!(plan["from"], "2026-10-20", "{plan}");
    blind
        .plan_of_period("2026-10-20", day, day)
        .await
        .expect_err("a plan that cannot be worked out is an error");
}

/// **A plan whose owed work includes a thing that cannot be scanned names it and
/// plans the rest** (rule 130). The shared walk keeps a failed scan beside the
/// answer; the plan takes the unreadable thing out, names it under `unreadable`
/// with the mark a recall serves, and plans every readable thing. **Paired**: the
/// healthy handler names both.
#[tokio::test]
async fn a_plan_whose_owed_work_cannot_be_scanned_names_it_and_plans_the_rest() {
    let (healthy, blind) = healthy_and_down_shipped(Down::ScanOf("work:gamma"));
    let _ = writing_as(&healthy);
    healthy
        .add_entity(Parameters(add_args("project", "project:atlas", "Atlas")))
        .await
        .expect("add ok");
    for slug in ["alpha", "gamma"] {
        healthy
            .add_entity(Parameters(AddEntityArgs {
                sets: Some(std::collections::BTreeMap::from([
                    ("status".to_string(), "next".to_string()),
                    ("runs_out".to_string(), "2026-10-20".to_string()),
                ])),
                parent: Some("project:atlas".into()),
                ..add_args("work", slug, slug)
            }))
            .await
            .expect("add ok");
    }
    let day = jiff::civil::date(2026, 10, 20);
    let plan = healthy
        .plan_of_period("2026-10-20", day, day)
        .await
        .expect("the healthy handler works the plan out");
    assert!(plan.to_string().contains("work:gamma"), "{plan}");
    assert!(plan.get("unreadable").is_none(), "{plan}");
    let served = blind
        .plan_of_period("2026-10-20", day, day)
        .await
        .expect("a plan over work that cannot be scanned is still served");
    let text = served["due"].to_string();
    assert!(text.contains("work:alpha"), "{served}");
    assert!(!text.contains("work:gamma"), "{served}");
    assert_eq!(served["unreadable"][0]["handle"], "work:gamma", "{served}");
    assert_eq!(served["unreadable"][0]["fix_by"], "person", "{served}");
}

/// **A backing whose instants cannot be read is a declined read, never an entry
/// without `written_at`.** The healthy store serves the instant of the claim that
/// set the key; the store whose age read fails declines the same call.
#[tokio::test]
async fn a_backing_over_a_store_that_cannot_read_ages_declines_instead_of_dropping_the_instant() {
    let memory = shared_memory();
    let healthy = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    let sid = writing_as(&healthy);
    capture_ok(
        &healthy,
        CaptureArgs {
            sid: Some(sid.clone()),
            sets: Some([("rent".to_string(), "900".to_string())].into()),
            ..capture_args("person:alpha", "the rent")
        },
    )
    .await;
    let ask = || RecallArgs {
        sid: Some(sid.clone()),
        backing: Some(true),
        facts: None,
        ..of("person:alpha")
    };

    let read = healthy.recall(Parameters(ask())).await.expect("it answers");
    assert!(
        json_of(&read)["objects"][0]["fields_backing"]["rent"]["written_at"].is_string(),
        "the instant is served while ages are readable: {read:?}"
    );

    // **The same world read through a handle whose age read fails**: the instants of the
    // claims that set a key come with the backing of the fields.
    let age_reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = age_reads.clone();
    let blind = handler_on(memory.clone(), Arc::new(SpySearch::default())).with_reads(
        memory.reads.clone().with_read_fault(move |read| {
            if read == "backing" {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                return Err(MemoryError::Store("the ages are unavailable".into()));
            }
            Ok(())
        }),
    );
    writing_as(&blind);
    let declined = blind.recall(Parameters(ask())).await;
    // **The decline is the storage failure, and the age read is what failed.** A
    // storage failure's words give no cause by design, so the cause is pinned
    // twice: the refusal is the `Store` code with `retry` (a malformed ask or a
    // missing subject says another code), and the failing read was reached.
    let error = declined.expect_err("the read is declined, not served without the instant");
    let data = error.data.as_ref().expect("a refusal carries its code");
    assert_eq!(data["refusal_code"], "Store", "{error:?}");
    assert_eq!(data["fix_by"], "retry", "{error:?}");
    assert!(
        age_reads.load(std::sync::atomic::Ordering::SeqCst) > 0,
        "the decline did not come through the age read: {error:?}"
    );
}

/// **The ready view serves every readable piece of work when one cannot be read,
/// and names the unreadable one**, as a recall over a kind does (rule 130).
#[tokio::test]
async fn the_ready_and_plan_views_serve_the_readable_work_and_name_the_unreadable_one() {
    let (healthy, blind) = healthy_and_down_shipped(Down::ScanOf("work:gamma"));
    let _ = writing_as(&healthy);
    for slug in ["alpha", "gamma", "delta"] {
        healthy
            .add_entity(Parameters(AddEntityArgs {
                sets: Some(std::collections::BTreeMap::from([(
                    "status".to_string(),
                    "next".to_string(),
                )])),
                ..add_args("work", slug, slug)
            }))
            .await
            .expect("add ok");
    }
    for view in ["ready", "plan"] {
        let args = || RecallArgs {
            view: Some(view.into()),
            ..of_nothing()
        };
        let whole = recall_json(&healthy, args()).await;
        assert_eq!(whole["count"], 3, "{view}: {whole}");
        let served = recall_json(&blind, args()).await;
        let mut readable = handles(&served);
        readable.sort();
        assert_eq!(
            readable,
            vec!["work:alpha".to_string(), "work:delta".to_string()],
            "{view}: {served}"
        );
        assert_eq!(
            served["unreadable"][0]["handle"], "work:gamma",
            "{view}: {served}"
        );
        assert_eq!(
            served["unreadable"][0]["fix_by"], "person",
            "{view}: {served}"
        );
    }
}

/// **An instance that maps `shipped` to done and `doing` to now**, written
/// through the healthy handler: both handlers share the store, so the blind one
/// holds the same record and cannot read it.
async fn an_instance_mapping_shipped_and_doing(healthy: &Jojobot) {
    let _ = writing_as(healthy);
    healthy
        .add_entity(Parameters(add_args("topic", "instance", "Instance")))
        .await
        .expect("add ok");
    capture_ok(
        healthy,
        CaptureArgs {
            sets: Some(std::collections::BTreeMap::from([
                (
                    format!("{}shipped", jojobot_domain::memory::kinds::STATUS_WORD),
                    "done".to_string(),
                ),
                (
                    format!("{}doing", jojobot_domain::memory::kinds::STATUS_WORD),
                    "now".to_string(),
                ),
            ])),
            provenance: Some("testimony".into()),
            ..capture_args("topic:instance", "maps shipped to done and doing to now")
        },
    )
    .await;
}

/// A capture that sets one status on a piece of work, through `jojobot`.
async fn set_status(jojobot: &Jojobot, work: &str, word: &str) -> serde_json::Value {
    capture_ok(
        jojobot,
        CaptureArgs {
            sets: Some(std::collections::BTreeMap::from([(
                "status".to_string(),
                word.to_string(),
            )])),
            ..capture_args(work, "moves the status")
        },
    )
    .await
}

/// **A write over an instance record that cannot be read lands, and a word the instance may have
/// mapped stores no day and takes none off** (rule 130). On the healthy handler `shipped` means
/// done, so the stored due day comes off. On the blind one the same write lands, the status is
/// the word written and the due day stays, because whether the word finishes the work is not
/// known. The receipt names the due-day calculation it left under `reads_left`.
/// Sabotage: judge the unread word as the shipped five do (take the day off).
#[tokio::test]
async fn a_finishing_word_over_an_unreadable_instance_record_stores_no_due_day() {
    // The world that declares the shipped kinds with their keys: a decision day is derived only
    // from the keys a kind declares.
    let (healthy, blind) = faulted_reads(&Served::plain(), |read, subject| match (read, subject) {
        ("fields", "topic:instance") => Err(jojobot_domain::memory::MemoryError::Store(
            "the instance cannot be read".into(),
        )),
        _ => Ok(()),
    });
    an_instance_mapping_shipped_and_doing(&healthy).await;
    work_with(&healthy, "work:delta", &[("decide_by", "2031-11-01")]).await;
    work_with(&healthy, "work:gamma", &[("decide_by", "2031-11-01")]).await;
    for work in ["work:delta", "work:gamma"] {
        assert_eq!(fields_of(&healthy, work).await["due_on"], "2031-11-01");
    }

    let landed = set_status(&healthy, "work:delta", "shipped").await;
    assert!(landed.get("reads_left").is_none(), "{landed}");
    assert!(fields_of(&healthy, "work:delta").await["due_on"].is_null());

    let blind_landed = set_status(&blind, "work:gamma", "shipped").await;
    assert!(
        blind_landed["address"].is_string(),
        "the write landed: {blind_landed}"
    );
    assert!(
        blind_landed["reads_left"]["not_worked_out"]
            .as_array()
            .is_some_and(|left| {
                left.contains(&serde_json::json!({"what": "due_on", "read": "instance_fields"}))
            }),
        "the unread due-day calculation is named: {blind_landed}"
    );
    assert_eq!(fields_of(&healthy, "work:gamma").await["status"], "shipped");
    assert_eq!(
        fields_of(&healthy, "work:gamma").await["due_on"],
        "2031-11-01",
        "a word the instance may have mapped takes no day off"
    );
}

/// **A status word the instance maps is not called unmapped because the record could not be
/// read.** The healthy write of `shipped` carries no `status_word_note`, and neither does the
/// blind one. The blind receipt names the note it could not work out under `reads_left`.
/// Sabotage: call the word unmapped when the record cannot be read.
#[tokio::test]
async fn a_mapped_word_over_an_unreadable_instance_record_is_not_called_unmapped() {
    let (healthy, blind) = healthy_and_down(Down::FieldsOf("topic:instance"));
    an_instance_mapping_shipped_and_doing(&healthy).await;
    work_with(&healthy, "work:delta", &[("status", "next")]).await;
    work_with(&healthy, "work:gamma", &[("status", "next")]).await;

    let landed = set_status(&healthy, "work:delta", "shipped").await;
    assert!(landed["status_word_note"].is_null(), "{landed}");
    assert!(landed.get("reads_left").is_none(), "{landed}");

    let blind_landed = set_status(&blind, "work:gamma", "shipped").await;
    assert!(blind_landed["status_word_note"].is_null(), "{blind_landed}");
    assert!(
        blind_landed["reads_left"]["not_worked_out"]
            .as_array()
            .is_some_and(|left| {
                left.contains(
                    &serde_json::json!({"what": "status_word_note", "read": "instance_fields"}),
                )
            }),
        "the unread status-word note is named: {blind_landed}"
    );
    assert_eq!(fields_of(&healthy, "work:gamma").await["status"], "shipped");
}

/// **Owned work moved to a mapped `now` word fills the bot's `working_on` on the healthy
/// handler, and the blind write leaves it where it was.** The healthy write of `doing` points
/// `bot:otto` at the work; the blind write of `doing` on other work lands and leaves
/// `working_on` unset, because whether the word is `now` is not known.
/// Sabotage: fill `working_on` from a word the unread record may have mapped.
#[tokio::test]
async fn owned_work_moved_to_now_over_an_unreadable_instance_record_does_not_fill_working_on() {
    let (healthy, blind) = healthy_and_down(Down::FieldsOf("topic:instance"));
    an_instance_mapping_shipped_and_doing(&healthy).await;
    ensure(&healthy, "bot:otto").await;
    for work in ["work:delta", "work:gamma"] {
        work_with(&healthy, work, &[("status", "next"), ("owner", "bot:otto")]).await;
    }
    let working_on = || async {
        healthy
            .reads
            .fields(&EntityId("bot:otto".into()))
            .await
            .expect("the bot reads")
            .get("working_on")
            .cloned()
    };

    let blind_landed = set_status(&blind, "work:gamma", "doing").await;
    assert!(blind_landed["address"].is_string(), "{blind_landed}");
    assert!(
        blind_landed["reads_left"]["not_worked_out"]
            .as_array()
            .is_some_and(|left| {
                left.contains(
                    &serde_json::json!({"what": "working_on_fill", "read": "instance_fields"}),
                )
            }),
        "the unread working_on fill is named: {blind_landed}"
    );
    assert_eq!(working_on().await, None);

    let landed = set_status(&healthy, "work:delta", "doing").await;
    assert!(landed.get("reads_left").is_none(), "{landed}");
    assert_eq!(working_on().await.as_deref(), Some("work:delta"));
}

/// An edit of the claim at `address` that sets the status to `word`, through `jojobot`.
async fn edited_status(jojobot: &Jojobot, address: &str, word: &str) -> serde_json::Value {
    json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sets: Some(std::collections::BTreeMap::from([(
                    "status".to_string(),
                    word.to_string(),
                )])),
                ..update_args(address)
            }))
            .await
            .expect("update_fact call ok"),
    )
}

/// An edit of the thing `work` that sets the status to `word`, through `jojobot`.
async fn relabelled_status(jojobot: &Jojobot, work: &str, word: &str) -> serde_json::Value {
    let args: UpdateEntityArgs = serde_json::from_value(serde_json::json!({
        "handle": work,
        "sets": {"status": word},
        "sid": crate::harness::TEST_SID,
    }))
    .expect("the arguments of update_entity");
    json_of(
        &jojobot
            .update_entity(Parameters(args))
            .await
            .expect("update_entity call ok"),
    )
}

/// **An edit that finishes a thing over an unreadable instance record names the due day it left
/// undone, on both edit verbs** (rule 130). The healthy edit of `shipped` takes the stored day off
/// and carries no `reads_left`; the blind one lands, keeps the day, and names `due_on` read from
/// `instance_fields`, as a capture of the same word does.
/// Sabotage: record no entry for the due day when the instance record cannot be read.
#[tokio::test]
async fn an_edit_over_an_unreadable_instance_record_names_the_due_day_it_left() {
    let (healthy, blind) = faulted_reads(&Served::plain(), |read, subject| match (read, subject) {
        ("fields", "topic:instance") => Err(jojobot_domain::memory::MemoryError::Store(
            "the instance cannot be read".into(),
        )),
        _ => Ok(()),
    });
    an_instance_mapping_shipped_and_doing(&healthy).await;
    let due_on = serde_json::json!({"what": "due_on", "read": "instance_fields"});
    let named = |receipt: &serde_json::Value| {
        receipt["reads_left"]["not_worked_out"]
            .as_array()
            .is_some_and(|left| left.contains(&due_on))
    };

    // The edit of a claim.
    for work in ["work:delta", "work:gamma"] {
        work_with(&healthy, work, &[("decide_by", "2031-11-01")]).await;
    }
    let delta = set_status(&healthy, "work:delta", "next").await["address"]
        .as_str()
        .expect("the claim has an address")
        .to_string();
    let gamma = set_status(&healthy, "work:gamma", "next").await["address"]
        .as_str()
        .expect("the claim has an address")
        .to_string();
    let landed = edited_status(&healthy, &delta, "shipped").await;
    assert!(landed.get("reads_left").is_none(), "{landed}");
    assert!(fields_of(&healthy, "work:delta").await["due_on"].is_null());
    let blind_landed = edited_status(&blind, &gamma, "shipped").await;
    assert!(
        blind_landed["address"].is_string(),
        "the edit landed: {blind_landed}"
    );
    assert!(
        named(&blind_landed),
        "the due day left undone is named: {blind_landed}"
    );
    assert_eq!(
        fields_of(&healthy, "work:gamma").await["due_on"],
        "2031-11-01"
    );

    // The edit of a thing.
    for work in ["work:omega", "work:kappa"] {
        work_with(&healthy, work, &[("decide_by", "2031-11-01")]).await;
    }
    let landed = relabelled_status(&healthy, "work:omega", "shipped").await;
    assert!(landed.get("reads_left").is_none(), "{landed}");
    assert!(fields_of(&healthy, "work:omega").await["due_on"].is_null());
    let blind_landed = relabelled_status(&blind, "work:kappa", "shipped").await;
    assert!(
        named(&blind_landed),
        "the due day left undone is named: {blind_landed}"
    );
    assert_eq!(
        fields_of(&healthy, "work:kappa").await["due_on"],
        "2031-11-01"
    );
}
