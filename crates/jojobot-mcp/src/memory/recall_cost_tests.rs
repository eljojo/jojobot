//! **What a recall costs on a world of production's size, by the shape of the
//! call.** One case builds a log world with about as many things as production
//! holds (work under one project, bots with charters, lists whose entries link
//! work, plans among them, a subject with many claims and a bot many claims point
//! at), then times each shape of recall the production log shows. It appends p50
//! and p95 per shape to `target/bar/recall-cost.log`, with a digest of what each
//! shape answered. It asserts what each shape must carry, and nothing about time:
//! the wall time moves with the host. The digest is how two builds are shown to
//! answer the same bytes.
//!
//! The world is one batch of claims events, as the homepage's budget case builds
//! its world: a write at a time costs minutes at this size. Every claim body is
//! the body of one claim written through the verbs.

use crate::harness::with_args;
use jojobot_domain::testing::*;
use serde_json::json;
use std::sync::Arc;

use crate::harness::{Served, handler_on_searching, json_of, writing_as};
use crate::memory::testing::SpySearch;
use jojobot_domain::log::claims::entity_change::{EntityChange, entity_change_events};
use jojobot_domain::log::claims::{ClaimEvent, emit, import};
use jojobot_domain::log::{Event, ObjectId, RecordId};
use jojobot_domain::memory::WriteClass;
use jojobot_domain::memory::{Edge, EdgeShape, EntityId, Fact, Guarded, NewEntity};
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

const WORK: usize = 2_500;
const CLAIMS_PER_WORK: usize = 3;
const BOTS: usize = 40;
const LISTS: usize = 36;
const PLANS: usize = 6;
const ENTRIES_PER_LIST: usize = 20;
const DECISIONS: usize = 599;
const SUBJECT_CLAIMS: usize = 200;
const RUNS: usize = 15;

/// **A handle of a kind, a greek letter and a number**, as the homepage's budget
/// case names its world.
fn numbered(kind: &str, letter: &str, n: usize) -> String {
    format!("{kind}:{letter}-{n:04}")
}

struct World {
    subject: String,
    held_bot: String,
    former: String,
}

struct Batch {
    events: Vec<Event<ClaimEvent>>,
    origin: emit::Origin,
    at: jiff::Timestamp,
    sample: Fact,
    records: usize,
}

impl Batch {
    fn entity(
        &mut self,
        key: &str,
        handle: &str,
        parent: Option<&str>,
        prose: &str,
    ) -> import::EntityRow {
        let row = import::EntityRow {
            key: ObjectId(key.into()),
            handle: handle.into(),
            kind: handle.split(':').next().expect("a kind").into(),
            name: format!("Gizmo {key}"),
            source: "contract-fixture".into(),
            boot: None,
            parent: parent.map(|parent| ObjectId(parent.into())),
            aliases: Vec::new(),
            crm: None,
            prose: prose.into(),
            badge: Some(key.into()),
            archived: None,
            merged_into: None,
            taken_in: Some(self.at),
        };
        self.events.extend(entity_change_events(
            &row,
            EntityChange::Created,
            self.at,
            None,
        ));
        row
    }

    /// One claim on `home`, labelled `label`, optionally drawing an edge, and the
    /// keys it writes: `(key, class, value, targets)`.
    fn claim(
        &mut self,
        home: &str,
        label: usize,
        edge: Option<&str>,
        keys: &[(&str, WriteClass, String, Vec<&str>)],
    ) {
        self.records += 1;
        let record = RecordId(format!("r{}", self.records));
        let body = emit::claim_body(
            &self.sample,
            emit::Served {
                home: ObjectId(home.into()),
                label: format!("f{label}"),
                edge: edge.map(|object| ("connection".to_string(), ObjectId(object.into()))),
                derived_from: None,
                refs: Vec::new(),
                stands_for: Vec::new(),
            },
        );
        self.events
            .push(emit::claim_write(record.clone(), 1, body, &self.origin));
        for (key, class, value, targets) in keys {
            self.events.push(emit::key_write(
                record.clone(),
                ObjectId(home.into()),
                key,
                1,
                *class,
                &Some(value.clone()),
                targets.iter().map(|t| ObjectId(t.to_string())).collect(),
                &self.origin,
            ));
        }
    }
}

