//! **The app API: one route for an outside program with a login of its own.**
//!
//! An app is a service principal the operator registered in the server's
//! configuration (rule 542). It holds an opaque token and one grant. This
//! module holds the three things that make that safe, in the order a request
//! meets them:
//!
//! 1. [`require_app`] — the bearer is an app token, it hashes to a registered
//!    app, and that app is not revoked. Everything else is a 401 and one log
//!    line.
//! 2. [`refuse_app_bearer`] — the same shape of bearer is refused at `/mcp`,
//!    whether or not a token validator is mounted there.
//! 3. [`deploy_event`] — the body is judged by [`jojobot_domain::app::authorize`],
//!    the one check, and only what it returns reaches the store.
//!
//! **A log line carries the reason and the app's name when known, and never a
//! body or a token.**

use std::collections::HashMap;
use std::sync::Arc;

use axum::{
    Json,
    extract::{Request, State},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
use jojobot_domain::app::{
    AppError, AppOutcome, AppPrincipal, AppReceipt, DeployEvent, RECORD_DEPLOY_EVENT, authorize,
    hash_token, is_token,
};
use jojobot_domain::memory::{Entity, Fact, Guarded, MemoryError};
use jojobot_domain::request::in_time;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;
use crate::auth::{SeveralCredentials, authorization_of, bearer_from_header};

/// The path an app records a deploy event at.
pub const DEPLOY_EVENTS_PATH: &str = "/app/v1/deploy-events";

/// **The registered apps, found by the hash of their token.**
#[derive(Debug, Default)]
pub struct Apps {
    by_hash: HashMap<String, AppPrincipal>,
}

impl Apps {
    /// The apps the operator registered. Two apps with one token hash would
    /// answer as one, so the later is refused at configuration; here the map
    /// simply keeps the last.
    pub fn new(apps: Vec<AppPrincipal>) -> Arc<Self> {
        Arc::new(Apps {
            by_hash: apps
                .into_iter()
                .map(|app| (app.token_hash.clone(), app))
                .collect(),
        })
    }

    /// Whether no app is registered.
    pub fn is_empty(&self) -> bool {
        self.by_hash.is_empty()
    }

    fn lookup(&self, token: &str) -> Option<&AppPrincipal> {
        self.by_hash.get(&hash_token(token))
    }
}

/// The bearer a request carries: `Err` when it carries several credentials,
/// `Ok(None)` when it carries none that reads as a bearer.
fn bearer_of(req: &Request) -> Result<Option<&str>, SeveralCredentials> {
    Ok(bearer_from_header(authorization_of(req.headers())?).ok())
}

fn several_credentials() -> Response {
    (
        StatusCode::BAD_REQUEST,
        "more than one Authorization header",
    )
        .into_response()
}

fn unauthorized() -> Response {
    (StatusCode::UNAUTHORIZED, "unauthorized").into_response()
}

/// **Let an app's request through, or refuse it.** The principal travels in the
/// request's extensions.
pub async fn require_app(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let token = match bearer_of(&req) {
        Ok(token) => token,
        Err(SeveralCredentials) => {
            tracing::info!(reason = "several credentials", "app request refused");
            return several_credentials();
        }
    };
    let Some(token) = token.filter(|t| is_token(t)) else {
        tracing::info!(reason = "no app token", "app request refused");
        return unauthorized();
    };
    match state.apps.lookup(token) {
        None => {
            tracing::info!(reason = "unknown token", "app request refused");
            unauthorized()
        }
        Some(app) if app.revoked => {
            tracing::info!(reason = "revoked", app = %app.id, "app request refused");
            unauthorized()
        }
        Some(app) => {
            let app = app.clone();
            req.extensions_mut().insert(app);
            next.run(req).await
        }
    }
}

/// **Refuse an app's token at `/mcp`.** An app is not a bot and has no
/// session, so nothing it holds may open the tool surface. Mounted whether or
/// not a validator is: with the guard off, an app token is just a bearer nobody
/// looks at, and this is what stops it opening the surface.
pub async fn refuse_app_bearer(req: Request, next: Next) -> Response {
    match bearer_of(&req) {
        Err(SeveralCredentials) => {
            tracing::info!(reason = "several credentials", "request refused");
            return several_credentials();
        }
        Ok(token) if token.is_some_and(is_token) => {
            tracing::info!(reason = "app token at the tool surface", "request refused");
            return unauthorized();
        }
        Ok(_) => {}
    }
    next.run(req).await
}

/// What an app sends. `deny_unknown_fields`: a key the shape does not name is
/// refused rather than ignored.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeployEventBody {
    /// The caller's name for this attempt.
    pub attempt_id: String,
    /// The keys and values of the event.
    pub fields: std::collections::BTreeMap<String, String>,
}

