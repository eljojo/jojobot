//! **A manager asks for a bot, and only the app bound to the request reports on
//! it.** A manager writes one record naming the bot, what should run and the app
//! that watches it; a bot that is not above the target is refused, and the
//! refusal names who may. The bound app finds its request by listing the
//! requests bound to it, writes what it observed, and no bot writes that.

use jojobot_domain::app::operations::OperationSpec;
use jojobot_domain::memory::testing::contract;
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::testing::*;
use serde_json::json;

use super::dsl::{Session, Story};

const APP: &str = "beta";
const OTHER_APP: &str = "gamma";

fn status_keys() -> Vec<String> {
    [
        "observed_state",
        "observed_generation",
        "runtime_ref",
        "last_result",
    ]
    .map(String::from)
    .to_vec()
}

fn spec(target: &str, machine: &str) -> serde_json::Value {
    json!({
        "target_bot": target, "desired": "running", "machine": machine,
        "model": "model-a", "bound_app": APP,
    })
}

fn creating(spec: serde_json::Value) -> serde_json::Value {
    json!({"kind": "bot-request", "handle": "alpha", "name": "Homer runs",
           "source": "user-named", "sets": spec})
}

fn bound_to_the_app() -> serde_json::Value {
    json!({"kind": "bot-request", "fields": [{"key": "bound_app", "value": APP}]})
}

/// The bot a request names, reporting to the manager, and the machine it runs on.
async fn a_bot_and_a_machine(marge: &Session) {
    marge
        .call(
            "add_entity",
            json!({"kind": "bot", "handle": "homer", "name": "Homer",
                   "source": "user-named", "sets": {"reports_to": "bot:marge"}}),
        )
        .await;
    marge.add("machine:theta", "Theta").await;
}

/// **A boot refused for its runtime opens no box.** Homer is written with no
/// box. The accepted boot that follows says it opened one, so the refused boot
/// before it opened none.
#[tokio::test]
async fn a_boot_refused_for_its_runtime_opens_no_box() {
    let post = serde_json::from_value(json!({
        "operation": "capture", "kinds": ["bot-request"], "keys": ["runtime_ref"]
    }))
    .expect("the bound app's grant");
    let (story, token) = Story::begin_serving_an_app("bot:marge", APP, vec![post]).await;
    let marge = story.session().await;
    story
        .writes()
        .add_entity(NewEntity::new(
            EntityId("bot:homer".into()),
            "Homer",
            "user-named",
        ))
        .await
        .expect("the store takes the bot")
        .written()
        .expect("an empty roster blocks nothing");
    // Only the assistant may place a bot that no write placed yet, so the
    // line goes through the store as the bot did.
    let placed = contract::state(
        build_new_fact(
            EntityId("bot:homer".into()),
            "Homer reports to Marge",
            "2026-10-09".parse().expect("a day"),
        )
        .with_fields([("reports_to".to_string(), "bot:marge".to_string())].into()),
    );
    story
        .writes()
        .capture(placed)
        .await
        .expect("the store takes the line")
        .written()
        .expect("the manager exists");
    marge.add("machine:theta", "Theta").await;
    marge
        .call("add_entity", creating(spec("bot:homer", "machine:theta")))
        .await;
    let (status, observed) = story
        .app_calls(
            &token,
            "capture",
            json!({
                "subject": "bot-request:alpha", "content": "The runtime started.",
                "sets": {"runtime_ref": "rt-1"}
            }),
        )
        .await;
    assert_eq!(status, 200, "{observed}");

    let (refused, run) = story
        .call_either(
            "start_here",
            json!({"bot": "homer", "resume": "new", "agent": "rt-2", "brief": true}),
        )
        .await;
    assert!(run.is_none(), "{}", refused.json());
    assert_eq!(
        refused.json()["session"]["request"],
        "bot-request:alpha",
        "{}",
        refused.json()
    );

    let (booted, _) = story
        .call(
            "start_here",
            json!({"bot": "homer", "resume": "new", "agent": "rt-1", "brief": true}),
        )
        .await;
    let booted = booted.json();
    assert_eq!(
        booted["identity"]["owned_mailbox"]["healed"], true,
        "{booted}"
    );
}

