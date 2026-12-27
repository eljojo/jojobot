//! **The unstable tier of the app API through the served router**: an app calls an
//! operation of the registry by name, as itself, under its grant.
//!
//! Every case sends HTTP to a listening server built by `build_app_operating`, so
//! a route that was never mounted or a call that skips the grant fails here.
//! This is the proof table of the route: a value rule is a row here, and the
//! journey of watchbot's calls is a story.

use jojobot_domain::testing::*;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use jojobot::app_api::Apps;
use jojobot::{AppState, build_app_operating};
use jojobot_domain::app::operations::OperationSpec;
use jojobot_domain::app::{AppPrincipal, AppSpec, hash_token, mint_token};
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity, Provenance};
use jojobot_mcp::app_ops::{Answer, Entry, Registry};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

mod support;

fn op(operation: &str, kinds: &[&str], keys: &[&str]) -> OperationSpec {
    OperationSpec {
        operation: operation.into(),
        kinds: kinds.iter().map(|s| s.to_string()).collect(),
        keys: keys.iter().map(|s| s.to_string()).collect(),
        recipients: vec![],
    }
}

/// An app that holds only unstable-tier operations.
fn enrolled(name: &str, operations: Vec<OperationSpec>) -> (AppPrincipal, String) {
    let token = mint_token();
    let spec = AppSpec {
        name: name.into(),
        operation: String::new(),
        thread: String::new(),
        kind: String::new(),
        keys: vec![],
        operations,
        revoked: false,
    };
    let app = AppPrincipal::from_spec(&spec, &hash_token(&token)).expect("a grant");
    (app, token)
}

/// The grant the watcher of the line is given.
fn watcher() -> (AppPrincipal, String) {
    enrolled(
        "springfield-watch",
        vec![
            op("capture", &["role", "work"], &["watch_state", "watch_seen"]),
            op("post_message", &[], &[]),
        ],
    )
}

struct Served {
    addr: SocketAddr,
    memory: jojobot_domain::log::claims::Reads,
    writes: jojobot_domain::log::claims::Writes,
    mailboxes: Arc<jojobot_domain::log::mail::Mail>,
    session_log: jojobot_domain::log::sessions::Sessions,
    metrics: Arc<jojobot::metrics::Metrics>,
    _stop: CancellationToken,
}

/// A read that fails by the name of the read and the thing it asks about, as a damaged record's
/// or a store's age read would.
type ReadFault = Arc<dyn Fn(&'static str, &str) -> Result<(), MemoryError> + Send + Sync>;

/// A read that fails by its name alone, as the age or backing read of a store would.
type NamedFault = Arc<dyn Fn(&'static str) -> Result<(), MemoryError> + Send + Sync>;

async fn serve(apps: Vec<AppPrincipal>, registry: Registry) -> Served {
    serve_over(apps, registry, None, None).await
}

async fn serve_over(
    apps: Vec<AppPrincipal>,
    registry: Registry,
    fault: Option<ReadFault>,
    named: Option<NamedFault>,
) -> Served {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    // **The views the build ships are served by the store, as in the binary**, so
    // an app that asks the view `ready` meets the one a bot meets.
    let stack = support::log_stack::LogStack::boot(jojobot_domain::clock::Clock::default()).await;
    let mailboxes = stack.harness.mail.clone();
    let metrics = Arc::new(jojobot::metrics::Metrics::new());
    let state = AppState {
        resource: format!("http://{addr}/mcp"),
        issuer: None,
        validator: None,
        metadata_url: format!("http://{addr}/.well-known/oauth-protected-resource"),
        reads: {
            let mut reads = stack.harness.reads.clone();
            if let Some(fault) = fault {
                reads = reads.with_subject_fault(move |read, subject| fault(read, subject));
            }
            if let Some(named) = named {
                reads = reads.with_read_fault(move |read| named(read));
            }
            reads
        },
        writes: stack.harness.writes.clone(),
        search: stack.search.clone(),
        session_log: mailboxes.sessions(),
        counting: Arc::new(jojobot_adapters::counting::Counting::new(
            mailboxes.sessions(),
            jojobot_domain::clock::Clock::Real,
        )),
        mailboxes: mailboxes.clone(),
        teachings: Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        requests: None,
        registry: Arc::new(jojobot_mcp::sid::SessionRegistry::new()),
        ui: None,
        clock: jojobot_domain::clock::Clock::default(),
        quiet_after: None,
        apps: Apps::new(apps),
        metrics: Some(metrics.clone()),
    };
    jojobot_mcp::seed::ensure_default_identity(&state.writes, &state.reads, &state.mailboxes).await;
    let _ = jojobot_mcp::seed::ensure_shipped_types(&state.writes).await;
    for (handle, name) in [
        ("role:alpha", "Alpha"),
        ("work:beta", "Beta"),
        ("thread:gamma", "Gamma"),
        ("person:homer", "Homer"),
    ] {
        state
            .writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
    }
    // **The operator is the person the instance's record names**, the one box an
    // app may post to.
    // The instance record is the one the startup passes seed, as on every served instance.
    let instance = EntityId("topic:instance".into());
    let mut naming = build_new_fact(
        instance,
        "who the operator is",
        jiff::civil::Date::constant(2026, 3, 4),
    );
    naming.provenance = Provenance::Testimony;
    naming
        .fields
        .insert("operator".to_string(), "person:homer".to_string());
    naming.sets.insert("operator".to_string());
    state
        .writes
        .capture(naming)
        .await
        .expect("the operator is named");
    let ct = CancellationToken::new();
    let reads = state.reads.clone();
    let writes = state.writes.clone();
    let app = build_app_operating(state, ct.child_token(), registry);
    let shutdown = ct.clone();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { shutdown.cancelled().await })
            .await
            .unwrap();
    });
    Served {
        addr,
        memory: reads,
        writes,
        session_log: mailboxes.sessions(),
        mailboxes,
        metrics,
        _stop: ct,
    }
}

