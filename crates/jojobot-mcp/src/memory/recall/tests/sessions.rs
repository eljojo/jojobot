//! Runs and rooms through recall: a caller reads its own runs' chronology, other runs
//! are withheld and counted, and a room says what aged out.

use super::*;

/// **A session's chronology is recalled, and capture onto its handle
/// stays refused — the read half and the protecting half proved in one
/// case.**
///
/// The read half is new: `session::projected` builds the object, but
/// nothing in `graph::walk` reads it yet, so this fails at the recall
/// step until that wiring lands. The protecting half is not new — `capture`
/// already refuses a session-kind subject through `validate_write_subject`
/// — and this is what proves that refusal keeps holding once the same
/// session is a reachable object rather than an invisible one.
#[tokio::test]
async fn a_sessions_chronology_is_recalled_and_capture_onto_it_stays_refused() {
    let jojobot = crate::harness::handler();
    let sid = writing_as(&jojobot);
    let receipt = seeded_journal_entry(
        &jojobot,
        &sid,
        "traced the boot slowdown to a synchronous reindex on every capture",
    )
    .await;
    let session_id = receipt["session"]
        .as_str()
        .expect("journal answers with the session it landed in")
        .to_string();
    let handle = format!("session:{session_id}");

    let found = recall_json(
        &jojobot,
        RecallArgs {
            sid: Some(sid.clone()),
            ..recall_args(&handle)
        },
    )
    .await
    .to_string();
    assert!(
        found.contains("traced the boot slowdown"),
        "a session's own chronology did not come back through the ordinary lookup: {found}",
    );

    let refused = blocked(
        &jojobot
            .capture(Parameters(CaptureArgs {
                sid: Some(sid),
                ..capture_args(
                    &handle,
                    "a claim about the run, not written through journal",
                )
            }))
            .await
            .expect("capture answers rather than failing the protocol"),
    )
    .to_string();
    assert!(
        refused.contains("session") && refused.contains("journal"),
        "a session reachable by recall must still refuse an ordinary write onto its \
             handle, and name the way forward: {refused}",
    );
}

/// **A session answers its own bot alone.** A subject that names a run reads
/// that one run's summary whoever it belongs to, so a second bot naming the
/// first bot's session DOES reach it in the index; `graph::walk`'s owner check
/// (`session::projected_summary` sets `owner`, proven on this exact
/// shape at `19fca07`) is what refuses it, as somebody else's, never as
/// absent — the same distinction an ordinary owned entity already gets.
#[tokio::test]
async fn a_bots_session_is_not_readable_by_a_different_bot() {
    let jojobot = crate::harness::handler();
    let sid = writing_as(&jojobot);
    let receipt =
        seeded_journal_entry(&jojobot, &sid, "a beat that belongs to bot:otto alone").await;
    let session_id = receipt["session"]
        .as_str()
        .expect("journal answers with the session it landed in")
        .to_string();
    let handle = format!("session:{session_id}");

    let other_sid = jojobot
        .registry
        .mint(&EntityId("bot:milhouse".into()))
        .expect("a free handle in a fresh registry")
        .to_string();

    let refused = blocked(
        &jojobot
            .recall(Parameters(RecallArgs {
                sid: Some(other_sid),
                ..recall_args(&handle)
            }))
            .await
            .expect("recall answers rather than failing the protocol"),
    );
    assert_eq!(refused["attempted"], handle, "{refused}");
    let how = refused["how_to_proceed"]
        .as_str()
        .expect("a blocked answer says how to proceed");
    // **The refusal must say the object is another's, never that it does
    // not exist** — the pairing this bar exists for: a build that
    // regressed to "unknown" would still be `status: blocked` and would
    // still pass a check that stopped at that.
    assert!(
        how.contains("not yours"),
        "a different bot's run must be refused as somebody else's, never as absent: {how}",
    );
    // It says the run is not the caller's and does not say whose it is.
    assert!(
        !how.contains("bot:otto"),
        "the refusal named the bot that owns the run: {how}",
    );
    assert!(
        !refused
            .to_string()
            .contains("a beat that belongs to bot:otto alone"),
        "a different bot's run leaked into a caller that does not own it: {refused}",
    );
}

