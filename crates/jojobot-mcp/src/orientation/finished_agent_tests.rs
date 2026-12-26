//! A role's pointer and the run that finished behind it.

use super::*;
use crate::harness::*;
use jojobot_domain::testing::*;

use jojobot_domain::session::SessionId;
use serde_json::json;

/// The run a card holds, read off the sessions log.
fn read_run(
    jojobot: &Jojobot,
    run: &jojobot_domain::log::sessions::Run,
) -> jojobot_domain::log::sessions::Run {
    jojobot
        .run_of_card(&SessionId(run.id.0.clone()))
        .expect("the run")
}

/// Host a run by an agent, as a boot that named one would.
async fn host_run(jojobot: &Jojobot, run: &jojobot_domain::log::sessions::Run, agent: &str) {
    jojobot
        .session_log
        .agent(&run.run, agent.to_string(), jiff::Timestamp::now())
        .await
        .expect("the run is hosted by the agent");
}

async fn boot_args(jojobot: &Jojobot, args: serde_json::Value) -> serde_json::Value {
    json_of(
        &jojobot
            .call("start_here", args)
            .await
            .expect("boot answered"),
    )
}

async fn wrap(jojobot: &Jojobot, sid: String) -> serde_json::Value {
    json_of(
        &jojobot
            .call(
                "wrap_session",
                json!({"sid": sid,"story": "finished the dispatch"}),
            )
            .await
            .expect("wrap answered"),
    )
}

async fn stale_agent(jojobot: &Jojobot) {
    let role = EntityId("role:dev-dispatch".into());
    let record = jojobot.reads.recall(&role).expect("role record").remove(0);
    jojobot
        .writes
        .update_fact(
            &record.address(),
            build_fact_patch()
                .with_fields([("agent".into(), "old-agent".into())].into())
                .with_derived(["agent".into()].into()),
            &EntityId("bot:gamma".into()),
        )
        .await
        .expect("old boot's separate agent write");
}

#[tokio::test]
async fn p1_claim_writes_its_agent_with_its_holder() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(
        &jojobot,
        serde_json::json!({
            "bot":"gamma", "resume":"new", "claim":"dev-dispatch", "agent":"gamma-agent"
        }),
    )
    .await;
    assert_eq!(booted["session"]["claim"]["status"], "taken", "{booted}");
    let fields = jojobot
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .expect("role");
    assert_eq!(
        fields.get("agent").map(String::as_str),
        Some("gamma-agent"),
        "{fields:?}"
    );
    assert_eq!(
        fields.get("holder").map(String::as_str),
        booted["session"]["run"].as_str()
    );
    let caller = jojobot
        .caller(sid_of(&booted).as_deref())
        .expect("caller")
        .expect("run");
    let session = jojobot
        .run_of_card(&caller.card.expect("claim made a card"))
        .expect("card");
    assert_eq!(session.agent.as_deref(), Some("gamma-agent"));
}

#[tokio::test]
async fn p1_claim_without_agent_removes_the_previous_agent() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "claim":"dev-dispatch"}),
    )
    .await;
    stale_agent(&jojobot).await;
    let claimed = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "sid":sid_of(&booted), "claim":"dev-dispatch"}),
    )
    .await;
    assert_eq!(claimed["session"]["claim"]["status"], "taken", "{claimed}");
    let fields = jojobot
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .expect("role");
    assert!(
        !fields.contains_key("agent"),
        "stale agent survived: {fields:?}"
    );
}

#[tokio::test]
async fn p1_wrap_clears_the_holder_and_its_agent() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "claim":"dev-dispatch"}),
    )
    .await;
    stale_agent(&jojobot).await;
    let wrapped = wrap(&jojobot, sid_of(&booted).expect("key")).await;
    assert_eq!(wrapped["session"]["state"], "wrapped", "{wrapped}");
    let fields = jojobot
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .expect("role");
    assert!(!fields.contains_key("holder"), "{fields:?}");
    assert!(
        !fields.contains_key("agent"),
        "stale agent survived: {fields:?}"
    );
}

#[tokio::test]
async fn p1_finished_agent_cannot_boot_or_claim_again() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    finished_agent_journey(&jojobot).await;
}