fn answer(status: StatusCode, body: serde_json::Value) -> Response {
    (status, Json(body)).into_response()
}

/// **The answer for an event that was stored**: the one builder, so a write whose
/// fold refresh failed afterwards is answered exactly as an ordinary success is.
fn recorded(entity: &Entity, fact: &Fact) -> Response {
    answer(
        StatusCode::CREATED,
        json!({
            "handle": entity.id.to_string(),
            "address": fact.address().to_string(),
            "repeat": false,
        }),
    )
}

fn store_down() -> Response {
    answer(
        StatusCode::SERVICE_UNAVAILABLE,
        json!({ "error": "the store could not be reached; send the same call again" }),
    )
}

/// **Record one deploy event under the thread the app's grant names.**
pub async fn deploy_event(
    State(state): State<AppState>,
    axum::Extension(app): axum::Extension<AppPrincipal>,
    Json(body): Json<DeployEventBody>,
) -> Response {
    let judged = authorize(
        &app,
        &DeployEvent {
            attempt_id: body.attempt_id,
            fields: body.fields,
        },
    );
    let write = match judged {
        Ok(write) => write,
        Err(AppError::OutsideGrant(why)) => {
            tracing::info!(app = %app.id, reason = "outside the grant", "app write refused");
            return answer(StatusCode::FORBIDDEN, json!({ "error": why }));
        }
        Err(AppError::Invalid(why) | AppError::Config(why)) => {
            tracing::info!(app = %app.id, reason = "invalid", "app write refused");
            return answer(StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": why }));
        }
    };
    let received_at = state.clock.now().to_string();
    // **The day is the instance's own**, read through the frame the operator's pages
    // read, so an event taken in late evening there is not dated the next UTC day.
    let frame = jojobot_mcp::orientation::instance_zone::unzoned_frame(&state.reads).await;
    let today = state.clock.today_in(&frame);
    let event = write.into_event(RECORD_DEPLOY_EVENT, received_at, today);
    let writes = state.writes.clone();
    let done = in_time(async move { writes.record_app_event(event).await }).await;
    match done.and_then(|done| done) {
        Ok(AppOutcome::Landed(landed)) => match *landed {
            Guarded::Written((entity, fact)) => {
                tracing::info!(app = %app.id, outcome = "recorded", "app write landed");
                recorded(&entity, &fact)
            }
            Guarded::Blocked { .. } => {
                tracing::warn!(app = %app.id, outcome = "blocked", "app write blocked by the guard");
                answer(
                    StatusCode::CONFLICT,
                    json!({ "error": "the write was blocked and nothing was written" }),
                )
            }
        },
        Ok(AppOutcome::Repeat(landed)) => {
            let Ok(receipt) = serde_json::from_str::<AppReceipt>(&landed) else {
                return store_down();
            };
            tracing::info!(app = %app.id, outcome = "repeat", "app write repeated");
            answer(
                StatusCode::OK,
                json!({
                    "handle": receipt.handle,
                    "address": receipt.address,
                    "repeat": true,
                }),
            )
        }
        Ok(AppOutcome::Conflict) => {
            tracing::info!(app = %app.id, outcome = "conflict", "app attempt reused");
            answer(
                StatusCode::CONFLICT,
                json!({ "error": "this attempt_id already recorded an event with a different body" }),
            )
        }
        Err(MemoryError::Conflict) => answer(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "error": "another write landed at the same moment; send the same call again" }),
        ),
        Err(MemoryError::Store(_)) => store_down(),
        // The event may be saved, so the text must not say that it is not. The
        // attempt id makes a second send safe.
        Err(MemoryError::Indeterminate) => {
            tracing::warn!(app = %app.id, outcome = "unknown", "app write outcome unknown");
            answer(
                StatusCode::SERVICE_UNAVAILABLE,
                json!({ "error": "the outcome of the save is unknown; send the same call again" }),
            )
        }
        Err(other) => {
            tracing::warn!(app = %app.id, error = %other, "app write refused by the store");
            answer(
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({ "error": other.to_string() }),
            )
        }
    }
}

/// The path an app calls an operation at: the unstable tier.
pub const UNSTABLE_PATH: &str = "/app/unstable/{operation}";

