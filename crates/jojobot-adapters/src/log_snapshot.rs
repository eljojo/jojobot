//! One snapshot of every log-owned projection, followed by complete tail batches.
//! The family interpreters and codecs are the same ones ordinary writes use.

use jojobot_domain::log::projection::State;
use jojobot_domain::log::{LogError, LogStore, Position, ValidatedSnapshot, Validity};
use sha2::{Digest, Sha256};
use std::sync::Arc;

use crate::ledger_seam::Seam;
use crate::replica::{READ_BOUND, Replica, StoredBatch};

include!(concat!(env!("OUT_DIR"), "/snapshot_shape.rs"));

const FORMAT: u32 = 2;

/// Stream the JSON through compression so publication never holds the whole JSON value.
pub(crate) fn encode(state: &State) -> Result<Vec<u8>, LogError> {
    let encoder = zstd::stream::Encoder::new(Vec::new(), 1).map_err(unreadable)?;
    let mut buffered = std::io::BufWriter::new(encoder);
    serde_json::to_writer(&mut buffered, state).map_err(unreadable)?;
    buffered
        .into_inner()
        .map_err(unreadable)?
        .finish()
        .map_err(unreadable)
}

/// The process-wide count tests and foreign-shape boot tests share this lock.
#[cfg(test)]
pub(crate) static FINGERPRINT_SKIPS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub struct Boot {
    pub replica: Replica,
    batch_checksum: [u8; 32],
    /// What the boot did, for its line and for a case that reads it.
    pub report: BootReport,
}

impl Boot {
    /// The boot of a log with no history: an empty State at position zero.
    fn empty() -> Self {
        Boot {
            replica: Replica::empty(),
            batch_checksum: [0; 32],
            report: BootReport::default(),
        }
    }
}

/// **What one boot did**: whether it started from a snapshot and how far the snapshot
/// reached, what loading it cost, and the batches replayed after it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BootReport {
    pub from_snapshot: bool,
    pub restored_at: u64,
    /// The position this boot published from its replayed State, or zero.
    pub published_at: u64,
    /// The bytes of the snapshot the boot read, and the time its State took to decode.
    pub snapshot_bytes: u64,
    pub decode_ms: u64,
    pub tail_batches: u64,
}

fn unreadable(error: impl std::fmt::Display) -> LogError {
    LogError::Store(error.to_string())
}

/// **Why a boot did not use the snapshot the log holds.** A skip is never silent:
/// each one is counted, logged with its name, and the boot replays from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// The log holds no snapshot.
    NoneHeld,
    /// The snapshot's format is not the one this build reads.
    Format,
    /// The shape of the State changed: the build reads a different projection.
    Fingerprint,
    /// The snapshot is of another log.
    Identity,
    /// The log's representation epoch moved on.
    Epoch,
    /// An erasure reaches the snapshot's covered positions.
    Erasure,
    /// The stored length is not the blob's length.
    Length,
    /// The blob does not match its checksum.
    Checksum,
    /// The snapshot is not tied to a completed batch of the log.
    Boundary,
    /// The blob does not read as this build's State.
    Unreadable,
}

impl Skip {
    pub const ALL: [Skip; 10] = [
        Skip::NoneHeld,
        Skip::Format,
        Skip::Fingerprint,
        Skip::Identity,
        Skip::Epoch,
        Skip::Erasure,
        Skip::Length,
        Skip::Checksum,
        Skip::Boundary,
        Skip::Unreadable,
    ];

    /// The name the boot line and the metric carry.
    pub const fn name(self) -> &'static str {
        match self {
            Skip::NoneHeld => "none_held",
            Skip::Format => "format",
            Skip::Fingerprint => "fingerprint",
            Skip::Identity => "identity",
            Skip::Epoch => "epoch",
            Skip::Erasure => "erasure",
            Skip::Length => "length",
            Skip::Checksum => "checksum",
            Skip::Boundary => "boundary",
            Skip::Unreadable => "unreadable",
        }
    }

    /// **Where this reason sits in [`Skip::ALL`] and in the counters.** An
    /// exhaustive match, so a variant added to the enum has to be placed here
    /// before the crate builds, and a place past the end of `ALL` fails the count
    /// instead of passing unseen.
    const fn index(self) -> usize {
        match self {
            Skip::NoneHeld => 0,
            Skip::Format => 1,
            Skip::Fingerprint => 2,
            Skip::Identity => 3,
            Skip::Epoch => 4,
            Skip::Erasure => 5,
            Skip::Length => 6,
            Skip::Checksum => 7,
            Skip::Boundary => 8,
            Skip::Unreadable => 9,
        }
    }
}

static SKIPS: [std::sync::atomic::AtomicU64; Skip::ALL.len()] =
    [const { std::sync::atomic::AtomicU64::new(0) }; Skip::ALL.len()];