#[tokio::test]
async fn p1_every_host_is_refused_after_a_picked_up_run_wraps() {
    let jojobot = handler().quiet_after(jiff::SignedDuration::ZERO);
    make_bot(&jojobot, "gamma").await;
    let alpha = boot_args(
        &jojobot,
        serde_json::json!({
            "bot":"gamma", "resume":"new", "agent":"alpha-agent"
        }),
    )
    .await;
    let alpha_key = sid_of(&alpha).expect("alpha key");
    let caller = jojobot.identified(Some(&alpha_key)).expect("alpha caller");
    let gate = jojobot.registry.gate(caller.bot.as_str());
    {
        let held = gate.lock().await;
        jojobot
            .session_for(&held, &caller, Some("a quiet run"), None)
            .await
            .expect("run record");
    }
    let restored = boot_args(
        &jojobot,
        serde_json::json!({
            "bot":"gamma", "resume":alpha["session"]["run"], "agent":"alpha-agent"
        }),
    )
    .await;
    assert_eq!(
        restored["session"]["run"], alpha["session"]["run"],
        "{restored}"
    );
    let beta = boot_args(
        &jojobot,
        serde_json::json!({
            "bot":"gamma", "resume":alpha["session"]["run"], "agent":"beta-agent"
        }),
    )
    .await;
    assert_eq!(beta["session"]["run"], alpha["session"]["run"], "{beta}");
    let wrapped = wrap(&jojobot, sid_of(&beta).expect("beta key")).await;
    assert_eq!(wrapped["session"]["state"], "wrapped", "{wrapped}");
    let restarted = Jojobot::new(
        crate::MemoryPorts {
            reads: jojobot.reads.clone(),
            writes: jojobot.writes.clone(),
            sessions: jojobot.session_log.clone(),
            counting: jojobot.counting.clone(),
        },
        jojobot.search.clone(),
        jojobot.mailboxes.clone(),
        jojobot.teachings.clone(),
        std::sync::Arc::new(crate::sid::SessionRegistry::new()),
    )
    .with_reads(jojobot.reads.clone())
    .with_writes(jojobot.writes.clone());
    crate::session::testing::rebuild_registry(&restarted);
    for agent in ["alpha-agent", "beta-agent"] {
        let refused = boot_args(
            &restarted,
            serde_json::json!({
                "bot":"gamma", "resume":"new", "agent":agent
            }),
        )
        .await;
        assert_eq!(refused["status"], "blocked", "{agent}: {refused}");
        let text = refused.to_string();
        assert!(
            text.contains("end the turn and do nothing")
                && text.contains("start a new agent for it")
                && !text.contains("@document:"),
            "{text}"
        );
    }
}

async fn finished_agent_journey(jojobot: &Jojobot) {
    let booted = boot_args(
        jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "agent":"gamma-agent"}),
    )
    .await;
    let wrapped = wrap(jojobot, sid_of(&booted).expect("key")).await;
    let jojobot = Jojobot::new(
        crate::MemoryPorts {
            reads: jojobot.reads.clone(),
            writes: jojobot.writes.clone(),
            sessions: jojobot.session_log.clone(),
            counting: jojobot.counting.clone(),
        },
        jojobot.search.clone(),
        jojobot.mailboxes.clone(),
        jojobot.teachings.clone(),
        std::sync::Arc::new(crate::sid::SessionRegistry::new()),
    )
    .with_reads(jojobot.reads.clone())
    .with_writes(jojobot.writes.clone());
    crate::session::testing::rebuild_registry(&jojobot);
    let refused = boot_args(&jojobot, serde_json::json!({"bot":"gamma", "resume":"new", "agent":"gamma-agent", "claim":"dev-dispatch"})).await;
    assert_eq!(refused["status"], "blocked", "{refused}");
    let text = refused.to_string();
    assert!(
        text.contains("end the turn and do nothing")
            && text.contains("start a new agent for it")
            && !text.contains("@document:"),
        "{refused}"
    );
    assert!(
        text.contains(wrapped["session"]["id"].as_str().expect("run")),
        "{refused}"
    );
    assert!(
        jojobot
            .reads
            .fields(&EntityId("role:dev-dispatch".into()))
            .is_err(),
        "refused boot claimed a role"
    );
}

#[tokio::test]
async fn p1_agent_is_recorded_before_a_roleless_boot_returns() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "agent":"gamma-agent"}),
    )
    .await;
    let runs = crate::session::probes::runs_of(&jojobot, "bot:gamma");
    let run = runs
        .iter()
        .find(|run| run.sid.as_deref() == booted["session"]["run"].as_str())
        .expect("agent boot already persisted its run");
    assert_eq!(run.agent.as_deref(), Some("gamma-agent"));
}