async fn call(served: &Served, token: &str, operation: &str, body: Value) -> (u16, Value) {
    let response = reqwest::Client::new()
        .post(format!("http://{}/app/unstable/{operation}", served.addr))
        .header("authorization", format!("Bearer {token}"))
        .json(&body)
        .send()
        .await
        .expect("the server answers");
    let status = response.status().as_u16();
    let text = response.text().await.unwrap_or_default();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

#[tokio::test]
async fn unstable_a_granted_capture_lands_with_the_apps_mark_and_no_bot_writer() {
    let (app, token) = watcher();
    let served = serve(vec![app], Registry::shipped()).await;

    let (status, view) = call(
        &served,
        &token,
        "capture",
        json!({"subject": "role:alpha", "content": "Seen at the gate.", "sets": {"watch_state": "ok"}}),
    )
    .await;
    assert_eq!(status, 200, "{view}");
    assert_eq!(view["subject"], "role:alpha");

    let facts = served
        .memory
        .recall(&EntityId("role:alpha".into()))
        .expect("recall");
    let landed = facts
        .iter()
        .find(|f| f.address().to_string() == view["address"])
        .expect("the claim the route named");
    let stamp = landed.app_stamp.as_ref().expect("the app's mark");
    assert_eq!(stamp.app, "springfield-watch");
    assert_eq!(stamp.grant, "capture");
    assert_eq!(landed.content, "Seen at the gate.");
    let fields = served
        .memory
        .fields(&EntityId("role:alpha".into()))
        .expect("fields");
    assert_eq!(fields.get("watch_state").map(String::as_str), Some("ok"));
}

#[tokio::test]
async fn unstable_an_operation_outside_the_grant_is_refused_naming_it_and_writes_nothing() {
    let (app, token) = watcher();
    let served = serve(vec![app], Registry::shipped()).await;

    let (status, refused) = call(
        &served,
        &token,
        "add_entity",
        json!({"kind": "thread", "handle": "beta", "name": "Beta", "source": "the watcher"}),
    )
    .await;
    assert_eq!(status, 403, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("add_entity"),
        "{refused}"
    );
    assert!(
        served
            .memory
            .recall(&EntityId("thread:beta".into()))
            .map(|f| f.is_empty())
            .unwrap_or(true),
        "nothing was made"
    );
}

#[tokio::test]
async fn unstable_a_key_outside_the_grant_or_one_no_app_may_set_is_refused_naming_it() {
    let (app, token) = watcher();
    let served = serve(vec![app], Registry::shipped()).await;
    for key in ["holder", "claimed_at", "agent", "runs_out"] {
        let (status, refused) = call(
            &served,
            &token,
            "capture",
            json!({"subject": "role:alpha", "content": "Taken.", "sets": {key: "x"}}),
        )
        .await;
        assert_eq!(status, 403, "{key}: {refused}");
        assert!(
            refused["error"].as_str().unwrap().contains(key),
            "{refused}"
        );
    }
    let facts = served
        .memory
        .recall(&EntityId("role:alpha".into()))
        .expect("recall");
    assert!(
        facts.iter().all(|f| f.content != "Taken."),
        "nothing was written"
    );
}

#[tokio::test]
async fn unstable_a_kind_outside_the_grant_and_an_argument_nobody_listed_are_refused() {
    let (app, token) = watcher();
    let served = serve(vec![app], Registry::shipped()).await;
    let (status, refused) = call(
        &served,
        &token,
        "capture",
        json!({"subject": "thread:gamma", "content": "Nope."}),
    )
    .await;
    assert_eq!(status, 403, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("thread"),
        "{refused}"
    );
    let (status, refused) = call(
        &served,
        &token,
        "capture",
        json!({"subject": "role:alpha", "content": "Nope.", "check_in": "2026-11-01"}),
    )
    .await;
    assert_eq!(status, 403, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("check_in"),
        "{refused}"
    );
}

#[tokio::test]
async fn unstable_an_app_posts_to_the_operators_box_from_itself_and_to_no_other() {
    let (app, token) = watcher();
    let served = serve(vec![app], Registry::shipped()).await;

    let (status, posted) = call(
        &served,
        &token,
        "post_message",
        json!({"to": "person:homer", "body": "The gate is open.", "subject": "gate"}),
    )
    .await;
    assert_eq!(status, 200, "{posted}");
    let message = served
        .mailboxes
        .read_message(
            &jojobot_domain::mailbox::MessageId(posted["id"].as_str().unwrap().into()),
            jojobot_domain::mailbox::Acting::unnamed(jiff::Timestamp::UNIX_EPOCH),
        )
        .await
        .expect("reads")
        .message;
    assert_eq!(message.sender, "app/springfield-watch");
    assert_eq!(message.sender_mail_waiting_at_send, None);
    assert_eq!(message.posted_by_session, None);

    // **A box that exists**, so the refusal below can only be the grant: to a
    // name no box answers to, the verb refuses first and the guard is never met.
    open_box(&served, "alpha", "bot:alpha").await;
    let (status, refused) = call(
        &served,
        &token,
        "post_message",
        json!({"to": "bot:alpha", "body": "Hello."}),
    )
    .await;
    assert_eq!(status, 403, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("operator"),
        "{refused}"
    );
}

#[tokio::test]
async fn unstable_set_charter_is_in_the_registry_and_no_grant_reaches_it() {
    let (app, token) = watcher();
    let served = serve(vec![app], Registry::shipped()).await;
    let (status, refused) = call(
        &served,
        &token,
        "set_charter",
        json!({"bot": "bot:alpha", "prose": "Mine."}),
    )
    .await;
    assert_eq!(status, 403, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("set_charter"),
        "{refused}"
    );
}

#[tokio::test]
async fn unstable_an_entry_added_to_the_registry_is_served_with_no_other_edit() {
    let (app, token) = enrolled("springfield-watch", vec![op("echo", &[], &[])]);
    let registry =
        Registry::shipped().with(Entry::new(
            "echo",
            |call| async move { Answer::Done(call.body) },
        ));
    let served = serve(vec![app], registry).await;

    let (status, answered) = call(&served, &token, "echo", json!({"said": "hello"})).await;
    assert_eq!(status, 200, "{answered}");
    assert_eq!(answered, json!({"said": "hello"}));

    // The same app with the same grant, on a registry that lacks the entry.
    let (app, token) = enrolled("springfield-watch", vec![op("echo", &[], &[])]);
    let served = serve(vec![app], Registry::shipped()).await;
    let (status, _) = call(&served, &token, "echo", json!({"said": "hello"})).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn unstable_an_operation_nobody_has_is_a_404_naming_it_and_the_operations_the_app_was_granted()
 {
    let (app, token) = watcher();
    let served = serve(vec![app], Registry::shipped()).await;
    let (status, refused) = call(&served, &token, "nonesuch", json!({})).await;
    assert_eq!(status, 404, "{refused}");
    let said = refused["error"].as_str().expect("an error text");
    assert!(said.contains("nonesuch"), "{refused}");
    assert!(
        said.contains("capture") && said.contains("post_message"),
        "the granted operations ride beside it: {refused}"
    );
    // The set is the grant's, not the registry's: add_entity is served and was not granted.
    assert!(
        !said.contains("add_entity"),
        "an operation the registry holds and the app was not granted stays off the list: {refused}"
    );
}

#[tokio::test]
async fn unstable_a_token_that_names_no_app_opens_nothing() {
    let (app, _) = watcher();
    let served = serve(vec![app], Registry::shipped()).await;
    let (status, _) = call(&served, &mint_token(), "capture", json!({})).await;
    assert_eq!(status, 401);
}

/// The grant of an app that may create roles and works and set one key on them.
fn creator() -> (AppPrincipal, String) {
    enrolled(
        "springfield-maker",
        vec![op("add_entity", &["role", "work"], &["watch_state"])],
    )
}

#[tokio::test]
async fn unstable_a_creation_sets_a_granted_key_and_lands_with_the_apps_mark() {
    let (app, token) = creator();
    let served = serve(vec![app], Registry::shipped()).await;
    let (status, view) = call(
        &served,
        &token,
        "add_entity",
        json!({"kind": "role", "handle": "delta", "name": "Delta", "source": "the maker",
               "sets": {"watch_state": "ok"}}),
    )
    .await;
    assert_eq!(status, 200, "{view}");
    let fields = served
        .memory
        .fields(&EntityId("role:delta".into()))
        .expect("fields");
    assert_eq!(fields.get("watch_state").map(String::as_str), Some("ok"));
}

#[tokio::test]
async fn unstable_a_creation_with_a_key_outside_the_grant_or_one_no_app_may_set_is_refused() {
    let (app, token) = creator();
    let served = serve(vec![app], Registry::shipped()).await;
    for (kind, handle, key) in [
        ("role", "epsilon", "holder"),
        ("role", "zeta", "agent"),
        ("work", "eta", "status"),
        ("work", "theta", "runs_out"),
        ("work", "iota", "promised_by"),
    ] {
        let (status, refused) = call(
            &served,
            &token,
            "add_entity",
            json!({"kind": kind, "handle": handle, "name": "Fixture", "source": "the maker",
                   "sets": {key: "2026-12-01"}}),
        )
        .await;
        assert_eq!(status, 403, "{key}: {refused}");
        assert!(
            refused["error"].as_str().unwrap().contains(key),
            "{refused}"
        );
        let made = served
            .memory
            .recall(&EntityId(format!("{kind}:{handle}")))
            .map(|f| !f.is_empty())
            .unwrap_or(false);
        assert!(!made, "{key}: nothing was made");
    }
}

/// An app granted `recall` and nothing else.
fn reader() -> (AppPrincipal, String) {
    enrolled("springfield-reader", vec![op("recall", &[], &[])])
}

/// A work item with a status the reader can ask for.
async fn work_with_status(served: &Served, handle: &str, name: &str, status: &str) {
    served
        .writes
        .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    let mut fact = build_new_fact(
        EntityId(handle.into()),
        "where it stands",
        jiff::civil::Date::constant(2026, 3, 5),
    );
    fact.fields.insert("status".to_string(), status.to_string());
    fact.sets.insert("status".to_string());
    served.writes.capture(fact).await.expect("status lands");
}

#[tokio::test]
async fn unstable_a_granted_recall_reads_a_card_by_handle_and_by_status() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "now").await;
    work_with_status(&served, "work:sigma", "Paint the fence", "next").await;

    let (status, by_handle) =
        call(&served, &token, "recall", json!({"subject": "work:omega"})).await;
    assert_eq!(status, 200, "{by_handle}");
    assert_eq!(
        by_handle["objects"][0]["handle"], "work:omega",
        "{by_handle}"
    );
    assert_eq!(
        by_handle["objects"][0]["fields"]["status"], "now",
        "the card's fields come back: {by_handle}"
    );

    let (status, by_status) = call(
        &served,
        &token,
        "recall",
        json!({"kind": "work", "where": "status = now"}),
    )
    .await;
    assert_eq!(status, 200, "{by_status}");
    let handles: Vec<&str> = by_status["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .filter_map(|o| o["handle"].as_str())
        .collect();
    assert!(handles.contains(&"work:omega"), "{by_status}");
    assert!(
        !handles.contains(&"work:sigma"),
        "a card at another status came back: {by_status}"
    );
}

/// **An app's recall names a card whose record cannot be read and serves the rest**,
/// as the bots' recall does (rule 130): the damaged card is not among the objects,
/// it is under `unreadable` with the reason and the advice (`fix_by: retry` for a failed read of
/// the store, `person` for stored damage), and the readable
/// card beside it is there. A recall that dropped the damaged card without a word
/// would tell the watcher of the shelf a partial list is whole.
#[tokio::test]
async fn unstable_a_recall_names_a_card_it_could_not_read_and_serves_the_rest() {
    let (app, token) = reader();
    // The document scan of one card fails, as a damaged record's does; the filter that
    // selected it has already passed it.
    let fault: ReadFault = Arc::new(|read, subject| {
        if read == "scan_entity" && subject == "work:sigma" {
            return Err(MemoryError::Store("scan unavailable".into()));
        }
        Ok(())
    });
    let served = serve_over(vec![app], Registry::shipped(), Some(fault), None).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "now").await;
    work_with_status(&served, "work:sigma", "Paint the fence", "now").await;

    let (status, answer) = call(
        &served,
        &token,
        "recall",
        json!({"kind": "work", "where": "status = now"}),
    )
    .await;
    assert_eq!(status, 200, "{answer}");
    let handles: Vec<&str> = answer["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .filter_map(|o| o["handle"].as_str())
        .collect();
    assert_eq!(handles, ["work:omega"], "{answer}");
    let named = &answer["unreadable"];
    assert_eq!(named.as_array().map(Vec::len), Some(1), "{answer}");
    assert_eq!(named[0]["handle"], "work:sigma", "{answer}");
    // A failed read of the store is an outage, which heals itself: the same read may get past it.
    assert_eq!(named[0]["fix_by"], "retry", "{answer}");
    assert!(
        named[0]["unreadable"]
            .as_str()
            .is_some_and(|why| why.contains("scan unavailable")),
        "{answer}"
    );

    // Negative: a read that meets nothing damaged carries no `unreadable` key.
    let (status, whole) = call(&served, &token, "recall", json!({"subject": "work:omega"})).await;
    assert_eq!(status, 200, "{whole}");
    assert!(whole.get("unreadable").is_none(), "{whole}");
}

#[tokio::test]
async fn unstable_a_recall_outside_the_grant_is_refused_naming_it() {
    let (app, token) = watcher();
    let served = serve(vec![app], Registry::shipped()).await;
    let (status, refused) = call(&served, &token, "recall", json!({"subject": "work:beta"})).await;
    assert_eq!(status, 403, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("recall"),
        "{refused}"
    );
}

#[tokio::test]
async fn unstable_a_recall_argument_outside_the_input_is_refused_naming_it() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    for argument in ["follow", "charter", "history"] {
        let (status, refused) = call(
            &served,
            &token,
            "recall",
            json!({"subject": "work:beta", argument: "x"}),
        )
        .await;
        assert_eq!(status, 422, "{argument}: {refused}");
        assert!(
            refused.to_string().contains(argument),
            "the refusal does not name {argument}: {refused}"
        );
    }
}