/// **Browsing runs by kind returns only the caller's own, and the rest
/// is counted — a total, never a breakdown — rather than vanishing.**
/// 🚨 **Both halves in one read, the pairing the bar demands**: a caller
/// finds its own run AND the other bot's is `withheld` rather than
/// silently absent, so this cannot pass against a build where nothing
/// is indexed at all. The caller's own also reads whole — prose
/// included — proving selectable and readable land together.
#[tokio::test]
async fn browsing_runs_by_kind_finds_only_the_callers_own_and_counts_the_rest() {
    let jojobot = crate::harness::handler();
    let sid = writing_as(&jojobot);
    let receipt = seeded_journal_entry(&jojobot, &sid, "otto's own beat, browsed by kind").await;
    let session_id = receipt["session"]
        .as_str()
        .expect("journal answers with the session it landed in")
        .to_string();
    let handle = format!("session:{session_id}");

    let other_sid = jojobot
        .registry
        .mint(&EntityId("bot:milhouse".into()))
        .expect("a free handle in a fresh registry")
        .to_string();
    seeded_journal_entry(
        &jojobot,
        &other_sid,
        "milhouse's own beat, never otto's to read",
    )
    .await;

    let answer = recall_json(
        &jojobot,
        RecallArgs {
            subject: None,
            kind: Some("session".into()),
            prose: Some(true),
            sid: Some(sid),
            ..recall_args("unused")
        },
    )
    .await;
    assert_ne!(answer["status"], "blocked", "{answer}");
    let objects = answer["objects"]
        .as_array()
        .expect("a kind browse answers with a list");
    assert_eq!(
        objects.len(),
        1,
        "a bot must find only its own past run among both: {answer}"
    );
    assert_eq!(objects[0]["id"], handle, "{answer}");
    assert_eq!(
        objects[0]["prose"], "otto's own beat, browsed by kind",
        "the caller's own run must read whole, not merely be found: {answer}"
    );
    assert_eq!(
        answer["withheld"], 1,
        "the other bot's run must be counted as withheld, not dropped in silence: {answer}"
    );
    assert!(
        !answer.to_string().contains("milhouse's own beat"),
        "the other bot's content must never leak into a browse that withheld it: {answer}"
    );
}

/// **Naming one run reads that run's chronology and no other's.** Five of the caller's
/// own runs exist, each with its own beat; naming the third by handle answers with the
/// third run's beat alone, whole. A State lookup by card holds no per-run cost to count, so
/// the answer is what shows the read went to the one run asked for.
#[tokio::test]
async fn recall_reads_only_the_wanted_runs_chronology_not_every_ones() {
    let jojobot = crate::harness::handler();
    let mut wanted_handle = String::new();
    let mut last_sid = String::new();
    // **Five DIFFERENT runs, not five beats on one**: each run mints its own handle.
    for n in 0..5 {
        let sid = jojobot
            .registry
            .mint(&EntityId("bot:otto".into()))
            .expect("a free handle in a fresh registry")
            .to_string();
        let receipt = seeded_journal_entry(&jojobot, &sid, &format!("run {n}'s own beat")).await;
        if n == 2 {
            wanted_handle = format!(
                "session:{}",
                receipt["session"]
                    .as_str()
                    .expect("journal answers with the session it landed in")
            );
        }
        last_sid = sid;
    }
    let answer = recall_json(
        &jojobot,
        RecallArgs {
            sid: Some(last_sid),
            prose: Some(true),
            ..recall_args(&wanted_handle)
        },
    )
    .await;
    assert_ne!(answer["status"], "blocked", "{answer}");
    assert_eq!(
        answer["objects"].as_array().map(Vec::len),
        Some(1),
        "{answer}"
    );
    assert_eq!(
        answer["objects"][0]["prose"], "run 2's own beat",
        "the named run must read whole, and no other run's beat with it: {answer}"
    );
}