#[tokio::test]
async fn p1_agent_is_not_silently_dropped_beside_a_fetch() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(&jojobot, serde_json::json!({"bot":"gamma", "resume":"new"})).await;
    let refused = boot_args(&jojobot, serde_json::json!({"bot":"gamma", "sid":sid_of(&booted), "agent":"gamma-agent", "skill":"asking"})).await;
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert!(refused.to_string().contains("agent"), "{refused}");
}

/// A run that recorded its agent at boot keeps it on the role when it claims
/// again and names none, as after a resume or a compaction report.
#[tokio::test]
async fn p1_claim_without_agent_keeps_the_agent_the_run_booted_with() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(
        &jojobot,
        serde_json::json!({
            "bot":"gamma", "resume":"new", "claim":"dev-dispatch", "agent":"gamma-agent"
        }),
    )
    .await;
    let claimed = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "sid":sid_of(&booted), "claim":"dev-dispatch"}),
    )
    .await;
    assert_eq!(claimed["session"]["claim"]["status"], "taken", "{claimed}");
    let fields = jojobot
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .expect("role");
    assert_eq!(
        fields.get("agent").map(String::as_str),
        Some("gamma-agent"),
        "the re-claim blanked the run's own agent: {fields:?}"
    );
}

#[tokio::test]
async fn p1_claim_replaces_a_separate_legacy_agent_in_one_revision() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "claim":"dev-dispatch"}),
    )
    .await;
    separate_agent(&jojobot).await;
    let role = EntityId("role:dev-dispatch".into());
    let record = jojobot
        .reads
        .recall(&role)
        .expect("records")
        .into_iter()
        .find(|fact| fact.fields.contains_key("holder"))
        .expect("claim record")
        .address();
    let before = jojobot.reads.claim_history(&record).expect("history").len();
    let claimed = boot_args(&jojobot, serde_json::json!({"bot":"gamma", "sid":sid_of(&booted), "claim":"dev-dispatch", "agent":"gamma-agent"})).await;
    assert_eq!(claimed["session"]["claim"]["status"], "taken", "{claimed}");
    let fields = jojobot.reads.fields(&role).expect("role");
    assert_eq!(
        fields.get("agent").map(String::as_str),
        Some("gamma-agent"),
        "{fields:?}"
    );
    assert_eq!(
        jojobot.reads.claim_history(&record).expect("history").len(),
        before + 1
    );
}

#[tokio::test]
async fn p1_unwrapped_restore_and_wrap_code_correction_stay_available() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "agent":"gamma-agent"}),
    )
    .await;
    let key = sid_of(&booted).expect("key");
    let caller = jojobot.identified(Some(&key)).expect("caller");
    let gate = jojobot.registry.gate(caller.bot.as_str());
    let card = {
        let held = gate.lock().await;
        jojobot
            .session_for(&held, &caller, Some("paused"), None)
            .await
            .expect("materialized run")
    };
    crate::session::testing::close_seeded(
        &jojobot,
        &jojobot_domain::log::RunId(card.as_str().to_string()),
        SessionState::Abandoned,
        jiff::Timestamp::now(),
    )
    .await;
    let restored = boot_args(&jojobot, serde_json::json!({"bot":"gamma", "agent":"gamma-agent", "resume":booted["session"]["run"]})).await;
    assert_eq!(
        restored["session"]["run"], booted["session"]["run"],
        "{restored}"
    );
    let wrapped = wrap(&jojobot, sid_of(&restored).expect("restored key")).await;
    let correction = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "agent":"gamma-agent", "resume":wrapped["wrap_code"]}),
    )
    .await;
    assert!(sid_of(&correction).is_some(), "{correction}");
    assert_eq!(
        correction["session"]["run"], booted["session"]["run"],
        "{correction}"
    );
    let fetched = boot_args(
        &jojobot,
        serde_json::json!({"sid":sid_of(&correction), "skill":"evidence"}),
    )
    .await;
    assert!(
        fetched["skill"]["body"]
            .as_str()
            .is_some_and(|body| !body.is_empty()),
        "{fetched}"
    );
}

async fn separate_agent(jojobot: &Jojobot) {
    jojobot
        .writes
        .capture(
            build_new_fact(
                EntityId("role:dev-dispatch".into()),
                "the old boot recorded its agent",
                jiff::civil::date(2026, 7, 1),
            )
            .with_fields([("agent".into(), "old-agent".into())].into())
            .with_sets(["agent".into()].into()),
        )
        .await
        .expect("legacy agent capture")
        .written()
        .expect("capture lands");
}