#[tokio::test]
async fn unstable_a_recall_never_returns_a_run_and_still_reads_a_card_beside_it() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "now").await;
    let run = jojobot_domain::handle::draw(jojobot_domain::session::RUN_LEN);
    support::ui_board::seed_log_run(
        &served.session_log,
        "bot:assistant",
        &run,
        "mowing",
        jiff::Timestamp::now(),
        &[],
    )
    .await;

    // The positive, in the same case: an unowned card reads, so an empty answer
    // below is not an app that reads nothing.
    let (status, card) = call(&served, &token, "recall", json!({"subject": "work:omega"})).await;
    assert_eq!(status, 200, "{card}");
    assert_eq!(card["objects"][0]["handle"], "work:omega", "{card}");

    for body in [
        json!({"kind": "session"}),
        json!({"subject": format!("session:{run}")}),
    ] {
        let (status, runs) = call(&served, &token, "recall", body.clone()).await;
        assert!(
            status == 200 || status == 409,
            "{body}: neither an answer nor a refusal by the verb: {status} {runs}"
        );
        assert!(
            !runs.to_string().contains("mowing"),
            "{body}: a run came back to an app: {runs}"
        );
        assert!(
            runs["objects"]
                .as_array()
                .is_none_or(|objects| objects.is_empty()),
            "{body}: an object came back with a run asked for: {runs}"
        );
    }
}

/// A key set on a work item in a claim of its own, after the status.
async fn set_key(served: &Served, handle: &str, key: &str, value: &str) {
    let mut fact = build_new_fact(
        EntityId(handle.into()),
        "a later write",
        jiff::civil::Date::constant(2026, 3, 6),
    );
    fact.fields.insert(key.to_string(), value.to_string());
    fact.sets.insert(key.to_string());
    served.writes.capture(fact).await.expect("the key lands");
}

/// **An app asks the ready view on work and gets the queued card that waits on
/// nothing, and not the one that waits on it.** Both halves in one read, so the
/// negative cannot pass on an empty answer.
#[tokio::test]
async fn unstable_the_ready_view_lists_the_unblocked_queued_card_and_not_the_blocked_one() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "queued").await;
    work_with_status(&served, "work:sigma", "Paint the fence", "queued").await;
    set_key(&served, "work:sigma", "depends_on", "work:omega").await;

    let (status, ready) = call(
        &served,
        &token,
        "recall",
        json!({"view": "ready", "where": "status = queued"}),
    )
    .await;
    assert_eq!(status, 200, "{ready}");
    let handles: Vec<&str> = ready["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .filter_map(|o| o["handle"].as_str())
        .collect();
    assert!(handles.contains(&"work:omega"), "{ready}");
    assert!(
        !handles.contains(&"work:sigma"),
        "the blocked card came back: {ready}"
    );
}

/// **Every card of a ready answer carries its verdict, and a card the call
/// named that is blocked says so.** Naming the blocked card brings it back, so
/// the answer must not read as a card to start: it comes back `ready: false`
/// with what stops it, and the unblocked card beside it comes back `ready: true`.
#[tokio::test]
async fn unstable_a_named_blocked_card_comes_back_not_ready_with_its_blockers() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "queued").await;
    work_with_status(&served, "work:sigma", "Paint the fence", "queued").await;
    set_key(&served, "work:sigma", "depends_on", "work:omega").await;

    let (status, blocked) = call(
        &served,
        &token,
        "recall",
        json!({"view": "ready", "subject": "work:sigma"}),
    )
    .await;
    assert_eq!(status, 200, "{blocked}");
    let sigma = &blocked["objects"][0];
    assert_eq!(sigma["handle"], "work:sigma", "{blocked}");
    assert_eq!(sigma["ready"], false, "the named blocked card: {blocked}");
    assert_eq!(
        sigma["blocked_by"][0]["handle"], "work:omega",
        "the blocker is named: {blocked}"
    );

    let (status, unblocked) = call(
        &served,
        &token,
        "recall",
        json!({"view": "ready", "subject": "work:omega"}),
    )
    .await;
    assert_eq!(status, 200, "{unblocked}");
    assert_eq!(
        unblocked["objects"][0]["handle"], "work:omega",
        "{unblocked}"
    );
    assert_eq!(unblocked["objects"][0]["ready"], true, "{unblocked}");
}

/// **A ready list says how many cards the ready question left out.** The blocked
/// card is not listed, and the count is the only way an app learns it exists.
#[tokio::test]
async fn unstable_a_ready_list_serves_how_many_cards_the_question_left_out() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "queued").await;
    work_with_status(&served, "work:sigma", "Paint the fence", "queued").await;
    set_key(&served, "work:sigma", "depends_on", "work:omega").await;

    let (status, ready) = call(
        &served,
        &token,
        "recall",
        json!({"view": "ready", "where": "status = queued"}),
    )
    .await;
    assert_eq!(status, 200, "{ready}");
    assert_eq!(ready["objects"][0]["handle"], "work:omega", "{ready}");
    assert_eq!(ready["objects"][0]["ready"], true, "{ready}");
    assert_eq!(
        ready["ready_left_out"]["count"], 1,
        "the blocked card is counted: {ready}"
    );
}

/// **Any other view is refused, naming the one an app may ask.**
#[tokio::test]
async fn unstable_a_view_other_than_ready_is_refused_naming_ready() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    let (status, refused) = call(&served, &token, "recall", json!({"view": "colleagues"})).await;
    assert_eq!(status, 422, "{refused}");
    assert!(refused.to_string().contains("ready"), "{refused}");
}

/// **Backing names when the claim that set a key was written.** The status is
/// written first and another key after it: the instant under `status` is the
/// status claim's own, earlier than the other key's, and never the object's
/// newest write.
#[tokio::test]
async fn unstable_backing_names_the_instant_of_the_claim_that_set_the_key() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "waiting").await;
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    set_key(&served, "work:omega", "waiting_on", "person:homer").await;

    let (status, read) = call(
        &served,
        &token,
        "recall",
        json!({"subject": "work:omega", "backing": true}),
    )
    .await;
    assert_eq!(status, 200, "{read}");
    let backing = &read["objects"][0]["fields_backing"];
    let at = |key: &str| -> jiff::Timestamp {
        backing[key]["written_at"]
            .as_str()
            .unwrap_or_else(|| panic!("no instant under {key}: {read}"))
            .parse()
            .expect("an instant")
    };
    assert!(
        backing["status"]["claim"].is_string(),
        "the claim is named beside its instant: {read}"
    );
    assert!(
        at("status") < at("waiting_on"),
        "the status instant is the status claim's, not the newest write's: {read}"
    );
}

