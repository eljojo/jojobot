//! **A store holding a merge loop is answered as damage a person must repair, by
//! every read that meets it, through the binary that serves it.**
//!
//! Merge events that lead back to where they began cannot be made by any verb; a
//! hand edit can. A read that meets one used to say the store could not be
//! reached and that trying again was reasonable. It cannot help: the same call
//! meets the same damage. This seeds a store with a loop as a previous process
//! would have left it, starts the real binary over it, and asks each read the
//! loop touches. **Paired**: a read the loop does not touch answers as before.

use jojobot_domain::testing::*;
use std::process::Stdio;

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::free_port;
use jojobot_domain::memory::{EntityId, NewEntity};
use tokio::io::AsyncBufReadExt;

use jojobot_adapters::testing::Scratch;

/// The handle of a character, built so the roster gate reads the slug and not a
/// literal.
fn person(slug: &str) -> EntityId {
    EntityId::person(format!("person:{slug}"))
}

#[tokio::test]
async fn every_read_a_stored_merge_loop_touches_is_answered_as_damage_a_person_repairs() {
    let state_dir = jojobot_adapters::testing::scratch_path("jojobot-merge-damage");
    std::fs::create_dir_all(&state_dir).expect("a scratch directory");
    let scratch = Scratch(state_dir.clone());
    let db_dir = state_dir.join("db");
    let store_port = free_port();

    // **Seed the store as an earlier process would have left it**: two things, a
    // merge, and then merge events edited by hand into a loop.
    let mut seeding_server = Dolt::start(&db_dir, store_port)
        .await
        .expect("the store comes up");
    migrate::run(seeding_server.pool())
        .await
        .expect("the schema applies");
    let fixture = jojobot_adapters::testing::TestStore::open(seeding_server.pool()).await;
    let (homer, apu) = (person("homer"), person("apu"));
    for (id, name, what) in [
        (&homer, "Homer", "keeps bees"),
        (&apu, "Apu", "runs the store"),
    ] {
        fixture
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
        fixture
            .writes
            .capture(build_new_fact(id.clone(), what, date(2026, 9, 1)))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    fixture
        .writes
        .merge(
            &apu,
            &homer,
            Some("filed twice"),
            date(2026, 9, 2),
            &homer,
            None,
        )
        .await
        .unwrap();
    let mut loop_event = jojobot_adapters::testing::claims_events(seeding_server.pool())
        .await
        .into_iter()
        .find(|event| {
            matches!(
                &event.payload,
                jojobot_domain::log::claims::ClaimEvent::ObjectsMerged { .. }
            )
        })
        .unwrap();
    let (homer_key, apu_key) = if let jojobot_domain::log::claims::ClaimEvent::ObjectsMerged {
        folded,
        survivor,
        records,
        writes,
    } = &mut loop_event.payload
    {
        let keys = (survivor.0.clone(), folded.0.clone());
        std::mem::swap(folded, survivor);
        records.clear();
        writes.clear();
        keys
    } else {
        unreachable!()
    };
    // The log takes one writer, so the fixture lets go of it before the merge is planted.
    drop(fixture);
    jojobot_adapters::testing::plant_claim_event(seeding_server.pool(), "merge-loop", &loop_event)
        .await;
    seeding_server.stop().await;

    let binary = jojobot_exercise::room::server_binary().expect("a jojobot binary to run");
    let mut child = tokio::process::Command::new(&binary)
        .env("STATE_DIRECTORY", &state_dir)
        .env("JOJOBOT_STORE_PORT", store_port.to_string())
        .env("JOJOBOT_BIND", "127.0.0.1:0")
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .env_remove("JOJOBOT_ISSUER")
        .env("RUST_LOG", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("the binary runs");
    let stdout = child.stdout.take().expect("stdout was piped");
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let mut seen = Vec::new();
    let boot_began = std::time::Instant::now();
    let served = tokio::time::timeout(jojobot_exercise::room::READY_TIMEOUT, async {
        loop {
            match lines.next_line().await {
                Ok(Some(line)) => {
                    let hit = line.contains("serving http://");
                    seen.push(line);
                    if hit {
                        return true;
                    }
                }
                Ok(None) | Err(_) => return false,
            }
        }
    })
    .await
    .unwrap_or(false);
    if !served {
        let _ = child.start_kill();
        let _ = child.wait().await;
    }
    assert!(
        served,
        "the server did not serve over a store holding a merge loop after {:?} (a boot is given \
         {:?}):\n{}",
        boot_began.elapsed(),
        jojobot_exercise::room::READY_TIMEOUT,
        seen.join("\n")
    );

    let http_port = seen
        .last()
        .and_then(|line| jojobot_adapters::testing::served_port(line))
        .expect("the serving line names a port");
    let surface =
        jojobot_exercise::surface::Surface::connect(&format!("http://127.0.0.1:{http_port}/mcp"))
            .await
            .expect("connecting to the real binary");
    let reads = [
        (
            "recall of the survivor with its claims",
            "recall",
            serde_json::json!({"subject": homer.as_str(), "facts": true}),
        ),
        (
            "recall of the thing that was folded in",
            "recall",
            serde_json::json!({"subject": apu.as_str()}),
        ),
        (
            "recall of a claim by the address it had",
            "recall",
            serde_json::json!({"history_record": format!("{apu}#f1")}),
        ),
        (
            "recall of what was built on a claim by the address it had",
            "recall",
            serde_json::json!({"built_on": format!("{apu}#f1")}),
        ),
    ];
    let mut answers = Vec::new();
    for (label, verb, arguments) in reads {
        answers.push((label, surface.call(verb, arguments).await));
    }
    let untouched = surface
        .call("recall", serde_json::json!({"subject": "topic:instance"}))
        .await;
    surface.finish().await;
    let _ = child.start_kill();
    let _ = child.wait().await;

    for (label, answer) in &answers {
        // **One answer: the damaged thing named under `unreadable`**, which a person
        // repairs (rule 130).
        let body = serde_json::from_str::<serde_json::Value>(answer).unwrap_or_default();
        let said = body["unreadable"][0]["unreadable"]
            .as_str()
            .unwrap_or_else(|| panic!("{label}: the damage was not named as unreadable: {answer}"))
            .to_string();
        assert_eq!(
            body["unreadable"][0]["fix_by"], "person",
            "{label}: a person must repair it, and the answer says so: {said}"
        );
        assert!(
            said.contains(homer.as_str()) && said.contains(apu.as_str()),
            "{label}: the answer names the things in the loop: {said}"
        );
        assert!(
            !said.contains(&homer_key) && !said.contains(&apu_key),
            "{label}: a key the store files them under reached the caller: {said}"
        );
        assert!(
            !said.contains("Try once more"),
            "{label}: damage was told the way an outage is: {said}"
        );
    }
    // **Paired**: a read the loop does not touch is answered as it always was.
    assert!(
        untouched.contains("\"id\":\"topic:instance\"") && !untouched.contains("transport_error"),
        "a read the loop does not touch is refused: {untouched}"
    );
    drop(scratch);
}
