//! **What one call reads while another caller writes** (rule 806). A case stops a call after
//! one of the moments it takes from the memory, lets a second caller write, and says which
//! world each part of the answer came from. A case stops a write after its save and before
//! its receipt, the same way.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::log::projection::{Keeper, Member, Memory, Work};
use serde_json::{Value, json};

use super::testing::*;
use super::*;
use crate::harness::*;

type Act = Box<dyn FnOnce() + Send>;

/// **A keeper that runs one act after the `left`th moment it hands out.** The caller holds its
/// moment already, so the act lands between that read and the next one.
struct Between {
    inner: Arc<dyn Keeper>,
    left: AtomicUsize,
    act: Mutex<Option<Act>>,
}

#[async_trait::async_trait]
impl Keeper for Between {
    fn now(&self) -> Arc<Memory> {
        let held = self.inner.now();
        if self.left.fetch_sub(1, Ordering::SeqCst) == 1 {
            let act = self.act.lock().expect("the act is not poisoned").take();
            if let Some(act) = act {
                act();
            }
        }
        held
    }

    fn queued(&self, work: Work) -> Work {
        self.inner.queued(work)
    }

    async fn submit(
        &self,
        members: Vec<Member>,
        at: jiff::Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        self.inner.submit(members, at).await
    }
}

/// **A keeper that runs one act when the `turn`th write it queued has ended**, so the act lands
/// between that save and whatever the verb does next, its receipt included.
struct Behind {
    inner: Arc<dyn Keeper>,
    turn: usize,
    turns: Arc<AtomicUsize>,
    act: Arc<Mutex<Option<Later>>>,
}

type Later = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

#[async_trait::async_trait]
impl Keeper for Behind {
    fn now(&self) -> Arc<Memory> {
        self.inner.now()
    }

    fn queued(&self, work: Work) -> Work {
        let queued = self.inner.queued(work);
        let (turn, turns, act) = (self.turn, self.turns.clone(), self.act.clone());
        Box::pin(async move {
            queued.await;
            if turns.fetch_add(1, Ordering::SeqCst) + 1 == turn {
                let act = act.lock().expect("the act is not poisoned").take();
                if let Some(act) = act {
                    act.await;
                }
            }
        })
    }

    async fn submit(
        &self,
        members: Vec<Member>,
        at: jiff::Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        self.inner.submit(members, at).await
    }
}

/// This world with `act` behind its `turn`th write, and the count of the writes it queued.
fn writing_behind(world: &Served, turn: usize, act: Later) -> (Served, Arc<AtomicUsize>) {
    let turns = Arc::new(AtomicUsize::new(0));
    let keeper = Behind {
        inner: world.port(),
        turn,
        turns: turns.clone(),
        act: Arc::new(Mutex::new(Some(act))),
    };
    let mut behind = world.clone();
    behind.writes = Writes::over_log(Arc::new(keeper), jojobot_domain::clock::Clock::Real);
    (behind, turns)
}

/// A world with the same things, words, rule and list in it every time.
async fn scene() -> (Served, Jojobot) {
    let world = Served::plain();
    let writer = handler_on(&world);
    make_bot(&writer, "gamma").await;
    make_bot(&writer, "otto").await;
    for (subject, words) in [
        ("thing:alpha", "the lamp is lit"),
        ("thing:delta", "the lamp cord is frayed"),
    ] {
        capture_ok(&writer, capture_args(subject, words)).await;
    }
    capture_ok(
        &writer,
        with_args(
            capture_args("bot:gamma", "tend the lamp of @thing:alpha"),
            json!({"fields": {"starred": "true"}}),
        ),
    )
    .await;
    capture_ok(
        &writer,
        with_args(
            capture_args("work:sigma", "row the boat"),
            json!({"sets": {"owner": "bot:otto", "status": "next"}}),
        ),
    )
    .await;
    ensure(&writer, "list:errands").await;
    for entry in ["trim the wick of @thing:alpha", "mend @thing:delta"] {
        capture_ok(&writer, capture_args("list:errands", entry)).await;
    }
    (world, writer)
}