#[tokio::test]
async fn p1_no_agent_claim_clears_a_separate_legacy_agent_fact() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "claim":"dev-dispatch"}),
    )
    .await;
    separate_agent(&jojobot).await;
    let claimed = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "sid":sid_of(&booted), "claim":"dev-dispatch"}),
    )
    .await;
    assert_eq!(claimed["session"]["claim"]["status"], "taken", "{claimed}");
    let fields = jojobot
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .expect("role");
    assert!(
        !fields.contains_key("agent"),
        "separate stale agent survived: {fields:?}"
    );
}

#[tokio::test]
async fn p1_wrap_clears_a_separate_legacy_agent_fact() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "claim":"dev-dispatch"}),
    )
    .await;
    separate_agent(&jojobot).await;
    let wrapped = wrap(&jojobot, sid_of(&booted).expect("key")).await;
    assert_eq!(wrapped["roles"][0]["released"], true, "{wrapped}");
    let fields = jojobot
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .expect("role");
    assert!(!fields.contains_key("holder"), "{fields:?}");
    assert!(
        !fields.contains_key("agent"),
        "separate stale agent survived: {fields:?}"
    );
}

/// **A role's first claim is jojobot's own record**, though it is written inside the
/// claimant's run: filing it under the claiming bot would make that bot its first
/// writer for good. The run has written before it claims, so the sessions State
/// names its bot.
#[tokio::test]
async fn p1_the_first_claim_of_a_role_is_not_filed_under_the_claimant() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(&jojobot, serde_json::json!({"bot":"gamma", "resume":"new"})).await;
    let sid = sid_of(&booted).expect("key");
    let noted = json_of(
        &jojobot
            .call(
                "capture",
                serde_json::json!({
                    "subject": "bot:gamma", "content": "a note", "sid": sid
                }),
            )
            .await
            .expect("capture answered"),
    );
    assert_eq!(noted["address"], "bot:gamma#f2", "{noted}");
    let claimed = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "sid":sid, "claim":"dev-dispatch"}),
    )
    .await;
    assert_eq!(claimed["session"]["claim"]["status"], "taken", "{claimed}");

    let asked = json_of(
        &jojobot
            .call(
                "recall",
                serde_json::json!({
                    "subject": "role:dev-dispatch", "history": "holder"
                }),
            )
            .await
            .expect("recall answered"),
    );
    let first = &asked["objects"][0]["history"]["writes"][0];
    assert!(first["run"].is_string(), "written inside the run: {asked}");
    assert!(
        first.get("writer").is_none_or(|writer| writer.is_null()),
        "the engine's record names no writer: {asked}"
    );

    // **Control**: a key the bot writes itself, in the same run, names the bot, so the
    // absence above is the first claim's and not a history that never names a writer.
    json_of(
        &jojobot
            .call(
                "capture",
                serde_json::json!({
                    "subject": "bot:gamma", "content": "a setting", "sid": sid,
                    "sets": {"shelf": "green"}
                }),
            )
            .await
            .expect("capture answered"),
    );
    let own = json_of(
        &jojobot
            .call(
                "recall",
                serde_json::json!({
                    "subject": "bot:gamma", "history": "shelf"
                }),
            )
            .await
            .expect("recall answered"),
    );
    assert_eq!(
        own["objects"][0]["history"]["writes"][0]["writer"], "bot:gamma",
        "{own}"
    );
}

#[test]
fn p1_domain_role_pointer_value_table() {
    jojobot_domain::session::role_write::testing::p1_role_pointer_value_table();
}

#[tokio::test]
async fn p1_shared_store_claim_pointer() {
    let world = served(&Default::default());
    let store = jojobot_adapters::testing::log_memory::LogMemory::of(&world);
    // Role keys are engine writes, under the same job as write_role_keys.
    Box::pin(jojobot_domain::log::claims::job::within(
        crate::memory::capture_job::engine_capture_job(&jojobot_domain::clock::Clock::Real),
        jojobot_domain::memory::testing::contract::p1_claim_replaces_or_clears_its_agent(&store),
    ))
    .await;
}