/// **A backing whose instants cannot be read is not served as a backing without
/// them.** The same read answers with the instant while the store reads ages, so
/// the failure cannot pass for a card that has none; once the age read fails the
/// call is unavailable and names no entry.
#[tokio::test]
async fn unstable_backing_is_unavailable_when_the_age_read_fails() {
    let (app, token) = reader();
    let failing = Arc::new(AtomicBool::new(false));
    let flag = failing.clone();
    let fault: NamedFault = Arc::new(move |read| {
        if read == "backing" && flag.load(Ordering::SeqCst) {
            return Err(MemoryError::Store("ages unavailable".into()));
        }
        Ok(())
    });
    let served = serve_over(vec![app], Registry::shipped(), None, Some(fault)).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "waiting").await;
    let ask = json!({"subject": "work:omega", "backing": true});

    let (status, read) = call(&served, &token, "recall", ask.clone()).await;
    assert_eq!(status, 200, "{read}");
    assert!(
        read["objects"][0]["fields_backing"]["status"]["written_at"].is_string(),
        "the instant is served while ages are readable: {read}"
    );

    failing.store(true, Ordering::SeqCst);
    let (status, down) = call(&served, &token, "recall", ask).await;
    assert_eq!(status, 503, "{down}");
    assert!(down.get("objects").is_none(), "{down}");
    // **Through the route, a read the store could not take is told to send it again**:
    // the answer comes from the route, not from the helper that words it.
    let said = down["error"].as_str().expect("an error text");
    assert!(said.contains("same call again"), "{said}");
    assert!(!said.contains("landed"), "{said}");
}

/// **A write the store could not take, through the route, says it may have
/// landed.** Apps cannot name an attempt yet, so a resend of a write that landed
/// makes a second one. The pair of the recall case above: the same 503, the other
/// advice.
#[tokio::test]
async fn unstable_a_write_the_store_could_not_take_says_it_may_have_landed() {
    let (app, token) = enrolled("springfield-writer", vec![op("flaky_write", &[], &[])]);
    let registry = Registry::shipped().with(Entry::new("flaky_write", |_| async move {
        Answer::Unavailable("the store dropped the commit".to_string())
    }));
    let served = serve(vec![app], registry).await;

    let (status, down) = call(&served, &token, "flaky_write", json!({})).await;
    assert_eq!(status, 503, "{down}");
    let said = down["error"].as_str().expect("an error text");
    assert!(said.contains("landed"), "{said}");
    assert!(!said.contains("same call again"), "{said}");
}

/// **A page cut is served and counted, and a key narrowing keeps only the keys
/// named.** Three cards at one status are read three ways: with no limit (all
/// three, nothing left out), with `limit` 2 (two, and the one left out counted)
/// and with `keys` naming one key of a card that holds two. **Each refusal to
/// show is read beside what it hides**: the unlimited read names the card the
/// page leaves out, and the whole read of the card names the key the narrowing
/// drops.
#[tokio::test]
async fn unstable_a_recall_page_cut_is_counted_and_a_key_narrowing_keeps_only_those_keys() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "now").await;
    work_with_status(&served, "work:sigma", "Paint the fence", "now").await;
    work_with_status(&served, "work:tau", "Rake the leaves", "now").await;
    set_key(&served, "work:omega", "waiting_on", "person:homer").await;
    let ask = json!({"kind": "work", "where": "status = now"});

    let (status, whole) = call(&served, &token, "recall", ask.clone()).await;
    assert_eq!(status, 200, "{whole}");
    assert_eq!(whole["objects"].as_array().expect("objects").len(), 3);
    assert_eq!(whole["left_out"], 0, "{whole}");

    let (status, page) = call(
        &served,
        &token,
        "recall",
        json!({"kind": "work", "where": "status = now", "limit": 2}),
    )
    .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["objects"].as_array().expect("objects").len(), 2);
    assert_eq!(page["left_out"], 1, "{page}");

    let (status, full) = call(&served, &token, "recall", json!({"subject": "work:omega"})).await;
    assert_eq!(status, 200, "{full}");
    assert!(
        full["objects"][0]["fields"].get("waiting_on").is_some(),
        "the card holds the key the narrowing will drop: {full}"
    );
    let (status, narrowed) = call(
        &served,
        &token,
        "recall",
        json!({"subject": "work:omega", "keys": ["status"]}),
    )
    .await;
    assert_eq!(status, 200, "{narrowed}");
    let kept: Vec<&str> = narrowed["objects"][0]["fields"]
        .as_object()
        .expect("fields")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(kept, ["status"], "{narrowed}");
}