#[tokio::test]
async fn an_app_binds_a_runtime_to_a_run_and_the_bot_reads_it() {
    let post = serde_json::from_value(json!({
        "operation": "capture", "kinds": ["bot-request"], "keys": ["runtime_ref"]
    }))
    .expect("the bound app's grant");
    let (story, token) = Story::begin_serving_an_app("bot:marge", APP, vec![post]).await;
    let marge = story.session().await;
    a_bot_and_a_machine(&marge).await;
    marge
        .call("add_entity", creating(spec("bot:homer", "machine:theta")))
        .await;
    let (status, observed) = story
        .app_calls(
            &token,
            "capture",
            json!({
                "subject": "bot-request:alpha", "content": "The runtime started.",
                "sets": {"runtime_ref": "rt-1"}
            }),
        )
        .await;
    assert_eq!(status, 200, "{observed}");
    let runs = || {
        story
            .session_log()
            .read(|view| {
                let owner = view.claims.resolve("bot:homer").expect("the bot exists");
                jojobot_domain::log::sessions::sessions_of(view.sessions, owner)
            })
            .expect("the sessions State answers")
            .expect("the bot's runs are readable")
    };
    assert!(runs().is_empty());
    for agent in [json!("rt-2"), serde_json::Value::Null] {
        let (refused, run) = story
            .call_either(
                "start_here",
                json!({
                    "bot": "homer", "resume": "new", "agent": agent, "brief": true
                }),
            )
            .await;
        assert!(
            run.is_none(),
            "a mismatched boot started a run: {}",
            refused.json()
        );
        assert_eq!(refused.json()["session"]["available"], false);
        assert!(refused.json().to_string().contains("bot-request:alpha"));
        assert!(runs().is_empty(), "a refused boot persisted a run");
    }
    let (booted, homer) = story
        .call(
            "start_here",
            json!({
                "bot": "homer", "resume": "new", "agent": "rt-1", "claim": "carpool", "brief": true
            }),
        )
        .await;
    let homer = homer.expect("the bound runtime boots");
    assert_eq!(runs().len(), 1);
    assert_eq!(runs()[0].agent.as_deref(), Some("rt-1"));
    assert_eq!(
        booted.json()["session"]["bound_request"],
        "bot-request:alpha"
    );
    let role = homer
        .call("recall", json!({"subject": "role:carpool"}))
        .await
        .json();
    assert_eq!(role["objects"][0]["fields"]["agent"], "rt-1");
    let resumed = homer
        .call("start_here", json!({"bot": "homer", "claim": "carpool"}))
        .await
        .json();
    assert_eq!(resumed["session"]["bound_request"], "bot-request:alpha");
    marge.names_lisa_the_operator().await;
    let (challenge, code) = super::chain_of_trust::ask_and_read(&story, "homer").await;
    let (coded, coded_run) = story
        .call(
            "start_here",
            json!({
                "bot": "homer", "resume": "new", "agent": "rt-2", "brief": true,
                "challenge": challenge, "code": code
            }),
        )
        .await;
    assert!(
        coded_run.is_some(),
        "the operator's code boots: {}",
        coded.json()
    );
    assert!(coded.json()["session"].get("bound_request").is_none());
    for (desired, runtime) in [("stopped", "rt-1"), ("running", "")] {
        marge
            .call(
                "capture",
                json!({
                    "subject": "bot-request:alpha", "content": "Set the desired state.",
                    "sets": {"desired": desired}
                }),
            )
            .await;
        let (status, response) = story
            .app_calls(
                &token,
                "capture",
                json!({
                    "subject": "bot-request:alpha", "content": "Report the runtime.",
                    "sets": {"runtime_ref": runtime}
                }),
            )
            .await;
        assert_eq!(status, 200, "{response}");
        let (plain, run) = story
            .call(
                "start_here",
                json!({
                    "bot": "homer", "resume": "new", "brief": true
                }),
            )
            .await;
        assert!(run.is_some(), "an unbound boot succeeds: {}", plain.json());
        assert!(plain.json()["session"].get("bound_request").is_none());
    }
}