/// **What the second caller does**: moves one thing's evidence onto another, renames the
/// survivor and posts to the bot.
async fn second_caller(writer: &Jojobot) {
    for (verb, args) in [
        (
            "merge_entities",
            json!({"duplicate": "thing:delta", "survivor": "thing:alpha", "sid": TEST_SID}),
        ),
        (
            "rename_entity",
            json!({"handle": "thing:alpha", "to": "thing:kappa", "sid": TEST_SID}),
        ),
        (
            "post_message",
            json!({"to": "bot:gamma", "body": "the cord is mended", "sid": TEST_SID}),
        ),
    ] {
        let answer = json_of(
            &writer
                .call(verb, args)
                .await
                .expect("the second caller writes"),
        );
        assert_ne!(answer["status"], "blocked", "{verb}: {answer}");
    }
}

/// **Which worlds an answer speaks of**, one digit for each mark: the old handle, the new
/// one, the merged-away handle, the merged evidence and the posted message.
fn marks(answer: &Value) -> String {
    let text = answer.to_string();
    [
        "thing:alpha",
        "thing:kappa",
        "thing:delta",
        "frayed",
        "\"new\":1",
    ]
    .iter()
    .map(|mark| if text.contains(mark) { '1' } else { '0' })
    .collect()
}

/// What a surface answered, stopped after each of its reads in turn.
struct Swept {
    /// With no second caller.
    earlier: String,
    /// Stopped after read 1, 2 and so on.
    stopped: Vec<String>,
    /// The same call made again after each stopped one.
    next: Vec<String>,
}

async fn sweep(verb: &str, args: Value) -> Swept {
    let mut earlier = None;
    let mut stopped = Vec::new();
    let mut next = Vec::new();
    for read in 0.. {
        let (world, writer) = scene().await;
        let between = Arc::new(Between {
            inner: world.port(),
            left: AtomicUsize::new(usize::MAX),
            act: Mutex::new(None),
        });
        let reader = handler_on(&world).with_reads(Reads::new(between.clone()));
        let writing = Arc::new(Mutex::new(None));
        if read > 0 {
            let started = writing.clone();
            *between.act.lock().expect("the act is not poisoned") = Some(Box::new(move || {
                let (done, landed) = std::sync::mpsc::channel();
                let thread = std::thread::spawn(move || {
                    on_a_runtime(second_caller(&writer));
                    let _ = done.send(());
                });
                // A second caller that cannot finish while this call is stopped is let
                // go on after the call, and the sweep says so.
                let waited = landed
                    .recv_timeout(std::time::Duration::from_secs(3))
                    .is_err();
                *started.lock().expect("not poisoned") = Some((thread, waited));
            }));
            between.left.store(read, Ordering::SeqCst);
        }
        let answer = through_the_door(&reader, verb, args.clone())
            .await
            .expect("the call answers");
        if read == 0 {
            earlier = Some(marks(&answer));
            continue;
        }
        if between
            .act
            .lock()
            .expect("the act is not poisoned")
            .is_some()
        {
            break;
        }
        let (thread, waited) = writing
            .lock()
            .expect("not poisoned")
            .take()
            .expect("the second caller started");
        thread.join().expect("the second caller writes");
        let mut saw = marks(&answer);
        if waited {
            saw.push_str(" the writer waited");
        }
        stopped.push(saw);
        let again = through_the_door(&reader, verb, args.clone())
            .await
            .expect("the next call answers");
        next.push(marks(&again));
    }
    Swept {
        earlier: earlier.expect("the sweep starts with no second caller"),
        stopped,
        next,
    }
}