#[tokio::test]
async fn p1_shared_store_release_pointer() {
    let world = served(&Default::default());
    let store = jojobot_adapters::testing::log_memory::LogMemory::of(&world);
    // Role keys are engine writes, under the same job as write_role_keys.
    Box::pin(jojobot_domain::log::claims::job::within(
        crate::memory::capture_job::engine_capture_job(&jojobot_domain::clock::Clock::Real),
        jojobot_domain::memory::testing::contract::p1_release_clears_its_agent(&store),
    ))
    .await;
}

#[tokio::test]
async fn p1_wrapped_sid_tells_the_caller_to_end_its_turn() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(&jojobot, serde_json::json!({"bot":"gamma", "resume":"new"})).await;
    let sid = sid_of(&booted).expect("key");
    wrap(&jojobot, sid.clone()).await;
    let refused = jojobot.caller(Some(&sid)).expect_err("wrapped key");
    let text = json_of(&refused).to_string();
    assert!(
        text.contains("end the turn and do nothing")
            && text.contains("start a new agent for it")
            && !text.contains("@document:"),
        "{text}"
    );
}

#[tokio::test]
async fn p1_wrapped_sid_cannot_boot_a_new_run() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(&jojobot, serde_json::json!({"bot":"gamma", "resume":"new"})).await;
    let sid = sid_of(&booted).expect("key");
    wrap(&jojobot, sid.clone()).await;
    let refused = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "sid":sid, "resume":"new", "claim":"dev-dispatch"}),
    )
    .await;
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert!(
        refused.to_string().contains("end the turn and do nothing"),
        "{refused}"
    );
}

/// **The finished refusal comes before every other answer of the door**: each
/// call below would be answered or refused another way, and gets the same
/// words as the plain boot.
#[tokio::test]
async fn p1_finished_agent_is_told_so_before_any_other_refusal() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let booted = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "agent":"gamma-agent"}),
    )
    .await;
    let wrapped = wrap(&jojobot, sid_of(&booted).expect("key")).await;
    let plain = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "agent":"gamma-agent"}),
    )
    .await;
    assert_eq!(plain["status"], "blocked", "{plain}");
    assert!(
        plain
            .to_string()
            .contains(wrapped["session"]["id"].as_str().expect("run")),
        "{plain}"
    );
    for args in [
        serde_json::json!({"bot":"epsilon", "agent":"gamma-agent"}),
        serde_json::json!({"bot":"epsilon", "compacted":true, "agent":"gamma-agent"}),
        serde_json::json!({"bot":"gamma", "ask_for_code":true, "agent":"gamma-agent"}),
        serde_json::json!({
            "bot":"gamma", "challenge":"challenge:alpha", "code":"00000000",
            "agent":"gamma-agent"
        }),
        serde_json::json!({"skill":"evidence", "brief":true, "agent":"gamma-agent"}),
        serde_json::json!({"section":"opening", "brief":true, "agent":"gamma-agent"}),
        serde_json::json!({"bot":"gamma", "timezone":"Mars/Base", "agent":"gamma-agent"}),
    ] {
        let refused = boot_args(&jojobot, args.clone()).await;
        assert_eq!(refused["status"], "blocked", "{args}: {refused}");
        assert_eq!(
            refused["how_to_proceed"], plain["how_to_proceed"],
            "{args}: {refused}"
        );
    }
}

/// **The agent gate accepts the agent of the arriving key's run when that run is not
/// live, and the run it starts records only the agent the call sends.**
#[tokio::test]
async fn p1_a_reopened_runs_key_passes_the_agent_gate_and_the_new_run_records_no_agent() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    jojobot
        .writes
        .capture(
            build_new_fact(
                EntityId("bot:gamma".into()),
                "Boot with an agent",
                jiff::civil::date(2026, 8, 1),
            )
            .with_fields([("requires_agent".into(), "true".into())].into())
            .with_sets(["requires_agent".into()].into()),
        )
        .await
        .expect("the manager marks the bot");
    let booted = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "agent":"gamma-agent"}),
    )
    .await;
    let wrapped = wrap(&jojobot, sid_of(&booted).expect("key")).await;
    let reopened = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":wrapped["wrap_code"]}),
    )
    .await;
    let key = sid_of(&reopened).expect("the reopened key");

    let claimed = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "sid":key, "claim":"dev-dispatch"}),
    )
    .await;
    assert_eq!(claimed["session"]["claim"]["status"], "taken", "{claimed}");
    let run = claimed["session"]["run"].as_str().expect("a new run");
    assert_ne!(claimed["session"]["run"], booted["session"]["run"]);
    assert!(
        crate::session::testing::run_named(&jojobot, run)
            .agent
            .is_none(),
        "{claimed}"
    );

    let bare = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "claim":"dev-dispatch"}),
    )
    .await;
    assert_eq!(bare["session"]["claim"]["status"], "refused", "{bare}");
}