#[tokio::test]
async fn a_manager_asks_for_a_bot_and_only_its_app_reports_on_it() {
    let (story, token) = Story::begin_serving_an_app(
        "bot:marge",
        APP,
        vec![
            OperationSpec {
                operation: "recall".into(),
                kinds: vec![],
                keys: vec![],
                recipients: vec![],
            },
            OperationSpec {
                operation: "capture".into(),
                kinds: vec!["bot-request".into()],
                keys: status_keys(),
                recipients: vec![],
            },
        ],
    )
    .await;
    let marge = story.session().await;
    marge
        .call(
            "add_entity",
            json!({"kind": "bot", "handle": "homer", "name": "Homer",
                   "source": "user-named", "sets": {"reports_to": "bot:marge"}}),
        )
        .await;
    marge.add("bot:bart", "Bart").await;
    marge.add("machine:theta", "Theta").await;
    let homer = story.as_bot("bot:homer").await;
    let bart = story.as_bot("bot:bart").await;

    // ── 1. a bot that is not above the target is refused, and told who may ──
    bart.refused("add_entity", creating(spec("bot:homer", "machine:theta")))
        .await
        .says("\"wrote\":false")
        .says("bot:marge");

    // ── 2. an unknown bot or machine in the spec is refused at the write ────
    marge
        .refused("add_entity", creating(spec("bot:omega", "machine:theta")))
        .await
        .says("\"wrote\":false");
    marge
        .refused("add_entity", creating(spec("bot:homer", "machine:omega")))
        .await
        .says("\"wrote\":false");

    // ── 2b. a target with no manager on the chart has no writer, whoever asks ─
    marge
        .refused("add_entity", creating(spec("bot:marge", "machine:theta")))
        .await
        .says("\"wrote\":false")
        .says("KeyNotYours");

    // ── 3. the manager above the target asks for the bot ───────────────────
    marge
        .call("add_entity", creating(spec("bot:homer", "machine:theta")))
        .await;

    // ── 4. the bound app lists the requests bound to it and finds it ───────
    let (status, listed) = story.app_calls(&token, "recall", bound_to_the_app()).await;
    assert_eq!(status, 200, "{listed}");
    let found = &listed["objects"][0];
    assert_eq!(found["handle"], "bot-request:alpha", "{listed}");
    assert_eq!(found["fields"]["desired"], "running", "{listed}");
    assert_eq!(found["fields"]["generation"], "1", "{listed}");

    // ── 5. a spec edit is the manager's alone, and it raises the generation ─
    bart.refused(
        "capture",
        json!({"subject": "bot-request:alpha", "content": "stop it",
               "sets": {"desired": "stopped"}}),
    )
    .await
    .says("\"wrote\":false")
    .says("bot:marge");
    homer
        .refused(
            "capture",
            json!({"subject": "bot-request:alpha", "content": "stop me",
                   "sets": {"desired": "stopped"}}),
        )
        .await
        .says("\"wrote\":false");
    marge
        .call(
            "capture",
            json!({"subject": "bot-request:alpha", "content": "Stop the bot.",
                   "sets": {"desired": "stopped"}}),
        )
        .await;
    let (_, edited) = story.app_calls(&token, "recall", bound_to_the_app()).await;
    assert_eq!(
        edited["objects"][0]["fields"]["desired"], "stopped",
        "{edited}"
    );
    assert_eq!(
        edited["objects"][0]["fields"]["generation"], "2",
        "{edited}"
    );

    // ── 6. no bot sends the generation, and the target never moves ─────────
    marge
        .refused(
            "capture",
            json!({"subject": "bot-request:alpha", "content": "Skip ahead.",
                   "sets": {"generation": "9"}}),
        )
        .await
        .says("\"wrote\":false");
    marge
        .refused(
            "capture",
            json!({"subject": "bot-request:alpha", "content": "Another bot.",
                   "sets": {"target_bot": "bot:bart"}}),
        )
        .await
        .says("\"wrote\":false");

    // ── 7. only the bound app writes status; no bot does, whoever it is ─────
    let status_of = json!({"subject": "bot-request:alpha", "content": "Seen.",
                           "sets": {"observed_state": "stopped", "observed_generation": "2"}});
    marge
        .refused("capture", status_of.clone())
        .await
        .says("\"wrote\":false");
    homer
        .refused("capture", status_of.clone())
        .await
        .says("\"wrote\":false");
    let (written, body) = story.app_calls(&token, "capture", status_of).await;
    assert_eq!(written, 200, "{body}");
    let (_, seen) = story.app_calls(&token, "recall", bound_to_the_app()).await;
    assert_eq!(
        seen["objects"][0]["fields"]["observed_generation"], "2",
        "{seen}"
    );
    assert_eq!(seen["objects"][0]["fields"]["generation"], "2", "{seen}");

    // ── 8. the app writes no spec, and anyone adds a note ──────────────────
    let (refused, body) = story
        .app_calls(
            &token,
            "capture",
            json!({"subject": "bot-request:alpha", "content": "Run it.",
                   "sets": {"desired": "running"}}),
        )
        .await;
    assert_ne!(refused, 200, "{body}");
    // The refused write left the request as it was: the spec the manager set,
    // the generation it raised, read back.
    let (_, unchanged) = story.app_calls(&token, "recall", bound_to_the_app()).await;
    assert_eq!(
        unchanged["objects"][0]["fields"]["desired"], "stopped",
        "{unchanged}"
    );
    assert_eq!(
        unchanged["objects"][0]["fields"]["generation"], "2",
        "{unchanged}"
    );
    bart.call(
        "capture",
        json!({"subject": "bot-request:alpha", "content": "A note from a bystander."}),
    )
    .await;
}

