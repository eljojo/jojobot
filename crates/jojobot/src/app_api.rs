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
//! 3. [`deploy_event`] and [`unstable_operation`] — the two routes. Each runs
//!    one operation of [`jojobot_mcp::app_ops`] and answers through [`respond`].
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
use jojobot_domain::app::operations::{Op, granted_operations};
use jojobot_domain::app::{AppPrincipal, AppStamp, DeployEvent, hash_token, is_token};
use jojobot_domain::request::in_time;
use jojobot_mcp::app_ops::{Answer, Call};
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

/// **The one mapping from how a call ended to the answer the app gets**, and the
/// line the log keeps of it.
fn respond(app: &AppPrincipal, operation: &str, end: Answer) -> Response {
    let (status, outcome, body) = match end {
        Answer::Done(view) => (StatusCode::OK, "done", view),
        Answer::Created(view) => (StatusCode::CREATED, "done", view),
        Answer::Outside(why) => (
            StatusCode::FORBIDDEN,
            "outside the grant",
            json!({ "error": why }),
        ),
        Answer::Invalid(why) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
            json!({ "error": why }),
        ),
        Answer::Refused(body) => (StatusCode::CONFLICT, "refused", body),
        Answer::Unavailable(why) => (
            StatusCode::SERVICE_UNAVAILABLE,
            "not taken",
            json!({ "error": why }),
        ),
    };
    tracing::info!(app = %app.id, operation, outcome, "app call answered");
    (status, Json(body)).into_response()
}

/// The path an app calls an operation at: the unstable tier.
pub const UNSTABLE_PATH: &str = "/app/unstable/{operation}";

/// **Record a deploy event**, at the route of its own that apps hold.
pub async fn deploy_event(
    axum::Extension(handler): axum::Extension<jojobot_mcp::Jojobot>,
    axum::Extension(app): axum::Extension<AppPrincipal>,
    Json(event): Json<DeployEvent>,
) -> Response {
    let end = jojobot_mcp::app_ops::record_deploy_event(&handler, &app, event).await;
    respond(&app, jojobot_domain::app::RECORD_DEPLOY_EVENT, end)
}

/// **Call one operation as the app.** The operation judges the call against the
/// app's grant before anything is written.
pub async fn unstable_operation(
    State(state): State<AppState>,
    axum::Extension(handler): axum::Extension<jojobot_mcp::Jojobot>,
    axum::Extension(app): axum::Extension<AppPrincipal>,
    axum::extract::Path(operation): axum::extract::Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let Some(op) = Op::parse(&operation) else {
        tracing::info!(app = %app.id, reason = "no such operation", "app call refused");
        let error = format!(
            "there is no operation {operation:?}; this app may call: {}",
            granted_operations(&app)
        );
        return (StatusCode::NOT_FOUND, Json(json!({ "error": error }))).into_response();
    };
    let stamp = AppStamp {
        app: app.id.to_string(),
        grant: operation.clone(),
        received_at: state.clock.now().to_string(),
    };
    let started = std::time::Instant::now();
    let run = jojobot_mcp::app_ops::run(
        op,
        Call {
            handler,
            app: app.clone(),
            stamp,
            body,
        },
    );
    let end = in_time(run).await;
    let end = end.unwrap_or_else(|late| Answer::Unavailable(late.to_string()));
    if let Some(metrics) = &state.metrics {
        use jojobot_mcp::observe::{CallEnd, CallObserver};
        let answered = matches!(&end, Answer::Done(_));
        metrics.call_answered(
            &format!("app_{}", op.name()),
            if answered {
                CallEnd::Answered
            } else {
                CallEnd::Refused
            },
            "",
            started.elapsed(),
        );
    }
    let end = match end {
        Answer::Unavailable(why) => {
            tracing::warn!(app = %app.id, operation, error = %why, "app call not taken");
            Answer::Unavailable(unavailable_text(op).to_string())
        }
        other => other,
    };
    respond(&app, &operation, end)
}

/// **What an app is told when the store could not take its call.** A read can be
/// sent again. A write may have landed before the store failed, so the app is
/// told it may have landed: an app with a read grant reads first, and one without
/// cannot tell, so a resend may be a duplicate.
fn unavailable_text(op: Op) -> &'static str {
    match op {
        Op::Recall => "the store could not take the call; send the same call again",
        _ => {
            "the store could not take the call, and the write may have landed; an app \
             holding a read grant reads to see whether it did before sending it again, and \
             an app without one cannot tell, so a resend may be a duplicate"
        }
    }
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
        let read = unavailable_text(Op::Recall);
        assert!(read.contains("send the same call again"), "{read}");
        for write in [Op::Capture, Op::AddEntity, Op::PostMessage] {
            let text = unavailable_text(write);
            assert!(text.contains("may have landed"), "{write:?}: {text}");
            assert!(
                !text.contains("send the same call again"),
                "{write:?}: {text}"
            );
        }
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
