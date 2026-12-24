//! Store failures as the metrics endpoint reports them.

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::http::Request;
use jojobot::metrics::{Metrics, Ports, router};
use jojobot_domain::mailbox::MailboxName;
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity};
use jojobot_domain::session::Sid;
use tower::ServiceExt;

async fn mail_fixture() -> Arc<jojobot_domain::log::mail::Mail> {
    let world =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    world.mail.clone()
}

/// The ports of a scrape over a fresh world.
async fn ports() -> Ports {
    let mailboxes = mail_fixture().await;
    Ports {
        clock: jojobot_domain::clock::Clock::default(),
        sessions: mailboxes.sessions(),
        mailboxes,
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
async fn metrics_store_mailbox_labels_use_the_shipped_owner_not_the_stored_name() {
    let world =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let mailboxes = world.mail.clone();
    for (name, owner) in [
        ("quartzite", "bot:assistant"),
        ("defrag", "bot:defrag"),
        ("person-milhouse", "person:milhouse"),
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
        mailboxes
            .create_mailbox(&MailboxName(name.into()), &EntityId(owner.into()), None)
            .await
            .unwrap()
            .written()
            .expect("the stored name and owner are accepted independently");
    }
    let text = scrape(
        Arc::new(Metrics::new()),
        Ports {
            clock: jojobot_domain::clock::Clock::default(),
            sessions: mailboxes.sessions(),
            mailboxes,
        },
    )
    .await;

    assert!(
        !text.contains("quartzite"),
        "stored names must not become labels"
    );
    for mailbox in ["assistant", "defrag", "operator"] {
        for state in ["new", "read", "processed"] {
            assert_eq!(
                sample(
                    &text,
                    "jojobot_mail_messages",
                    &[("mailbox", mailbox), ("state", state)]
                ),
                Some(0.0),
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
    ("mailboxes", "read"),
    ("mailboxes", "write"),
    ("sessions", "read"),
    ("sessions", "write"),
    ("requests", "lookup"),
    ("requests", "parts"),
    ("requests", "fill"),
    ("requests", "finish"),
];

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
                    Ok(Prepared::nothing(((), String::new())))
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
    use jojobot_domain::request::{Receipt, Request as Asked, RequestId};
    use jojobot_domain::teaching::Teachings;

    let metrics = Arc::new(Metrics::new());
    let observation = Watched::by(metrics.clone());
    let memory =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let mailboxes = memory.mail.clone();
    let teachings = jojobot_adapters::teaching_log::LoggedTeachings::on_writer(memory.writer())
        .watched_by(observation.clone());
    let sid = Sid("hmr1".into());
    assert!(!teachings.has_contact(&sid, "quartzite").await.unwrap());
    use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
    let log = InMemoryLog::default();
    let failed = jojobot_adapters::teaching_log::LoggedTeachings::open(Arc::new(log.clone()), &[])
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
    for (mail, answers) in [
        ((*memory.mail).clone(), true),
        (jojobot_domain::log::testing::unlent_mail(), false),
    ] {
        let mail = mail.watched_by(observation.clone());
        assert_eq!(mail.list_mailboxes().await.is_ok(), answers);
        assert_eq!(
            mail.create_mailbox(&MailboxName("quartzite".into()), &marge, None)
                .await
                .is_ok(),
            answers
        );
        let sessions = mail.sessions();
        assert_eq!(sessions.read(|_| ()).is_some(), answers);
        assert_eq!(session_write(&sessions, false).await.is_ok(), answers);
    }

    let asked = Receipt {
        request: Asked {
            bot: marge.clone(),
            id: RequestId::parse("hmr1").unwrap(),
            verb: "capture".into(),
            digest: "marble".into(),
        },
        key: None,
    };
    for (ledger, answers) in [
        ((*memory.requests()).clone(), true),
        (jojobot_domain::log::testing::unlent_requests(), false),
    ] {
        let ledger = ledger.watched_by(observation.clone());
        let id = &asked.request.id;
        assert_eq!(ledger.lookup(&marge, id).await.is_ok(), answers);
        assert_eq!(ledger.parts(&marge, id).await.is_ok(), answers);
        assert_eq!(ledger.fill(&asked, "marble").await.is_ok(), answers);
        assert_eq!(ledger.finish(&asked, "marble").await.is_ok(), answers);
    }

    scrape(
        metrics,
        Ports {
            clock: jojobot_domain::clock::Clock::default(),
            sessions: mailboxes.sessions(),
            mailboxes,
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
    let mail = (*mail_fixture().await)
        .clone()
        .watched_by(observation.clone());
    session_write(&mail.sessions(), true)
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
    let ledger = jojobot_adapters::teaching_log::LoggedTeachings::open(
        Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
        &[],
    )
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
    use jojobot_domain::log::testing::{unsettled_mail, unsettled_requests, unsettled_writes};
    use jojobot_domain::mailbox::MailboxError;
    use jojobot_domain::request::{Receipt, Request as Asked, RequestId};
    use jojobot_domain::session::SessionError;

    let marge = EntityId("bot:marge".into());
    let asked = Receipt {
        request: Asked {
            bot: marge.clone(),
            id: RequestId::parse("hmr1").unwrap(),
            verb: "capture".into(),
            digest: "marble".into(),
        },
        key: None,
    };
    let id = &asked.request.id;
    let mut miscounted = Vec::new();
    for error in [LogError::Indeterminate, LogError::Conflict] {
        let metrics = Arc::new(Metrics::new());
        let observation = jojobot_domain::log::watch::Watched::by(metrics.clone());

        let mail = unsettled_mail(error.clone()).watched_by(observation.clone());
        let made = mail
            .create_mailbox(&MailboxName("quartzite".into()), &marge, None)
            .await;
        let written = session_write(&mail.sessions(), false).await;
        let conflict = error == LogError::Conflict;
        assert!(
            match conflict {
                true => matches!(made, Err(MailboxError::Conflict)),
                false => matches!(made, Err(MailboxError::Indeterminate)),
            },
            "{error:?}: {made:?}"
        );
        assert!(
            match conflict {
                true => matches!(written, Err(SessionError::Conflict)),
                false => matches!(written, Err(SessionError::Indeterminate)),
            },
            "{error:?}: {written:?}"
        );

        let ledger = unsettled_requests(error.clone()).watched_by(observation.clone());
        assert!(ledger.lookup(&marge, id).await.is_err());
        assert!(ledger.parts(&marge, id).await.is_err());
        assert!(ledger.fill(&asked, "marble").await.is_err());
        assert!(ledger.finish(&asked, "marble").await.is_err());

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

        let text = scrape(metrics, ports().await).await;
        for (rail, operation) in [
            ("memory", "write"),
            ("mailboxes", "write"),
            ("sessions", "write"),
            ("requests", "lookup"),
            ("requests", "parts"),
            ("requests", "fill"),
            ("requests", "finish"),
        ] {
            let ends = timed(&text, rail, operation);
            if ends != [None, None, Some(1.0)] {
                miscounted.push((error.clone(), rail, operation, ends));
            }
        }
    }
    assert!(miscounted.is_empty(), "{miscounted:?}");
}

/// **One read of a box is one operation**: a write when it takes delivery, a read when there
/// is nothing to take. Asking for the log position is neither.
#[tokio::test]
async fn metrics_store_observer_counts_one_read_of_a_mailbox_once() {
    use jojobot_domain::mailbox::{Acting, NewMessage, TakenBy};

    let memory =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let marge = EntityId("bot:marge".into());
    memory
        .writes
        .add_entity(NewEntity::new(marge.clone(), "Marge", "fixture"))
        .await
        .unwrap()
        .written()
        .unwrap();
    let name = MailboxName("quartzite".into());
    memory
        .mail
        .create_mailbox(&name, &marge, None)
        .await
        .unwrap();
    memory
        .mail
        .post_message(NewMessage {
            mailbox: name.clone(),
            body: "the marble is back".into(),
            subject: None,
            sender: "bot:marge".into(),
            sent_at: jiff::Timestamp::UNIX_EPOCH,
            in_reply_to: None,
            supersedes: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
        })
        .await
        .unwrap()
        .written()
        .unwrap();

    // The first read takes the message; the second finds nothing to take.
    let mut counted = Vec::new();
    let metrics = Arc::new(Metrics::new());
    let observation = jojobot_domain::log::watch::Watched::by(metrics.clone());
    let mail = (*memory.mail).clone().watched_by(observation.clone());
    assert!(mail.changes().is_some());
    for seen_before in [false, true] {
        let delivery = mail
            .read_mailbox(&name, TakenBy::Reading, Acting::anyone_anytime())
            .await
            .unwrap()
            .written()
            .unwrap();
        let seen: Vec<bool> = delivery.messages.iter().map(|m| m.seen_before).collect();
        assert_eq!(seen, [seen_before]);
        let text = scrape(metrics.clone(), ports().await).await;
        counted.push(["read", "write"].map(|operation| timed(&text, "mailboxes", operation)));
    }
    let (none, one) = ([None, None, None], [Some(1.0), None, None]);
    assert_eq!(counted, [[none, one], [one, one]]);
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
        mailboxes: world.mail.clone(),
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
        mailboxes: world.mail.clone(),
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