async fn wrapped_after_pickup() -> (Jojobot, String, String) {
    let jojobot = handler().quiet_after(jiff::SignedDuration::ZERO);
    make_bot(&jojobot, "gamma").await;
    let first = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "claim":"dev-dispatch"}),
    )
    .await;
    let first_key = sid_of(&first).expect("first host key");
    let run = first["session"]["run"]
        .as_str()
        .expect("public run")
        .to_string();
    let picked_up = boot_args(&jojobot, serde_json::json!({"bot":"gamma", "resume":run})).await;
    assert_eq!(picked_up["session"]["run"], run, "{picked_up}");
    let wrapped = wrap(&jojobot, sid_of(&picked_up).expect("new host key")).await;
    assert_eq!(wrapped["session"]["state"], "wrapped", "{wrapped}");
    (jojobot, first_key, run)
}

#[tokio::test]
async fn p1_previous_host_sid_gets_finished_words_after_wrap() {
    let (jojobot, key, run) = wrapped_after_pickup().await;
    let refused = jojobot
        .caller(Some(&key))
        .expect_err("earlier key is retired");
    let text = json_of(&refused).to_string();
    assert!(
        text.contains("end the turn and do nothing")
            && text.contains("start a new agent for it")
            && !text.contains("@document:")
            && text.contains(&run),
        "{text}"
    );
}

#[tokio::test]
async fn p1_previous_host_sid_cannot_boot_after_wrap() {
    let (jojobot, key, _) = wrapped_after_pickup().await;
    let refused = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "sid":key, "resume":"new", "claim":"dev-dispatch"}),
    )
    .await;
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert!(
        refused.to_string().contains("end the turn and do nothing"),
        "{refused}"
    );
}

/// **An agent that hosts a live run is not finished because an old run it hosted is.**
/// The agent hosted a run that wrapped, and now hosts a live run of another bot. A boot
/// that names the agent after a compaction, with no key, resumes the live run: refusing
/// it as finished orders a working session to stop.
#[tokio::test]
async fn a_compacted_boot_by_an_agent_with_a_live_run_is_not_told_it_is_finished() {
    let jojobot = handler();
    live_agent_journey(&jojobot).await;
    another_bots_live_run_is_left_alone(&jojobot).await;
}

async fn live_agent_journey(jojobot: &Jojobot) {
    make_bot(jojobot, "gamma").await;
    make_bot(jojobot, "delta").await;
    let old = boot_args(
        jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "agent":"shared-agent"}),
    )
    .await;

    let live = boot_args(
        jojobot,
        serde_json::json!({"bot":"delta", "resume":"new", "claim":"dev-dispatch"}),
    )
    .await;
    assert_eq!(live["status"], serde_json::Value::Null, "{live}");
    let run = crate::session::probes::runs_of(jojobot, "bot:delta").remove(0);
    host_run(jojobot, &run, "shared-agent").await;
    // The agent hosts the live run before the first run wraps: a wrapped run's agent cannot take
    // another run afterwards.
    wrap(jojobot, sid_of(&old).expect("key")).await;
    let wrapped = crate::session::probes::runs_of(jojobot, "bot:gamma").remove(0);
    let before = read_run(jojobot, &run);

    // **A call that carries the live run's own key keeps the refusal**: the exception is for
    // the report that has no key to say whose it is. The refused call changes nothing.
    let keyed = boot_args(
        jojobot,
        serde_json::json!({
            "bot":"delta", "compacted":true, "agent":"shared-agent",
            "sid": sid_of(&live).expect("the live run's key"),
        }),
    )
    .await;
    assert_eq!(keyed["status"], "blocked", "{keyed}");
    assert!(
        keyed.to_string().contains("end the turn and do nothing"),
        "{keyed}"
    );
    assert_eq!(
        read_run(jojobot, &run),
        before,
        "a refused call changed the live run"
    );

    let answer = boot_args(
        jojobot,
        serde_json::json!({"bot":"delta", "compacted":true, "agent":"shared-agent"}),
    )
    .await;
    let text = answer.to_string();
    assert!(
        !text.contains("end the turn and do nothing"),
        "an active run was told it is finished: {answer}"
    );
    assert_ne!(answer["status"], "blocked", "{answer}");
    let after = read_run(jojobot, &run);
    assert_eq!(
        answer["session"]["run"], live["session"]["run"],
        "the report answered for another run: {answer}"
    );
    assert_eq!(
        after.entries.len(),
        before.entries.len() + 1,
        "the compaction mark was not appended to the live run: {after:?}"
    );
    assert_eq!(
        read_run(jojobot, &wrapped),
        wrapped,
        "the wrapped run was touched"
    );
}