/// How many boots of this process skipped a snapshot, by reason.
pub fn skip_counts() -> Vec<(&'static str, u64)> {
    Skip::ALL
        .iter()
        .zip(&SKIPS)
        .map(|(skip, count)| {
            (
                skip.name(),
                count.load(std::sync::atomic::Ordering::Relaxed),
            )
        })
        .collect()
}

/// A shape change is the designed replay path. Other defects warn; an empty
/// log with no snapshot has nothing to recover and is ordinary too.
fn skipped(skip: Skip, nothing_to_replay: bool) {
    SKIPS[skip.index()].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if skip == Skip::Fingerprint {
        tracing::info!(
            reason = skip.name(),
            "the State's shape changed: replaying the log"
        );
    } else if skip == Skip::NoneHeld && nothing_to_replay {
        tracing::info!(
            reason = skip.name(),
            "no snapshot held and no history to replay; the boot starts from an empty log"
        );
    } else {
        tracing::warn!(
            reason = skip.name(),
            "SNAPSHOT NOT USED — the boot replays the whole log, not a fast boot"
        );
    }
}

/// **The position a boot's snapshot covers**, or zero when the boot
/// neither restored nor published one. A refused snapshot earns no coverage; a
/// successful publication from this boot's replayed State does.
pub(crate) fn credited(report: &BootReport) -> Position {
    if report.published_at != 0 {
        Position(report.published_at)
    } else if report.from_snapshot {
        Position(report.restored_at)
    } else {
        Position(0)
    }
}

/// **Whether `snapshot` is of the shape this build reads.** The one place the
/// rule is written: the boot refuses a snapshot that fails it.
pub(crate) fn is_this_builds(snapshot: &ValidatedSnapshot) -> bool {
    snapshot.projection_version == PROJECTION_FINGERPRINT
}

/// **The reason `snapshot` cannot be used against `validity`**, or none when it
/// can. The checks run in a fixed order, so one defect has one name.
fn refusal(snapshot: &ValidatedSnapshot, validity: &Validity) -> Option<Skip> {
    // Format zero stands for an unreadable row, not a changed State shape.
    if snapshot.snapshot_format_version != 0 && !is_this_builds(snapshot) {
        return Some(Skip::Fingerprint);
    }
    if snapshot.snapshot_format_version != FORMAT {
        return Some(Skip::Format);
    }
    if snapshot.log_identity != validity.log_identity {
        return Some(Skip::Identity);
    }
    if snapshot.representation_epoch != validity.representation_epoch {
        return Some(Skip::Epoch);
    }
    let erased_after = snapshot.erasure_epoch < validity.erasure_epoch
        && validity
            .earliest_affected_position
            .is_some_and(|first| snapshot.covered_position < first);
    if snapshot.erasure_epoch != validity.erasure_epoch && !erased_after {
        return Some(Skip::Erasure);
    }
    if snapshot.serialized_length != snapshot.blob.len() as u64 {
        return Some(Skip::Length);
    }
    if snapshot.checksum != <[u8; 32]>::from(Sha256::digest(&snapshot.blob)) {
        return Some(Skip::Checksum);
    }
    None
}

async fn restored(log: &dyn LogStore, validity: &Validity) -> Result<Result<Boot, Skip>, LogError> {
    let Some(snapshot) = log.load_snapshot().await? else {
        return Ok(Err(Skip::NoneHeld));
    };
    if let Some(skip) = refusal(&snapshot, validity) {
        return Ok(Err(skip));
    }
    // One bounded read of a checksum ties the snapshot to a completed batch. It does
    // not replay the prefix, even when that batch has many members.
    if snapshot.covered_position != Position(0)
        && log.checksum_ending_at(snapshot.covered_position).await? != Some(snapshot.batch_checksum)
    {
        return Ok(Err(Skip::Boundary));
    }
    let decoding = std::time::Instant::now();
    let state = {
        let Ok(json) = zstd::stream::decode_all(&snapshot.blob[..]) else {
            return Ok(Err(Skip::Unreadable));
        };
        let Ok(state) = serde_json::from_slice::<State>(&json) else {
            return Ok(Err(Skip::Unreadable));
        };
        state
    };
    // **The one door a loaded State comes through**: what a family leaves out of its
    // serialized form is made again here.
    let Ok(state) = state.restored() else {
        return Ok(Err(Skip::Unreadable));
    };
    Ok(Ok(Boot {
        replica: Replica::at(state, snapshot.covered_position),
        batch_checksum: snapshot.batch_checksum,
        report: BootReport {
            from_snapshot: true,
            restored_at: snapshot.covered_position.0,
            published_at: 0,
            snapshot_bytes: snapshot.blob.len() as u64,
            decode_ms: decoding.elapsed().as_millis() as u64,
            tail_batches: 0,
        },
    }))
}