/// **The world**, one batch at the head of the log. The claim every body is
/// cloned from is written through the verbs first.
async fn seed(memory: &Served, work: usize) -> World {
    let instance = crate::seed::ensure_instance_record(&memory.writes, &memory.reads).await;
    assert!(
        matches!(
            instance,
            crate::seed::Seeded::Created | crate::seed::Seeded::AlreadyThere
        ),
        "{instance:?}",
    );
    let sampled = EntityId("thing:zeta".into());
    let added = memory
        .writes
        .add_entity(NewEntity::new(
            sampled.clone(),
            "Gizmo sample",
            "user-named",
        ))
        .await;
    assert!(matches!(added, Ok(Guarded::Written(_))), "{added:?}");
    let day: jiff::civil::Date = "2026-11-02".parse().expect("a day");
    let words = "Gizmo note: what is built, why it is shaped so, and what is owed. ".repeat(3);
    let noted = memory
        .writes
        .capture(build_new_fact(sampled.clone(), words, day))
        .await;
    assert!(matches!(noted, Ok(Guarded::Written(_))), "{noted:?}");
    let mut sample = memory
        .reads
        .recall(&sampled)
        .expect("the sample reads")
        .remove(0);
    let at: jiff::Timestamp = "2026-11-02T12:00:00Z".parse().expect("a moment");
    sample.inserted_at = Some(at);
    let mut batch = Batch {
        events: Vec::new(),
        origin: emit::Origin {
            written_at: Some(at),
            ..Default::default()
        },
        at,
        sample,
        records: 0,
    };
    batch.entity("p0", "project:alpha", None, "");
    let charter = "A charter line for this bot. ".repeat(40);
    for b in 0..BOTS {
        let prose = if b % 2 == 0 { charter.as_str() } else { "" };
        batch.entity(&format!("b{b}"), &numbered("bot", "beta", b), None, prose);
    }
    let statuses = ["queued", "working", "done", "waiting"];
    for w in 0..work {
        let key = format!("w{w}");
        let mut row = batch.entity(&key, &numbered("work", "gamma", w), Some("p0"), "");
        if w == 7 {
            row.handle = "work:eta".into();
            batch.events.extend(entity_change_events(
                &row,
                EntityChange::Renamed {
                    from: &numbered("work", "gamma", w),
                    day,
                },
                at,
                None,
            ));
        }
        let owner = format!("b{}", w % BOTS);
        batch.claim(
            &key,
            1,
            None,
            &[
                ("status", WriteClass::Sets, statuses[w % 4].into(), vec![]),
                (
                    "owner",
                    WriteClass::Sets,
                    numbered("bot", "beta", w % BOTS),
                    vec![owner.as_str()],
                ),
            ],
        );
        for n in 2..=CLAIMS_PER_WORK {
            batch.claim(&key, n, None, &[]);
        }
    }
    for n in 0..SUBJECT_CLAIMS {
        batch.claim("w7", CLAIMS_PER_WORK + 1 + n, None, &[]);
    }
    for d in 0..DECISIONS {
        batch.entity(
            &format!("d{d}"),
            &numbered("decision", "delta", d),
            None,
            "",
        );
    }
    for l in 0..LISTS {
        let key = format!("l{l}");
        batch.entity(&key, &numbered("list", "epsilon", l), Some("p0"), "");
        let mut label = 1;
        if l < PLANS {
            batch.claim(
                &key,
                label,
                None,
                &[("covers", WriteClass::Sets, "2026-W45".into(), vec![])],
            );
            label += 1;
        }
        for e in 0..ENTRIES_PER_LIST {
            let work = format!("w{}", (l * ENTRIES_PER_LIST + e) % work);
            batch.claim(
                &key,
                label,
                Some(&work),
                &[(
                    jojobot_domain::memory::document::ORDER,
                    WriteClass::Own,
                    format!("m{e:03}"),
                    vec![],
                )],
            );
            label += 1;
        }
    }
    batch.claim(
        "b0",
        1,
        None,
        &[(
            "working_on",
            WriteClass::Sets,
            "work:eta".into(),
            vec!["w7"],
        )],
    );
    memory.submit_events(batch.events).await;
    World {
        subject: "work:eta".into(),
        former: numbered("work", "gamma", 7),
        held_bot: numbered("bot", "beta", 0),
    }
}

