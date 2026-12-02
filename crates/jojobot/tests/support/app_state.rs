//! **The server state a case serves from when it needs no auth, no ui and no request log**:
//! every port but memory is what the caller hands in (the mail and runs the stack was
//! started over, so the passes it ran seeded the boxes served), and memory is one log's reads
//! and writes with the search over its index, wired the way `main` wires them.

// A binary that includes this file reaches for one function of it.
#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::Arc;

use jojobot::AppState;
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::log::mail::Mail;
use jojobot_domain::memory::search::Search;
use jojobot_domain::session::Sessions;

pub fn app_state(
    addr: SocketAddr,
    reads: Reads,
    writes: Writes,
    search: Arc<dyn Search>,
    mailboxes: Arc<Mail>,
    sessions: Arc<dyn Sessions>,
) -> AppState {
    AppState {
        apps: Default::default(),
        metrics: None,
        resource: format!("http://{addr}/mcp"),
        issuer: None,
        validator: None,
        metadata_url: format!("http://{addr}/.well-known/oauth-protected-resource"),
        reads,
        writes,
        search,
        session_log: mailboxes.door("sessions"),
        counting: Arc::new(jojobot_adapters::counting::Counting::new(
            mailboxes.door("sessions"),
            jojobot_domain::clock::Clock::Real,
        )),
        mailboxes,
        sessions,
        teachings: Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        requests: None,
        registry: Arc::new(jojobot_mcp::sid::SessionRegistry::new()),
        ui: None,
        clock: jojobot_domain::clock::Clock::default(),
        quiet_after: None,
    }
}
