//! **The server starts on a store with damaged rows, and each case holds what
//! the answers say about the damage.** An unreadable message is told as work
//! for a person. Two old boxes of one bot are no damage. A number held twice is not told as damage: reads answer one holder,
//! and a write on the other is refused. Each case seeds a store through the real
//! binary, stops it, plants rows no verb can write, and starts the binary again.
//! A merge loop has its own case, in
//! `real_binary_answers_stored_merge_damage.rs`.

use std::process::Stdio;

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_exercise::surface::Surface;
use serde_json::{Value, json};
use tokio::io::AsyncBufReadExt;

/// A store directory and the port its store serves on.
struct Store {
    dir: std::path::PathBuf,
    port: u16,
    _scratch: Scratch,
}

/// One run of the real binary over a store, and a session booted on it.
struct Run {
    child: tokio::process::Child,
    surface: Surface,
}

impl Store {
    fn new(label: &str) -> Store {
        let dir = jojobot_adapters::testing::scratch_path(label);
        std::fs::create_dir_all(&dir).expect("a scratch directory");
        Store {
            _scratch: Scratch(dir.clone()),
            port: free_port(),
            dir,
        }
    }

    /// Start the binary and wait for its serving line.
    async fn start(&self) -> Run {
        let binary = jojobot_exercise::room::server_binary().expect("a jojobot binary to run");
        let mut child = tokio::process::Command::new(&binary)
            .env("STATE_DIRECTORY", &self.dir)
            .env("JOJOBOT_STORE_PORT", self.port.to_string())
            .env("JOJOBOT_BIND", "127.0.0.1:0")
            .env("JOJOBOT_ALLOW_NO_AUTH", "1")
            .env_remove("JOJOBOT_ISSUER")
            .env("RUST_LOG", "info")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("the binary runs");
        let stdout = child.stdout.take().expect("stdout was piped");
        let mut lines = tokio::io::BufReader::new(stdout).lines();
        let mut seen = Vec::new();
        let port = tokio::time::timeout(jojobot_exercise::room::READY_TIMEOUT, async {
            while let Ok(Some(line)) = lines.next_line().await {
                let port = line
                    .contains("serving http://")
                    .then(|| jojobot_adapters::testing::served_port(&line))
                    .flatten();
                seen.push(line);
                if port.is_some() {
                    return port;
                }
            }
            None
        })
        .await
        .unwrap_or(None)
        .unwrap_or_else(|| panic!("the server did not serve:\n{}", seen.join("\n")));
        // The pipe is drained, so a chatty run does not block on it.
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        let surface = Surface::connect(&format!("http://127.0.0.1:{port}/mcp"))
            .await
            .expect("connecting to the real binary");
        Run { child, surface }
    }

    /// Open the store itself, between two runs of the binary.
    async fn open(&self) -> Dolt {
        Dolt::start(&self.dir.join("db"), self.port)
            .await
            .expect("the store comes up")
    }
}

impl Run {
    async fn call(&self, verb: &str, arguments: Value) -> Value {
        let text = self.surface.call(verb, arguments).await;
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("an answer in JSON ({e}): {text}"))
    }

    /// Boot `bot` and hand back the key of its run.
    async fn boot(&self, bot: &str) -> String {
        key_of(&self.booted(bot).await)
    }

    /// The answer of the boot that hands `bot` a run.
    async fn booted(&self, bot: &str) -> Value {
        let mut booted = self
            .call("start_here", json!({"bot": bot, "brief": true}))
            .await;
        if booted
            .pointer("/session/sid")
            .and_then(Value::as_str)
            .is_none()
        {
            booted = self
                .call(
                    "start_here",
                    json!({"bot": bot, "brief": true, "resume": "new"}),
                )
                .await;
        }
        booted
    }

    async fn landed(&self, verb: &str, arguments: Value) -> Value {
        let answer = self.call(verb, arguments).await;
        assert_ne!(answer["status"], "blocked", "{verb}: {answer}");
        answer
    }

    async fn add(&self, sid: &str, kind: &str, handle: &str, name: &str, parent: Option<&str>) {
        self.landed(
            "add_entity",
            json!({"kind": kind, "handle": handle, "name": name, "source": "user-named",
                   "parent": parent, "sid": sid}),
        )
        .await;
    }

    async fn stop(mut self) {
        self.surface.finish().await;
        let _ = self.child.start_kill();
        let _ = self.child.wait().await;
    }
}

fn key_of(booted: &Value) -> String {
    booted
        .pointer("/session/sid")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("a boot hands back a sid: {booted}"))
        .to_string()
}

/// The answer is a refusal under `code` that only a person can clear.
fn needs_a_person(answer: &Value, code: &str) {
    assert_eq!(answer["status"], "blocked", "{answer}");
    assert_eq!(answer["refusal_code"], code, "{answer}");
    assert_eq!(answer["fix_by"], "person", "{answer}");
}

fn names(answer: &Value, pointer: &str, needle: &str) {
    let told = answer.pointer(pointer).and_then(Value::as_str);
    assert!(
        told.is_some_and(|told| told.contains(needle)),
        "{pointer} names {needle}: {answer}"
    );
}

