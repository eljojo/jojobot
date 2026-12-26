//! **The State a process holds, and the one way a batch of the log reaches it.** The boot's
//! replay, the seam's catch-up and a write's own commit all apply a [`StoredBatch`] here, so
//! a State replayed from the log is the State the writes built.

use std::sync::Arc;

use jojobot_domain::log::projection::{ApplyError, Member, State};
use jojobot_domain::log::{Position, Range, SealedBatch};

use crate::family_codec::{CodecError, Undecoded, decode_member};

/// The batches one read of the log returns.
pub(crate) const READ_BOUND: usize = 256;

/// **One batch of the log, read.** Every member keeps its own position, which is the batch's
/// first position plus its place in the batch. The writer publishes a batch in this form once
/// its State has applied it, so a subscriber reads the members and not the store.
#[derive(Debug)]
pub struct StoredBatch {
    pub range: Range,
    /// The members this build could read, of every family.
    pub members: Vec<(Position, Member)>,
    /// Why the first claims member that could not be read could not. None of the batch's
    /// claims is applied then.
    unreadable_claim: Option<String>,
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
        let mut unreadable_claim = None;
        for (index, bytes) in batch.members().iter().enumerate() {
            match decode_member(bytes) {
                Ok(Some(member)) => {
                    members.push((Position(range.first.0 + index as u64), member));
                }
                Ok(None) => {}
                Err(Undecoded::Claim(why)) => {
                    unreadable_claim.get_or_insert_with(|| {
                        format!("the batch ending at {}: {why}", range.last.0)
                    });
                }
                Err(Undecoded::Other(error)) => return Err(error),
            }
        }
        Ok(Self {
            range,
            members,
            unreadable_claim,
            import: crate::ledger_seam::is_claims_import(batch),
        })
    }

    /// **The batch a write committed**, from the members it was sealed of, in their order.
    pub(crate) fn committed(range: Range, members: Vec<Member>, import: bool) -> Self {
        Self {
            range,
            members: (range.first.0..).map(Position).zip(members).collect(),
            unreadable_claim: None,
            import,
        }
    }
}

/// **The State, and how far into the log it has applied.**
pub struct Replica {
    /// Every family's State. One replay of the log fills them all, because a batch may carry
    /// members of several. A read takes this pointer and drops the lock, so a change goes
    /// through [`Arc::make_mut`]: it copies the State only while a read still holds it.
    pub projection: Arc<State>,
    #[cfg(test)]
    pub(crate) writer_refreshes: usize,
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
    /// A commit's outcome was not known: the log may hold a batch this State has not applied.
    pub(crate) behind: bool,
    /// A committed apply failed: no read may use the partial State before a replay.
    pub(crate) replay_required: bool,
}

impl Replica {
    /// The State of every batch through `position`.
    pub(crate) fn at(projection: State, position: Position) -> Self {
        Self {
            // A State restored from a snapshot that covers the import holds its event.
            claims_import: projection.claims.import_completed(),
            #[cfg(test)]
            writer_refreshes: 0,
            projection: Arc::new(projection),
            applied: position,
            claims_applied: position,
            claims_unreadable: None,
            behind: false,
            replay_required: false,
        }
    }

    /// The State of a log with no history.
    pub(crate) fn empty() -> Self {
        Self::at(State::default(), Position(0))
    }

    /// Finish the writer map before the State is lent to readers.
    pub(crate) fn refresh_working_on_writers(&mut self) {
        #[cfg(test)]
        {
            self.writer_refreshes += 1;
        }
        Arc::make_mut(&mut self.projection).refresh_working_on_writers();
    }

    /// **Apply one batch.** A member its family refuses is an error that leaves the batch
    /// applied in part, so the caller replays before the State is read again.
    pub(crate) fn apply(&mut self, batch: &StoredBatch) -> Result<(), ApplyError> {
        for (position, member) in &batch.members {
            if !matches!(member, Member::Claims(_)) {
                Arc::make_mut(&mut self.projection).apply(member, *position)?;
            }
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
        if let Some(why) = &batch.unreadable_claim {
            return Err(why.clone());
        }
        for (position, member) in &batch.members {
            if matches!(member, Member::Claims(_)) {
                crate::claims_log::apply(Arc::make_mut(&mut self.projection), member, *position)
                    .map_err(|error| error.to_string())?;
            }
        }
        self.claims_applied = batch.range.last;
        self.claims_import |= self.projection.claims.import_completed();
        Ok(())
    }
}
