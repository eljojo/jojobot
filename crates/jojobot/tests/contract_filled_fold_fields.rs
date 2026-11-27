//! Contract: numbered mention writes preserve the roles held by other runs.

use std::sync::Arc;

use jojobot_adapters::testing::log_harness::LogHarness;
use jojobot_domain::memory::{EntityId, NewEntity, NewFact};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

mod support;

async fn call(surface: &jojobot_exercise::surface::Surface, tool: &str, args: Value) -> Value {
    serde_json::from_str(&surface.call(tool, args).await).expect("the surface returns JSON")
}

#[tokio::test]
async fn filled_fold_serves_recall_and_capture_without_store_fields() {
    let harness = LogHarness::boot(&jojobot_mcp::provisions(), &[]).await;
    for (handle, name, parent) in [
        ("bot:gamma", "Gamma", None),
        ("topic:alpha", "Alpha", None),
        ("thing:beta", "Beta", Some("topic:alpha")),
        ("thing:delta", "Delta", None),
        ("role:gamma", "Gamma role", Some("bot:gamma")),
        ("role:alpha", "Alpha role", Some("bot:gamma")),
    ] {
        let mut new = NewEntity::new(EntityId(handle.into()), name, "fixture");
        new.parent = parent.map(|handle| EntityId(handle.into()));
        match harness.writes.add_entity(new.clone()).await.unwrap() {
            jojobot_domain::memory::Guarded::Written(_) => {}
            jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } => {
                new.override_token = Some(jojobot_domain::memory::guard::override_token(
                    &attempted,
                    &candidates,
                ));
                new.override_reason = Some("Distinct fixture identities.".into());
                harness
                    .writes
                    .add_entity(new)
                    .await
                    .unwrap()
                    .written()
                    .unwrap();
            }
        }
    }
    for (subject, key, value) in [
        ("topic:alpha", "numbers_by", "number"),
        ("thing:beta", "number", "1"),
    ] {
        let mut fact = NewFact::about(
            EntityId(subject.into()),
            "A numbered fixture.",
            jiff::civil::date(2026, 10, 1),
        );
        fact.fields.insert(key.into(), value.into());
        fact.sets.insert(key.into());
        harness
            .writes
            .capture(fact)
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let indexed = Arc::new(harness.indexed().await);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = support::app_state::app_state(
        addr,
        harness.reads.clone(),
        harness.writes.clone(),
        Arc::new(jojobot_adapters::search::Retrieval::new(
            indexed.index(),
            vec![indexed],
        )),
        Arc::new(jojobot_domain::mailbox::testing::InMemoryMailboxes::knowing_any_owner()),
        Arc::new(jojobot_domain::session::testing::InMemorySessions::new()),
    );
    state.registry = jojobot::wiring::run_startup_passes(
        &state.sessions,
        &state.writes,
        &state.reads,
        &state.mailboxes,
        &state.clock,
    )
    .await;
    let stop = CancellationToken::new();
    let app = jojobot::build_app(state, stop.clone());
    let shutdown = stop.clone();
    let serving = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown.cancelled_owned())
            .await
            .unwrap();
    });
    let surface = jojobot_exercise::surface::Surface::connect(&format!("http://{addr}/mcp"))
        .await
        .unwrap();
    let boot = call(&surface, "start_here", json!({"bot":"gamma"})).await;
    let sid = boot["session"]["sid"].as_str().unwrap();
    let claimed = call(
        &surface,
        "start_here",
        json!({"bot":"gamma", "sid":sid, "claim":"gamma", "agent":"gamma-agent", "brief":true}),
    )
    .await;
    assert_eq!(claimed["session"]["claim"]["status"], "taken", "{claimed}");
    let role = EntityId("role:gamma".into());
    assert_eq!(
        harness.reads.fields(&role).await.unwrap()["holder"],
        claimed["session"]["run"].as_str().unwrap()
    );
    let foreign = call(&surface, "start_here", json!({"bot":"gamma", "resume":"new", "claim":"alpha", "agent":"alpha-agent", "brief":true})).await;
    assert_eq!(foreign["session"]["claim"]["status"], "taken", "{foreign}");
    let foreign_run = foreign["session"]["run"].as_str().unwrap();
    assert_ne!(foreign_run, claimed["session"]["run"].as_str().unwrap());
    let foreign_role = EntityId("role:alpha".into());
    let address = harness.reads.recall(&foreign_role).await.unwrap()[0].address();
    let now = jiff::Timestamp::now();
    let mut foreign_fields = Default::default();
    for at in [
        now,
        now - jojobot_domain::session::LEASE_FRESHNESS - jiff::SignedDuration::from_mins(1),
    ] {
        jojobot_domain::log::claims::job::within(
            jojobot_domain::log::claims::job::CaptureJob::new(
                &jojobot_domain::actor::Actor::System("jojobot".into()),
                None,
                Arc::new(|_, _| None),
                None,
            ),
            harness.writes.update_fact(
                &address,
                jojobot_domain::session::role_write::RoleWrite::Claim {
                    claimant: foreign_run,
                    now: at,
                    agent: Some("alpha-agent"),
                    runs_agent: None,
                }
                .patch("alpha"),
                &EntityId("bot:gamma".into()),
            ),
        )
        .await
        .unwrap()
        .written()
        .unwrap();
        foreign_fields = harness.reads.fields(&foreign_role).await.unwrap();
        assert_eq!(foreign_fields["holder"], foreign_run);
        assert_eq!(foreign_fields["claimed_at"], at.to_string());
        let captured = call(
            &surface,
            "capture",
            json!({"subject":"thing:delta", "content":"see @topic:alpha/1", "sid":sid}),
        )
        .await;
        assert_eq!(captured["success"], true, "{captured}");
        let read = call(
            &surface,
            "recall",
            json!({"subject":"thing:delta", "facts":true, "sid":sid}),
        )
        .await;
        assert!(read.to_string().contains("@thing:beta"), "{read}");
        assert_eq!(
            harness.reads.fields(&foreign_role).await.unwrap(),
            foreign_fields
        );
        assert_eq!(
            harness.reads.fields(&role).await.unwrap()["holder"],
            claimed["session"]["run"].as_str().unwrap()
        );
    }
    let wrapped = call(
        &surface,
        "wrap_session",
        json!({"sid":sid, "story":"The fixture run finished."}),
    )
    .await;
    let own = harness.reads.fields(&role).await.unwrap();
    assert!(
        own.get("holder").is_none_or(|holder| holder.is_empty()),
        "{wrapped}"
    );
    assert_eq!(
        harness.reads.fields(&foreign_role).await.unwrap(),
        foreign_fields
    );
    surface.finish().await;
    stop.cancel();
    serving.await.unwrap();
}
