//! Store failures as the metrics endpoint reports them.

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::http::Request;
use jojobot::metrics::{Metrics, Ports, router};
use jojobot_domain::mailbox::MailboxName;
use jojobot_domain::memory::{EntityId, NewEntity};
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
        sessions: mailboxes.door("sessions"),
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
            sessions: mailboxes.door("sessions"),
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

const STORE_CALLS: &[(&str, &str)] = &[("teachings", "has_contact")];

/// Both successful and failed calls pass through the assembly's observation
/// boundary. The closed pool reproduces real adapter errors without a server.
async fn observed_calls() -> String {
    use jojobot_adapters::observe::Observation;

    let metrics = Arc::new(Metrics::new());
    let observation = Observation::new(metrics.clone());
    let memory =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let mailboxes = memory.mail.clone();
    let teachings = Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new());
    let sid = Sid("hmr1".into());

    assert!(
        !observation
            .teachings(teachings)
            .has_contact(&sid, "quartzite")
            .await
            .unwrap()
    );

    let failed_teachings = jojobot_adapters::counted_rails::CountedTeachings::new(Arc::new(
        jojobot_domain::teaching::testing::InMemoryTeachings::new(),
    ));
    failed_teachings.calls.set_unreachable(true);
    assert!(
        observation
            .teachings(Arc::new(failed_teachings))
            .has_contact(&sid, "quartzite")
            .await
            .is_err()
    );

    scrape(
        metrics,
        Ports {
            sessions: mailboxes.door("sessions"),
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
async fn metrics_store_observer_counts_errors_on_the_remaining_store_rails() {
    let text = observed_calls().await;
    assert!(
        !text
            .lines()
            .any(|line| line.starts_with("jojobot_store_operation_")
                && line.contains("rail=\"mailboxes\"")),
        "mail reads the State and records no store round trip: {text}"
    );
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

#[tokio::test]
async fn metrics_store_observer_times_the_operation_on_all_four_rails() {
    let text = observed_calls().await;
    for (rail, operation) in STORE_CALLS {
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
                "{rail}.{operation}: {text}"
            );
            assert!(
                sample(
                    &text,
                    "jojobot_store_operation_duration_seconds_sum",
                    &labels
                )
                .is_some_and(|elapsed| elapsed > 0.0),
                "{rail}.{operation}: {text}"
            );
        }
    }
}

/// **The per-verb timing is the one that times a memory verb.** The mcp layer times every
/// verb it answers, whatever sits beneath it, so a verb that reads from the State leaves
/// this series and no store operation. One call of `recall` is counted and timed under its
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
    use jojobot_domain::log::command::Prepared;
    use jojobot_domain::log::projection::{FamilyLender, FamilyPort, FamilyView, Member};
    use jojobot_domain::log::sessions::{Started, prepare_start};
    use jojobot_domain::log::{RunId, SessionCardId};

    /// A sessions family whose State the writer cannot lend.
    struct Unlent;
    impl FamilyLender for Unlent {
        fn lend(&self, _: &mut dyn FnMut(FamilyView<'_>)) -> bool {
            false
        }
    }
    #[async_trait::async_trait]
    impl FamilyPort for Unlent {
        async fn settle(&self) -> Result<(), jojobot_domain::log::LogError> {
            Ok(())
        }
        async fn submit(
            &self,
            _: Option<(jojobot_domain::request::Reservation, String)>,
            _: Vec<Member>,
            _: jiff::Timestamp,
        ) -> Result<(), jojobot_domain::log::LogError> {
            Err(jojobot_domain::log::LogError::Store("no writer".into()))
        }
    }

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
    let at: jiff::Timestamp = "2026-10-24T12:00:00Z".parse().unwrap();
    world
        .sessions
        .execute(None, at, Member::Sessions, |view| {
            let owner = view
                .claims
                .resolve("bot:marge")
                .cloned()
                .expect("the bot is held");
            let decided = prepare_start(
                view.sessions,
                Started {
                    run: RunId("hmr1".into()),
                    card: SessionCardId("hmr1".into()),
                    bot: owner,
                    focus: "working".into(),
                    started_at: at,
                    timezone: None,
                    started_on: None,
                },
            )?;
            Ok::<_, jojobot_domain::session::SessionError>(Prepared {
                events: decided.events,
                answer: ((), "one live run".to_string()),
            })
        })
        .await
        .expect("one live run");
    let ports = Ports {
        sessions: world.sessions.clone(),
        mailboxes: world.mail.clone(),
    };
    let failed = Ports {
        sessions: jojobot_domain::log::command::Log::new(Arc::new(Unlent), "sessions"),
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