/// **A bot reading its own room, adding nothing, still learns what aged
/// out of it.** Ageing's own refusal already says how many aged out;
/// this is the other half — an ordinary `recall`, no write at all, over
/// a room already at capacity with one thought aged past the cutoff.
/// The answer must carry the room's own count AND let a caller pick the
/// aged thought out of the facts already in front of it, since nothing
/// here is a new verb: the pointer rides the answer that already
/// exists.
#[tokio::test]
async fn a_bots_room_read_says_what_aged_out_without_a_write() {
    let (jojobot, _world) = crate::session::testing::with_sessions_port_and_memory();
    let bot = "bot:mcp-thought-aging";
    ensure(&jojobot, bot).await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [(
                    jojobot_domain::memory::THOUGHT_CAPACITY.to_string(),
                    "1".to_string(),
                )]
                .into_iter()
                .collect(),
            ),
            ..capture_args(bot, "capacity is one")
        },
    )
    .await;

    let old = capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(crate::harness::writing_as_bot(&jojobot, bot)),
            shape: Some("connection".into()),
            object: Some("thing:the-couch".into()),
            ..capture_args(bot, "the couch needs a leg fixed")
        },
    )
    .await;
    let old_address = address_of(&old);

    for n in 0..20 {
        crate::session::testing::seed_run(
            &jojobot,
            bot.trim_start_matches("bot:"),
            &format!("rr{n:02}"),
            "working",
            jiff::Timestamp::now(),
        )
        .await;
    }

    // Nothing captured since the runs — a plain read, adding nothing.
    let recalled = recall_json(&jojobot, recall_args(bot)).await;
    let object = &recalled["objects"][0];
    assert_eq!(object["room"]["capacity"], 1, "{object}");
    assert_eq!(
        object["room"]["live"], 0,
        "the only thought in the room aged out, so live must read zero: {object}"
    );
    assert_eq!(
        object["room"]["aged_out"], 1,
        "a read that adds nothing must still say one thought aged out: {object}"
    );

    let facts = object["facts"].as_array().expect("facts asked for");
    let old_fact = facts
        .iter()
        .find(|f| f["address"] == old_address)
        .expect("the aged thought is still an ordinary fact on the answer");
    assert_eq!(
        old_fact["aged_out"], true,
        "the aged thought must be pickable out of the facts already returned, with no \
             second call: {old_fact}"
    );
    assert_eq!(
        old_fact["status"], "active",
        "ageing must not archive a row a plain read passes over: {old_fact}"
    );
}