/// **A capture is judged by the kind the store holds, not the spelling the call
/// sent.** A role is retyped to a thread, which the app's grant does not cover; the
/// old spelling still answers to it. Paired: before the retype the same call lands
/// on the role, so the refusal below is the retype and nothing else.
#[tokio::test]
async fn unstable_a_capture_is_judged_by_the_kind_the_store_holds_and_not_the_spelling_sent() {
    let (app, token) = watcher();
    let served = serve(vec![app], Registry::shipped()).await;
    let body = json!({"subject": "role:alpha", "content": "Seen at the gate."});

    let (status, landed) = call(&served, &token, "capture", body.clone()).await;
    assert_eq!(status, 200, "{landed}");

    served
        .writes
        .rename_entity(
            &EntityId("role:alpha".into()),
            &EntityId("thread:alpha".into()),
            None,
            jiff::civil::Date::constant(2026, 3, 7),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the retype lands")
        .written()
        .expect("the retype is not blocked");

    let (status, refused) = call(
        &served,
        &token,
        "capture",
        json!({"subject": "role:alpha", "content": "Seen again."}),
    )
    .await;
    assert_eq!(status, 403, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("thread"),
        "{refused}"
    );
    let facts = served
        .memory
        .recall(&EntityId("thread:alpha".into()))
        .expect("recall");
    assert!(
        facts.iter().all(|f| f.content != "Seen again."),
        "nothing was written under the old spelling"
    );
}

/// **A thing an app creates always carries the app's mark.** The mark rides on the
/// first claim, which a creation writes only when it sets a key. A creation that
/// sets nothing is refused and makes nothing, where it used to make a thing no one
/// could trace to the app. Paired: the same creation with a granted key lands with
/// the mark.
#[tokio::test]
async fn unstable_a_creation_that_sets_nothing_is_refused_and_one_that_sets_a_key_is_marked() {
    let (app, token) = creator();
    let served = serve(vec![app], Registry::shipped()).await;

    let (status, refused) = call(
        &served,
        &token,
        "add_entity",
        json!({"kind": "role", "handle": "kappa", "name": "Kappa", "source": "the maker"}),
    )
    .await;
    assert_eq!(status, 409, "{refused}");
    assert_eq!(
        refused["refused"]["refusal_code"], "HandleDeclined",
        "{refused}"
    );
    assert!(
        refused.to_string().contains("sets"),
        "the refusal names what to send: {refused}"
    );
    // `change`, because sending a key the grant allows lands the same call; `person`
    // would tell a caller that routes on the word to wait on an operator.
    assert_eq!(refused["refused"]["fix_by"], "change", "{refused}");
    // **The entity itself is read**, because a creation with no first claim reads
    // as empty claims whether the thing was made or not.
    assert!(
        served
            .memory
            .list_entities(None)
            .expect("the listing reads")
            .iter()
            .all(|entity| entity.id.as_str() != "role:kappa"),
        "a refused creation made nothing"
    );

    let (status, view) = call(
        &served,
        &token,
        "add_entity",
        json!({"kind": "role", "handle": "kappa", "name": "Kappa", "source": "the maker",
               "sets": {"watch_state": "ok"}}),
    )
    .await;
    assert_eq!(status, 200, "{view}");
    assert!(view["refused"].is_null(), "{view}");
    let claims = served
        .memory
        .recall(&EntityId("role:kappa".into()))
        .expect("recall");
    assert!(
        claims.iter().any(|claim| claim
            .app_stamp
            .as_ref()
            .is_some_and(|s| s.app == "springfield-maker")),
        "the thing carries the app's mark: {claims:?}"
    );
}

/// **A caller's mistake is a 422 that says what was wrong, never a 503 that asks
/// for the same call again.** One case per verb that parses its input: a bad day
/// on a capture, a kind that is no kind on a recall, and a handle that spells a
/// different kind than the one sent on a creation. The paired positive: the same
/// capture with a good day lands.
#[tokio::test]
async fn unstable_a_callers_mistake_is_unprocessable_and_names_the_mistake() {
    let (app, token) = enrolled(
        "springfield-maker",
        vec![
            op("capture", &["role"], &["watch_state"]),
            op("add_entity", &["role"], &[]),
            op("recall", &[], &[]),
        ],
    );
    let served = serve(vec![app], Registry::shipped()).await;

    let (status, landed) = call(
        &served,
        &token,
        "capture",
        json!({"subject": "role:alpha", "content": "Seen.", "recorded_at": "2026-03-05"}),
    )
    .await;
    assert_eq!(status, 200, "{landed}");
    for (operation, body, named) in [
        (
            "capture",
            json!({"subject": "role:alpha", "content": "Seen.", "recorded_at": "yesterday"}),
            "yesterday",
        ),
        ("recall", json!({"kind": "bogus"}), "bogus"),
        (
            "add_entity",
            json!({"kind": "role", "handle": "thing:omega", "name": "Omega", "source": "the maker"}),
            "omega",
        ),
    ] {
        let (status, refused) = call(&served, &token, operation, body).await;
        assert_eq!(status, 422, "{operation}: {refused}");
        assert!(
            refused.to_string().contains(named),
            "{operation} does not name {named}: {refused}"
        );
    }
}

/// A person named Lambda, outside every grant here, whose handle and name a
/// refusal must not give away.
async fn an_unreadable_person(served: &Served) {
    served
        .writes
        .add_entity(NewEntity::new(
            EntityId("person:lambda".into()),
            "Lambda",
            "fixture",
        ))
        .await
        .expect("add")
        .written()
        .expect("not blocked");
}

/// An app that may create and write roles and works under one key.
fn scribe() -> (AppPrincipal, String) {
    enrolled(
        "springfield-scribe",
        vec![
            op("add_entity", &["role", "work"], &["watch_state"]),
            op("capture", &["role", "work"], &["watch_state"]),
        ],
    )
}

/// **What an app is told when a name is too close or a handle names nothing**
/// (rules 731, 732). The refusal is a 409 that names the reason and the handle
/// the app sent, and it lists no handle the app did not send, offers no
/// override and names no thing of a kind outside the grant. `person:lambda` is
/// outside the grant, so its handle in the body
/// is the leak.
fn assert_a_closed_refusal(operation: &str, status: u16, refused: &Value, code: &str) {
    assert_eq!(status, 409, "{operation}: {refused}");
    let body = &refused["refused"];
    assert_eq!(body["refusal_code"], code, "{operation}: {refused}");
    assert_eq!(body["wrote"], false, "{operation}: {refused}");
    assert!(
        body["how_to_proceed"]
            .as_str()
            .is_some_and(|how| !how.trim().is_empty()),
        "{operation}: the refusal says what to do: {refused}"
    );
    assert!(
        body.get("candidates").is_none(),
        "{operation}: no candidates: {refused}"
    );
    let text = refused.to_string();
    for leaked in ["person:lambda", "override", "Lambda"] {
        assert!(
            !text.contains(leaked),
            "{operation}: the refusal carries {leaked}: {refused}"
        );
    }
}

/// An app that creates a thing whose name an unreadable thing already wears is
/// refused without a name or a route it may not take, and the same creation under
/// a name nobody wears lands.
#[tokio::test]
async fn unstable_a_near_name_creation_is_refused_without_candidates_or_an_override() {
    let (app, token) = scribe();
    let served = serve(vec![app], Registry::shipped()).await;
    an_unreadable_person(&served).await;

    let (status, refused) = call(
        &served,
        &token,
        "add_entity",
        json!({"kind": "role", "handle": "lambda", "name": "Lambda", "source": "the scribe",
               "sets": {"watch_state": "ok"}}),
    )
    .await;
    assert_a_closed_refusal("add_entity", status, &refused, "NearName");
    assert_eq!(refused["refused"]["attempted"], "role:lambda", "{refused}");
    assert!(
        served
            .memory
            .list_entities(None)
            .expect("the listing reads")
            .iter()
            .all(|entity| entity.id.as_str() != "role:lambda"),
        "a refused creation made nothing"
    );

    let (status, landed) = call(
        &served,
        &token,
        "add_entity",
        json!({"kind": "role", "handle": "kappa", "name": "Kappa", "source": "the scribe",
               "sets": {"watch_state": "ok"}}),
    )
    .await;
    assert_eq!(status, 200, "{landed}");
}

/// An app that creates a handle already in use is refused without the thing that
/// wears it as a candidate and without an override, and the same creation under a
/// free handle lands.
#[tokio::test]
async fn unstable_an_exact_handle_collision_serves_no_candidates_and_no_override_token() {
    let (app, token) = scribe();
    let served = serve(vec![app], Registry::shipped()).await;
    let (status, created) = call(
        &served,
        &token,
        "add_entity",
        json!({"kind": "role", "handle": "lambda", "name": "Kappa", "source": "the scribe",
               "sets": {"watch_state": "ok"}}),
    )
    .await;
    assert_eq!(status, 200, "{created}");

    let (status, refused) = call(
        &served,
        &token,
        "add_entity",
        json!({"kind": "role", "handle": "lambda", "name": "Kappa", "source": "the scribe",
               "sets": {"watch_state": "ok"}}),
    )
    .await;
    assert_a_closed_refusal("add_entity", status, &refused, "HandleTaken");
    assert_eq!(refused["refused"]["attempted"], "role:lambda", "{refused}");

    let (status, landed) = call(
        &served,
        &token,
        "add_entity",
        json!({"kind": "role", "handle": "sigma", "name": "Sigma", "source": "the scribe",
               "sets": {"watch_state": "ok"}}),
    )
    .await;
    assert_eq!(status, 200, "{landed}");
}

/// An app that writes to a handle nothing wears, one letter from an unreadable
/// thing's, is refused without that name, and the same write to a thing that is
/// there lands.
#[tokio::test]
async fn unstable_a_capture_on_a_handle_nothing_wears_is_refused_without_candidates() {
    let (app, token) = scribe();
    let served = serve(vec![app], Registry::shipped()).await;
    an_unreadable_person(&served).await;

    let (status, refused) = call(
        &served,
        &token,
        "capture",
        json!({"subject": "role:lambda", "content": "Seen.", "sets": {"watch_state": "ok"}}),
    )
    .await;
    assert_a_closed_refusal("capture", status, &refused, "UnknownEntity");
    assert_eq!(refused["refused"]["attempted"], "role:lambda", "{refused}");

    let (status, landed) = call(
        &served,
        &token,
        "capture",
        json!({"subject": "role:alpha", "content": "Seen.", "sets": {"watch_state": "ok"}}),
    )
    .await;
    assert_eq!(status, 200, "{landed}");
}

/// A message left in a box, sent at a moment the case names.
async fn leave(served: &Served, bot: &str, sent_at: &str) {
    leave_replacing(served, bot, sent_at, None).await;
}

/// A message that may replace an earlier one of the same sender in the box.
async fn leave_replacing(
    served: &Served,
    bot: &str,
    sent_at: &str,
    supersedes: Option<jojobot_domain::mailbox::MessageId>,
) -> jojobot_domain::mailbox::MessageId {
    served
        .mailboxes
        .post_message(
            build_new_message(
                jojobot_domain::mailbox::MailboxName(bot.into()),
                "A body no counts read may carry.",
                "jojobot",
                sent_at.parse().expect("a moment"),
            )
            .with_subject(Some("A subject no counts read may carry".into()))
            .with_supersedes(supersedes),
        )
        .await
        .expect("the post lands")
        .written()
        .expect("the box exists")
        .id
}

async fn open_box(served: &Served, name: &str, owner: &str) {
    let owner = EntityId(owner.into());
    if served
        .memory
        .scan_entity(&owner)
        .expect("the owner lookup reads")
        .is_none()
    {
        let mut new = NewEntity::new(owner.clone(), owner.slug(), "fixture");
        match served
            .writes
            .add_entity(new.clone())
            .await
            .expect("the owner write answers")
        {
            jojobot_domain::memory::Guarded::Written(_) => {}
            jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } => {
                new.override_token = Some(jojobot_domain::memory::guard::override_token(
                    &attempted,
                    &candidates,
                ));
                new.override_reason = Some(
                    "The mailbox bot and the existing role or work are distinct fixtures.".into(),
                );
                served
                    .writes
                    .add_entity(new)
                    .await
                    .expect("the owner write answers")
                    .written()
                    .expect("the distinct fixture owner is admitted");
            }
        }
    }
    served
        .mailboxes
        .create_mailbox(
            &jojobot_domain::mailbox::MailboxName(name.into()),
            &owner,
            None,
        )
        .await
        .expect("the box creation answers")
        .written()
        .expect("the box creation is admitted");
}

