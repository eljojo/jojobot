//! **The State a process holds, and the one way a batch of the log reaches it.** The boot's
//! replay, the seam's catch-up and a write's own commit all apply a [`StoredBatch`] here, so
//! a State replayed from the log is the State the writes built.

use jojobot_domain::log::claims::ClaimEvent;
use jojobot_domain::log::projection::{ApplyError, Member, State};
use jojobot_domain::log::{Event, Position, Range, SealedBatch};
use jojobot_domain::request::events::LedgerEvent;

use crate::family_codec::{CodecError, Stored, decode_stored};

/// The batches one read of the log returns.
pub(crate) const READ_BOUND: usize = 256;

type Placed<T> = Vec<(Position, T)>;

/// **One batch of the log, read.** Every member keeps its own position, which is the batch's
/// first position plus its place in the batch. The writer publishes a batch in this form once
/// its State has applied it, so a subscriber reads the members and not the store.
#[derive(Debug)]
pub struct StoredBatch {
    pub range: Range,
    /// The members of every family but the claims.
    pub members: Placed<Member>,
    /// The claims events, or why one of them could not be read.
    claims: Result<Placed<Event<ClaimEvent>>, String>,
    /// The batch is the claims import, by the id it carries.
    import: bool,
}

impl StoredBatch {
    /// **Read a batch the log holds.** A member that cannot be read is an error, except a
    /// claims member: that one leaves the batch's claims unread and says why, because every
    /// write that spends a request id needs the ledgers, and the claims can catch up later.
    pub(crate) fn read(batch: &SealedBatch) -> Result<Self, CodecError> {
        let range = batch.range();
        let mut members = Vec::new();
        let mut claims = Ok(Vec::new());
        for (index, bytes) in batch.members().iter().enumerate() {
            let position = Position(range.first.0 + index as u64);
            match decode_stored(bytes)? {
                Some(Stored::Member(member)) => members.push((position, member)),
                Some(Stored::Claim(Ok(event))) => {
                    if let Ok(read) = &mut claims {
                        read.push((position, event));
                    }
                }
                Some(Stored::Claim(Err(why))) if claims.is_ok() => {
                    claims = Err(format!("the batch ending at {}: {why}", range.last.0));
                }
                Some(Stored::Claim(Err(_))) | None => {}
            }
        }
        Ok(Self {
            range,
            members,
            claims,
            import: crate::ledger_seam::is_claims_import(batch),
        })
    }

    /// **The batch a write committed**, from the events it was sealed of and in their order:
    /// the ledger events, the claims events, then the other members.
    pub(crate) fn committed(
        range: Range,
        events: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        members: Vec<Member>,
        import: bool,
    ) -> Self {
        let mut positions = (range.first.0..).map(Position);
        let mut placed: Placed<Member> = positions
            .by_ref()
            .zip(events.into_iter().map(Member::Ledger))
            .collect();
        let claims = claims
            .into_iter()
            .map(|claim| (positions.next().expect("positions go on"), claim))
            .collect();
        placed.extend(
            members
                .into_iter()
                .map(|member| (positions.next().expect("positions go on"), member)),
        );
        Self {
            range,
            members: placed,
            claims: Ok(claims),
            import,
        }
    }

    /// The members a write may have been decided over. No write is decided over the teaching
    /// family. A claims member that could not be read counts: it moved the head with no change
    /// to the claims State, which is as much a move past a decision as one that applied. A
    /// caller reads only whether its sum of these moved, so such a batch counts as one.
    pub(crate) fn decided_over(&self) -> u64 {
        let members = self
            .members
            .iter()
            .filter(|(_, member)| !matches!(member, Member::Teaching(_)))
            .count();
        (members + self.claims.as_ref().map_or(1, Vec::len)) as u64
    }
}

/// **The State, and how far into the log it has applied.**
pub struct Replica {
    /// Every family's State. One replay of the log fills them all, because a batch may carry
    /// members of several.
    pub projection: State,
    /// The position of the last batch applied.
    pub applied: Position,
    /// **The position of the last batch whose claims members were applied.** It follows
    /// `applied` while every claims member reads. A claims member the process cannot read (a
    /// declaration naming a kind the set does not hold yet) stops it, and `claims_unreadable`
    /// says why: the other families go on, the claims State stays at the last batch it could
    /// read whole, and [`Seam::settle_claims`](crate::ledger_seam::Seam::settle_claims) reads
    /// on from here once the member can be read.
    pub claims_applied: Position,
    /// Why the claims State stopped behind the log, while it is behind.
    pub claims_unreadable: Option<String>,
    /// **The log holds a completed claims import.** A claims event staged before it would
    /// make the import skip the history it covers, so none is staged until this is set.
    pub claims_import: bool,
}

impl Replica {
    /// The State of every batch through `position`.
    pub(crate) fn at(projection: State, position: Position) -> Self {
        Self {
            // A State restored from a snapshot that covers the import holds its event.
            claims_import: projection.claims.import_completed(),
            projection,
            applied: position,
            claims_applied: position,
            claims_unreadable: None,
        }
    }

    /// The State of a log with no history.
    pub(crate) fn empty() -> Self {
        Self::at(State::default(), Position(0))
    }

    /// **Apply one batch.** A member its family refuses is an error that leaves the batch
    /// applied in part, so the caller replays before the State is read again.
    pub(crate) fn apply(&mut self, batch: &StoredBatch) -> Result<(), ApplyError> {
        for (position, member) in &batch.members {
            self.projection.apply(member, *position)?;
        }
        // While the claims State is behind the log nothing more is applied to it, so it never
        // skips a batch it could not read. It may also have read ahead of `applied`.
        if self.claims_unreadable.is_none() && batch.range.last > self.claims_applied {
            self.claims_unreadable = self.apply_claims(batch).err();
        }
        self.claims_import |= batch.import;
        self.applied = batch.range.last;
        Ok(())
    }

    /// **Apply the claims events of one batch, all of them or none**, and say why when one
    /// cannot be read.
    pub(crate) fn apply_claims(&mut self, batch: &StoredBatch) -> Result<(), String> {
        for (position, event) in batch.claims.as_ref().map_err(Clone::clone)? {
            crate::claims_log::apply(&mut self.projection.claims, event, *position);
        }
        self.claims_applied = batch.range.last;
        self.claims_import |= self.projection.claims.import_completed();
        Ok(())
    }
}