/// **Naming a run tells the caller nothing about how many runs other bots have.**
/// A browse of runs counts the rest as `withheld`, because the caller asked for
/// the runs and is owed the number it was not shown. A subject names one thing:
/// the caller's own run comes back with nothing withheld, and another bot's run
/// is refused as theirs and nothing else is said of the bots that hold runs.
///
/// Three bots hold runs so the count means something: gamma, delta with two and
/// epsilon with one. Paired in one case: the browse still counts delta's and
/// epsilon's runs, so a count that is gone altogether fails here, and a subject
/// read that still reports it fails above.
#[tokio::test]
async fn naming_a_run_withholds_nothing_and_a_browse_of_runs_still_counts_the_rest() {
    let jojobot = crate::harness::handler();
    let gamma = as_bot(&jojobot, "gamma");
    let own = seeded_journal_entry(&jojobot, &gamma, "gamma's own beat").await["session"]
        .as_str()
        .expect("journal answers with the session it landed in")
        .to_string();
    let mut delta_runs = Vec::new();
    for _ in 0..2 {
        let delta = as_bot(&jojobot, "delta");
        let receipt = seeded_journal_entry(&jojobot, &delta, "delta's own beat").await;
        delta_runs.push(format!(
            "session:{}",
            receipt["session"].as_str().expect("the run it landed in")
        ));
    }
    let epsilon = as_bot(&jojobot, "epsilon");
    seeded_journal_entry(&jojobot, &epsilon, "epsilon's own beat").await;
    let own_handle = format!("session:{own}");

    let named = |subject: &str| RecallArgs {
        sid: Some(gamma.clone()),
        ..recall_args(subject)
    };

    // Its own run: shown, and nothing is withheld.
    let mine = recall_json(&jojobot, named(&own_handle)).await;
    assert_eq!(mine["objects"][0]["id"], own_handle, "{mine}");
    assert_eq!(
        mine["withheld"], 0,
        "naming the caller's own run withholds nothing: {mine}"
    );

    // Another bot's run: refused as theirs, and the answer carries no count of
    // anybody's runs.
    let refused = blocked(
        &jojobot
            .recall(Parameters(named(&delta_runs[0])))
            .await
            .expect("recall answers"),
    );
    assert_eq!(refused["attempted"], delta_runs[0], "{refused}");
    assert!(
        refused["how_to_proceed"]
            .as_str()
            .is_some_and(|how| how.contains("not yours")),
        "another bot's run is refused as theirs: {refused}"
    );
    assert!(
        refused.get("withheld").is_none(),
        "a refusal carries no count of other runs: {refused}"
    );

    // A browse is unchanged: the caller's own, and delta's two and epsilon's one
    // counted.
    let browse = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("session".into()),
            subject: None,
            sid: Some(gamma.clone()),
            ..recall_args("unused")
        },
    )
    .await;
    assert_eq!(
        browse["objects"].as_array().map(Vec::len),
        Some(1),
        "{browse}"
    );
    assert_eq!(browse["withheld"], 3, "{browse}");
}