/// Each shape: its name, the call, and what its answer must carry.
fn shapes(world: &World, sid: &str) -> Vec<(&'static str, serde_json::Value)> {
    let base = || json!({"sid": sid,"reship": true});
    vec![
        (
            "current handle",
            with_args(base(), json!({"subject": world.subject.clone()})),
        ),
        (
            "former handle",
            with_args(base(), json!({"subject": world.former.clone()})),
        ),
        (
            "subject+facts",
            with_args(
                base(),
                json!({"subject": world.subject.clone(),"facts": true}),
            ),
        ),
        ("kind work", with_args(base(), json!({"kind": "work"}))),
        ("kind bot", with_args(base(), json!({"kind": "bot"}))),
        ("kind list", with_args(base(), json!({"kind": "list"}))),
        (
            "follow in",
            with_args(
                base(),
                json!({"subject": world.held_bot.clone(),"follow": {"direction": "in"}}),
            ),
        ),
        (
            "held bot",
            with_args(base(), json!({"subject": world.held_bot.clone()})),
        ),
        (
            "empty kind",
            with_args(
                base(),
                json!({"kind": "work","fields": [{"key": "status","value": "nowhere"}]}),
            ),
        ),
    ]
}

/// **What each shape must carry**, so a world the reads do not recognise fails
/// here rather than timing a read that skipped the work.
fn carries(name: &str, body: &serde_json::Value) {
    let objects = body["objects"].as_array();
    let first = &body["objects"][0];
    let held = match name {
        "current handle" | "former handle" => first["id"] == "work:eta",
        "subject+facts" => first["facts"].as_array().is_some_and(|f| f.len() > 20),
        "kind work" | "kind bot" => objects.is_some_and(|o| o.len() > 5),
        "kind list" => first["entries"].as_array().is_some_and(|e| !e.is_empty()),
        "follow in" => first["connected"].as_array().is_some_and(|c| c.len() > 5),
        "held bot" => first["held"]["count"].as_u64().is_some_and(|n| n > 20),
        "empty kind" => objects.is_some_and(|o| o.is_empty()),
        _ => false,
    };
    assert!(held, "{name} does not carry its work: {body}");
}

fn quantile(sorted: &[Duration], q: f64) -> Duration {
    let at = ((sorted.len() as f64 - 1.0) * q).round() as usize;
    sorted[at]
}

/// **Each shape of recall on a world of production's size, timed.** Appends one
/// line per shape: p50, p95, the answer's size and a digest of its bytes.
#[tokio::test]
async fn recall_cost_by_shape_on_a_production_sized_world() {
    let memory = Served::plain();
    let jojobot = handler_on_searching(&memory, Arc::new(SpySearch::default()));
    let sid = writing_as(&jojobot);
    let seeding = Instant::now();
    let world = seed(&memory, WORK).await;
    let seeded = seeding.elapsed();
    let mut lines = vec![format!(
        "recall cost: {} things seeded in {:.1}s, {RUNS} runs per shape",
        memory.reads.list_entities(None).expect("a listing").len(),
        seeded.as_secs_f64()
    )];
    let count = shapes(&world, &sid).len();
    for at in 0..count {
        let args = || shapes(&world, &sid).swap_remove(at).1;
        let name = shapes(&world, &sid)[at].0;
        let first = json_of(&jojobot.call("recall", args()).await.expect("recall ok"));
        carries(name, &first);
        let bytes = first.to_string();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let mut times = Vec::with_capacity(RUNS);
        for _ in 0..RUNS {
            let began = Instant::now();
            let _ = jojobot.call("recall", args()).await.expect("recall ok");
            times.push(began.elapsed());
        }
        times.sort();
        lines.push(format!(
            "  {name:<14} p50 {:>7.1} ms  p95 {:>7.1} ms  {:>6} bytes  digest {:016x}",
            quantile(&times, 0.5).as_secs_f64() * 1e3,
            quantile(&times, 0.95).as_secs_f64() * 1e3,
            bytes.len(),
            hasher.finish()
        ));
    }
    let mut times = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let began = Instant::now();
        let stale = jojobot.stale_working_on_bots().await;
        times.push(began.elapsed());
        assert_eq!(
            stale.into_iter().map(|id| id.0).collect::<Vec<_>>(),
            vec![world.held_bot.clone()]
        );
    }
    times.sort();
    lines.push(format!(
        "  stale working_on p50 {:.1} ms p95 {:.1} ms",
        quantile(&times, 0.5).as_secs_f64() * 1e3,
        quantile(&times, 0.95).as_secs_f64() * 1e3
    ));
    record(&lines.join("\n"));
}

