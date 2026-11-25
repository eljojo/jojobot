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
use jojobot_domain::mailbox::Mailboxes;
use jojobot_domain::memory::Memory;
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

impl LogStack {
    /// **A stack booted the way the binary boots one**: the kinds and the declarations the
    /// build ships, the records it supplies, then the startup passes (the handle registry,
    /// the shipped identities with their boxes, the instance record, the shipped types).
    pub async fn boot(
        clock: Clock,
        sessions: &Arc<dyn Sessions>,
        mailboxes: &Arc<dyn Mailboxes>,
    ) -> LogStack {
        let shipped: Vec<_> = jojobot_domain::memory::kinds::shipped_declarations()
            .into_iter()
            .chain(jojobot_mcp::seed::shipped_types())
            .collect();
        let harness = LogHarness::boot_at(clock, &jojobot_mcp::provisions(), &shipped).await;
        let registry = jojobot::wiring::run_startup_passes(
            sessions,
            &harness.writes,
            &harness.reads,
            mailboxes,
            &clock,
        )
        .await;
        let indexed = Arc::new(harness.indexed().await);
        let search: Arc<dyn Search> =
            Arc::new(Retrieval::new(indexed.index(), vec![indexed.clone()]));
        LogStack {
            harness,
            indexed,
            search,
            registry,
        }
    }

    /// **The state a case serves from**: every memory read answers from the log's State, every
    /// write commits to it, and `search` is the index the follower keeps. `memory` is the port
    /// that still stands beside them.
    pub fn app_state(
        &self,
        addr: SocketAddr,
        memory: Arc<dyn Memory>,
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
            memory,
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