/// **A read of runs asks the board for the caller's own and counts the rest.**
/// Every run on the board used to be read as summaries to find the caller's own
/// and to count the others, so the read grew with every run any bot ever had.
/// The caller's own runs, the one run a subject names, and a count of the
/// others now answer the same questions.
///
/// The answers are the ones the whole read gave: a browse shows the caller's
/// own and counts the rest, a run of another bot is refused as theirs and an
/// unknown one offers the caller's own as a near miss, a parent narrows what is
/// counted, and a caller with no identity is told how many exist.
#[tokio::test]
async fn a_read_of_runs_asks_for_the_callers_own_and_counts_the_rest() {
    let (jojobot, memory) = crate::session::testing::with_sessions_port_and_memory();
    let sid = writing_as(&jojobot);
    // **A parent on a read of runs is the bot that owns them**, and a bot is a
    // thing: a parent that names nothing is refused, so both bots exist. A bot
    // that exists already answers blocked, which is fine here.
    for (handle, name) in [("bot:otto", "Otto"), ("bot:milhouse", "Milhouse")] {
        let _ = memory
            .writes
            .add_entity(NewEntity::new(
                EntityId(handle.into()),
                name,
                "the fixture roster",
            ))
            .await;
    }
    let own = seeded_journal_entry(&jojobot, &sid, "otto's own beat").await["session"]
        .as_str()
        .expect("journal answers with the session it landed in")
        .to_string();
    let mut theirs = Vec::new();
    for _ in 0..2 {
        let other = jojobot
            .registry
            .mint(&EntityId("bot:milhouse".into()))
            .expect("a free handle in a fresh registry")
            .as_str()
            .to_string();
        let receipt = seeded_journal_entry(&jojobot, &other, "milhouse's own beat").await;
        theirs.push(format!(
            "session:{}",
            receipt["session"].as_str().expect("the run it landed in")
        ));
    }
    let own_handle = format!("session:{own}");

    let ask = |sid: Option<&str>, subject: Option<&str>, parent: Option<&str>| RecallArgs {
        subject: subject.map(str::to_string),
        kind: subject.is_none().then(|| "session".to_string()),
        parent: parent.map(str::to_string),
        sid: sid.map(str::to_string),
        ..recall_args("unused")
    };

    // A browse: the caller's own, and the two of the other bot counted.
    let browse = recall_json(&jojobot, ask(Some(&sid), None, None)).await;
    assert_eq!(
        browse["objects"].as_array().map(Vec::len),
        Some(1),
        "{browse}"
    );
    assert_eq!(browse["objects"][0]["id"], own_handle, "{browse}");
    assert_eq!(browse["withheld"], 2, "{browse}");

    // The parent narrows what is counted, in both directions.
    let theirs_only = recall_json(&jojobot, ask(Some(&sid), None, Some("bot:milhouse"))).await;
    assert_eq!(
        theirs_only["objects"].as_array().map(Vec::len),
        Some(0),
        "{theirs_only}"
    );
    assert_eq!(theirs_only["withheld"], 2, "{theirs_only}");
    let mine_only = recall_json(&jojobot, ask(Some(&sid), None, Some("bot:otto"))).await;
    assert_eq!(mine_only["objects"][0]["id"], own_handle, "{mine_only}");
    assert_eq!(mine_only["withheld"], 0, "{mine_only}");

    // **A parent that names nothing is refused, and the near miss is a bot.** The
    // screen sees what the caller may read, so no run of another bot is offered.
    let mut typo = String::from("bot:milhouse");
    typo.push('d');
    let missed = blocked(
        &jojobot
            .recall(Parameters(ask(Some(&sid), None, Some(&typo))))
            .await
            .expect("recall answers"),
    );
    let offered: Vec<String> = missed["candidates"]
        .as_array()
        .expect("the refusal lists candidates")
        .iter()
        .filter_map(|one| one["handle"].as_str().map(str::to_string))
        .collect();
    assert!(
        offered.iter().any(|handle| handle == "bot:milhouse"),
        "the bot the parent was meant for is offered: {missed}"
    );
    assert!(
        theirs.iter().all(|handle| !offered.contains(handle)),
        "another bot's run is never offered for a parent: {missed}"
    );

    // Naming another bot's run: theirs, never absent, and not leaked.
    let refused = blocked(
        &jojobot
            .recall(Parameters(ask(Some(&sid), Some(&theirs[0]), None)))
            .await
            .expect("recall answers"),
    );
    assert!(
        refused["how_to_proceed"]
            .as_str()
            .is_some_and(|how| how.contains("not yours")),
        "another bot's run is refused as somebody else's: {refused}"
    );
    assert!(
        !refused.to_string().contains("milhouse's own beat"),
        "{refused}"
    );

    // Naming a run that is not there: the caller's own is the near miss.
    let mut near = own_handle.clone();
    let last = near.pop().expect("a handle is not empty");
    near.push(if last == 'a' { 'b' } else { 'a' });
    let missed = blocked(
        &jojobot
            .recall(Parameters(ask(Some(&sid), Some(&near), None)))
            .await
            .expect("recall answers"),
    )
    .to_string();
    assert!(
        missed.contains(&own_handle),
        "the caller's own run is offered as the near miss: {missed}"
    );
    assert!(
        theirs
            .iter()
            .all(|handle| !missed.contains(handle.as_str())),
        "another bot's run is never offered: {missed}"
    );

    // A caller with no identity: how many exist, and none shown.
    let anonymous = recall_json(&jojobot, ask(None, None, None)).await;
    assert_eq!(
        anonymous["objects"].as_array().map(Vec::len),
        Some(0),
        "{anonymous}"
    );
    assert_eq!(anonymous["withheld"], 3, "{anonymous}");
}