#[tokio::test]
async fn unstable_a_granted_mailbox_counts_reads_each_bots_new_count_and_oldest_age_and_moves_nothing()
 {
    let (app, token) = enrolled("springfield-watch", vec![op("mailbox_counts", &[], &[])]);
    let served = serve(vec![app], Registry::shipped()).await;
    open_box(&served, "alpha", "bot:alpha").await;
    open_box(&served, "beta", "bot:beta").await;
    open_box(&served, "homer", "person:homer").await;
    leave(&served, "alpha", "2026-03-05T10:00:00Z").await;
    leave(&served, "alpha", "2026-03-05T09:00:00Z").await;
    leave(&served, "beta", "2026-03-05T11:00:00Z").await;
    leave(&served, "homer", "2026-03-05T08:00:00Z").await;

    let (status, counted) = call(&served, &token, "mailbox_counts", json!({})).await;
    assert_eq!(status, 200, "{counted}");
    assert_eq!(
        counted,
        json!({"boxes": [
            {"bot": "bot:alpha", "new": 2, "quarantined": 0, "oldest_new_sent_at": "2026-03-05T09:00:00Z"},
            {"bot": "bot:assistant", "new": 0, "quarantined": 0, "oldest_new_sent_at": null},
            {"bot": "bot:beta", "new": 1, "quarantined": 0, "oldest_new_sent_at": "2026-03-05T11:00:00Z"},
            // The box the startup passes open for the other identity the build ships.
            {"bot": "bot:defrag", "new": 0, "quarantined": 0, "oldest_new_sent_at": null},
        ]}),
        "a person's box is not listed, an empty box has no age, and a row carries nothing but its four keys"
    );

    // **Nothing moved**: the same two boxes still hold the same messages at `new`.
    let boxes = served.mailboxes.list_mailboxes().await.expect("lists");
    let waiting = |name: &str| {
        boxes
            .iter()
            .find(|held| held.name.as_str() == name)
            .map(|held| (held.counts.new, held.counts.read))
    };
    assert_eq!(waiting("alpha"), Some((2, 0)));
    assert_eq!(waiting("beta"), Some((1, 0)));
}

#[tokio::test]
async fn unstable_mailbox_counts_outside_the_grant_is_refused_naming_what_the_app_may_call() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    open_box(&served, "alpha", "bot:alpha").await;
    leave(&served, "alpha", "2026-03-05T10:00:00Z").await;

    let (status, refused) = call(&served, &token, "mailbox_counts", json!({})).await;
    assert_eq!(status, 403, "{refused}");
    let why = refused["error"].as_str().unwrap();
    assert!(
        why.contains("mailbox_counts") && why.contains("recall"),
        "{refused}"
    );
}

/// **A replaced message waits in no one's `new`**: the count and the age are the
/// newer message's, not the one it replaced.
#[tokio::test]
async fn unstable_mailbox_counts_reads_a_replacing_message_and_not_the_one_it_replaced() {
    let (app, token) = enrolled("springfield-watch", vec![op("mailbox_counts", &[], &[])]);
    let served = serve(vec![app], Registry::shipped()).await;
    open_box(&served, "alpha", "bot:alpha").await;
    let older = leave_replacing(&served, "alpha", "2026-03-05T09:00:00Z", None).await;
    leave_replacing(&served, "alpha", "2026-03-05T10:00:00Z", Some(older)).await;

    let (status, counted) = call(&served, &token, "mailbox_counts", json!({})).await;
    assert_eq!(status, 200, "{counted}");
    let row = counted["boxes"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["bot"] == "bot:alpha"))
        .unwrap_or_else(|| panic!("a row for the box: {counted}"));
    assert_eq!(row["new"], 1, "only the newer message waits: {counted}");
    assert_eq!(
        row["oldest_new_sent_at"], "2026-03-05T10:00:00Z",
        "the age is the newer message's: {counted}"
    );
}

/// **A box whose only mail is quarantined reads the way `counts_only` reads it**:
/// nothing in `new`, and the quarantined card counted beside it.
#[tokio::test]
async fn unstable_mailbox_counts_says_how_many_cards_of_a_box_were_quarantined() {
    let (app, token) = enrolled("springfield-watch", vec![op("mailbox_counts", &[], &[])]);
    let served = serve(vec![app], Registry::shipped()).await;
    open_box(&served, "alpha", "bot:alpha").await;
    let only = leave_replacing(&served, "alpha", "2026-03-05T09:00:00Z", None).await;
    served
        .mailboxes
        .quarantine(
            &only,
            &jojobot_domain::mailbox::MailboxName("alpha".into()),
            "a fixture's reason",
            jojobot_domain::mailbox::Acting::unnamed(jiff::Timestamp::UNIX_EPOCH),
        )
        .await
        .expect("the message is quarantined");

    let (status, counted) = call(&served, &token, "mailbox_counts", json!({})).await;
    assert_eq!(status, 200, "{counted}");
    let row = counted["boxes"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["bot"] == "bot:alpha"))
        .unwrap_or_else(|| panic!("a row for the box: {counted}"));
    assert_eq!(row["new"], 0, "{counted}");
    assert_eq!(row["quarantined"], 1, "{counted}");
    assert!(row["oldest_new_sent_at"].is_null(), "{counted}");
}

/// **The row agrees with the board it no longer renders**, over processed, read and
/// new mail and a quarantined replacement: the older mail leaves the age alone, and
/// the replacement hands its original back as new with the original's own age.
/// Unreadable cards and read-then-resent leftovers are not covered here.
#[tokio::test]
async fn unstable_mailbox_counts_agrees_with_the_board_over_processed_read_new_and_replaced() {
    use jojobot_domain::mailbox::{Acting, MailboxName, MessageState};
    let (app, token) = enrolled("springfield-watch", vec![op("mailbox_counts", &[], &[])]);
    let served = serve(vec![app], Registry::shipped()).await;
    open_box(&served, "alpha", "bot:alpha").await;
    let acting = Acting::unnamed(jiff::Timestamp::UNIX_EPOCH);
    let alpha = MailboxName("alpha".into());
    let processed = leave_replacing(&served, "alpha", "2026-03-05T08:00:00Z", None).await;
    let read = leave_replacing(&served, "alpha", "2026-03-05T09:00:00Z", None).await;
    let original = leave_replacing(&served, "alpha", "2026-03-05T10:00:00Z", None).await;
    let replacement =
        leave_replacing(&served, "alpha", "2026-03-05T11:00:00Z", Some(original)).await;
    leave_replacing(&served, "alpha", "2026-03-05T12:00:00Z", None).await;
    served
        .mailboxes
        .mark_processed(&processed, &alpha, None, acting)
        .await
        .expect("closed");
    served
        .mailboxes
        .read_message(&read, acting)
        .await
        .expect("read");
    served
        .mailboxes
        .quarantine(&replacement, &alpha, "a fixture's reason", acting)
        .await
        .expect("quarantined");

    let (status, counted) = call(&served, &token, "mailbox_counts", json!({})).await;
    assert_eq!(status, 200, "{counted}");
    let row = counted["boxes"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["bot"] == "bot:alpha"))
        .unwrap_or_else(|| panic!("a row for the box: {counted}"));
    let board = served.mailboxes.scan_messages().await.expect("the board");
    let waiting = || {
        board
            .iter()
            .filter(|m| m.mailbox == alpha && m.state == MessageState::New)
    };
    let oldest = waiting().map(|m| m.sent_at.to_string()).min();
    assert_eq!(row["new"], waiting().count(), "{counted}");
    assert_eq!(
        oldest.as_deref(),
        Some("2026-03-05T10:00:00Z"),
        "the board's own age"
    );
    assert_eq!(row["oldest_new_sent_at"], json!(oldest), "{counted}");
    assert_eq!(
        (row["new"].as_u64(), row["quarantined"].as_u64()),
        (Some(2), Some(1)),
        "{counted}"
    );
}