/// **Where the numbers are kept.** A passing test's output is captured, so the
/// lines are appended to `target/bar/recall-cost.log`, which CI uploads with the
/// run's other logs.
fn record(text: &str) {
    use std::io::Write as _;
    // Direct output reaches the runner even when libtest captures print macros.
    writeln!(std::io::stdout().lock(), "{text}").expect("the runner takes the table");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/bar");
    std::fs::create_dir_all(&dir).expect("target/bar");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("recall-cost.log"))
        .expect("the measures file");
    writeln!(file, "{text}").expect("the measures file takes the line");
}

#[tokio::test]
async fn stale_working_on_read_builds_stay_constant_when_the_world_doubles() {
    use jojobot_domain::log::claims::State;
    let mut costs = Vec::new();
    for size in [16, 32] {
        let memory = Served::plain();
        let jojobot = handler_on_searching(&memory, Arc::new(SpySearch::default()));
        writing_as(&jojobot);
        let world = seed(&memory, size).await;
        State::reset_read_builds();
        State::reset_read_walks();
        let stale = jojobot.stale_working_on_bots().await;
        costs.push(State::read_builds());
        assert_eq!(
            State::read_walks(),
            [0, 0, 0],
            "stale working_on reads no key streams, backing or history per request"
        );
        assert_eq!(
            stale.into_iter().map(|id| id.0).collect::<Vec<_>>(),
            vec![world.held_bot]
        );
    }
    assert_eq!(costs[0], costs[1], "stale working_on reads only its bots");
    assert!(costs.iter().all(|cost| *cost <= BOTS * 4), "{costs:?}");
}

#[tokio::test]
async fn linked_list_read_builds_stay_constant_when_unrelated_work_doubles() {
    use jojobot_domain::log::claims::State;
    let mut costs = Vec::new();
    for size in [128, 256] {
        let memory = Served::plain();
        let jojobot = handler_on_searching(&memory, Arc::new(SpySearch::default()));
        writing_as(&jojobot);
        let world = seed(&memory, size).await;
        let handles = (0..ENTRIES_PER_LIST)
            .map(|n| {
                EntityId(if n == 7 {
                    world.subject.clone()
                } else {
                    numbered("work", "gamma", n)
                })
            })
            .collect();
        State::reset_read_builds();
        let linked = jojobot
            .linked_state(&handles)
            .await
            .expect("linked work answers");
        costs.push(State::read_builds());
        assert_eq!(linked.len(), ENTRIES_PER_LIST);
        assert_eq!(
            linked[&EntityId(numbered("work", "gamma", 0))].as_read()["status"],
            "queued"
        );
    }
    assert_eq!(
        costs[0], costs[1],
        "linked lists build only their fixed links"
    );
}

#[tokio::test]
async fn kind_list_plan_reads_require_a_subject_or_explicit_keys() {
    let memory = Served::plain();
    let jojobot = handler_on_searching(&memory, Arc::new(SpySearch::default()));
    let sid = writing_as(&jojobot);
    seed(&memory, 128).await;
    let args = || json!({"kind": "list","sid": sid.clone(),"reship": true});
    let browse = json_of(&jojobot.call("recall", args()).await.expect("lists answer"));
    let pointer = &browse["objects"][0]["plan"];
    let how = pointer["how_to_read"]
        .as_str()
        .expect("a kind browse names the plan read");
    assert_eq!(how.lines().count(), 1);
    assert!(!how.contains("  "));
    for key in ["due", "overdue", "ready"] {
        assert!(
            pointer.get(key).is_none(),
            "a browse leaves {key} to the plan read"
        );
    }
    let explicit = json_of(
        &jojobot
            .call("recall", with_args(args(), json!({"keys": ["plan"]})))
            .await
            .expect("an explicit plan answers"),
    );
    let subject = json_of(
        &jojobot
            .call(
                "recall",
                with_args(
                    args(),
                    json!({"kind": null,"subject": numbered("list", "epsilon", 0)}),
                ),
            )
            .await
            .expect("a subject plan answers"),
    );
    assert_eq!(
        explicit["objects"][0]["plan"],
        subject["objects"][0]["plan"]
    );
    assert_eq!(subject["objects"][0]["plan"]["covers"], "2026-W45");
    for key in ["due", "overdue", "ready"] {
        assert!(subject["objects"][0]["plan"][key].is_array(), "{subject}");
    }
}

