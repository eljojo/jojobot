//! The durable boundary: complete, immutable batches, never business-policy reads.
//!
//! Event meaning belongs to each domain interpreter. Storage preserves the
//! sealed envelopes byte for byte, including unknown versions and source times.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub mod claims;
pub mod command;
pub mod mail;
pub mod projection;
pub mod sessions;
pub(crate) mod shared_map;
pub mod watch;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

macro_rules! identity {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize, schemars::JsonSchema)]
        pub struct $name(pub String);
    )+};
}

identity!(
    ObjectId,
    RecordId,
    RunId,
    SessionCardId,
    MessageId,
    BatchId,
    RequestId
);

/// The family chooses P and its encoding before sealing; a backend decodes neither.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Event<P> {
    pub event_kind: String,
    pub meaning_version: u32,
    pub actor: Option<crate::actor::Actor>,
    pub run: Option<RunId>,
    pub session_card: Option<SessionCardId>,
    pub request: Option<RequestId>,
    pub part: Option<String>,
    pub occurred_at: Option<Timestamp>,
    pub written_at: Option<Timestamp>,
    pub imported_source_time: Option<Timestamp>,
    pub payload: P,
}

/// Zero is the empty prefix. An event occupies one position; a cursor is exclusive.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Eq,
    PartialEq,
    Ord,
    PartialOrd,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
pub struct Position(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Range {
    pub first: Position,
    pub last: Position,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Header {
    pub batch_id: BatchId,
    pub expected_previous_position: Position,
    pub first_position: Position,
    pub event_count: u64,
    pub append_time_utc: Timestamp,
    pub representation_version: u32,
    pub checksum: [u8; 32],
}

/// Each member is an already encoded typed Event. No backend re-encodes it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SealedBatch {
    header: Header,
    members: Vec<Vec<u8>>,
}

impl SealedBatch {
    pub fn seal(
        batch_id: BatchId,
        previous: Position,
        at: Timestamp,
        representation_version: u32,
        members: Vec<Vec<u8>>,
    ) -> Result<Self, LogError> {
        let count = u64::try_from(members.len()).map_err(|_| LogError::InvalidBatch)?;
        if count == 0 || previous.0.checked_add(count).is_none() {
            return Err(LogError::InvalidBatch);
        }
        // Length framing distinguishes [a, bc] from [ab, c], and [] from [empty].
        let mut digest = Sha256::new();
        for member in &members {
            digest.update((member.len() as u64).to_be_bytes());
            digest.update(member);
        }
        Ok(Self {
            header: Header {
                batch_id,
                expected_previous_position: previous,
                first_position: Position(previous.0 + 1),
                event_count: count,
                append_time_utc: at,
                representation_version,
                checksum: digest.finalize().into(),
            },
            members,
        })
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    pub fn members(&self) -> &[Vec<u8>] {
        &self.members
    }

    pub fn range(&self) -> Range {
        Range {
            first: self.header.first_position,
            last: Position(self.header.expected_previous_position.0 + self.header.event_count),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Append {
    Committed(Range),
    DefinitelyNotCommitted,
    Indeterminate,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum LogError {
    /// A constraint refused the batch before append; changing the call can admit it.
    #[error("{0}")]
    Refused(String),
    #[error("the write is empty or too large; send changes that fit in one write")]
    InvalidBatch,
    #[error("this write conflicts with one already recorded; read before writing again")]
    Conflict,
    #[error("{}", crate::request::INDETERMINATE_WRITE)]
    Indeterminate,
    #[error("jojobot could not access its recorded writes: {0}; read before writing again")]
    Store(String),
}

/// Reserved storage shape only. The projection layer validates compatibility,
/// epochs, complete-byte checksum and length before supplying this opaque blob.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValidatedSnapshot {
    pub snapshot_format_version: u32,
    pub projection_version: u32,
    pub log_identity: String,
    pub representation_epoch: u64,
    pub erasure_epoch: u64,
    pub covered_position: Position,
    pub batch_checksum: [u8; 32],
    pub created_at: Timestamp,
    pub checksum: [u8; 32],
    pub serialized_length: u64,
    pub blob: Vec<u8>,
}

/// Snapshot validity belongs to the log generation. An erasure invalidates
/// snapshots covering its earliest affected position, including that position.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Validity {
    pub log_identity: String,
    pub representation_epoch: u64,
    pub erasure_epoch: u64,
    pub earliest_affected_position: Option<Position>,
}

impl Validity {
    /// A serializer from an earlier generation cannot publish after a rewrite.
    pub fn permits_publication(&self, snapshot: &ValidatedSnapshot) -> bool {
        snapshot.log_identity == self.log_identity
            && snapshot.representation_epoch == self.representation_epoch
            && snapshot.erasure_epoch == self.erasure_epoch
    }
}

/// No maintenance, erasure or Memory methods are available through this port.
#[async_trait::async_trait]
pub trait LogStore: Send + Sync {
    /// Read the identity and validity epochs together, from one log generation.
    async fn validity(&self) -> Result<Validity, LogError>;

    async fn append(
        &self,
        expected_head: Position,
        batch: &SealedBatch,
    ) -> Result<Append, LogError>;

    /// At most bound complete batches whose last position is after position.
    /// An interior cursor returns its whole batch. Unknown commit status is an
    /// error, never an empty tail that a caller could mistake for non-commit.
    async fn read_from(
        &self,
        position: Position,
        bound: usize,
    ) -> Result<Vec<SealedBatch>, LogError>;

    /// The checksum of the batch whose last position is `position`, or none when no batch
    /// ends there. A store that holds the checksum beside the positions overrides this and
    /// reads no member; the default reads the whole batch.
    async fn checksum_ending_at(&self, position: Position) -> Result<Option<[u8; 32]>, LogError> {
        let Some(before) = position.0.checked_sub(1) else {
            return Ok(None);
        };
        Ok(self
            .read_from(Position(before), 1)
            .await?
            .first()
            .filter(|batch| batch.range().last == position)
            .map(|batch| batch.header().checksum))
    }

    async fn load_snapshot(&self) -> Result<Option<ValidatedSnapshot>, LogError>;
    async fn store_snapshot(&self, snapshot: &ValidatedSnapshot) -> Result<(), LogError>;
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_store_error_keeps_its_cause_in_display() {
        let cause = "alpha";
        let shown = super::LogError::Store(cause.into()).to_string();
        assert!(shown.contains(cause), "{shown}");
        assert_ne!(
            shown, cause,
            "the cause needs the failed operation's context"
        );
    }
}