#[tokio::test]
async fn unstable_app_reads_reach_the_call_timer_and_its_100_ms_bucket() {
    use tower::ServiceExt;
    let (app, token) = enrolled(
        "springfield-reader",
        vec![op("recall", &[], &[]), op("mailbox_counts", &[], &[])],
    );
    let mut registry = Registry::shipped();
    for name in ["recall", "mailbox_counts"] {
        let entry = registry.get(name).unwrap().clone();
        registry = registry.with(Entry::new(name, move |call| {
            let entry = entry.clone();
            async move {
                tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                entry.run(call).await
            }
        }));
    }
    let served = serve(vec![app], registry).await;
    for (operation, body) in [
        ("recall", json!({"subject": "work:beta"})),
        ("mailbox_counts", json!({})),
    ] {
        let (status, view) = call(&served, &token, operation, body).await;
        assert_eq!(status, 200, "{view}");
    }
    let (status, _) = call(&served, &token, "recall", json!({"unexpected": true})).await;
    assert_eq!(status, 422);
    let (status, _) = call(
        &served,
        &token,
        "capture",
        json!({"subject": "work:beta", "content": "Seen at the gate."}),
    )
    .await;
    assert_eq!(status, 403);
    let (status, _) = call(&served, &token, "caller_chosen", json!({})).await;
    assert_eq!(status, 404);
    let response = jojobot::metrics::router(
        served.metrics.clone(),
        jojobot::metrics::Ports {
            clock: Default::default(),
            sessions: served.session_log.clone(),
            mailboxes: served.mailboxes.clone(),
        },
    )
    .oneshot(
        axum::http::Request::builder()
            .uri("/metrics")
            .body(axum::body::Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    for (verb, count) in [
        ("app_recall", "2"),
        ("app_mailbox_counts", "1"),
        ("app_capture", "1"),
    ] {
        assert!(
            text.lines().any(|line| line
                == format!("jojobot_mcp_call_duration_seconds_count{{verb=\"{verb}\"}} {count}")),
            "{verb}: {text}"
        );
    }
    for verb in ["app_recall", "app_mailbox_counts"] {
        assert!(
            text.lines().any(
                |line| line.starts_with("jojobot_mcp_call_duration_seconds_bucket{")
                    && line.contains(&format!("verb=\"{verb}\""))
                    && line.contains("le=\"0.1\"")
                    && line.ends_with(" 0")
            ),
            "{verb}: {text}"
        );
    }
    assert!(!text.contains("caller_chosen"), "{text}");
    assert!(!text.contains("verb=\"recall\""), "{text}");
}

/// What a call can change, read below the route: the claims on the card the
/// writes aim at, the thing a creation would make, every box's counts and a
/// bot's charter prose.
#[derive(Debug, PartialEq)]
struct Held {
    claims: Vec<String>,
    created: usize,
    boxes: Vec<(String, usize, usize)>,
    prose: Option<String>,
}

async fn held(served: &Served) -> Held {
    let claims_on = |handle: &str| {
        served
            .memory
            .recall(&EntityId(handle.into()))
            .map(|facts| facts.iter().map(|f| f.content.clone()).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    let mut boxes: Vec<_> = served
        .mailboxes
        .list_mailboxes()
        .await
        .expect("lists")
        .iter()
        .map(|b| (b.name.as_str().to_string(), b.counts.new, b.counts.read))
        .collect();
    boxes.sort();
    Held {
        claims: claims_on("role:alpha"),
        created: claims_on("role:delta").len(),
        boxes,
        prose: served
            .memory
            .scan_entity(&EntityId("bot:assistant".into()))
            .expect("the page reads")
            .map(|page| page.prose),
    }
}

/// An app under this grant, live or switched off by the operator.
fn narrow(operations: Vec<OperationSpec>, revoked: bool) -> (AppPrincipal, String) {
    let (mut app, token) = enrolled("springfield-narrow", operations);
    app.revoked = revoked;
    (app, token)
}

/// **Every operation the registry serves, three ways**: an app granted that one
/// operation runs it, an app granted every other one is refused it, and a
/// revoked app is refused at the door. A refused call leaves the store as it was.
#[tokio::test]
async fn unstable_each_operation_runs_under_its_own_grant_and_no_other() {
    let rows: Vec<(&str, Option<OperationSpec>, Value)> = vec![
        (
            "recall",
            Some(op("recall", &[], &[])),
            json!({"subject": "role:alpha"}),
        ),
        (
            "capture",
            Some(op("capture", &["role"], &["watch_state"])),
            json!({"subject": "role:alpha", "content": "Seen at the gate.",
                   "sets": {"watch_state": "ok"}}),
        ),
        (
            "add_entity",
            Some(op("add_entity", &["role"], &["watch_state"])),
            json!({"kind": "role", "handle": "delta", "name": "Delta", "source": "the watcher",
                   "sets": {"watch_state": "ok"}}),
        ),
        (
            "post_message",
            Some(op("post_message", &[], &[])),
            json!({"to": "person:homer", "body": "The gate is open."}),
        ),
        (
            "mailbox_counts",
            Some(op("mailbox_counts", &[], &[])),
            json!({}),
        ),
        // No grant can name it, so it has no allowed column.
        (
            "set_charter",
            None,
            json!({"bot": "bot:assistant", "prose": "Mine."}),
        ),
    ];
    let mut served_names: Vec<String> = Registry::shipped()
        .names()
        .iter()
        .map(|n| n.to_string())
        .collect();
    served_names.sort();
    let mut row_names: Vec<String> = rows.iter().map(|(name, ..)| name.to_string()).collect();
    row_names.sort();
    assert_eq!(row_names, served_names, "one row for each operation served");

    for (name, grant, body) in &rows {
        let others: Vec<OperationSpec> = rows
            .iter()
            .filter(|(other, ..)| other != name)
            .filter_map(|(_, grant, _)| grant.clone())
            .collect();

        if let Some(grant) = grant {
            let (app, token) = narrow(vec![grant.clone()], false);
            let served = serve(vec![app], Registry::shipped()).await;
            let before = held(&served).await;
            let (status, answer) = call(&served, &token, name, body.clone()).await;
            assert_eq!(status, 200, "{name} allowed: {answer}");
            let after = held(&served).await;
            match *name {
                "recall" => {
                    assert_eq!(answer["objects"][0]["handle"], "role:alpha", "{answer}");
                    assert_eq!(after, before, "{name} is a read");
                }
                "mailbox_counts" => {
                    assert!(
                        answer["boxes"].as_array().is_some_and(|b| !b.is_empty()),
                        "{answer}"
                    );
                    assert_eq!(after, before, "{name} is a read");
                }
                // The positive the refusals below rest on: `held` sees each write.
                _ => assert_ne!(after, before, "{name} writes: {answer}"),
            }
        } else {
            let token = mint_token();
            let spec = AppSpec {
                name: "springfield-narrow".into(),
                operation: String::new(),
                thread: String::new(),
                kind: String::new(),
                keys: vec![],
                operations: vec![op(name, &[], &[])],
                revoked: false,
            };
            assert!(
                AppPrincipal::from_spec(&spec, &hash_token(&token)).is_err(),
                "{name} cannot be granted"
            );
        }

        let mut every_grant = others.clone();
        every_grant.extend(grant.clone());
        for (case, operations, revoked, expected) in [
            ("not allowed", others, false, 403),
            ("revoked", every_grant, true, 401),
        ] {
            let (app, token) = narrow(operations, revoked);
            let served = serve(vec![app], Registry::shipped()).await;
            let before = held(&served).await;
            let (status, refused) = call(&served, &token, name, body.clone()).await;
            assert_eq!(status, expected, "{name} {case}: {refused}");
            if revoked {
                // The door's one refusal, which says nothing about the app.
                assert_eq!(refused, json!("unauthorized"), "{name} {case}");
            } else {
                let said: Vec<&String> = refused
                    .as_object()
                    .map(|o| o.keys().collect())
                    .unwrap_or_default();
                assert_eq!(said, ["error"], "{name} {case} serves no data: {refused}");
                assert!(
                    refused["error"]
                        .as_str()
                        .is_some_and(|why| why.contains(name)),
                    "{name} {case}: {refused}"
                );
            }
            assert_eq!(held(&served).await, before, "{name} {case} writes nothing");
        }
    }
}

/// The handles of an app's `recall` answer, in the order served.
fn served_handles(answer: &Value) -> Vec<&str> {
    answer["objects"]
        .as_array()
        .unwrap_or_else(|| panic!("objects: {answer}"))
        .iter()
        .filter_map(|object| object["handle"].as_str())
        .collect()
}

/// **A handle that names nothing is refused with the attempt alone**: no near name and no
/// advice, because either would name things the grant never judged.
#[tokio::test]
async fn unstable_a_recall_of_an_unknown_handle_names_no_near_handle() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "now").await;

    let (status, refused) = call(&served, &token, "recall", json!({"subject": "work:kappa"})).await;
    assert_eq!(status, 409, "{refused}");
    assert_eq!(
        refused,
        json!({"refused": {"unknown_entity": "work:kappa"}}),
        "{refused}"
    );
}

/// **An app reads fifty objects unless it names a number, and at most two hundred**, and every
/// object it did not get is counted. A page of zero is refused.
#[tokio::test]
async fn unstable_a_recall_serves_at_most_two_hundred_objects_counts_the_rest_and_refuses_zero() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    // Names unlike each other, so the near-name screen lets each through.
    for n in 0..201_u64 {
        let mut state = 0x9e37_79b9_u64.wrapping_mul(n + 1);
        let name: String = (0..16)
            .map(|_| {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                char::from(b'a' + ((state >> 33) % 26) as u8)
            })
            .collect();
        work_with_status(&served, &format!("work:{name}"), &name, "next").await;
    }

    for (limit, shown) in [(None, 50), (Some(7), 7), (Some(200), 200), (Some(500), 200)] {
        let mut asked = json!({"kind": "work", "where": "status = next"});
        if let Some(limit) = limit {
            asked["limit"] = json!(limit);
        }
        let (status, answer) = call(&served, &token, "recall", asked).await;
        assert_eq!(status, 200, "{limit:?}: {answer}");
        assert_eq!(served_handles(&answer).len(), shown, "{limit:?}");
        assert_eq!(answer["left_out"], 201 - shown, "{limit:?}");
        assert_eq!(
            answer
                .as_object()
                .expect("an object")
                .keys()
                .collect::<Vec<_>>(),
            ["left_out", "objects"],
            "{limit:?}"
        );
    }

    let (status, refused) = call(
        &served,
        &token,
        "recall",
        json!({"kind": "work", "where": "status = next", "limit": 0}),
    )
    .await;
    assert_eq!(status, 409, "{refused}");
    assert_eq!(refused["refused"]["status"], "blocked", "{refused}");
    assert!(refused.to_string().contains("limit"), "{refused}");
}

/// **The view may be named with its `view:` prefix**, and it answers as the bare name does.
#[tokio::test]
async fn unstable_the_ready_view_answers_to_its_prefixed_name() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "queued").await;
    work_with_status(&served, "work:sigma", "Paint the fence", "queued").await;
    set_key(&served, "work:sigma", "depends_on", "work:omega").await;

    let asked = |view: &str| json!({"view": view, "where": "status = queued"});
    let (status, bare) = call(&served, &token, "recall", asked("ready")).await;
    assert_eq!(status, 200, "{bare}");
    let (status, prefixed) = call(&served, &token, "recall", asked("view:ready")).await;
    assert_eq!(status, 200, "{prefixed}");
    assert_eq!(served_handles(&prefixed), ["work:omega"], "{prefixed}");
    assert_eq!(prefixed, bare);
}