async fn list_browse_read_builds_stay_constant(key: Option<&str>) {
    use jojobot_domain::log::claims::State;
    let mut costs = Vec::new();
    // Both worlds keep all 720 entry targets; the added work is unlinked.
    for size in [1_024, 2_048] {
        let memory = Served::plain();
        let jojobot = handler_on_searching(&memory, Arc::new(SpySearch::default()));
        let sid = writing_as(&jojobot);
        seed(&memory, size).await;
        State::reset_read_builds();
        let answer = jojobot
            .call("recall", json!({"kind": "list","keys": key.map(|key| vec![key]),"ticks": (key == Some("ticks")).then_some(true),"sid": sid,"reship": true}))
            .await
            .expect("lists answer");
        costs.push(State::read_builds());
        let body = json_of(&answer);
        let first = &body["objects"][0];
        assert_eq!(first["id"], numbered("list", "epsilon", 0));
        if key.is_none() || key == Some("entries") {
            let entries = first["entries"].as_array().expect("list entries answer");
            assert_eq!(entries.len(), ENTRIES_PER_LIST);
            assert_eq!(entries[0]["linked"]["status"], "queued");
            assert_eq!(entries[0]["linked"]["handle"], numbered("work", "gamma", 0));
        }
        if key.is_none() || key == Some("progress") {
            assert_eq!(first["progress"]["of"], ENTRIES_PER_LIST);
            assert_eq!(first["progress"]["done"], ENTRIES_PER_LIST / 4);
        }
        if key == Some("ticks") {
            assert_eq!(first["ticks_total"], 0);
            assert_eq!(first["ticks"], serde_json::json!([]));
        }
    }
    assert_eq!(
        costs[0], costs[1],
        "{key:?}: unrelated work must not increase a fixed list browse's builds"
    );
}

#[tokio::test]
async fn kind_list_default_read_builds_stay_constant_when_unrelated_work_doubles() {
    list_browse_read_builds_stay_constant(None).await;
}

#[tokio::test]
async fn kind_list_entries_read_builds_stay_constant_when_unrelated_work_doubles() {
    list_browse_read_builds_stay_constant(Some("entries")).await;
}

#[tokio::test]
async fn kind_list_progress_read_builds_stay_constant_when_unrelated_work_doubles() {
    list_browse_read_builds_stay_constant(Some("progress")).await;
}

#[tokio::test]
async fn kind_list_ticks_read_builds_stay_constant_when_unrelated_work_doubles() {
    list_browse_read_builds_stay_constant(Some("ticks")).await;
}

