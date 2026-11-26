//! **A served stack over the log alone**: the reads, the writes, the search index and the
//! follower of one [`LogHarness`], behind the [`AppState`] a case serves from. A case that
//! writes through a verb finds the write through `recall` and `search`, because the follower
//! tells the index and the reads answer from the State the writes landed in.
//!
//! **The memory port is still beside it.** `AppState.memory` and the mail and session
//! decorators take one until their parts of step 6 land, so a caller hands one in; nothing
//! the stack reads or writes goes through it.

// A binary that includes this file reaches for one function of it.
#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::Arc;

use jojobot::AppState;
use jojobot_adapters::search::{IndexedMemory, Retrieval};
use jojobot_adapters::testing::log_harness::LogHarness;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::mailbox::Mailboxes;
use jojobot_domain::memory::search::Search;
use jojobot_domain::session::Sessions;

/// The log, the index over its State, and the search over that index.
pub struct LogStack {
    pub harness: LogHarness,
    pub indexed: Arc<IndexedMemory>,
    pub search: Arc<dyn Search>,
    /// The handle registry the startup passes filled from the board.
    pub registry: Arc<jojobot_mcp::sid::SessionRegistry>,
}

/// A [`LogStack`] before its startup passes.
pub struct Opened {
    pub harness: LogHarness,
    pub indexed: Arc<IndexedMemory>,
    pub search: Arc<dyn Search>,
}

impl Opened {
    /// **Run the startup passes the binary runs** over the decorated ports: the handle
    /// registry, the shipped identities with their boxes, the instance record and the
    /// shipped types.
    pub async fn start(
        self,
        clock: Clock,
        sessions: &Arc<dyn Sessions>,
        mailboxes: &Arc<dyn Mailboxes>,
    ) -> LogStack {
        let registry = jojobot::wiring::run_startup_passes(
            sessions,
            &self.harness.writes,
            &self.harness.reads,
            mailboxes,
            &clock,
        )
        .await;
        LogStack {
            harness: self.harness,
            indexed: self.indexed,
            search: self.search,
            registry,
        }
    }
}

impl LogStack {
    /// **A stack booted the way the binary boots one**: the kinds and the declarations the
    /// build ships, the records it supplies, then the startup passes (the handle registry,
    /// the shipped identities with their boxes, the instance record, the shipped types).
    pub async fn boot(
        clock: Clock,
        sessions: &Arc<dyn Sessions>,
        mailboxes: &Arc<dyn Mailboxes>,
    ) -> LogStack {
        Self::open(clock, None)
            .await
            .start(clock, sessions, mailboxes)
            .await
    }

    /// **The harness, the index over its State and the search over that index**, with no
    /// startup pass run. The mail and session ports a case decorates take the index and the
    /// reads before the passes, and the passes take the decorated ports, so the two halves
    /// are called one after the other ([`Opened::start`]). A `log` the caller keeps boots over
    /// what an earlier stack wrote, as a restart does.
    pub async fn open(clock: Clock, log: Option<InMemoryLog>) -> Opened {
        let shipped: Vec<_> = jojobot_domain::memory::kinds::shipped_declarations()
            .into_iter()
            .chain(jojobot_mcp::seed::shipped_types())
            .collect();
        Self::open_declaring(clock, log, &shipped).await
    }

    async fn open_declaring(
        clock: Clock,
        log: Option<InMemoryLog>,
        shipped: &[jojobot_domain::memory::types::DeclaredType],
    ) -> Opened {
        let supplied = jojobot_mcp::provisions();
        let harness = match log {
            None => LogHarness::boot_at(clock, &supplied, shipped).await,
            Some(log) => LogHarness::boot_over_at(clock, log, &supplied, shipped).await,
        };
        let indexed = Arc::new(harness.indexed().await);
        let search: Arc<dyn Search> =
            Arc::new(Retrieval::new(indexed.index(), vec![indexed.clone()]));
        Opened {
            harness,
            indexed,
            search,
        }
    }

    /// **The state a case serves from**: every memory read answers from the log's State, every
    /// write commits to it, and `search` is the index the follower keeps. `memory` is the port
    /// that still stands beside them.
    pub fn app_state(
        &self,
        addr: SocketAddr,
        mailboxes: Arc<dyn Mailboxes>,
        sessions: Arc<dyn Sessions>,
        clock: Clock,
    ) -> AppState {
        AppState {
            apps: Default::default(),
            metrics: None,
            resource: format!("http://{addr}/mcp"),
            issuer: None,
            validator: None,
            metadata_url: format!("http://{addr}/.well-known/oauth-protected-resource"),
            reads: self.harness.reads.clone(),
            writes: self.harness.writes.clone(),
            search: self.search.clone(),
            mailboxes,
            sessions,
            teachings: Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
            requests: None,
            registry: self.registry.clone(),
            ui: None,
            clock,
            quiet_after: None,
        }
    }
}