/// **What the unstable route serves from**: the handler the write functions run
/// on and the registry of operations. The route holds no code for any operation.
pub struct UnstableOps {
    pub handler: jojobot_mcp::Jojobot,
    pub registry: jojobot_mcp::app_ops::Registry,
}

/// **Call one operation of the registry as the app.** The entry judges the call
/// against the app's grant before anything is written, and the route only maps
/// what it answers to a status.
pub async fn unstable_operation(
    State(state): State<AppState>,
    axum::Extension(ops): axum::Extension<Arc<UnstableOps>>,
    axum::Extension(app): axum::Extension<AppPrincipal>,
    axum::extract::Path(operation): axum::extract::Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    use jojobot_mcp::app_ops::{Answer, Call};
    let Some(entry) = ops.registry.get(&operation) else {
        tracing::info!(app = %app.id, reason = "no such operation", "app call refused");
        return answer(
            StatusCode::NOT_FOUND,
            json!({ "error": format!(
                "there is no operation {operation:?}; this app may call: {}",
                jojobot_domain::app::operations::granted_operations(&app)
            ) }),
        );
    };
    let stamp = jojobot_domain::app::AppStamp {
        app: app.id.to_string(),
        grant: operation.clone(),
        received_at: state.clock.now().to_string(),
    };
    let app_id = app.id.clone();
    let started = std::time::Instant::now();
    let run = entry.run(Call {
        handler: ops.handler.clone(),
        app,
        stamp,
        body,
    });
    let answered = in_time(run).await;
    let answered = answered.unwrap_or_else(|late| Answer::Unavailable(late.to_string()));
    if let Some(metrics) = &state.metrics {
        use jojobot_mcp::observe::{CallEnd, CallObserver};
        metrics.call_answered(
            &format!("app_{}", entry.name()),
            if matches!(&answered, Answer::Done(_)) {
                CallEnd::Answered
            } else {
                CallEnd::Refused
            },
            "",
            started.elapsed(),
        );
    }
    match answered {
        Answer::Done(view) => {
            tracing::info!(app = %app_id, operation, outcome = "done", "app call landed");
            answer(StatusCode::OK, view)
        }
        Answer::Outside(why) => {
            tracing::info!(app = %app_id, operation, reason = "outside the grant", "app call refused");
            answer(StatusCode::FORBIDDEN, json!({ "error": why }))
        }
        Answer::Invalid(why) => {
            tracing::info!(app = %app_id, operation, reason = "invalid", "app call refused");
            answer(StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": why }))
        }
        Answer::Refused(refusal) => {
            tracing::info!(app = %app_id, operation, reason = "refused by the verb", "app call refused");
            answer(StatusCode::CONFLICT, json!({ "refused": refusal }))
        }
        Answer::Unavailable(why) => {
            tracing::warn!(app = %app_id, operation, error = %why, "app call not taken");
            answer(
                StatusCode::SERVICE_UNAVAILABLE,
                json!({ "error": unavailable_text(&operation) }),
            )
        }
    }
}

/// **What an app is told when the store could not take its call.** A read can be
/// sent again. A write may have landed before the store failed, so the app is
/// told it may have landed: an app with a read grant reads first, and one without
/// cannot tell, so a resend may be a duplicate.
fn unavailable_text(operation: &str) -> &'static str {
    match operation {
        "recall" => "the store could not take the call; send the same call again",
        _ => {
            "the store could not take the call, and the write may have landed; an app \
             holding a read grant reads to see whether it did before sending it again, and \
             an app without one cannot tell, so a resend may be a duplicate"
        }
    }
}

/// **Refuse to start on a grant the registry does not serve.** The domain reads
/// only that an operation's name is a plain one, because it does not know the
/// registry. A name nobody serves would be a grant that never works, and the
/// operator would learn it from a 404.
///
/// **A revoked app is not checked.** It is refused at the door and its keys stay
/// locked, so a grant it still holds is inert and never a reason not to start.
pub fn check_grants_are_served(
    apps: &[AppPrincipal],
    registry: &jojobot_mcp::app_ops::Registry,
) -> Result<(), String> {
    for app in apps.iter().filter(|app| !app.revoked) {
        for grant in &app.operations {
            if registry.get(&grant.operation).is_none() {
                return Err(format!(
                    "app {}: the operation {:?} is not one the server serves; the ones are {}",
                    app.id,
                    grant.operation,
                    registry.names().join(", ")
                ));
            }
        }
    }
    Ok(())
}