#[tokio::test]
async fn explicit_list_plan_keeps_due_overdue_and_ready_work() {
    let memory = Served::plain();
    let jojobot = handler_on_searching(&memory, Arc::new(SpySearch::default()));
    let sid = writing_as(&jojobot);
    seed(&memory, 128).await;
    let day = "2026-11-02".parse().expect("a day");
    for (n, date) in [(0, "2026-11-04"), (1, "2026-11-01"), (2, "2026-11-05")] {
        let mut fact = build_new_fact(
            EntityId(numbered("work", "gamma", n)),
            "Gizmo decision day",
            day,
        );
        fact.fields.insert("decide_by".into(), date.into());
        fact.sets.insert("decide_by".into());
        let wrote = memory.writes.capture(fact).await;
        assert!(matches!(wrote, Ok(Guarded::Written(_))), "{wrote:?}");
    }
    let mut plans = Vec::new();
    for (subject, kind, keys) in [
        (
            None,
            Some("list".to_string()),
            Some(vec!["plan".to_string()]),
        ),
        (Some(numbered("list", "epsilon", 0)), None, None),
        (
            Some(numbered("list", "epsilon", 0)),
            Some("list".into()),
            None,
        ),
    ] {
        let body = json_of(
            &jojobot
                .call("recall", json!({"subject": subject,"kind": kind,"keys": keys,"sid": sid.clone(),"reship": true}))
                .await
                .expect("the explicit plan answers"),
        );
        let plan = &body["objects"][0]["plan"];
        assert_eq!(plan["due"][0]["handle"], numbered("work", "gamma", 0));
        assert_eq!(plan["due"][0]["due_on"], "2026-11-04");
        assert_eq!(plan["overdue"][0]["handle"], numbered("work", "gamma", 1));
        assert_eq!(plan["overdue"][0]["due_on"], "2026-11-01");
        assert_eq!(plan["overdue"][0]["overdue_by_days"], 1);
        let ready: Vec<_> = plan["ready"]
            .as_array()
            .expect("ready work answers")
            .iter()
            .map(|item| item["handle"].as_str().expect("a handle"))
            .collect();
        assert!(
            ready.contains(&numbered("work", "gamma", 0).as_str()),
            "{plan}"
        );
        assert!(
            ready.contains(&numbered("work", "gamma", 1).as_str()),
            "{plan}"
        );
        assert!(
            !ready.contains(&numbered("work", "gamma", 2).as_str()),
            "{plan}"
        );
        assert_eq!(plan["due"].as_array().expect("due work").len(), 1);
        assert_eq!(plan["overdue"].as_array().expect("overdue work").len(), 1);
        plans.push(plan.clone());
    }
    assert!(plans.windows(2).all(|pair| pair[0] == pair[1]), "{plans:?}");
}