/// **Only the app a request names writes its status, whichever other app holds
/// the same grant.** Two apps hold the same grant on the same kind and keys. The
/// request names the first; a second request names the second app; a third names
/// an app that is not served; a fourth names none. The named app writes each of
/// the first two. The other app, the app on the unserved name and both apps on
/// the bare request are refused for the bound app, and each refused write leaves
/// the request as it was.
#[tokio::test]
async fn only_the_app_a_request_names_writes_its_status() {
    let grant = || {
        vec![
            OperationSpec {
                operation: "recall".into(),
                kinds: vec![],
                keys: vec![],
                recipients: vec![],
            },
            OperationSpec {
                operation: "capture".into(),
                kinds: vec!["bot-request".into()],
                keys: status_keys(),
                recipients: vec![],
            },
        ]
    };
    let (story, tokens) =
        Story::begin_serving_apps("bot:marge", vec![(APP, grant()), (OTHER_APP, grant())]).await;
    let (first, second) = (&tokens[0], &tokens[1]);
    let marge = story.session().await;
    a_bot_and_a_machine(&marge).await;
    marge
        .call("add_entity", creating(spec("bot:homer", "machine:theta")))
        .await;
    let mut unserved = spec("bot:homer", "machine:theta");
    unserved["bound_app"] = json!("omega");
    marge
        .call(
            "add_entity",
            json!({"kind": "bot-request", "handle": "gamma", "name": "Homer elsewhere",
                   "source": "user-named", "sets": unserved}),
        )
        .await;
    marge
        .call(
            "add_entity",
            json!({"kind": "bot-request", "handle": "beta", "name": "Homer unbound",
                   "source": "user-named"}),
        )
        .await;
    let mut names_second = spec("bot:homer", "machine:theta");
    names_second["bound_app"] = json!(OTHER_APP);
    marge
        .call(
            "add_entity",
            json!({"kind": "bot-request", "handle": "epsilon", "name": "Homer on the second app",
                   "source": "user-named", "sets": names_second}),
        )
        .await;
    let reports = |handle: &str, state: &str| json!({"subject": handle, "content": "Seen.", "sets": {"observed_state": state}});
    let seen = |handle: &str| reports(handle, "running");
    // A refused write says a different state from the one held, so a read-back
    // after it can tell the write was kept out.
    let stopped = |handle: &str| reports(handle, "stopped");

    // ── the app the request names writes it ─────────────────────────────────
    let (written, body) = story
        .app_calls(first, "capture", seen("bot-request:alpha"))
        .await;
    assert_eq!(written, 200, "{body}");
    assert_eq!(
        observed(&story, first, "bot-request:alpha").await,
        "running"
    );

    // ── the second app writes the request that names it, with the same grant ──
    let (written, body) = story
        .app_calls(second, "capture", seen("bot-request:epsilon"))
        .await;
    assert_eq!(written, 200, "{body}");
    assert_eq!(
        observed(&story, second, "bot-request:epsilon").await,
        "running"
    );

    // ── another app with the same grant does not, on a request that names the
    //    other, one that names an app nobody serves, or one that names none ────
    for (token, handle) in [
        (second, "bot-request:alpha"),
        (first, "bot-request:gamma"),
        (second, "bot-request:gamma"),
        (first, "bot-request:beta"),
        (second, "bot-request:beta"),
        (first, "bot-request:epsilon"),
    ] {
        let (status, body) = story.app_calls(token, "capture", stopped(handle)).await;
        assert_ne!(status, 200, "{handle}: {body}");
        // The cause, not any failure: a bad token is refused too.
        assert!(
            body.to_string().contains("bound_app"),
            "{handle} is refused for another cause: {body}"
        );
    }
    for (handle, held) in [
        ("bot-request:alpha", json!("running")),
        ("bot-request:gamma", serde_json::Value::Null),
        ("bot-request:beta", serde_json::Value::Null),
        ("bot-request:epsilon", json!("running")),
    ] {
        assert_eq!(
            observed(&story, first, handle).await,
            held,
            "{handle} is as it was"
        );
    }
}