/// **Every stopped answer speaks of one world**: the one before the second caller wrote, or
/// the one the next call reads. A call that was never stopped proves nothing, and neither
/// does a write that no later call sees.
async fn answers_one_world(verb: &str, args: Value) {
    let swept = sweep(verb, args).await;
    assert!(!swept.stopped.is_empty(), "{verb} was never stopped");
    for (read, (stopped, next)) in swept.stopped.iter().zip(&swept.next).enumerate() {
        assert_ne!(next, &swept.earlier, "{verb}: the second caller shows");
        assert!(
            stopped == &swept.earlier || stopped == next,
            "{verb} stopped after moment {}: {stopped}, neither {} nor {next}",
            read + 1,
            swept.earlier
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recall_stopped_between_its_reads() {
    answers_one_world("recall", json!({"subject": "thing:alpha", "facts": true})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_stopped_between_its_reads() {
    answers_one_world("search", json!({"query": "lamp"})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_linked_list_read_stopped_between_its_reads() {
    answers_one_world("recall", json!({"subject": "list:errands", "facts": true})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_boot_stopped_between_its_reads() {
    answers_one_world("start_here", json!({"bot": "gamma", "brief": true})).await;
}

/// **An answer without the instants in it**, so two runs of one world compare.
fn timeless(value: &Value) -> Value {
    match value {
        Value::String(text) if text.parse::<jiff::Timestamp>().is_ok() => "instant".into(),
        Value::Array(items) => items.iter().map(timeless).collect(),
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| (key.clone(), timeless(value)))
            .collect(),
        other => other.clone(),
    }
}

/// **Where two answers differ**, one line for each path: `path: alone -> contested`.
fn differences(path: &str, alone: &Value, contested: &Value, out: &mut Vec<String>) {
    match (alone, contested) {
        (Value::Object(left), Value::Object(right)) => {
            let keys: std::collections::BTreeSet<_> = left.keys().chain(right.keys()).collect();
            for key in keys {
                differences(&format!("{path}.{key}"), &alone[key], &contested[key], out);
            }
        }
        (Value::Array(left), Value::Array(right)) => {
            for at in 0..left.len().max(right.len()) {
                differences(&format!("{path}.{at}"), &alone[at], &contested[at], out);
            }
        }
        _ if alone != contested => {
            let short = |value: &Value| value.to_string().chars().take(80).collect::<String>();
            out.push(format!("{path}: {} -> {}", short(alone), short(contested)));
        }
        _ => {}
    }
}

/// One write, and the write of a second caller to the same record.
struct Contest {
    verb: &'static str,
    args: Value,
    second: (&'static str, Value),
}

fn contests() -> Vec<Contest> {
    let sid = TEST_SID;
    vec![
        Contest {
            verb: "update_fact",
            args: json!({"address": "thing:alpha#f1", "content": "the lamp is out", "sid": sid}),
            second: (
                "update_fact",
                json!({"address": "thing:alpha#f1", "content": "the lamp is gone", "sid": sid}),
            ),
        },
        Contest {
            verb: "capture",
            args: json!({"subject": "thing:alpha", "content": "a shade is on",
                "sets": {"shade": "green"}, "sid": sid}),
            second: (
                "rename_entity",
                json!({"handle": "thing:alpha", "to": "thing:kappa", "sid": sid}),
            ),
        },
        Contest {
            verb: "update_entity",
            args: json!({"handle": "thing:alpha", "name": "Alpha Lamp", "sid": sid}),
            second: (
                "update_entity",
                json!({"handle": "thing:alpha", "name": "Gamma Lamp", "sid": sid}),
            ),
        },
        Contest {
            verb: "journal",
            args: json!({"entry": "trimmed the wick", "focus": "the lamp",
                "working_on": "thing:alpha", "sid": sid}),
            second: (
                "rename_entity",
                json!({"handle": "thing:alpha", "to": "thing:kappa", "sid": sid}),
            ),
        },
        Contest {
            verb: "capture",
            args: json!({"subject": "list:errands", "entries": ["fill the oil", "shut the door"],
                "sid": sid}),
            second: (
                "rename_entity",
                json!({"handle": "list:errands", "to": "list:lambda", "sid": sid}),
            ),
        },
        Contest {
            verb: "capture",
            args: json!({"subject": "work:sigma", "content": "taken up",
                "sets": {"status": "now"}, "sid": sid}),
            second: (
                "capture",
                json!({"subject": "work:sigma", "content": "put down",
                    "sets": {"status": "done"}}),
            ),
        },
    ]
}

/// **The first receipt of a write says what that write did**, whatever a second caller writes
/// after any of its saves: it is the receipt the same write has in a world with no second
/// caller.
#[tokio::test(flavor = "multi_thread")]
async fn a_receipt_is_the_one_of_its_own_save_after_a_competing_write() {
    let mut differing = Vec::new();
    let mut saves = Vec::new();
    for contest in contests() {
        let (world, _writer) = scene().await;
        let (counted, turns) = writing_behind(&world, usize::MAX, Box::pin(async {}));
        let alone = json_of(
            &handler_on(&counted)
                .call(contest.verb, contest.args.clone())
                .await
                .expect("the write answers"),
        );
        assert_ne!(alone["status"], "blocked", "{}: {alone}", contest.verb);
        let count = turns.load(Ordering::SeqCst);
        saves.push((contest.verb, count));

        for turn in 1..=count {
            let (world, writer) = scene().await;
            let (verb, mut args) = contest.second.clone();
            args["sid"] = writing_as_bot(&writer, "bot:gamma").into();
            let ran = Arc::new(AtomicUsize::new(0));
            let witness = ran.clone();
            let (behind, _) = writing_behind(
                &world,
                turn,
                Box::pin(async move {
                    let answer = json_of(
                        &writer
                            .call(verb, args)
                            .await
                            .expect("the second caller writes"),
                    );
                    assert_ne!(answer["status"], "blocked", "{verb}: {answer}");
                    witness.fetch_add(1, Ordering::SeqCst);
                }),
            );
            let contested = json_of(
                &handler_on(&behind)
                    .call(contest.verb, contest.args.clone())
                    .await
                    .expect("the write answers"),
            );
            assert_eq!(ran.load(Ordering::SeqCst), 1, "the second caller wrote");
            let mut found = Vec::new();
            differences("", &timeless(&alone), &timeless(&contested), &mut found);
            differing.extend(
                found
                    .into_iter()
                    // A beat's id is drawn afresh each time, and the note that goes with
                    // an unread `changed` is a sentence.
                    .filter(|line| {
                        !line.starts_with(".entry.id") && !line.starts_with(".changed_note")
                    })
                    .filter(|line| {
                        !(contest.verb == "journal" && line.starts_with(".changed.0.to"))
                    })
                    .map(|line| {
                        // An unread list and a sentence are pinned by their path.
                        let path = line.split(':').next().unwrap_or_default();
                        let line = match () {
                            _ if line.ends_with("\"not_read\"") => format!("{path}: not_read"),
                            _ if path == ".postcondition" => path.to_string(),
                            _ => line.clone(),
                        };
                        format!("{} {turn}/{count}{line}", contest.verb)
                    }),
            );
        }
    }
    assert_eq!(
        saves,
        vec![
            ("update_fact", 2),
            ("capture", 2),
            ("update_entity", 2),
            ("journal", 1),
            ("capture", 2),
            ("capture", 2),
        ]
    );
    assert_eq!(differing, Vec::<String>::new());
}

/// **A call through the door a session comes in by**, entry checks included: the body of the
/// answer, or the error the door refused it with.
async fn through_the_door(handler: &Jojobot, verb: &str, args: Value) -> Result<Value, Value> {
    use rmcp::model::{ClientCapabilities, ClientInfo, Implementation, ProtocolVersion};
    let request = serde_json::from_value(json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": verb, "arguments": args}
    }))
    .expect("a tool request");
    let (transport, mut replies) =
        rmcp::transport::OneshotTransport::<rmcp::RoleServer>::new(request);
    let mut info = ClientInfo::new(
        ClientCapabilities::default(),
        Implementation::new("edition-case", "0.0.1"),
    );
    info.protocol_version = ProtocolVersion::V_2024_11_05;
    let server = rmcp::service::serve_directly(handler.clone(), transport, Some(info));
    let reply = tokio::time::timeout(std::time::Duration::from_secs(20), replies.recv())
        .await
        .expect("the reply arrives")
        .expect("a tool response");
    server.waiting().await.expect("the request ends");
    let reply = serde_json::to_value(reply).expect("a JSON response");
    if !reply["error"].is_null() {
        return Err(reply["error"].clone());
    }
    Ok(serde_json::from_str(
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("an answer: {reply}")),
    )
    .expect("an answer body"))
}

/// How a call came back: an answer, an answer that blocked, or a refusal and who fixes it.
/// `+unreadable` marks an answer that names a thing it could not read.
fn outcome(result: Result<Value, Value>) -> String {
    match result {
        Err(error) => format!(
            "refused:{}",
            error["data"]["fix_by"].as_str().unwrap_or("-")
        ),
        Ok(body) => {
            let mut said = body["status"].as_str().unwrap_or("answered").to_string();
            if let Some(word) = body["fix_by"].as_str() {
                said = format!("{said}:{word}");
            }
            if body.to_string().contains("\"unreadable\"") {
                said.push_str("+unreadable");
            }
            said
        }
    }
}

/// The surfaces the matrix asks, each about the thing `handle`.
fn surfaces(handle: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("recall", json!({"subject": handle, "facts": true})),
        ("recall", json!({"kind": "thing", "facts": true})),
        ("search", json!({"query": "lamp"})),
        ("list_entities", json!({"kind": "thing"})),
        ("recall", json!({"subject": "list:errands", "facts": true})),
        ("start_here", json!({"bot": "gamma", "brief": true})),
        (
            "capture",
            json!({"subject": handle, "content": "a shade is on", "sid": TEST_SID}),
        ),
        (
            "read_mailbox",
            json!({"sid": TEST_SID, "counts_only": true}),
        ),
        ("list_runs", json!({"sid": TEST_SID})),
        ("recall", json!({"kind": "session", "sid": TEST_SID})),
    ]
}

/// **Every surface over a thing that is there, absent and damaged.** Each row is what the ten surfaces of [`surfaces`] answered, in that order.
#[tokio::test(flavor = "multi_thread")]
async fn each_surface_over_an_absent_and_a_damaged_thing() {
    let mut rows = Vec::new();
    for case in ["healthy", "absent", "damaged"] {
        let mut row = Vec::new();
        for at in 0..surfaces("thing:alpha").len() {
            let (world, _writer) = scene().await;
            let handler = handler_on(&world);
            let mut handle = "thing:alpha";
            match case {
                "absent" => handle = "thing:omega",
                "damaged" => world.damage_the_merge_chain_of("thing:alpha"),
                _ => {}
            }
            writing_as(&handler);
            let (verb, args) = surfaces(handle).swap_remove(at);
            row.push(outcome(through_the_door(&handler, verb, args).await));
        }
        rows.push(format!("{case}: {}", row.join(" | ")));
    }
    let ok = "answered";
    let row = |case: &str, cells: [&str; 10]| format!("{case}: {}", cells.join(" | "));
    let blocked = "blocked:change";
    let mut damaged = [ok; 10];
    damaged[6] = "refused:person";
    assert_eq!(
        rows,
        vec![
            row("healthy", [ok; 10]),
            row("absent", [blocked, ok, ok, ok, ok, ok, blocked, ok, ok, ok]),
            row("damaged", damaged),
        ]
    );
}

/// **A call that finished is answered again with its first receipt over a thing damaged
/// since**, and a fresh call is not.
#[tokio::test(flavor = "multi_thread")]
async fn a_finished_repeat_is_answered_when_a_fresh_call_is_not() {
    let (world, writer) = scene().await;
    let sent = json!({"subject": "thing:alpha", "content": "a shade is on",
        "request_id": "shade-1", "sid": TEST_SID});
    let first = through_the_door(&writer, "capture", sent.clone())
        .await
        .expect("the first call answers");
    assert!(first["address"].is_string(), "{first}");
    world.damage_the_merge_chain_of("thing:alpha");
    let again = through_the_door(&writer, "capture", sent.clone())
        .await
        .expect("the repeat answers");
    assert_eq!(again["address"], first["address"], "{again}");
    let mut other = sent.clone();
    other["request_id"] = "shade-2".into();
    let fresh = through_the_door(&writer, "capture", other).await;
    assert_eq!(outcome(fresh), "refused:person");
}

/// **A moment kept from before 1,000 writes still answers as it did**, and every one of the
/// writes lands while it is kept.
#[tokio::test(flavor = "multi_thread")]
async fn a_state_held_over_a_thousand_writes_stays_as_it_was() {
    let (world, writer) = scene().await;
    let held = world.reads.now();
    for turn in 0..1000 {
        capture_ok(
            &writer,
            capture_args("thing:alpha", &format!("turn {turn} of the lamp")),
        )
        .await;
    }

    let alpha = EntityId("thing:alpha".into());
    assert_eq!(
        held.claims
            .claims_of(&alpha)
            .expect("the held moment reads")
            .len(),
        1
    );
    assert_eq!(
        world.reads.recall(&alpha).expect("a fresh read").len(),
        1001
    );
}

/// **The instance record, a role object and a thing that links in read the same healthy and
/// damaged**, as a log can hold them: a damaged thing reads as itself and takes no write. The
/// claim on the role is refused both ways by its owner's name.
#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_thing_answers_where_a_failed_read_of_it_is_tested() {
    let mut said = Vec::new();
    for (damaged, hurt) in ["topic:instance", "role:omega", "work:lambda"]
        .into_iter()
        .flat_map(|thing| [(thing, false), (thing, true)])
    {
        let (world, writer) = scene().await;
        ensure(&writer, "topic:instance").await;
        through_the_door(
            &writer,
            "start_here",
            json!({"bot": "gamma", "claim": "omega", "brief": true}),
        )
        .await
        .expect("the role is claimed once");
        capture_ok(
            &writer,
            with_args(
                capture_args("topic:instance", "the zone of this instance"),
                json!({"sets": {"timezone": "America/Toronto"}}),
            ),
        )
        .await;
        capture_ok(
            &writer,
            with_args(
                capture_args("work:lambda", "mend the lamp"),
                json!({"sets": {"owner": "bot:otto", "depends_on": "work:sigma"}}),
            ),
        )
        .await;
        if hurt {
            world.damage_the_merge_chain_of(damaged);
            let write = json!({"subject": damaged, "content": "a shade is on", "sid": TEST_SID});
            let written = through_the_door(&writer, "capture", write).await;
            assert_eq!(outcome(written), "refused:person", "{damaged} is damaged");
        }
        let (verb, args) = match damaged {
            "topic:instance" => ("start_here", json!({"bot": "gamma", "brief": true})),
            "role:omega" => (
                "start_here",
                json!({"bot": "otto", "claim": "omega", "brief": true, "resume": "new"}),
            ),
            _ => (
                "recall",
                json!({"subject": "work:sigma",
                    "follow": {"relation": "depends_on", "direction": "in"}}),
            ),
        };
        let answer = through_the_door(&writer, verb, args).await;
        let body = answer.unwrap_or_else(|error| panic!("{damaged}: {error}"));
        said.push(match damaged {
            "topic:instance" => format!(
                "{damaged}: {} from {}",
                body["timezone"]["zone"], body["timezone"]["from"]
            ),
            "role:omega" => format!("{damaged}: {}", timeless(&body["session"]["claim"])),
            _ => format!(
                "{damaged}: connected {} unreadable {}",
                body["objects"][0]["connected"][0]["id"], body["unreadable"][0]["handle"]
            ),
        });
    }
    let claim = concat!(
        r#"role:omega: {"fix_by":"change","how_to_proceed":"'omega' belongs to bot:gamma. "#,
        r#"To claim it, call start_here with bot set to 'gamma'. Or claim a name no bot "#,
        r#"owns. Nothing was written.","owner":"bot:gamma","refusal_code":"HandleDeclined","#,
        r#""role":"omega","status":"refused","wrote":false}"#,
    );
    assert_eq!(
        said,
        [
            r#"topic:instance: "America/Toronto" from "instance""#,
            r#"topic:instance: "America/Toronto" from "instance""#,
            claim,
            claim,
            r#"work:lambda: connected "work:lambda" unreadable null"#,
            r#"work:lambda: connected "work:lambda" unreadable null"#,
        ]
    );
}

/// **Another bot's runs are withheld, and a damaged asker reads as the case pins**, through
/// the one read of runs that `list_runs` and `recall` share.
#[tokio::test(flavor = "multi_thread")]
async fn runs_are_read_under_the_asker_it_was_given() {
    let (world, writer) = scene().await;
    let gamma = writing_as_bot(&writer, "bot:gamma");
    through_the_door(
        &writer,
        "journal",
        json!({"entry": "trimmed the wick", "sid": gamma}),
    )
    .await
    .expect("the run is written");
    let mut said = Vec::new();
    for case in ["healthy", "damaged"] {
        if case == "damaged" {
            world.damage_the_merge_chain_of("bot:gamma");
        }
        for (verb, args) in [
            ("list_runs", json!({"sid": gamma})),
            (
                "recall",
                json!({"kind": "session", "parent": "bot:otto", "sid": gamma}),
            ),
        ] {
            let body = through_the_door(&writer, verb, args)
                .await
                .expect("the read answers");
            said.push(format!(
                "{case} {verb}: {} runs, {} withheld",
                body["count"], body["withheld"]
            ));
        }
    }
    assert_eq!(
        said,
        [
            "healthy list_runs: 1 runs, null withheld",
            "healthy recall: 0 runs, 1 withheld",
            "damaged list_runs: 1 runs, null withheld",
            "damaged recall: 0 runs, 1 withheld",
        ]
    );
}
