//! **When the serving process takes a snapshot of the log's State.** The design
//! (event log, section 7) names three moments: after a full replay or family
//! import, after [`CADENCE`] events, and on an orderly shutdown with writes not
//! yet covered. A snapshot is the State the process serves, encoded where it stands, and
//! that State is coherent at the last batch it applied. The shutdown snapshot is the
//! writer's last job. The number is an engineering default to measure, not a setting.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use jojobot_domain::log::{LogError, Position};

use crate::ledger_seam::Seam;
use crate::writer::Writer;

/// How many committed events past the newest snapshot make the next one due.
pub const CADENCE: u64 = 10_000;

/// How often the serving loop asks whether a snapshot is due.
pub const TICK: Duration = Duration::from_secs(30);

/// **The snapshots of the log the process serves from**: the State they are taken of, and
/// the position the newest one covers.
pub struct ServingSnapshots {
    seam: Arc<Seam>,
    cadence: u64,
    covered: Mutex<Position>,
}

impl ServingSnapshots {
    /// Those of the log `writer` writes, when it is open.
    pub fn of(writer: &Writer) -> Option<Self> {
        writer.seam().map(Self::over)
    }

    /// Start from the position the boot's snapshot covered, as
    /// [`crate::log_snapshot::credited`] reads it off the boot: a restored snapshot
    /// or one successfully published from the boot's full replay earns coverage.
    /// A full replay whose snapshot publication failed earns zero coverage.
    fn over(seam: Arc<Seam>) -> Self {
        let covered = Mutex::new(crate::log_snapshot::credited(seam.boot_report()));
        Self {
            seam,
            cadence: CADENCE,
            covered,
        }
    }

    /// The position the newest snapshot this process knows covers.
    pub fn covered(&self) -> Position {
        *self.covered.lock().expect("the coverage is not poisoned")
    }

    /// Take a snapshot when the State holds at least `uncovered` events the newest one does
    /// not. A State that may be behind the log takes none: the next write settles it.
    async fn take_past(
        &self,
        uncovered: u64,
        at: jiff::Timestamp,
    ) -> Result<Option<Position>, LogError> {
        let Some(applied) = self.seam.applied() else {
            return Ok(None);
        };
        if applied.0.saturating_sub(self.covered().0) < uncovered {
            return Ok(None);
        }
        let covered = crate::log_snapshot::take(self.seam.clone(), at).await?;
        let mut newest = self.covered.lock().expect("the coverage is not poisoned");
        *newest = covered.max(*newest);
        Ok(Some(covered))
    }

    /// **Take a snapshot and say so**, with the `moment` it was taken at. A failed one is
    /// logged and nothing else: a snapshot is disposable, so a miss costs boot time.
    async fn keep(&self, uncovered: u64, moment: &str) {
        match self.take_past(uncovered, jiff::Timestamp::now()).await {
            Ok(Some(covered)) => tracing::info!(covered = covered.0, "snapshot taken{moment}"),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, "snapshot not taken{moment}; until one is, a boot replays more of the log")
            }
        }
    }

    /// A family import landed: cover it, so the next boot does not replay it.
    pub async fn after_import(&self) {
        self.keep(1, " after import").await;
    }

    /// Serve until `stop` ends. The writer takes the shutdown snapshot separately.
    pub async fn run(&self, stop: impl std::future::Future<Output = ()>) {
        self.run_every(TICK, stop).await;
    }

    async fn run_every(&self, every: Duration, stop: impl std::future::Future<Output = ()>) {
        tokio::pin!(stop);
        let mut ticks = tokio::time::interval(every);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                () = &mut stop => break,
                _ = ticks.tick() => self.keep(self.cadence, "").await,
            }
        }
    }

    /// Called as the writer's last job, after its other writes have drained.
    pub async fn shutdown(&self) {
        self.keep(1, " at shutdown").await;
    }
}

#[cfg(test)]
mod serving_tests;
#[cfg(test)]
mod tests;
