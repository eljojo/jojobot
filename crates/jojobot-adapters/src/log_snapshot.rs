//! One snapshot of every log-owned projection, followed by complete tail batches.
//! The family interpreters and codecs are the same ones ordinary writes use.

use jojobot_domain::log::projection::Memory;
use jojobot_domain::log::{LogError, LogStore, Position, ValidatedSnapshot, Validity};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// The batches that one read of the log returns.
pub(crate) const READ_BOUND: usize = 256;

include!(concat!(env!("OUT_DIR"), "/snapshot_shape.rs"));

const FORMAT: u32 = 2;

/// Stream the JSON through compression so publication never holds the whole JSON value.
pub(crate) fn encode(memory: &Memory) -> Result<Vec<u8>, LogError> {
    let encoder = zstd::stream::Encoder::new(Vec::new(), 1).map_err(unreadable)?;
    let mut buffered = std::io::BufWriter::new(encoder);
    serde_json::to_writer(&mut buffered, memory).map_err(unreadable)?;
    buffered
        .into_inner()
        .map_err(unreadable)?
        .finish()
        .map_err(unreadable)
}

/// The blob, and the milliseconds that its encode took.
fn encode_timed(memory: &Memory) -> Result<(Vec<u8>, u64), LogError> {
    let began = std::time::Instant::now();
    let blob = encode(memory)?;
    Ok((blob, began.elapsed().as_millis() as u64))
}

/// The process-wide count tests and foreign-shape boot tests share this lock.
#[cfg(test)]
pub(crate) static FINGERPRINT_SKIPS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn unreadable(error: impl std::fmt::Display) -> LogError {
    LogError::Store(error.to_string())
}

jojobot_domain::closed_set! {
    /// **Why a boot did not use the snapshot the log holds.** A skip is never silent:
    /// each one is counted, logged with its name, and the boot replays from zero.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Skip {
        /// The log holds no snapshot.
        NoneHeld => "none_held",
        /// The snapshot's format is not the one this build reads.
        Format => "format",
        /// The shape of the State changed: the build reads a different projection.
        Fingerprint => "fingerprint",
        /// The snapshot is of another log.
        Identity => "identity",
        /// The log's representation epoch moved on.
        Epoch => "epoch",
        /// An erasure reaches the snapshot's covered positions.
        Erasure => "erasure",
        /// The stored length is not the blob's length.
        Length => "length",
        /// The blob does not match its checksum.
        Checksum => "checksum",
        /// The snapshot is not tied to a completed batch of the log.
        Boundary => "boundary",
        /// The blob does not read as this build's State.
        Unreadable => "unreadable",
    }

    /// The name the boot line and the metric carry.
    pub const fn name;
    pub const ALL;
}