/// The status a request holds, as an app reads it with the token it holds.
async fn observed(story: &Story, token: &str, handle: &str) -> serde_json::Value {
    let (status, read) = story
        .app_calls(token, "recall", json!({"subject": handle}))
        .await;
    assert_eq!(status, 200, "{read}");
    read["objects"][0]["fields"]["observed_state"].clone()
}

/// Clearing an older spec claim leaves the app reconciled with the held spec.
#[tokio::test]
async fn clearing_an_older_desired_claim_keeps_the_generation() {
    let (story, token) = Story::begin_serving_an_app(
        "bot:marge",
        APP,
        vec![
            OperationSpec {
                operation: "recall".into(),
                kinds: vec![],
                keys: vec![],
                recipients: vec![],
            },
            OperationSpec {
                operation: "capture".into(),
                kinds: vec!["bot-request".into()],
                keys: status_keys(),
                recipients: vec![],
            },
        ],
    )
    .await;
    let marge = story.session().await.asking_whole();
    a_bot_and_a_machine(&marge).await;
    let older = marge
        .call("add_entity", creating(spec("bot:homer", "machine:theta")))
        .await
        .field("address");
    marge
        .call(
            "capture",
            json!({"subject": "bot-request:alpha", "content": "Stop the bot.",
                   "sets": {"desired": "stopped"}}),
        )
        .await;
    let (status, written) = story
        .app_calls(
            &token,
            "capture",
            json!({"subject": "bot-request:alpha", "content": "Stopped.",
                   "sets": {"observed_state": "stopped", "observed_generation": "2"}}),
        )
        .await;
    assert_eq!(status, 200, "{written}");
    let read = || async {
        let (status, read) = story.app_calls(&token, "recall", bound_to_the_app()).await;
        assert_eq!(status, 200, "{read}");
        read["objects"][0]["fields"].clone()
    };
    let before = read().await;
    assert_eq!(before["desired"], "stopped", "{before}");
    assert_eq!(before["generation"], "2", "{before}");
    assert_eq!(before["observed_generation"], "2", "{before}");

    marge
        .call(
            "update_fact",
            json!({"address": &older, "clear_fields": ["desired"]}),
        )
        .await;
    let after = read().await;
    assert_eq!(after["desired"], "stopped", "{after}");
    assert_eq!(after["generation"], "2", "{after}");
    assert_eq!(after["observed_generation"], after["generation"], "{after}");

    // The model on the creation claim still supplies the held spec.
    assert_eq!(after["model"], "model-a", "{after}");
    marge
        .call(
            "update_fact",
            json!({"address": older, "clear_fields": ["model"]}),
        )
        .await;
    let cleared = read().await;
    assert!(cleared.get("model").is_none(), "{cleared}");
    assert_eq!(cleared["generation"], "3", "{cleared}");
    assert_eq!(cleared["observed_generation"], "2", "{cleared}");
}