/// 🚨 **A caller with no identity is told how many runs exist and nothing
/// else.** A run's entity is named for its focus text and owned by a bot, and
/// the walk's near-miss screen and its not-yours branch both say so. Feeding
/// the runs into the walk for a caller that owns none let a near miss of a
/// run's id return the focus text of somebody else's run, a subject equal to
/// the slugified focus confirm it, and an exact id name the owner.
///
/// Paired with the count itself, which is still the number of runs that exist:
/// an answer that said nothing at all would pass every negative below.
#[tokio::test]
async fn a_caller_with_no_identity_is_told_how_many_runs_exist_and_nothing_else() {
    const FOCUS: &str = "pricing the replacement wheels";
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    seeded_journal(&jojobot, &sid, "started on the wheels", Some(FOCUS)).await;

    let runs_query = |sid: Option<String>, subject: Option<String>| RecallArgs {
        subject,
        kind: Some("session".into()),
        sid,
        ..recall_args("person:bart")
    };
    // What an identified caller sees: its own run shown, the rest counted.
    let identified = recall_json(&jojobot, runs_query(Some(sid.clone()), None)).await;
    let own = identified["objects"].as_array().expect("a list").len() as u64;
    assert_eq!(own, 1, "the run exists and is the caller's: {identified}");
    let run_id = identified["objects"][0]["id"]
        .as_str()
        .expect("a run carries its id")
        .to_string();
    let everything = own + identified["withheld"].as_u64().expect("a count");

    let text_of_answer = |answered: Result<crate::answer::compose::Answer, McpError>| match answered
    {
        Ok(result) => text_of(&result),
        Err(error) => error.message.to_string(),
    };

    // The count: every run that exists, shown none.
    let anonymous = recall_json(&jojobot, runs_query(None, None)).await;
    assert!(
        anonymous["objects"].as_array().expect("a list").is_empty(),
        "a caller with no identity owns no run: {anonymous}"
    );
    assert_eq!(
        anonymous["withheld"].as_u64(),
        Some(everything),
        "withheld is the number of runs that exist: {anonymous}"
    );

    // Every way of naming a run: a near miss of its id, the slug of its focus,
    // and its exact id.
    let mut near_miss = run_id.clone();
    let last = near_miss.pop().expect("an id is not empty");
    near_miss.push(if last == 'a' { 'b' } else { 'a' });
    let by_focus = format!("session:{}", jojobot_domain::memory::guard::slugify(FOCUS));
    for subject in [near_miss, by_focus, run_id] {
        let text = text_of_answer(
            jojobot
                .recall(Parameters(runs_query(None, Some(subject.clone()))))
                .await,
        );
        assert!(!text.is_empty(), "{subject} got no answer at all");
        // The caller's own words come back to it in the answer, and a subject
        // spelled from the focus carries the focus. That is an echo, not a leak.
        let text = text.replace(subject.as_str(), "");
        assert!(
            !text.contains("wheels"),
            "naming {subject} gave a caller with no identity a run's focus text: {text}"
        );
        assert!(
            !text.contains("bot:otto"),
            "naming {subject} gave a caller with no identity a run's owner: {text}"
        );
    }
}