/// **An agent's live run is only a reason to go on for the bot that run belongs to.** The
/// agent hosted a run that wrapped and now hosts a live run of one bot. A compacted boot
/// that names ANOTHER bot, which has a live run hosted by someone else, is still refused as
/// finished, and the run of the bot it names is left as it was.
async fn another_bots_live_run_is_left_alone(jojobot: &Jojobot) {
    for slug in ["omicron", "kappa", "upsilon"] {
        make_bot(jojobot, slug).await;
    }
    let old = boot_args(
        jojobot,
        serde_json::json!({"bot":"omicron", "resume":"new", "agent":"agent-a"}),
    )
    .await;

    boot_args(
        jojobot,
        serde_json::json!({"bot":"kappa", "resume":"new", "claim":"dev-dispatch-two"}),
    )
    .await;
    let hosted = crate::session::probes::runs_of(jojobot, "bot:kappa").remove(0);
    host_run(jojobot, &hosted, "agent-a").await;
    // The bot with two live runs is set up before the first agent's run wraps: a wrapped run's
    // agent cannot take another run afterwards.
    make_bot(jojobot, "chi").await;
    boot_args(
        jojobot,
        serde_json::json!({"bot":"chi", "resume":"new", "claim":"dev-dispatch-three"}),
    )
    .await;
    boot_args(
        jojobot,
        serde_json::json!({"bot":"chi", "resume":"new", "agent":"agent-d"}),
    )
    .await;
    let runs = crate::session::probes::runs_of(jojobot, "bot:chi");
    assert_eq!(runs.len(), 2, "two live runs of one bot: {runs:?}");
    host_run(jojobot, &runs[0], "agent-a").await;
    wrap(jojobot, sid_of(&old).expect("key")).await;

    boot_args(
        jojobot,
        serde_json::json!({"bot":"upsilon", "resume":"new", "agent":"agent-b"}),
    )
    .await;
    let named = crate::session::probes::runs_of(jojobot, "bot:upsilon").remove(0);
    let before = read_run(jojobot, &named);

    let answer = boot_args(
        jojobot,
        serde_json::json!({"bot":"upsilon", "compacted":true, "agent":"agent-a"}),
    )
    .await;
    assert_eq!(answer["status"], "blocked", "{answer}");
    assert!(
        answer.to_string().contains("end the turn and do nothing"),
        "{answer}"
    );
    assert_eq!(
        read_run(jojobot, &named),
        before,
        "a compaction was reported on a run the call did not name its agent for"
    );

    // **The run the report would select has to be the agent's.** A bot with two live runs, one
    // of them hosted by the agent, has no one run a report with no key is about.
    let answer = boot_args(
        jojobot,
        serde_json::json!({"bot":"chi", "compacted":true, "agent":"agent-a"}),
    )
    .await;
    assert!(
        answer.to_string().contains("end the turn and do nothing"),
        "a report with no key was let through for a bot with two live runs: {answer}"
    );
}