/// **A box is the mail of its owner**, so two boxes that an old log opened for
/// one bot are no damage: the mail of both is that bot's.
#[tokio::test]
async fn a_store_with_two_old_boxes_for_one_bot_gives_it_the_mail_of_both() {
    let store = Store::new("jojobot-two-boxes");
    let run = store.start().await;
    let sid = run.boot("assistant").await;
    run.add(&sid, "bot", "sigma", "Sigma", None).await;
    run.stop().await;

    let mut server = store.open().await;
    for id in ["4212", "4213"] {
        jojobot_adapters::testing::plant_an_unreadable_message(server.pool(), "bot:sigma", id)
            .await;
    }
    server.stop().await;

    let run = store.start().await;
    let booted = run.booted("sigma").await;
    assert_eq!(
        booted.pointer("/identity/owned_mailbox/quarantined/ids"),
        Some(&json!(["4212", "4213"])),
        "{booted}"
    );
    let mine = booted["identity"]["owned_mailbox"].to_string();
    assert!(!mine.contains("damage"), "{booted}");
    let other = run.boot("assistant").await;
    run.landed(
        "post_message",
        json!({"to": "sigma", "body": "the kiln is hot", "sid": other}),
    )
    .await;
    let read = run
        .call("read_mailbox", json!({"sid": key_of(&booted)}))
        .await;
    assert_eq!(read["count"], 1, "{read}");
    assert!(!read.to_string().contains("damage"), "{read}");
    run.stop().await;
}

#[tokio::test]
async fn a_damaged_store_with_an_unreadable_message_asks_for_a_person() {
    let store = Store::new("jojobot-unreadable-mail");
    let run = store.start().await;
    let sid = run.boot("assistant").await;
    run.add(&sid, "bot", "sigma", "Sigma", None).await;
    run.stop().await;

    let mut server = store.open().await;
    jojobot_adapters::testing::plant_an_unreadable_message(server.pool(), "bot:sigma", "4212")
        .await;
    server.stop().await;

    let run = store.start().await;
    let booted = run.booted("sigma").await;
    assert_eq!(
        booted.pointer("/identity/owned_mailbox/quarantined/ids"),
        Some(&json!(["4212"])),
        "{booted}"
    );
    let sigma = key_of(&booted);
    // The delivery counts the message and does not say who can repair it. That
    // silence is known and not wanted.
    let read = run.call("read_mailbox", json!({"sid": sigma})).await;
    assert_eq!(read["count"], 0, "{read}");
    names(&read, "/searched", "unreadable");
    for verb in ["read_message", "mark_processed"] {
        let answer = run
            .call(verb, json!({"message_id": "4212", "sid": sigma}))
            .await;
        needs_a_person(&answer, "Quarantined");
        assert_eq!(answer["attempted"], "4212", "{answer}");
    }
    run.stop().await;
}

#[tokio::test]
async fn a_damaged_store_with_a_number_held_twice_reads_one_holder_in_silence() {
    use jojobot_domain::log::claims::{ClaimEvent, FieldValue};

    let store = Store::new("jojobot-number-twice");
    let run = store.start().await;
    let sid = run.boot("assistant").await;
    run.add(&sid, "topic", "kappa", "Kappa", None).await;
    run.landed(
        "capture",
        json!({"subject": "topic:kappa", "content": "numbers what it holds",
               "sets": {"numbers_by": "number"}, "sid": sid}),
    )
    .await;
    for (slug, name, number) in [("alpha", "Alpha", "1"), ("delta", "Delta", "2")] {
        run.add(&sid, "thing", slug, name, Some("topic:kappa"))
            .await;
        run.landed(
            "capture",
            json!({"subject": format!("thing:{slug}"), "content": "is numbered",
                   "sets": {"number": number}, "sid": sid}),
        )
        .await;
    }
    run.stop().await;

    let mut server = store.open().await;
    let mut write = jojobot_adapters::testing::claims_events(server.pool())
        .await
        .into_iter()
        .find(|event| {
            matches!(
                &event.payload,
                ClaimEvent::FieldWritten { write: FieldValue::Set(value), .. } if value == "2"
            )
        })
        .expect("the second member's number is in the log");
    if let ClaimEvent::FieldWritten {
        write: value,
        ordinal,
        ..
    } = &mut write.payload
    {
        *value = FieldValue::Set("1".into());
        *ordinal += 1;
    }
    jojobot_adapters::testing::plant_claim_event(server.pool(), "number-twice", &write).await;
    server.stop().await;

    let run = store.start().await;
    let sid = run.boot("assistant").await;
    // Both things hold 1. The read by number answers one of them, which one is
    // not fixed, and says nothing of the other. That silence is known and not wanted.
    let by_number = run
        .call("recall", json!({"subject": "topic:kappa/1", "sid": sid}))
        .await;
    assert_eq!(by_number["count"], 1, "{by_number}");
    assert!(
        ["thing:alpha", "thing:delta"]
            .iter()
            .any(|holder| by_number["objects"][0]["id"] == *holder),
        "{by_number}"
    );
    assert!(by_number.get("fix_by").is_none(), "{by_number}");
    let refused = run
        .call(
            "capture",
            json!({"subject": "thing:delta", "content": "is polished", "sid": sid}),
        )
        .await;
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["refusal_code"], "NumberTaken", "{refused}");
    assert_eq!(refused["fix_by"], "change", "{refused}");
    names(&refused, "/how_to_proceed", "thing:alpha");
    run.landed(
        "capture",
        json!({"subject": "thing:delta", "content": "is renumbered",
               "sets": {"number": "3"}, "sid": sid}),
    )
    .await;
    let repaired = run
        .call("recall", json!({"subject": "topic:kappa/1", "sid": sid}))
        .await;
    assert_eq!(repaired["objects"][0]["id"], "thing:alpha", "{repaired}");
    run.stop().await;
}