/// **An entity update that changes the spec raises the generation too.** The
/// same change through `capture` and `update_fact` is held by other cases; this
/// is the third verb that writes the keys.
#[tokio::test]
async fn updating_the_entity_raises_the_generation_of_a_request() {
    let (_story, marge) = Story::begin_with_session("bot:marge").await;
    a_bot_and_a_machine(&marge).await;
    marge
        .call("add_entity", creating(spec("bot:homer", "machine:theta")))
        .await;
    let read = || async {
        let read = marge
            .call("recall", json!({"subject": "bot-request:alpha"}))
            .await;
        let fields = read.json()["objects"][0]["fields"].clone();
        (fields["generation"].clone(), fields["desired"].clone())
    };
    assert_eq!(read().await, ("1".into(), "running".into()));

    marge
        .call(
            "update_entity",
            json!({"handle": "bot-request:alpha", "sets": {"desired": "stopped"}}),
        )
        .await;
    assert_eq!(read().await, ("2".into(), "stopped".into()));
}

/// **A request is not merged away, and the refusal does not send the caller to a
/// ceiling it has nothing to do with.** The merge is refused for the manager of
/// the target and for a bystander alike, into a topic and into another request.
/// The refusal names the request. A bare request, which carries no spec, still
/// folds.
#[tokio::test]
async fn a_request_is_not_merged_away_and_the_refusal_names_it() {
    let (story, marge) = Story::begin_with_session("bot:marge").await;
    marge
        .call(
            "add_entity",
            json!({"kind": "bot", "handle": "homer", "name": "Homer",
                   "source": "user-named", "sets": {"reports_to": "bot:marge"}}),
        )
        .await;
    marge.add("bot:bart", "Bart").await;
    marge.add("machine:theta", "Theta").await;
    marge.add("topic:scrapbook", "Scrapbook").await;
    marge
        .call("add_entity", creating(spec("bot:homer", "machine:theta")))
        .await;
    marge
        .call(
            "add_entity",
            json!({"kind": "bot-request", "handle": "beta", "name": "Homer waits",
                   "source": "user-named"}),
        )
        .await;
    let bart = story.as_bot("bot:bart").await;

    for (who, survivor) in [
        (&marge, "topic:scrapbook"),
        (&bart, "topic:scrapbook"),
        (&marge, "bot-request:beta"),
    ] {
        who.refused(
            "merge_entities",
            json!({"duplicate": "bot-request:alpha", "survivor": survivor}),
        )
        .await
        .says("bot-request:alpha")
        .never_says("ceiling");
    }
    // The control: a request with no spec carries nothing to move.
    marge
        .call(
            "merge_entities",
            json!({"duplicate": "bot-request:beta", "survivor": "topic:scrapbook"}),
        )
        .await;
}

/// **An ordinary thing that carries a status key is not a request, and the
/// refusal that keeps it out of a request tells the caller to archive the claim
/// that sets the key.** The request is the survivor, so the key cannot land on
/// it. The merge judges every key the thing wrote, and clearing a key is a write
/// of it, so the merge is still refused after a clear. Archiving the claim takes
/// its writes out of that history: the merge then lands, and the request is left
/// without the key.
#[tokio::test]
async fn an_ordinary_thing_merged_into_a_request_is_told_to_archive_the_claim_that_sets_its_status_key()
 {
    let (_story, marge) = Story::begin_with_session("bot:marge").await;
    marge
        .call(
            "add_entity",
            json!({"kind": "bot-request", "handle": "beta", "name": "Homer waits",
                   "source": "user-named"}),
        )
        .await;
    let created = marge
        .call(
            "add_entity",
            json!({"kind": "topic", "handle": "scrapbook", "name": "Scrapbook",
                   "source": "user-named", "sets": {"observed_state": "running"}}),
        )
        .await;
    let address = created.field("address");

    marge
        .refused(
            "merge_entities",
            json!({"duplicate": "topic:scrapbook", "survivor": "bot-request:beta"}),
        )
        .await
        .says("topic:scrapbook")
        .says("bot-request:beta")
        .says("archived")
        .never_says("clear_fields");
    marge
        .call(
            "update_fact",
            json!({"address": &address, "clear_fields": ["observed_state"]}),
        )
        .await;
    marge
        .refused(
            "merge_entities",
            json!({"duplicate": "topic:scrapbook", "survivor": "bot-request:beta"}),
        )
        .await
        .says("observed_state")
        .says("archived");
    marge
        .call(
            "update_fact",
            json!({"address": &address, "status": "archived"}),
        )
        .await;
    marge
        .call(
            "merge_entities",
            json!({"duplicate": "topic:scrapbook", "survivor": "bot-request:beta"}),
        )
        .await;
    let request = marge
        .call("recall", json!({"subject": "bot-request:beta"}))
        .await
        .json();
    assert!(
        request["objects"][0]["fields"]
            .get("observed_state")
            .is_none(),
        "the merge put the archived status key on the request: {request}"
    );
}