#[tokio::test]
async fn a_bot_requiring_an_agent_refuses_a_plain_boot_before_creating_a_run() {
    use jojobot_domain::log::{LogStore, Position};
    let harness =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let log = harness.log().clone();
    let served = Served::of(harness);
    let jojobot = handler_on(&served);
    seed_bot_in(&served, "gamma").await;
    jojobot
        .writes
        .capture(
            build_new_fact(
                EntityId("bot:gamma".into()),
                "Boot with an agent",
                jiff::civil::date(2026, 8, 1),
            )
            .with_fields([("requires_agent".into(), "true".into())].into())
            .with_sets(["requires_agent".into()].into()),
        )
        .await
        .expect("the manager marks the bot");
    let bot = EntityId("bot:gamma".into());
    let before = jojobot.registry.held_runs_of(&bot).len();
    let batches_before = log
        .read_from(Position(0), 100_000)
        .await
        .expect("the log reads")
        .len();
    assert!(batches_before > 0);
    assert!(
        jojobot
            .mailboxes
            .list_mailboxes()
            .await
            .unwrap()
            .iter()
            .all(|mailbox| mailbox.owner != bot)
    );
    let field_reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let failed_reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (asked, failed) = (field_reads.clone(), failed_reads.clone());
    let blind = jojobot
        .clone()
        .with_reads(
            jojobot
                .reads
                .clone()
                .with_subject_fault(move |read, subject| {
                    if read == "fields" && subject == "bot:gamma" {
                        let at = asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        // The carried-role lookup answers; only the following admission read fails.
                        if at == 1 {
                            failed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            eprintln!(
                                "one-shot admission fault: {read} of {subject}, read {}",
                                at + 1
                            );
                            return Err(jojobot_domain::memory::MemoryError::Store(
                                "alpha outage".into(),
                            ));
                        }
                    }
                    Ok(())
                }),
        );
    let unavailable = boot_args(&blind, serde_json::json!({"bot":"gamma", "resume":"new"})).await;
    assert_eq!(failed_reads.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(field_reads.load(std::sync::atomic::Ordering::SeqCst) >= 2);
    assert_eq!(
        unavailable["session"]["claim"]["status"], "unavailable",
        "{unavailable}"
    );
    assert_eq!(unavailable["session"]["available"], false, "{unavailable}");
    assert!(unavailable["session"]["sid"].is_null(), "{unavailable}");
    assert_eq!(jojobot.registry.held_runs_of(&bot).len(), before);
    assert_eq!(
        log.read_from(Position(0), 100_000).await.unwrap().len(),
        batches_before
    );
    assert!(crate::session::probes::runs_of(&jojobot, bot.as_str()).is_empty());
    assert!(
        jojobot
            .mailboxes
            .list_mailboxes()
            .await
            .unwrap()
            .iter()
            .all(|mailbox| mailbox.owner != bot)
    );
    let plain = boot_args(&jojobot, serde_json::json!({"bot":"gamma", "resume":"new"})).await;
    assert_eq!(plain["session"]["claim"]["status"], "refused", "{plain}");
    assert_eq!(plain["session"]["claim"]["wrote"], false, "{plain}");
    assert_eq!(
        plain["session"]["claim"]["refusal_code"], "HandleDeclined",
        "{plain}"
    );
    assert!(plain["session"]["sid"].is_null(), "{plain}");
    assert_eq!(jojobot.registry.held_runs_of(&bot).len(), before);
    assert!(
        jojobot
            .mailboxes
            .list_mailboxes()
            .await
            .unwrap()
            .iter()
            .all(|mailbox| mailbox.owner != bot),
        "a refused boot must not repair the missing mailbox"
    );
    assert_eq!(
        log.read_from(Position(0), 100_000).await.unwrap().len(),
        batches_before,
        "a refused boot appends no write"
    );
    assert!(crate::session::probes::runs_of(&jojobot, bot.as_str()).is_empty());
    let claim = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "claim":"gamma"}),
    )
    .await;
    assert_eq!(
        plain["session"]["claim"]["how_to_proceed"],
        claim["session"]["claim"]["how_to_proceed"]
    );
    let advice = plain["session"]["claim"]["how_to_proceed"]
        .as_str()
        .unwrap();
    let generic = advice
        .find("<runtime-agent-id>")
        .expect("the served refusal gives a runtime-independent agent argument");
    let example = advice
        .find("$PASEO_AGENT_ID")
        .expect("the runtime-specific variable remains an example");
    assert!(generic < example, "the generic route comes first: {advice}");
    assert!(advice.contains("start_here"), "{advice}");
    let named = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":"new", "agent":"gamma-agent"}),
    )
    .await;
    assert!(
        jojobot
            .mailboxes
            .list_mailboxes()
            .await
            .unwrap()
            .iter()
            .any(|mailbox| mailbox.owner == bot),
        "an accepted boot still repairs its mailbox"
    );
    let sid = sid_of(&named);
    let resumed = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "sid":sid, "claim":"gamma"}),
    )
    .await;
    assert_eq!(resumed["session"]["claim"]["status"], "taken", "{resumed}");
    let resumed = boot_args(
        &jojobot,
        serde_json::json!({"bot":"gamma", "resume":named["session"]["run"], "claim":"gamma"}),
    )
    .await;
    assert_eq!(resumed["session"]["claim"]["status"], "taken", "{resumed}");
    assert!(
        log.read_from(Position(0), 100_000).await.unwrap().len() > batches_before,
        "a taken role exercises the write counter"
    );
}