/// **What `jojobot app-token` prints**: a fresh token and its hash. It touches no
/// store. The operator puts the hash in the secret the module reads and gives the
/// token to the app.
pub fn token_report() -> String {
    let token = jojobot_domain::app::mint_token();
    let hash = hash_token(&token);
    format!("token: {token}\nhash:  {hash}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **An unavailable store never tells an app to resend a write blind.** A write
    /// that was taken may have landed before the store failed, so the answer says
    /// so, tells an app with a read grant to read first and an app without one that
    /// a resend may be a duplicate; a read keeps the plain advice.
    #[test]
    fn an_unavailable_write_may_have_landed_and_an_unavailable_read_may_be_resent() {
        let read = unavailable_text("recall");
        assert!(read.contains("send the same call again"), "{read}");
        for write in ["capture", "add_entity", "post_message", "set_charter"] {
            let text = unavailable_text(write);
            assert!(text.contains("may have landed"), "{write}: {text}");
            assert!(
                !text.contains("send the same call again"),
                "{write}: {text}"
            );
        }
    }

    /// The server refuses to start on a grant of an operation the registry does
    /// not serve, and names the operations it does.
    #[test]
    fn a_grant_of_an_operation_nobody_serves_is_refused_at_start() {
        use jojobot_domain::app::operations::OperationSpec;
        use jojobot_domain::app::{AppSpec, hash_token, mint_token};
        let app = |operation: &str| {
            AppPrincipal::from_spec(
                &AppSpec {
                    name: "springfield-watch".into(),
                    operation: String::new(),
                    thread: String::new(),
                    kind: String::new(),
                    keys: vec![],
                    operations: vec![OperationSpec {
                        operation: operation.into(),
                        kinds: vec![],
                        keys: vec![],
                        recipients: vec![],
                    }],
                    revoked: false,
                },
                &hash_token(&mint_token()),
            )
            .expect("a plain grant")
        };
        let registry = jojobot_mcp::app_ops::Registry::shipped();
        assert_eq!(
            check_grants_are_served(&[app("post_message")], &registry),
            Ok(())
        );
        let why = check_grants_are_served(&[app("dance")], &registry).expect_err("not served");
        assert!(why.contains("dance") && why.contains("capture"), "{why}");
    }

    /// **A revoked app's stale grant never stops the boot.** A revoked app is refused at
    /// the door and its keys stay locked, so a grant it still holds of an operation the
    /// registry no longer serves is inert. Paired in one read with a live app holding
    /// the same unserved grant, which still refuses and names the app and the operation.
    #[test]
    fn a_revoked_apps_unserved_grant_does_not_stop_the_boot() {
        use jojobot_domain::app::operations::OperationSpec;
        use jojobot_domain::app::{AppSpec, hash_token, mint_token};
        let app = |name: &str, operation: &str, revoked: bool| {
            AppPrincipal::from_spec(
                &AppSpec {
                    name: name.into(),
                    operation: String::new(),
                    thread: String::new(),
                    kind: String::new(),
                    keys: vec![],
                    operations: vec![OperationSpec {
                        operation: operation.into(),
                        kinds: vec![],
                        keys: vec![],
                        recipients: vec![],
                    }],
                    revoked,
                },
                &hash_token(&mint_token()),
            )
            .expect("a plain grant")
        };
        let registry = jojobot_mcp::app_ops::Registry::shipped();
        let live = app("springfield-watch", "post_message", false);
        let revoked = app("shelbyville-watch", "dance", true);
        assert_eq!(
            check_grants_are_served(&[live.clone(), revoked], &registry),
            Ok(())
        );
        let stale_live = app("capital-city-watch", "dance", false);
        let why = check_grants_are_served(&[live, stale_live], &registry).expect_err("not served");
        assert!(
            why.contains("capital-city-watch") && why.contains("dance"),
            "{why}"
        );
    }

    /// `jojobot app-token` prints a token an app can send and the hash the
    /// operator stores, and the hash is the one the server looks the token up by.
    #[test]
    fn the_token_report_prints_a_token_and_the_hash_the_server_looks_it_up_by() {
        let report = token_report();
        let token = report
            .lines()
            .find_map(|l| l.strip_prefix("token: "))
            .expect("a token line");
        let hash = report
            .lines()
            .find_map(|l| l.strip_prefix("hash:  "))
            .expect("a hash line");
        assert!(is_token(token));
        assert_eq!(hash, hash_token(token));
        assert_ne!(token_report(), report, "a fresh token each time");
    }
}
