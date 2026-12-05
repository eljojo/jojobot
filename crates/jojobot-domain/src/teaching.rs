//! Teaching — whether a session has already been told how a domain behaves.
//!
//! **The problem this answers.** A rule an agent needs is sometimes true only
//! at the moment it decides whether to write: "a further claim does not
//! destroy the one already there" has to reach a session before it decides
//! not to write a second, contradicting claim — not after, on a receipt the
//! session that needed it will never call. A footer on every read reaches
//! that session too, forever, on every call it ever makes. Neither is right;
//! what is wanted is once, and early enough.
//!
//! **The shape is a fact, not a rule.** A `domain` is a caller-declared
//! string — `"claims"`, and later whatever else needs this — never a
//! compiled enum: this build has already paid once for a fixed set of kinds
//! that had to become data, and a teaching domain is not going to be the
//! second one.
//!
//! **Keyed on the session's handle, not its card.** A session's [`Sid`] exists
//! from the moment it boots; the store row a session eventually gets
//! ([`crate::session::SessionId`]) exists only once something writes. The
//! sessions this exists for are exactly the ones that only ever read — they
//! search, they see a claim, they decide — so keying on the card would mean
//! the read-only case, which is the whole reason this exists, never
//! qualifies for a row at all.
//!
//! **One row per `(sid, domain)`, and existence is the whole answer.**
//! `first_contact` reports whether this call is the one that created the row.
//! There is no separate "has been taught" read: a caller that needs to know
//! calls the same verb it would call to record it, because those are one
//! question, not two.

use jiff::Timestamp;

use crate::session::Sid;

pub mod events;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

/// **The widest domain the ledger's store holds**, in characters: the width of
/// the `domain` column. A domain over it is refused by the store, so every key a
/// caller builds is kept within it, and the test double refuses what the store
/// refuses.
pub const DOMAIN_WIDTH: usize = 64;

/// The pure last selection of an answer's teaching domains. The ledger runs it
/// inside its writer over the candidates still untaught at that position.
pub type ContactSelection = Box<
    dyn FnOnce(&std::collections::BTreeSet<String>) -> std::collections::BTreeSet<String> + Send,
>;

/// A port onto the per-session teaching ledger.
///
/// **Records, never gates.** Nothing here withholds anything or answers
/// `blocked` — a caller decides what to do with a `true`; this only tells the
/// truth about whether it has said so before.
#[jojobot_forward::port(
    callback = forward_teachings,
    scope = "teaching",
    uses(crate::session::Sid, ::jiff::Timestamp)
)]
pub trait Teachings: Send + Sync {
    /// Record that `domain` has reached this session, and say whether this is
    /// the first time.
    ///
    /// `true` means no earlier call recorded this `(sid, domain)` pair, and
    /// this one just did — the caller should teach. `false` means an earlier
    /// call already did, on this session or a predecessor it resumed from
    /// (the same `sid` addresses both), and this one changed nothing.
    ///
    /// `at` is passed in rather than read off a clock, so the store stays
    /// deterministic under test — the same convention [`crate::mailbox`]
    /// uses for `sent_at`.
    async fn first_contact(
        &self,
        sid: &Sid,
        domain: &str,
        at: Timestamp,
    ) -> Result<bool, TeachingError>;

    /// Record the domains kept by one answer, returning only the domains this
    /// call first taught. A caller uses the result to remove a part another
    /// answer taught first.
    async fn first_contacts(
        &self,
        sid: &Sid,
        domains: &[String],
        at: Timestamp,
    ) -> Result<std::collections::BTreeSet<String>, TeachingError> {
        self.select_contacts(sid, domains, Box::new(|untaught| untaught.clone()), at)
            .await
    }

    /// Select against the writer's current teaching State, then commit only
    /// the kept domains once. Selection must not keep an absent candidate.
    async fn select_contacts(
        &self,
        sid: &Sid,
        domains: &[String],
        select: ContactSelection,
        at: Timestamp,
    ) -> Result<std::collections::BTreeSet<String>, TeachingError>;

    /// Forget everything this session was taught, so its next contact with
    /// any domain is a first contact again.
    ///
    /// Another session's rows are untouched. A session with no rows is not an
    /// error: there is nothing to forget.
    async fn forget(&self, sid: &Sid) -> Result<(), TeachingError>;

    /// **Whether this pair is in the ledger — a read that records nothing.**
    /// [`first_contact`](Self::first_contact) is the other way to ask and it
    /// writes the row as it answers, so a caller that must know without marking
    /// the pair asks here.
    ///
    /// The default reads the whole list and looks the pair up; a port that can
    /// answer for one pair says so by overriding it. A port with neither is an
    /// error, never `false`: an answer of absent that was a guess would offer a
    /// session what it already read.
    async fn has_contact(&self, sid: &Sid, domain: &str) -> Result<bool, TeachingError> {
        match self.taught().await? {
            Some(all) => Ok(all.iter().any(|(s, d)| s == sid && d == domain)),
            None => Err(TeachingError::Store(
                "this ledger keeps no list to look a pair up in".to_string(),
            )),
        }
    }

    /// **Every `(sid, domain)` pair the ledger holds** — what a reader that keeps
    /// the whole ledger in memory fills itself from. `None`, the default, says
    /// this port keeps no list it can hand over, so a reader must ask
    /// [`first_contact`](Self::first_contact) each time.
    async fn taught(&self) -> Result<Option<Vec<(Sid, String)>>, TeachingError> {
        Ok(None)
    }
}

/// Why a teaching operation failed. Adapters map their transport errors into
/// this; the domain and the MCP layer speak only this vocabulary.
#[derive(Debug, Clone, thiserror::Error)]
pub enum TeachingError {
    /// The commit may have landed, but no result can be reconstructed.
    #[error("{}", crate::request::INDETERMINATE_WRITE)]
    Indeterminate,
    /// The store could not be reached or answered with something this port
    /// cannot read.
    #[error("teaching store error: {0}")]
    Store(String),
    /// **The store was reached and refused the write** on a rule it enforces
    /// itself: see [`crate::memory::MemoryError::Refused`], the same distinction
    /// on this rail. The word is the rule's kind and nothing of the server's own
    /// account.
    #[error(
        "the store refused this write on a rule it enforces ({0}); nothing was written, and \
         sending the same call again will meet the same refusal"
    )]
    Refused(String),
    /// **A write collided with another that landed the same instant** — see
    /// [`crate::memory::MemoryError::Conflict`], the same distinction on
    /// this rail: the store answered correctly and promptly, so this is not
    /// the escalate-to-a-person failure [`TeachingError::Store`] is.
    #[error(
        "this write collided with another that landed the same instant; nothing was written \
         here — the store is working, and retrying the same call is the right response to a \
         transient conflict rather than a mistake in what was sent"
    )]
    Conflict,
}