/// **`fits_type` on a walk that reaches nothing says what the type is**, as
/// `answers_type` on a selection that finds nothing does.
#[tokio::test]
async fn a_fits_type_that_reached_nothing_names_the_types_keys() {
    let jojobot = handler();
    jojobot
        .declare_type(Parameters(DeclareTypeArgs {
            must: None,
            request_id: None,
            override_token: None,
            override_reason: None,
            name: "trip".into(),
            fields: vec![FieldArgs {
                key: "leaves_on".into(),
                holds: Some("date".into()),
                folds: None,
                required: false,
                one_of: None,
            }],
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("declare_type ok");
    ensure(&jojobot, "person:alpha").await;
    let walk = |fits: &str| RecallArgs {
        follow: Some(FollowArgs {
            shape: None,
            relation: None,
            direction: Some("out".into()),
            depth: None,
            keeping: None,
            fits_type: Some(fits.into()),
        }),
        ..recall_args("person:alpha")
    };

    let empty = recall_json(&jojobot, walk("trip")).await;
    let names: Vec<&str> = empty["type_keys"][0]["fields"]
        .as_array()
        .expect("a walk that reached nothing describes the type it was asked for")
        .iter()
        .filter_map(|key| key["key"].as_str())
        .collect();
    assert!(names.contains(&"leaves_on"), "{empty}");
}

/// **A room read ages a thought on the bot's own setting, and names where the
/// threshold came from.** The first bot carries a setting of two and has run
/// twice, which is far below the default of twenty, so a build that ignores
/// the setting reports nothing aged for it. The second carries none, has run
/// twenty times, and reads back the default and says so.
#[tokio::test]
async fn a_room_read_ages_on_the_bots_own_setting_and_names_where_it_came_from() {
    let (jojobot, _world) = crate::session::testing::with_sessions_port_and_memory();
    let set = "bot:mcp-thought-aging";
    let unset = "bot:mcp-seats-capture";
    for (bot, tag, ageing, runs) in [(set, "ar", Some("2"), 2), (unset, "rr", None, 20)] {
        ensure(&jojobot, bot).await;
        let mut fields: std::collections::BTreeMap<String, String> = [(
            jojobot_domain::memory::THOUGHT_CAPACITY.to_string(),
            "1".to_string(),
        )]
        .into_iter()
        .collect();
        if let Some(ageing) = ageing {
            // Pinned as a literal: the spelling is stored on the bot.
            fields.insert("thought_ages_after_runs".to_string(), ageing.to_string());
        }
        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some(fields),
                ..capture_args(bot, "capacity is one")
            },
        )
        .await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                sid: Some(crate::harness::writing_as_bot(&jojobot, bot)),
                shape: Some("connection".into()),
                object: Some("thing:the-couch".into()),
                ..capture_args(bot, "the couch needs a leg fixed")
            },
        )
        .await;
        for n in 0..runs {
            crate::session::testing::seed_run(
                &jojobot,
                bot.trim_start_matches("bot:"),
                &format!("{tag}{n:02}"),
                "working",
                jiff::Timestamp::now(),
            )
            .await;
        }
    }

    for (bot, threshold, from) in [(set, 2, "thought_ages_after_runs"), (unset, 20, "default")] {
        let recalled = recall_json(&jojobot, recall_args(bot)).await;
        let room = &recalled["objects"][0]["room"];
        assert_eq!(room["aged_out"], 1, "{bot}: {recalled}");
        assert_eq!(room["ages_after_runs"], threshold, "{bot}: {recalled}");
        assert_eq!(room["ages_after_from"], from, "{bot}: {recalled}");
    }
}

/// **No `room` block when nothing has aged out**, which is what the verb's
/// description says: the block is sent only when at least one thought has gone
/// quiet, so its absence means none has. Paired with
/// [`a_bots_room_read_says_what_aged_out_without_a_write`], where the block is
/// there because one has.
#[tokio::test]
async fn a_room_nothing_has_aged_out_of_carries_no_room_block() {
    let jojobot = handler();
    let bot = "bot:mcp-thought-aging";
    ensure(&jojobot, bot).await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [(
                    jojobot_domain::memory::THOUGHT_CAPACITY.to_string(),
                    "2".to_string(),
                )]
                .into_iter()
                .collect(),
            ),
            ..capture_args(bot, "capacity is two")
        },
    )
    .await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(crate::harness::writing_as_bot(&jojobot, bot)),
            shape: Some("connection".into()),
            object: Some("thing:the-couch".into()),
            ..capture_args(bot, "the couch needs a leg fixed")
        },
    )
    .await;

    let recalled = recall_json(&jojobot, recall_args(bot)).await;
    let object = &recalled["objects"][0];
    assert!(
        object["facts"].as_array().is_some_and(|facts| facts
            .iter()
            .any(|f| f["content"].as_str().is_some_and(|c| c.contains("couch")))),
        "the thought is there, or the absence below proves nothing: {object}"
    );
    assert!(
        object.get("room").is_none(),
        "nothing has aged out, so no room block is sent: {object}"
    );
}