/// **A manager sends a `reports_to` beside the target, and the target's own
/// chain still judges the request.** Marge manages homer and not lisa. She names
/// homer as the manager and lisa as the target, so the request is asked for a
/// bot nobody above her authorised. Bart manages lisa and makes the same write.
#[tokio::test]
async fn naming_a_manager_beside_the_target_does_not_change_who_judges_it() {
    let (story, marge) = Story::begin_with_session("bot:marge").await;
    marge.add("bot:bart", "Bart").await;
    marge.add("machine:theta", "Theta").await;
    let bart = story.as_bot("bot:bart").await;
    for (by, handle, name, boss) in [
        (&marge, "homer", "Homer", "bot:marge"),
        (&bart, "lisa", "Lisa", "bot:bart"),
    ] {
        by.call(
            "add_entity",
            json!({"kind": "bot", "handle": handle, "name": name,
                   "source": "user-named", "sets": {"reports_to": boss}}),
        )
        .await;
    }
    let mut asked = spec("bot:lisa", "machine:theta");
    asked["reports_to"] = json!("bot:homer");

    marge
        .refused("add_entity", creating(asked.clone()))
        .await
        .says("\"wrote\":false")
        .says("bot:bart");
    bart.call("add_entity", creating(asked)).await;
}

/// **Taking back the claim that carries the newest number, under a later resend
/// that covers its spec, still carries the next number.** The spec is the same
/// before and after, but the fold of the generation would fall to an older number
/// that named another spec. A reads 1; D sets `desired` paused and reads 2; E
/// sends paused again, a resend that carries no number. Taking D back leaves the
/// spec as it was, and the number goes to 3 and never down to 1. An archive of
/// such a carrier does the same.
#[tokio::test]
async fn taking_back_a_covered_carrier_carries_the_next_generation() {
    let (_story, marge) = Story::begin_with_session("bot:marge").await;
    a_bot_and_a_machine(&marge).await;
    marge
        .call("add_entity", creating(spec("bot:homer", "machine:theta")))
        .await;
    let read = || async {
        let read = marge
            .call("recall", json!({"subject": "bot-request:alpha"}))
            .await;
        let fields = read.json()["objects"][0]["fields"].clone();
        (fields["generation"].clone(), fields["desired"].clone())
    };
    let capture = |content: &'static str, sets: serde_json::Value| {
        let marge = &marge;
        async move {
            marge
                .call(
                    "capture",
                    json!({"subject": "bot-request:alpha", "content": content, "sets": sets}),
                )
                .await
                .field("address")
        }
    };
    let carrier = capture("pause it", json!({"desired": "paused"})).await;
    capture("pause it again", json!({"desired": "paused"})).await;
    assert_eq!(read().await, ("2".into(), "paused".into()));

    marge
        .call(
            "retract",
            json!({"address": &carrier, "reason": "written in error"}),
        )
        .await;
    assert_eq!(
        read().await,
        ("3".into(), "paused".into()),
        "the spec is as it was, and the number never falls back to 1",
    );

    let carrier = capture("halt it", json!({"desired": "halted"})).await;
    capture("halt it again", json!({"desired": "halted"})).await;
    assert_eq!(read().await, ("4".into(), "halted".into()));
    marge
        .call(
            "update_fact",
            json!({"address": &carrier, "status": "archived",
                   "details": "written in error"}),
        )
        .await;
    assert_eq!(
        read().await,
        ("5".into(), "halted".into()),
        "an archive of the covered carrier carries the next number too",
    );
}