/// **A plan reads whole only what can be in it**: a thing that owes nothing by
/// the last day of the period is dropped on its kind and fields, and its
/// document is never read.
#[tokio::test]
async fn a_list_plan_reads_no_document_of_a_thing_that_owes_nothing() {
    let memory = Served::plain();
    let mut jojobot = handler_on_searching(&memory, Arc::new(SpySearch::default()));
    let sid = writing_as(&jojobot);
    seed(&memory, 128).await;
    let owes_nothing = numbered("work", "gamma", 50);
    let read = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (counted, asked) = (read.clone(), owes_nothing.clone());
    jojobot.reads = jojobot
        .reads
        .clone()
        .with_subject_fault(move |name, subject| {
            if name == "recall" && subject == asked {
                counted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            Ok(())
        });

    let body = json_of(
        &jojobot
            .call(
                "recall",
                json!({"subject": numbered("list", "epsilon", 0), "sid": sid, "reship": true}),
            )
            .await
            .expect("the plan answers"),
    );

    assert!(body["objects"][0]["plan"].is_object(), "{body}");
    assert_eq!(read.load(std::sync::atomic::Ordering::Relaxed), 0);
}

/// **A named thing with a filter on its records reads that thing alone**: its
/// claims are on its own page, so no other thing's document can change the
/// answer.
#[tokio::test]
async fn a_record_filter_on_a_named_thing_reads_no_other_document() {
    let memory = Served::plain();
    let mut jojobot = handler_on_searching(&memory, Arc::new(SpySearch::default()));
    let sid = writing_as(&jojobot);
    let world = seed(&memory, 128).await;
    let day = "2026-11-02".parse().expect("a day");
    let mut fact = build_new_fact(EntityId(world.subject.clone()), "Gizmo hand-off note", day);
    fact.fields.insert("purpose".into(), "hand-off".into());
    let wrote = memory.writes.capture(fact).await;
    assert!(matches!(wrote, Ok(Guarded::Written(_))), "{wrote:?}");
    let other = numbered("work", "gamma", 50);
    let read = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (counted, asked) = (read.clone(), other.clone());
    jojobot.reads = jojobot
        .reads
        .clone()
        .with_subject_fault(move |name, subject| {
            if name == "recall" && subject == asked {
                counted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            Ok(())
        });

    let body = json_of(
        &jojobot
            .call(
                "recall",
                json!({
                    "subject": world.subject.clone(),
                    "fields": [{"key": "purpose", "value": "hand-off", "scope": "record"}],
                    "facts": true,
                    "sid": sid,
                    "reship": true,
                }),
            )
            .await
            .expect("the filtered read answers"),
    );

    assert!(body.to_string().contains("Gizmo hand-off note"), "{body}");
    assert_eq!(read.load(std::sync::atomic::Ordering::Relaxed), 0);
}

/// A walk over every piece of work, which reads the whole selection.
fn walk_of_the_work(sid: &str, offset: Option<u32>) -> serde_json::Value {
    json!({
        "kind": "work",
        // No work draws a location edge, so no object carries anything
        // reached, which would be served whole whatever the session holds.
        "follow": {"shape": "location"},
        "offset": offset,
        "sid": sid,
    })
}

/// **A page past the last object is not an empty selection**: it says it is past
/// the end, and does not say what it looked through.
#[tokio::test]
async fn a_walk_read_past_its_end_is_not_answered_as_an_empty_selection() {
    let memory = Served::plain();
    let jojobot = handler_on_searching(&memory, Arc::new(SpySearch::default()));
    let sid = writing_as(&jojobot);
    seed(&memory, 8).await;

    let body = json_of(
        &jojobot
            .call("recall", walk_of_the_work(&sid, Some(10_000)))
            .await
            .expect("the walk answers"),
    );

    assert!(body["past_the_end"].is_string(), "{body}");
    assert!(body.get("searched").is_none(), "{body}");
}

/// **A page holds more of what the session already holds**, which is served as
/// its handle alone.
#[tokio::test]
async fn a_walk_read_again_serves_more_things_to_a_page() {
    let memory = Served::plain();
    let jojobot = handler_on_searching(&memory, Arc::new(SpySearch::default()));
    let sid = writing_as(&jojobot);
    seed(&memory, 512).await;
    let page = async || {
        let answer = jojobot
            .call("recall", walk_of_the_work(&sid, None))
            .await
            .expect("the walk answers");
        // Delivered as the surface delivers it, which is what records it as held.
        let body = crate::harness::delivered(&jojobot, answer, Some(&sid), "recall").await;
        body["objects"].as_array().expect("objects").len()
    };

    let first = page().await;
    let again = page().await;

    // By a quarter: a window read for whole things holds only the one or two
    // past its page.
    assert!(again > first + first / 4, "{first} then {again}");
}

/// **A walk out of one thing reads what that thing links to and nothing else**:
/// its own claims name every thing it can reach in one hop.
#[tokio::test]
async fn a_walk_out_of_a_named_thing_reads_no_document_it_cannot_reach() {
    let memory = Served::plain();
    let mut jojobot = handler_on_searching(&memory, Arc::new(SpySearch::default()));
    let sid = writing_as(&jojobot);
    let world = seed(&memory, 128).await;
    let target = numbered("work", "gamma", 40);
    let day = "2026-11-02".parse().expect("a day");
    let fact = build_new_fact(EntityId(world.subject.clone()), "Gizmo hand-off note", day)
        .with_edge(Some(Edge {
            shape: EdgeShape::Connection,
            object: EntityId(target.clone()),
        }));
    let wrote = memory.writes.capture(fact).await;
    assert!(matches!(wrote, Ok(Guarded::Written(_))), "{wrote:?}");
    let other = numbered("work", "gamma", 50);
    let read = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (counted, asked) = (read.clone(), other.clone());
    jojobot.reads = jojobot
        .reads
        .clone()
        .with_subject_fault(move |name, subject| {
            if matches!(name, "recall" | "scan_entity") && subject == asked {
                counted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            Ok(())
        });

    let asked = json!({
        "subject": world.subject,
        "follow": {"direction": "out"},
        "sid": sid,
        "reship": true,
    });
    let body = json_of(
        &jojobot
            .call("recall", asked)
            .await
            .expect("the walk answers"),
    );

    let connected = body["objects"][0]["connected"].to_string();
    assert!(connected.contains(&target), "{body}");
    assert!(!connected.contains(&other), "{body}");
    assert_eq!(read.load(std::sync::atomic::Ordering::Relaxed), 0);
}