impl Skip {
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

/// **Whether `snapshot` is of the shape this build reads.** The one place the
/// rule is written: the boot refuses a snapshot that fails it.
pub(crate) fn is_this_builds(snapshot: &ValidatedSnapshot) -> bool {
    snapshot.projection_version == PROJECTION_FINGERPRINT
}

/// Whether an erasure since `snapshot` was taken reaches what it covers.
fn erasure_reaches(snapshot: &ValidatedSnapshot, validity: &Validity) -> bool {
    let erased_after = snapshot.erasure_epoch < validity.erasure_epoch
        && validity
            .earliest_affected_position
            .is_some_and(|first| snapshot.covered_position < first);
    snapshot.erasure_epoch != validity.erasure_epoch && !erased_after
}

/// **Whether the positions of `snapshot` are positions of this log**, whatever shape it has and
/// whether or not its blob reads.
fn counts_this_log(snapshot: &ValidatedSnapshot, validity: &Validity) -> bool {
    snapshot.log_identity == validity.log_identity
        && snapshot.representation_epoch == validity.representation_epoch
        && !erasure_reaches(snapshot, validity)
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
    if erasure_reaches(snapshot, validity) {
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

/// The memory of the snapshot the log holds, and the checksum of the last batch in it.
async fn restored(
    log: &dyn LogStore,
    validity: &Validity,
    held: Option<&ValidatedSnapshot>,
) -> Result<Result<(Memory, [u8; 32]), Skip>, LogError> {
    let Some(snapshot) = held else {
        return Ok(Err(Skip::NoneHeld));
    };
    if let Some(skip) = refusal(snapshot, validity) {
        return Ok(Err(skip));
    }
    // One bounded read of a checksum ties the snapshot to a completed batch. It does
    // not replay the prefix, even when that batch has many members.
    if snapshot.covered_position != Position(0)
        && log.checksum_ending_at(snapshot.covered_position).await? != Some(snapshot.batch_checksum)
    {
        return Ok(Err(Skip::Boundary));
    }
    let Ok(json) = zstd::stream::decode_all(&snapshot.blob[..]) else {
        return Ok(Err(Skip::Unreadable));
    };
    // **The one door a loaded memory comes through**: what a family leaves out of its
    // serialized form is made again here.
    let read = serde_json::from_slice::<Memory>(&json).map(Memory::restored);
    let Ok(Ok(mut memory)) = read else {
        return Ok(Err(Skip::Unreadable));
    };
    memory.position = snapshot.covered_position;
    Ok(Ok((memory, snapshot.batch_checksum)))
}

/// **The memory a start serves**, and the last event the newest snapshot holds. It is the
/// snapshot the log holds and the events after it, or the whole log when that snapshot cannot be
/// used, which is said and counted. A start that read the whole log leaves a snapshot.
///
/// **A log that ends before its snapshot refuses the start**, and the snapshot is kept: the log
/// lost events, and a new snapshot would remove what still holds them.
pub async fn boot(log: &dyn LogStore) -> Result<(Memory, Position), LogError> {
    let began = std::time::Instant::now();
    let validity = log.validity().await?;
    let held = log.load_snapshot().await?;
    let (mut memory, mut checksum, skip) = match restored(log, &validity, held.as_ref()).await? {
        Ok((memory, checksum)) => (memory, checksum, None),
        Err(skip) => (Memory::default(), [0; 32], Some(skip)),
    };
    let restored_at = memory.position;
    let snapshot_load_ms = began.elapsed().as_millis() as u64;
    let mut tail_batches = 0u64;
    loop {
        let batches = log.read_from(memory.position, READ_BOUND).await?;
        let Some(last) = batches.last() else {
            break;
        };
        checksum = last.header().checksum;
        tail_batches += batches.len() as u64;
        for batch in &batches {
            crate::writer::read_into(&mut memory, batch).map_err(LogError::Store)?;
        }
    }
    if let Some(held) = held.filter(|held| counts_this_log(held, &validity))
        && held.covered_position > memory.position
    {
        return Err(LogError::Store(format!(
            "the log ends at position {} and its snapshot covers position {}. Either the log \
             lost events and the snapshot is the longer copy, or the position that the snapshot \
             holds is damaged. The start is refused and changed neither of them. Restore the \
             store by the restore steps of the release, then start again",
            memory.position.0, held.covered_position.0
        )));
    }
    memory.refresh_working_on_writers();
    if let Some(skip) = skip {
        skipped(skip, memory.position == Position(0));
    }
    tracing::info!(
        from_snapshot = skip.is_none(),
        restored_at = restored_at.0,
        snapshot_load_ms,
        tail_batches,
        head = memory.position.0,
        total_ms = began.elapsed().as_millis() as u64,
        "event log boot"
    );
    let mut covered = restored_at;
    if skip.is_some() && memory.position != Position(0) {
        let now = jiff::Timestamp::now();
        let published = match encode_timed(&memory) {
            Ok(encoded) => publish(log, validity, encoded, memory.position, checksum, now).await,
            Err(error) => Err(error),
        };
        match published {
            Ok(()) => covered = memory.position,
            Err(error) => {
                tracing::warn!(%error, "no snapshot after replay; the boot uses the replayed State")
            }
        }
    }
    Ok((memory, covered))
}

/// **Publish `memory` as the snapshot of the log.** It replays nothing: later events stay in the
/// tail. Publication checks the generation again atomically in the backend.
pub(crate) async fn take(
    log: &dyn LogStore,
    memory: Arc<Memory>,
    at: jiff::Timestamp,
) -> Result<(), LogError> {
    // Read first, so a generation that moves while the memory is encoded refuses the result.
    let validity = log.validity().await?;
    let covered = memory.position;
    let checksum = match covered {
        Position(0) => [0; 32],
        covered => log
            .checksum_ending_at(covered)
            .await?
            .ok_or_else(|| LogError::Store(format!("no batch of the log ends at {}", covered.0)))?,
    };
    // Off the executor: the memory of a served log takes a long time to encode.
    let encoded = tokio::task::spawn_blocking(move || encode_timed(&memory))
        .await
        .map_err(unreadable)??;
    publish(log, validity, encoded, covered, checksum, at).await
}

/// Leave a snapshot on a log no process serves, for a case.
#[cfg(any(test, feature = "testing"))]
pub async fn take_snapshot(log: &dyn LogStore, at: jiff::Timestamp) -> Result<Position, LogError> {
    let (memory, _) = boot(log).await?;
    let covered = memory.position;
    take(log, Arc::new(memory), at).await?;
    Ok(covered)
}

async fn publish(
    log: &dyn LogStore,
    validity: Validity,
    (blob, encode_ms): (Vec<u8>, u64),
    covered_position: Position,
    batch_checksum: [u8; 32],
    at: jiff::Timestamp,
) -> Result<(), LogError> {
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
    // The memory report reads these two keys from the server's log. Said here, on the
    // caller's task: the encode can run on a blocking thread.
    tracing::info!(
        encoded_bytes = snapshot.blob.len(),
        encode_ms,
        "served State encoded"
    );
    log.store_snapshot(&snapshot).await
}

#[cfg(test)]
mod shape;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod closed_set_words {
    #[test]
    fn closed_set_words_skip() {
        use super::Skip;

        let cases = [
            (Skip::NoneHeld, "none_held"),
            (Skip::Format, "format"),
            (Skip::Fingerprint, "fingerprint"),
            (Skip::Identity, "identity"),
            (Skip::Epoch, "epoch"),
            (Skip::Erasure, "erasure"),
            (Skip::Length, "length"),
            (Skip::Checksum, "checksum"),
            (Skip::Boundary, "boundary"),
            (Skip::Unreadable, "unreadable"),
        ];
        assert_eq!(Skip::ALL, cases.map(|(variant, _)| variant));
        for (variant, word) in cases {
            assert_eq!(variant.name(), word);
        }
    }
}