/// **A run that went quiet is recalled as abandoned**, the state every other reader gives it,
/// while the record still holds it as the run left it.
#[tokio::test]
async fn a_quiet_run_is_recalled_as_abandoned() {
    use crate::harness::make_bot;
    use crate::session::testing::{as_run, seed_run};
    let jojobot = crate::harness::handler();
    make_bot(&jojobot, "otto").await;
    let quiet = seed_run(
        &jojobot,
        "otto",
        "t030",
        "reading the hand-off",
        jiff::Timestamp::now() - jiff::SignedDuration::from_hours(30),
    )
    .await;
    let sid = as_run(
        &jojobot,
        "otto",
        &jojobot_domain::session::SessionId(quiet.0.clone()),
    );
    let answer = recall_json(
        &jojobot,
        RecallArgs {
            subject: None,
            kind: Some("session".into()),
            sid: Some(sid),
            ..recall_args("unused")
        },
    )
    .await;
    let objects = answer["objects"].as_array().expect("a list");
    let seeded = objects
        .iter()
        .find(|object| object["id"] == format!("session:{}", quiet.0).as_str())
        .unwrap_or_else(|| panic!("the quiet run is listed: {answer}"));
    assert_eq!(seeded["fields"]["state"], "abandoned", "{answer}");
}

/// **A quiet run named by its handle is recalled as abandoned too**, not as the record holds it.
#[tokio::test]
async fn a_quiet_run_named_by_its_handle_is_recalled_as_abandoned() {
    use crate::harness::make_bot;
    use crate::session::testing::{as_run, seed_run};
    let jojobot = crate::harness::handler();
    make_bot(&jojobot, "otto").await;
    let quiet = seed_run(
        &jojobot,
        "otto",
        "t031",
        "reading the hand-off",
        jiff::Timestamp::now() - jiff::SignedDuration::from_hours(30),
    )
    .await;
    let sid = as_run(
        &jojobot,
        "otto",
        &jojobot_domain::session::SessionId(quiet.0.clone()),
    );
    let handle = format!("session:{}", quiet.0);
    let answer = recall_json(
        &jojobot,
        RecallArgs {
            sid: Some(sid),
            ..recall_args(&handle)
        },
    )
    .await;
    assert_eq!(answer["objects"][0]["id"], handle.as_str(), "{answer}");
    assert_eq!(
        answer["objects"][0]["fields"]["state"], "abandoned",
        "{answer}"
    );
}

/// **The caller's stated day decides a recalled run's state**, not the run's own.
#[tokio::test]
async fn recall_reads_a_quiet_active_run_in_the_callers_stated_day() {
    use crate::harness::{boot_answering_dated, boot_on, make_bot, sid_of};
    use crate::session::testing::{journal_entry, with_sessions};
    let jojobot = with_sessions();
    make_bot(&jojobot, "gamma").await;
    let january = sid_of(&boot_on(&jojobot, "gamma", "2026-01-12").await).expect("a sid");
    let beat = journal_entry(&jojobot, &january, "reading the hand-off").await;
    let handle = format!("session:{}", beat["session"].as_str().expect("the run"));
    for (day, expected) in [("2026-01-13", "active"), ("2026-06-01", "abandoned")] {
        let caller = boot_answering_dated(&jojobot, "gamma", "new", Some(day), None).await;
        let answer = recall_json(
            &jojobot,
            RecallArgs {
                sid: sid_of(&caller),
                ..recall_args(&handle)
            },
        )
        .await;
        assert_eq!(
            answer["objects"][0]["fields"]["state"], expected,
            "from {day}: {answer}"
        );
    }
}