/// Restore a compatible whole State, or replay from zero when it is disposable.
/// **A boot that cannot use the snapshot the log holds says so and is counted.**
pub async fn boot(log: &dyn LogStore) -> Result<Boot, LogError> {
    let began = std::time::Instant::now();
    let validity = log.validity().await?;
    // The skip is reported once the replay is done: whether the log held any history
    // is known only then.
    let mut skip_to_report = None;
    let (mut boot, from_snapshot) = match restored(log, &validity).await? {
        Ok(boot) => (boot, true),
        Err(skip) => {
            skip_to_report = Some(skip);
            (Boot::empty(), false)
        }
    };
    let (restored_at, loaded_ms) = (boot.replica.applied, began.elapsed().as_millis() as u64);
    let mut tail_batches = 0u64;
    loop {
        let batches = log.read_from(boot.replica.applied, READ_BOUND).await?;
        if batches.is_empty() {
            boot.replica.refresh_working_on_writers();
            if let Some(skip) = skip_to_report {
                skipped(skip, boot.replica.applied == Position(0));
            }
            boot.report.tail_batches = tail_batches;
            tracing::info!(
                from_snapshot,
                restored_at = restored_at.0,
                snapshot_load_ms = loaded_ms,
                snapshot_bytes = boot.report.snapshot_bytes,
                snapshot_decode_ms = boot.report.decode_ms,
                tail_batches,
                head = boot.replica.applied.0,
                total_ms = began.elapsed().as_millis() as u64,
                "event log boot"
            );
            // A State whose claims stopped at a member this build cannot read is not
            // published as the State of the whole log.
            if !from_snapshot
                && boot.replica.applied != Position(0)
                && boot.replica.claims_unreadable.is_none()
            {
                let (position, checksum) = (boot.replica.applied, boot.batch_checksum);
                let now = jiff::Timestamp::now();
                let published = match encode(&boot.replica.projection) {
                    Ok(blob) => publish(log, validity, blob, position, checksum, now).await,
                    Err(error) => Err(error),
                };
                match published {
                    Ok(position) => boot.report.published_at = position.0,
                    Err(error) => {
                        tracing::warn!(%error, "no snapshot after replay; the boot uses the replayed State")
                    }
                }
            }
            return Ok(boot);
        }
        for batch in batches {
            let read = StoredBatch::read(&batch).map_err(unreadable)?;
            boot.replica.apply(&read).map_err(unreadable)?;
            boot.batch_checksum = batch.header().checksum;
            tail_batches += 1;
        }
    }
}

/// **Publish the State the process serves** as the snapshot of the log, and answer the
/// position it covers. It replays nothing and reads no batch: the State is whole at the last
/// batch it applied, and later appends stay in the tail. Publication checks the generation
/// again atomically in the backend.
pub(crate) async fn take(seam: Arc<Seam>, at: jiff::Timestamp) -> Result<Position, LogError> {
    let log = seam.store().clone();
    // Read first, so a generation that moves while the State is encoded refuses the result.
    let validity = log.validity().await?;
    // Off the executor: the State of a served log takes a long time to encode.
    let (blob, covered) = tokio::task::spawn_blocking(move || seam.encoded())
        .await
        .map_err(unreadable)??;
    let checksum = match covered {
        Position(0) => [0; 32],
        covered => log
            .checksum_ending_at(covered)
            .await?
            .ok_or_else(|| LogError::Store(format!("no batch of the log ends at {}", covered.0)))?,
    };
    publish(&*log, validity, blob, covered, checksum, at).await
}

/// Leave a snapshot on a log no process serves, for a case: the log is opened as a process
/// opens it, and the State that opening holds is published.
#[cfg(any(test, feature = "testing"))]
pub async fn take_snapshot(
    log: &(impl LogStore + Clone + 'static),
    at: jiff::Timestamp,
) -> Result<Position, LogError> {
    let seam = Seam::over(Arc::new(log.clone()))
        .await
        .map_err(unreadable)?;
    take(seam, at).await
}

async fn publish(
    log: &dyn LogStore,
    validity: Validity,
    blob: Vec<u8>,
    covered_position: Position,
    batch_checksum: [u8; 32],
    at: jiff::Timestamp,
) -> Result<Position, LogError> {
    let snapshot = ValidatedSnapshot {
        snapshot_format_version: FORMAT,
        projection_version: PROJECTION_FINGERPRINT,
        log_identity: validity.log_identity,
        representation_epoch: validity.representation_epoch,
        erasure_epoch: validity.erasure_epoch,
        covered_position,
        batch_checksum,
        created_at: at,
        checksum: Sha256::digest(&blob).into(),
        serialized_length: blob.len() as u64,
        blob,
    };
    log.store_snapshot(&snapshot).await?;
    Ok(covered_position)
}

#[cfg(test)]
mod shape;
#[cfg(test)]
mod tests;
