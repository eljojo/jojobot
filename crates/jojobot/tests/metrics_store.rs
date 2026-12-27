//! Store failures as the metrics endpoint reports them.

use jojobot_domain::testing::*;
use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::http::Request;
use jojobot::metrics::{Metrics, Ports, router};
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity};
use jojobot_domain::session::Sid;
use tower::ServiceExt;

/// The ports of a scrape over a fresh world.
async fn ports() -> Ports {
    let world =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    Ports {
        clock: jojobot_domain::clock::Clock::default(),
        sessions: world.sessions.clone(),
    }
}

async fn scrape(metrics: Arc<Metrics>, ports: Ports) -> String {
    let response = router(metrics, ports)
        .oneshot(
            Request::builder()
                .uri("/metrics")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("the metrics endpoint answers");
    assert_eq!(response.status(), 200);
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    openmetrics_parser::openmetrics::parse_openmetrics(&text)
        .unwrap_or_else(|error| panic!("the scrape parses: {error}\n{text}"));
    text
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[tokio::test]
async fn process_memory_is_on_each_metrics_scrape() {
    let metrics = Arc::new(Metrics::new());
    let ports = ports().await;
    for _ in 0..2 {
        let text = scrape(metrics.clone(), ports.clone()).await;
        assert!(
            sample(&text, "process_resident_memory_bytes", &[]).is_some_and(|bytes| bytes > 0.0),
            "resident bytes on every scrape: {text}"
        );
        // The heap series are the binary's, read from the allocator it installs; a
        // library scrape with no reader has neither (metrics.rs of the binary's tests).
        assert!(
            sample(&text, "process_heap_in_use_bytes", &[]).is_none(),
            "a library registered a heap series with no allocator to read: {text}"
        );
    }
}

#[tokio::test]
async fn metrics_store_mailbox_labels_name_a_shipped_owner_and_no_other() {
    let world =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    for owner in [
        "bot:assistant",
        "bot:defrag",
        "bot:quartzite",
        "person:milhouse",
    ] {
        world
            .writes
            .add_entity(NewEntity::new(
                EntityId(owner.into()),
                owner.split(':').next_back().unwrap(),
                "fixture",
            ))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let instance = EntityId("topic:instance".into());
    let made = world
        .writes
        .add_entity(NewEntity::new(instance.clone(), "This instance", "fixture"))
        .await;
    made.unwrap().written().unwrap();
    let mut naming = build_new_fact(
        instance,
        "who the operator is",
        jiff::civil::date(2026, 3, 4),
    )
    .with_fields([("operator".to_string(), "person:milhouse".to_string())].into())
    .with_sets(["operator".to_string()].into());
    naming.provenance = jojobot_domain::memory::Provenance::Testimony;
    world
        .writes
        .capture(naming)
        .await
        .unwrap()
        .written()
        .unwrap();
    let person = EntityId("person:milhouse".into());
    let word = build_new_message(
        person,
        "the marble is back",
        "jojobot",
        jiff::Timestamp::UNIX_EPOCH,
    );
    world.mail.leave(word).await;
    let metrics = Arc::new(Metrics::new());
    metrics.watch_reads(world.reads.clone());
    let text = scrape(
        metrics,
        Ports {
            clock: jojobot_domain::clock::Clock::default(),
            sessions: world.sessions.clone(),
        },
    )
    .await;

    assert!(
        !text.contains("quartzite"),
        "the name of a bot a caller made must not become a label"
    );
    for mailbox in ["assistant", "defrag", "operator"] {
        for state in ["new", "read", "processed"] {
            assert_eq!(
                sample(
                    &text,
                    "jojobot_mail_messages",
                    &[("mailbox", mailbox), ("state", state)]
                ),
                Some(if (mailbox, state) == ("operator", "new") {
                    1.0
                } else {
                    0.0
                }),
                "missing bounded mailbox label {mailbox}/{state}"
            );
        }
    }
}

/// Each rail, and the operations the fixture makes on it: each once to its end and once
/// over a store that cannot answer.
const STORE_CALLS: &[(&str, &str)] = &[
    ("teachings", "has_contact"),
    ("memory", "write"),
    ("mailboxes", "write"),
    ("sessions", "read"),
    ("sessions", "write"),
    ("requests", "lookup"),
    ("requests", "fill"),
];

/// The key of a use of `id`.
fn a_spent(id: &jojobot_domain::request::RequestId) -> jojobot_domain::request::events::RequestKey {
    let actor = jojobot_domain::log::ObjectId("k1".into());
    jojobot_domain::request::events::RequestKey {
        actor,
        id: id.clone(),
        generation: 1,
    }
}

/// A session write that decides nothing or is refused, through `door`.
async fn session_write(
    door: &jojobot_domain::log::sessions::Sessions,
    refused: bool,
) -> Result<(), jojobot_domain::session::SessionError> {
    use jojobot_domain::log::command::Prepared;
    use jojobot_domain::log::projection::Member;
    use jojobot_domain::session::SessionError;

    door.log()
        .execute(
            None,
            jiff::Timestamp::UNIX_EPOCH,
            Member::Sessions,
            move |_| {
                if refused {
                    Err(SessionError::UnknownSession {
                        attempted: "hmr1".into(),
                    })
                } else {
                    Ok(Prepared::nothing(()))
                }
            },
        )
        .await
}

/// Both successful and failed calls pass through the assembly's observation
/// boundary. A State that cannot be lent and an unsettled append reproduce real
/// adapter errors without a server.
async fn observed_calls() -> String {
    use jojobot_domain::log::watch::Watched;
    use jojobot_domain::request::RequestId;
    use jojobot_domain::teaching::Teachings;

    let metrics = Arc::new(Metrics::new());
    let observation = Watched::by(metrics.clone());
    let memory =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let teachings = jojobot_adapters::teaching_log::LoggedTeachings::on_writer(memory.writer())
        .watched_by(observation.clone());
    let sid = Sid("hmr1".into());
    assert!(!teachings.has_contact(&sid, "quartzite").await.unwrap());
    use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
    let log = InMemoryLog::default();
    let failed = jojobot_adapters::teaching_log::LoggedTeachings::open(Arc::new(log.clone()))
        .await
        .unwrap();
    log.inject(Fault::DelayedCommit).await;
    assert!(
        failed
            .first_contact(&sid, "quartzite", jiff::Timestamp::UNIX_EPOCH)
            .await
            .is_err()
    );
    assert!(
        failed
            .watched_by(observation.clone())
            .has_contact(&sid, "quartzite")
            .await
            .is_err()
    );
    log.finish_delayed(false).await;

    let marge = EntityId("bot:marge".into());
    for (writes, answers) in [
        (memory.writes.clone(), true),
        (
            jojobot_domain::log::testing::unsettled_writes(jojobot_domain::log::LogError::Store(
                "the writer is gone".into(),
            )),
            false,
        ),
    ] {
        let made = writes
            .watched_by(observation.clone())
            .add_entity(NewEntity::new(marge.clone(), "Marge", "fixture"))
            .await;
        assert_eq!(made.is_ok_and(|made| made.written().is_some()), answers);
    }
    let gone = jojobot_domain::log::testing::unsettled_writes(
        jojobot_domain::log::LogError::Store("the writer is gone".into()),
    );
    for (writes, answers) in [(memory.writes.clone(), true), (gone.clone(), false)] {
        let mail = jojobot_domain::log::mail::testing::Mail {
            reads: memory.reads.clone(),
            writes: writes.watched_by(observation.clone()),
        };
        let word = build_new_message(
            marge.clone(),
            "a word",
            "jojobot",
            jiff::Timestamp::UNIX_EPOCH,
        );
        assert_eq!(mail.try_leave(word).await.is_ok(), answers);
    }
    for (sessions, answers) in [
        (memory.sessions.clone(), true),
        (jojobot_domain::log::testing::unlent_sessions(), false),
    ] {
        let sessions = sessions.watched_by(observation.clone());
        assert_eq!(sessions.read(|_| ()).is_some(), answers);
        assert_eq!(session_write(&sessions, false).await.is_ok(), answers);
    }

    let id = RequestId::parse("hmr1").unwrap();
    for (writes, answers) in [(memory.writes.clone(), true), (gone, false)] {
        let writes = writes.watched_by(observation.clone());
        assert_eq!(writes.spent(&marge, &id).await.is_ok(), answers);
        let kept = writes.keep_answer(a_spent(&id), "marble".into()).await;
        assert_eq!(kept.is_ok(), answers);
    }

    scrape(
        metrics,
        Ports {
            clock: jojobot_domain::clock::Clock::default(),
            sessions: memory.sessions.clone(),
        },
    )
    .await
}

fn sample(text: &str, name: &str, labels: &[(&str, &str)]) -> Option<f64> {
    text.lines()
        .find(|line| {
            if labels.is_empty() {
                line.starts_with(&format!("{name} "))
            } else {
                line.starts_with(&format!("{name}{{"))
                    && labels
                        .iter()
                        .all(|(key, value)| line.contains(&format!("{key}=\"{value}\"")))
            }
        })
        .and_then(|line| line.split_whitespace().last()?.parse().ok())
}

#[tokio::test]
async fn metrics_store_observer_counts_errors_on_every_store_rail() {
    let text = observed_calls().await;
    for (rail, operation) in STORE_CALLS {
        assert_eq!(
            sample(
                &text,
                "jojobot_store_operation_errors_total",
                &[
                    ("rail", rail),
                    ("operation", operation),
                    ("outcome", "store_error"),
                ]
            ),
            Some(1.0),
            "{rail}.{operation}: {text}"
        );
        for outcome in ["ok", "refused"] {
            assert_eq!(
                sample(
                    &text,
                    "jojobot_store_operation_errors_total",
                    &[
                        ("rail", rail),
                        ("operation", operation),
                        ("outcome", outcome),
                    ]
                ),
                None,
                "{rail}.{operation}: {text}"
            );
        }
    }
}

/// Each operation the fixture makes on `rail` is timed once at each of its two ends.
async fn each_operation_is_timed_once(rail: &str) {
    let text = observed_calls().await;
    let calls: Vec<_> = STORE_CALLS.iter().filter(|(on, _)| *on == rail).collect();
    assert!(!calls.is_empty(), "the fixture calls {rail}");
    for (rail, operation) in calls {
        for outcome in ["ok", "store_error"] {
            let labels = [
                ("rail", *rail),
                ("operation", *operation),
                ("outcome", outcome),
            ];
            assert_eq!(
                sample(
                    &text,
                    "jojobot_store_operation_duration_seconds_count",
                    &labels
                ),
                Some(1.0),
                "{rail}.{operation} {outcome}: {text}"
            );
            assert!(
                sample(
                    &text,
                    "jojobot_store_operation_duration_seconds_sum",
                    &labels
                )
                .is_some_and(|elapsed| elapsed > 0.0),
                "{rail}.{operation} {outcome}: {text}"
            );
        }
    }
}

#[tokio::test]
async fn metrics_store_observer_times_the_teachings_rail() {
    each_operation_is_timed_once("teachings").await;
}

#[tokio::test]
async fn metrics_store_observer_times_the_memory_rail() {
    each_operation_is_timed_once("memory").await;
}

#[tokio::test]
async fn metrics_store_observer_times_the_mailboxes_rail() {
    each_operation_is_timed_once("mailboxes").await;
}

#[tokio::test]
async fn metrics_store_observer_times_the_sessions_rail() {
    each_operation_is_timed_once("sessions").await;
}

#[tokio::test]
async fn metrics_store_observer_times_the_requests_rail() {
    each_operation_is_timed_once("requests").await;
}

/// A write the family refuses is a refusal on the rail, and no store error.
#[tokio::test]
async fn metrics_store_observer_tells_a_refused_write_from_a_store_error() {
    let metrics = Arc::new(Metrics::new());
    let observation = jojobot_domain::log::watch::Watched::by(metrics.clone());
    let sessions = ports().await.sessions.watched_by(observation);
    session_write(&sessions, true)
        .await
        .expect_err("the write is refused");
    let text = scrape(metrics, ports().await).await;
    let ends = ["ok", "refused", "store_error"].map(|outcome| {
        sample(
            &text,
            "jojobot_store_operation_duration_seconds_count",
            &[
                ("rail", "sessions"),
                ("operation", "write"),
                ("outcome", outcome),
            ],
        )
    });
    assert_eq!(ends, [None, Some(1.0), None], "{text}");
}

#[tokio::test]
async fn metrics_store_first_contact_keeps_its_inner_lookup_untimed() {
    use jojobot_domain::teaching::Teachings;
    let metrics = Arc::new(Metrics::new());
    let ledger = jojobot_adapters::teaching_log::LoggedTeachings::open(Arc::new(
        jojobot_domain::log::testing::InMemoryLog::default(),
    ))
    .await
    .unwrap();
    let ledger = ledger.watched_by(jojobot_domain::log::watch::Watched::by(metrics.clone()));
    let sid = Sid("hmr1".into());
    for expected in [true, false] {
        assert_eq!(
            ledger
                .first_contact(&sid, "quartzite", jiff::Timestamp::UNIX_EPOCH)
                .await
                .unwrap(),
            expected
        );
    }
    let text = scrape(metrics.clone(), ports().await).await;
    assert_eq!(
        timed(&text, "teachings", "first_contact"),
        [Some(2.0), None, None]
    );
    assert_eq!(timed(&text, "teachings", "has_contact"), [None, None, None]);
    assert!(ledger.has_contact(&sid, "quartzite").await.unwrap());
    let text = scrape(metrics, ports().await).await;
    assert_eq!(
        timed(&text, "teachings", "has_contact"),
        [Some(1.0), None, None]
    );
}

/// How many operations of `rail` were timed at each end: ok, refused, store error.
fn timed(text: &str, rail: &str, operation: &str) -> [Option<f64>; 3] {
    ["ok", "refused", "store_error"].map(|outcome| {
        sample(
            text,
            "jojobot_store_operation_duration_seconds_count",
            &[
                ("rail", rail),
                ("operation", operation),
                ("outcome", outcome),
            ],
        )
    })
}

/// **An outcome nobody can tell and a write that collided are store errors, never
/// refusals.** The caller did nothing wrong, and a reader of the store errors alone would not
/// see the outage or the contention.
#[tokio::test]
async fn metrics_store_observer_counts_an_unknown_outcome_and_a_conflict_as_store_errors() {
    use jojobot_domain::log::LogError;
    use jojobot_domain::log::testing::unsettled_writes;
    use jojobot_domain::request::RequestId;

    let world =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let marge = EntityId("bot:marge".into());
    let id = RequestId::parse("hmr1").unwrap();
    let mut miscounted = Vec::new();
    for error in [LogError::Indeterminate, LogError::Conflict] {
        let metrics = Arc::new(Metrics::new());
        let observation = jojobot_domain::log::watch::Watched::by(metrics.clone());

        let conflict = error == LogError::Conflict;
        let writes = unsettled_writes(error.clone()).watched_by(observation.clone());
        let made = writes
            .add_entity(NewEntity::new(marge.clone(), "Marge", "fixture"))
            .await;
        assert!(
            match conflict {
                true => matches!(made, Err(MemoryError::Conflict)),
                false => matches!(made, Err(MemoryError::Indeterminate)),
            },
            "{error:?}: {made:?}"
        );

        assert!(writes.spent(&marge, &id).await.is_err());
        assert!(
            writes
                .keep_answer(a_spent(&id), "marble".into())
                .await
                .is_err()
        );
        let mail = jojobot_domain::log::mail::testing::Mail {
            reads: world.reads.clone(),
            writes,
        };
        let word = build_new_message(
            marge.clone(),
            "a word",
            "jojobot",
            jiff::Timestamp::UNIX_EPOCH,
        );
        assert!(mail.try_leave(word).await.is_err());

        let text = scrape(metrics, ports().await).await;
        for (rail, operation) in [
            ("memory", "write"),
            ("mailboxes", "write"),
            ("requests", "lookup"),
            ("requests", "fill"),
        ] {
            let ends = timed(&text, rail, operation);
            if ends != [None, None, Some(1.0)] {
                miscounted.push((error.clone(), rail, operation, ends));
            }
        }
    }
    assert!(miscounted.is_empty(), "{miscounted:?}");
}

/// **Each read of a message by its owner is one act on mail**, counted as one write, also when
/// the message was taken before and nothing changes.
#[tokio::test]
async fn metrics_store_observer_counts_one_read_of_a_mailbox_once() {
    let memory =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let marge = EntityId("bot:marge".into());
    let made = memory
        .writes
        .add_entity(NewEntity::new(marge.clone(), "Marge", "fixture"))
        .await;
    made.unwrap().written().unwrap();
    let word = build_new_message(
        marge,
        "the marble is back",
        "jojobot",
        jiff::Timestamp::UNIX_EPOCH,
    );
    let left = memory.mail.leave(word).await;

    let metrics = Arc::new(Metrics::new());
    let watched = jojobot_domain::log::watch::Watched::by(metrics.clone());
    let writes = memory.writes.clone().watched_by(watched);
    let mail = jojobot_domain::log::mail::testing::Mail {
        writes,
        ..memory.mail.clone()
    };
    for (seen_before, acts) in [(false, 1.0), (true, 2.0)] {
        assert_eq!(mail.read(&left.id).await.seen_before, seen_before);
        let text = scrape(metrics.clone(), ports().await).await;
        assert_eq!(timed(&text, "mailboxes", "write"), [Some(acts), None, None]);
        assert_eq!(timed(&text, "mailboxes", "read"), [None, None, None]);
    }
}

/// **A mail write that is refused, or that changes nothing, is counted as a write too.** The
/// pair is the case above, where the write lands.
#[tokio::test]
async fn metrics_store_a_mail_write_that_is_refused_or_changes_nothing_is_counted() {
    use jojobot_domain::mailbox::{MessageId, TakenBy};
    let memory =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let marge = EntityId("bot:marge".into());
    let made = memory
        .writes
        .add_entity(NewEntity::new(marge.clone(), "Marge", "fixture"))
        .await;
    made.unwrap().written().unwrap();
    let metrics = Arc::new(Metrics::new());
    let watched = jojobot_domain::log::watch::Watched::by(metrics.clone());
    let writes = memory.writes.clone().watched_by(watched);
    let by = || jojobot_domain::actor::Actor::System("jojobot".into());

    let nobody = writes
        .mail(by(), None, |post, at| {
            post.read_one(&MessageId("m9".into()), at)
        })
        .await;
    assert!(nobody.is_err(), "{nobody:?}");
    let empty = writes
        .mail(by(), None, move |post, at| {
            post.read_all(&marge, TakenBy::Reading, at)
        })
        .await;
    assert!(empty.expect("an empty box reads").messages.is_empty());

    let text = scrape(metrics.clone(), ports().await).await;
    assert_eq!(
        timed(&text, "mailboxes", "write"),
        [Some(1.0), Some(1.0), None],
        "{text}"
    );
}

/// **The per-verb timing is the one that times a memory verb.** The mcp layer times every
/// verb it answers, whatever sits beneath it, and a memory verb's read of the claims State
/// is on no store rail. One call of `recall` is counted and timed under its
/// verb.
#[tokio::test]
async fn metrics_store_times_each_verb_the_mcp_layer_answers() {
    use jojobot_mcp::observe::{CallEnd, CallObserver};
    let metrics = Arc::new(Metrics::new());
    metrics.call_answered("recall", CallEnd::Answered, "", Duration::from_millis(5));
    let text = scrape(metrics, ports().await).await;
    assert_eq!(
        sample(
            &text,
            "jojobot_mcp_call_duration_seconds_count",
            &[("verb", "recall")]
        ),
        Some(1.0),
        "{text}"
    );
    assert!(
        sample(
            &text,
            "jojobot_mcp_call_duration_seconds_sum",
            &[("verb", "recall")]
        )
        .is_some_and(|elapsed| elapsed > 0.0),
        "{text}"
    );
}

#[tokio::test]
async fn metrics_store_observer_labels_are_closed_and_carry_no_record_data() {
    let text = observed_calls().await;
    let exposition = openmetrics_parser::openmetrics::parse_openmetrics(&text).unwrap();
    let mut count = 0;
    for (family, metrics) in &exposition.families {
        if !family.starts_with("jojobot_store_operation") {
            continue;
        }
        for metric in metrics.iter_samples() {
            let labels: std::collections::BTreeMap<_, _> = metric
                .get_labelset()
                .unwrap()
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            let rail = labels.get("rail").expect("a rail label");
            let operation = labels.get("operation").expect("an operation label");
            assert!(
                STORE_CALLS.contains(&(rail.as_str(), operation.as_str())),
                "{family}: {labels:?}"
            );
            for (key, value) in labels {
                assert!(
                    ![
                        "milhouse",
                        "marge",
                        "hmr1",
                        "marble",
                        "quartzite",
                        "localhost"
                    ]
                    .iter()
                    .any(|word| value.contains(word)),
                    "{family}: {key}={value}"
                );
                assert!(
                    matches!(key.as_str(), "rail" | "operation")
                        || (key == "outcome"
                            && matches!(value.as_str(), "ok" | "store_error" | "refused"))
                        || (key == "le" && (value == "+Inf" || value.parse::<f64>().is_ok())),
                    "{family}: {key}={value}"
                );
            }
            count += 1;
        }
    }
    assert!(
        count > 0,
        "the store observations reached the scrape: {text}"
    );
}

fn live(text: &str) -> Option<f64> {
    text.lines()
        .find(|line| line.starts_with("jojobot_sessions_live"))
        .and_then(|line| line.split_whitespace().last()?.parse().ok())
}

/// A failed first read is unknown, and a failed later read cannot keep the
/// previous live count. Recovery serves the count again through the same route.
#[tokio::test]
async fn metrics_store_failed_session_refresh_clears_the_previous_sample() {
    use jojobot_domain::log::RunId;
    use jojobot_domain::log::sessions::Begin;

    let world =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    world
        .writes
        .add_entity(NewEntity::new(
            EntityId("bot:marge".into()),
            "Marge",
            "fixture",
        ))
        .await
        .expect("the bot is added");
    // A run that began long ago and never wrote reads as abandoned, so it began now.
    let at = jiff::Timestamp::now();
    world
        .sessions
        .begin(
            Begin {
                run: RunId("hmr1".into()),
                bot: EntityId("bot:marge".into()),
                focus: "working".into(),
                started_at: at,
                timezone: None,
                started_on: None,
                charter_told: None,
            },
            at,
        )
        .await
        .expect("one live run");
    let ports = Ports {
        clock: jojobot_domain::clock::Clock::default(),
        sessions: world.sessions.clone(),
    };
    let failed = Ports {
        clock: jojobot_domain::clock::Clock::default(),
        sessions: jojobot_domain::log::testing::unlent_sessions(),
        ..ports.clone()
    };
    let metrics = Arc::new(Metrics::new().refreshing_every(Duration::ZERO));
    let first_failed = scrape(metrics.clone(), failed.clone()).await;
    let healthy = scrape(metrics.clone(), ports.clone()).await;
    let later_failed = scrape(metrics.clone(), failed).await;
    let recovered = scrape(metrics, ports).await;
    assert_eq!(
        [
            live(&first_failed),
            live(&healthy),
            live(&later_failed),
            live(&recovered)
        ],
        [None, Some(1.0), None, Some(1.0)],
        "failed refreshes must not report a default zero or the previous count"
    );
    assert!(
        later_failed.lines().any(|line| {
            line.starts_with("jojobot_scrape_read_ok{read=\"sessions\"}") && line.ends_with(" 0")
        }),
        "{later_failed}"
    );
}

/// **A run stored active that went quiet is not live.** The count reads each run as every other
/// reader does, so a run with no beat for a day is left out and a fresh one is counted.
#[tokio::test]
async fn metrics_store_live_sessions_leave_out_a_quiet_run() {
    use jojobot_domain::log::RunId;
    use jojobot_domain::log::sessions::Begin;

    let world =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    world
        .writes
        .add_entity(NewEntity::new(
            EntityId("bot:marge".into()),
            "Marge",
            "fixture",
        ))
        .await
        .expect("the bot is added");
    let now = jiff::Timestamp::now();
    // Both runs state the same day; the first began four days before it, so it is quiet by that
    // day, and the clock is no part of it.
    let stated = jiff::civil::date(2026, 3, 5);
    for (run, began_on) in [("hmr1", jiff::civil::date(2026, 3, 1)), ("hmr2", stated)] {
        let began = now;
        world
            .sessions
            .begin(
                Begin {
                    run: RunId(run.into()),
                    bot: EntityId("bot:marge".into()),
                    focus: "working".into(),
                    started_at: began,
                    timezone: None,
                    started_on: Some(began_on),
                    charter_told: None,
                },
                began,
            )
            .await
            .expect("the run begins");
        world
            .sessions
            .stated_day(&RunId(run.into()), stated, began)
            .await
            .expect("the run states its day");
    }
    let ports = Ports {
        clock: jojobot_domain::clock::Clock::default(),
        sessions: world.sessions.clone(),
    };
    let text = scrape(Arc::new(Metrics::new()), ports).await;
    assert_eq!(live(&text), Some(1.0), "{text}");
}

/// **Every reason a boot can skip a snapshot has a line on /metrics**, at zero when
/// none was skipped, so a deploy whose boot replayed from zero is seen by a scraper
/// as a number that moved and not as a line that appeared.
#[tokio::test]
async fn every_reason_a_boot_skips_a_snapshot_is_on_the_scrape() {
    let text = scrape(Arc::new(Metrics::new()), ports().await).await;
    for (reason, _) in jojobot_adapters::log_snapshot::skip_counts() {
        assert!(
            sample(&text, "jojobot_snapshot_skips", &[("reason", reason)]).is_some(),
            "no line for the skip reason {reason}:\n{text}"
        );
    }
}