/// **An argument the app's `recall` does not take is refused naming it**, the ones that page,
/// that carry a run's key and that fill a view included.
#[tokio::test]
async fn unstable_a_recall_takes_no_offset_no_run_key_and_no_view_inputs() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "now").await;
    for (argument, value) in [
        ("offset", json!(1)),
        ("sid", json!("sk-alpha")),
        ("inputs", json!({"by": "today"})),
        ("facts", json!(true)),
        ("near", json!({"day": "2026-03-05"})),
    ] {
        let (status, refused) = call(
            &served,
            &token,
            "recall",
            json!({"subject": "work:omega", argument: value}),
        )
        .await;
        assert_eq!(status, 422, "{argument}: {refused}");
        assert!(
            refused.to_string().contains(&format!("`{argument}`")),
            "the refusal does not name {argument}: {refused}"
        );
    }
}

const PREFIXED: &str = "view:ready";

/// **A view named with its prefix twice passes the app's check and is refused by the verb,
/// which names every view.** Release 1 keeps this
/// answer.
#[tokio::test]
async fn unstable_a_recall_of_a_twice_prefixed_view_is_told_the_names_of_the_views() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;

    let (status, refused) = call(
        &served,
        &token,
        "recall",
        json!({"view": format!("view:{PREFIXED}")}),
    )
    .await;
    assert_eq!(status, 409, "{refused}");
    for view in ["colleagues", "loops", "board"] {
        assert!(refused.to_string().contains(view), "{view}: {refused}");
    }
}

/// **An argument sent as null is not sent, and a blank or false one is.** The
/// grant is judged on the arguments that carry a value.
#[tokio::test]
async fn unstable_an_argument_sent_as_null_passes_the_grant_and_a_blank_or_false_one_does_not() {
    let (app, token) = watcher();
    let served = serve(vec![app], Registry::shipped()).await;

    let (status, view) = call(
        &served,
        &token,
        "capture",
        json!({"subject": "role:alpha", "content": "Seen.", "borrow": null, "check_in": null}),
    )
    .await;
    assert_eq!(status, 200, "{view}");

    for (name, value) in [("borrow", json!(false)), ("check_in", json!(""))] {
        let mut body = json!({"subject": "role:alpha", "content": "Refused."});
        body[name] = value;
        let (status, refused) = call(&served, &token, "capture", body).await;
        assert_eq!(status, 403, "{name}: {refused}");
        assert!(
            refused["error"].as_str().unwrap().contains(name),
            "{refused}"
        );
    }
    let facts = served
        .memory
        .recall(&EntityId("role:alpha".into()))
        .expect("recall");
    assert!(
        facts.iter().all(|f| f.content != "Refused."),
        "nothing was written"
    );
}

/// **Which answers first for an app with no grant: the grant or its input.**
/// `recall` checks the grant before it reads its input. `capture`, `add_entity`
/// and `post_message` read the input first, and `post_message` refuses a name
/// that is no handle before it checks the grant.
#[tokio::test]
async fn unstable_an_ungranted_call_is_judged_on_the_grant_or_the_input_by_operation() {
    let (app, token) = narrow(vec![op("mailbox_counts", &[], &[])], false);
    let served = serve(vec![app], Registry::shipped()).await;
    let before = held(&served).await;
    for (name, body, expected) in [
        ("recall", json!({"subject": 17}), 403),
        ("capture", json!({"subject": 17, "content": "x"}), 422),
        ("add_entity", json!({"kind": 17}), 422),
        ("post_message", json!({"to": 17, "body": "x"}), 422),
        ("post_message", json!({"to": "In Box!", "body": "x"}), 409),
    ] {
        let (status, refused) = call(&served, &token, name, body.clone()).await;
        assert_eq!(status, expected, "{name} {body}: {refused}");
    }
    assert_eq!(held(&served).await, before, "nothing was written");
}

/// **A revoked app calls nothing on this route**, whatever it was granted, and
/// writes nothing.
#[tokio::test]
async fn unstable_a_revoked_app_is_refused_and_writes_nothing() {
    let token = mint_token();
    let spec = AppSpec {
        name: "springfield-maker".into(),
        operation: String::new(),
        thread: String::new(),
        kind: String::new(),
        keys: vec![],
        operations: vec![op("add_entity", &["role"], &["watch_state"])],
        revoked: true,
    };
    let app = AppPrincipal::from_spec(&spec, &hash_token(&token)).expect("a grant");
    let served = serve(vec![app], Registry::shipped()).await;

    let (status, refused) = call(
        &served,
        &token,
        "add_entity",
        json!({"kind": "role", "handle": "delta", "name": "Delta", "source": "the maker",
               "sets": {"watch_state": "ok"}}),
    )
    .await;
    assert_eq!(status, 401, "{refused}");
    assert!(
        served
            .memory
            .list_entities(None)
            .expect("the listing reads")
            .iter()
            .all(|entity| entity.id.as_str() != "role:delta"),
        "a revoked app made nothing"
    );
}

/// **A key copied from a read is no key of the app's own**, so a creation that sends nothing else
/// is refused like one that sets nothing: the app's mark would be written nowhere.
#[tokio::test]
async fn unstable_a_creation_that_only_copies_a_key_of_a_read_is_refused() {
    let (app, token) = enrolled(
        "springfield-maker",
        vec![op("add_entity", &["list"], &["order"])],
    );
    let served = serve(vec![app], Registry::shipped()).await;
    let made = json!({"kind": "list", "handle": "packing", "name": "Packing", "source": "the maker",
                      "sets": {"order": "a0"}});
    let (status, refused) = call(&served, &token, "add_entity", made).await;
    assert_ne!(status, 200, "{refused}");
    let things = served
        .memory
        .list_entities(None)
        .expect("the listing reads");
    assert!(
        things
            .iter()
            .all(|thing| thing.id.as_str() != "list:packing"),
        "{refused}"
    );
}

/// **A comparison no declaration allows is refused for an app as it is for a session**, never
/// answered with nothing.
#[tokio::test]
async fn unstable_a_recall_that_compares_an_undeclared_key_is_refused_naming_it() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "next").await;
    set_key(&served, "work:omega", "rank_hint", "7").await;
    let asked = json!({"kind": "work", "where": "rank_hint >= 5"});
    let (status, refused) = call(&served, &token, "recall", asked).await;
    assert_ne!(status, 200, "{refused}");
    assert!(refused.to_string().contains("rank_hint"), "{refused}");
}

/// **Where a value came from is said of the values that are served.** What a bot was working on
/// is not served once its run is over, and the claim behind it is not named either.
#[tokio::test]
async fn unstable_backing_names_no_claim_of_a_value_that_is_not_served() {
    let (app, token) = reader();
    let served = serve(vec![app], Registry::shipped()).await;
    work_with_status(&served, "work:omega", "Mow the lawn", "now").await;
    let patty = NewEntity::new(EntityId("bot:patty".into()), "Patty", "fixture");
    served
        .writes
        .add_entity(patty)
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    let day = jiff::civil::Date::constant(2026, 3, 6);
    let mut fact = build_new_fact(EntityId("bot:patty".into()), "works on", day);
    fact.fields
        .insert("working_on".to_string(), "work:omega".to_string());
    fact.sets.insert("working_on".to_string());
    fact.session = Some("t001".into());
    served.writes.capture(fact).await.expect("the claim lands");

    let asked = json!({"subject": "bot:patty", "backing": true});
    let (status, read) = call(&served, &token, "recall", asked).await;
    assert_eq!(status, 200, "{read}");
    let bot = &read["objects"][0];
    assert!(bot["fields"].get("working_on").is_none(), "{read}");
    assert!(bot["fields_backing"].get("working_on").is_none(), "{read}");
}
