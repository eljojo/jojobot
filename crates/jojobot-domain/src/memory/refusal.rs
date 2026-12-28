//! The refusal vocabulary of the domain: every way a memory write or read says no.

use super::*;

/// Why a memory operation failed. Adapters map their transport/parse errors into
/// these; the domain and the MCP layer speak only this vocabulary.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MemoryError {
    /// A rule said no, and said all of it.
    #[error(transparent)]
    Declined(#[from] Box<Declined>),
    /// **The guard stopped the write on a name.** A verb that can be blocked answers it as
    /// [`Guarded::Blocked`], so no caller of one meets it as an error.
    #[error("'{attempted}' was blocked by the write guard")]
    Blocked {
        attempted: EntityId,
        candidates: Vec<guard::EntityMatch>,
    },
    /// The commit may have landed, but no result can be reconstructed.
    #[error("{}", crate::request::INDETERMINATE_WRITE)]
    Indeterminate,
    /// The claim is malformed for storage (empty, or spans multiple lines).
    #[error("bad claim: {0}")]
    InvalidFact(String),
    /// The subject id is not a well-formed entity id (see [`validate_subject_in`]).
    /// Treated as adversarial: it never reaches the store.
    /// **The refusal carries its own reason**, because there are three and they
    /// have three repairs: the handle is not shaped like one, the kind set was
    /// never loaded, or nobody declared that kind. **It does not recite a list
    /// of kinds**: the set is data, so a sentence naming ten of them is one
    /// that goes stale the first time an instance declares an eleventh.
    #[error("invalid entity id {0}")]
    InvalidSubject(String),
    /// **Nothing loaded the kind set, so no handle can be read** — including
    /// the most ordinary handle in the store.
    ///
    /// Apart from [`InvalidSubject`](Self::InvalidSubject) because the repair
    /// is a different act by a different person (rule 68). That one says the
    /// call carries something wrong and the caller fixes it. This one says the
    /// call is fine: the set is loaded at startup, no verb re-reads it, and
    /// what repairs it is a person restarting the server. Telling a caller to
    /// send the same call again here is advice that cannot succeed.
    ///
    /// `attempted` carries the handle that could not be read, when one was
    /// named. A read that failed on stored rows has no single handle to blame,
    /// and blaming one would be a guess.
    #[error("{}{}", attempted_handle(attempted), kinds::NotAKind::SetNeverLoaded)]
    KindsNeverLoaded {
        /// The handle that could not be read, if the call named one.
        attempted: Option<String>,
    },
    /// A fact address didn't parse (see [`FactAddress::parse`]).
    #[error("bad claim address '{0}': expected kind:slug#local-id, e.g. person:alpha#f3")]
    InvalidAddress(String),
    /// An entity field is malformed for storage (empty, multi-line, or carrying
    /// markdown that would break out of its frontmatter line).
    #[error("invalid entity: {0}")]
    InvalidEntity(String),
    /// The edge doesn't hold: a shape without an object (or the reverse), or an
    /// object of the wrong kind for its shape.
    #[error("invalid edge: {0}")]
    InvalidEdge(String),
    /// The search query can't be served as asked (see
    /// [`SearchQuery::validate`](search::SearchQuery::validate)).
    #[error("invalid query: {0}")]
    InvalidQuery(String),
    /// The type declaration is malformed for storage: no keys, a key named
    /// twice, or a name that is not one plain label (see
    /// [`validate_type`](types::validate_type)). **It never says a record is
    /// wrong** — nothing on this path checks a record against a declaration.
    #[error("invalid type: {0}")]
    InvalidType(String),
    /// **The write would finish a thing while something it needs is not met.**
    ///
    /// The write is well formed, and the thing stays as it is. A caller who
    /// finishes it anyway sends the same write again with the token this refusal
    /// minted and a reason, and the reason is kept (rule 769).
    #[error(
        "this cannot be finished while what it needs is unmet: {}. Finish each need, or send \
         the same write again with the override_token this refusal carries and an \
         override_reason",
        needs.join(", ")
    )]
    UnmetNeeds {
        /// The thing the write finishes, as its handle.
        subject: String,
        /// Each need that is not met, as `handle (why)`. A boxed slice, so the error
        /// stays under the size clippy holds an error to.
        needs: Box<[String]>,
    },
    /// **The value is no number, under a key a collection numbers by.** A
    /// numbered member holds a positive whole number in its one spelling.
    #[error(
        "'{collection}' numbers its members by '{key}', and '{value}' is no positive whole \
         number"
    )]
    NotANumber {
        /// The collection that numbers its members.
        collection: String,
        /// The key the members are numbered by.
        key: String,
        /// What the write put under the key.
        value: String,
    },
    /// The named entity doesn't exist. Same rule: report, never create.
    #[error("no entity '{attempted}'{}", nearest_handles(nearest))]
    UnknownEntity {
        /// The handle that missed.
        attempted: String,
        /// What the write guard found nearby.
        nearest: Vec<guard::EntityMatch>,
    },
    /// The store or its wire failed. An uncertain commit is
    /// [`Indeterminate`](Self::Indeterminate); a rejected concurrent write is
    /// [`Conflict`](Self::Conflict), which calls for a retry rather than repair.
    #[error("store error: {0}")]
    Store(String),
    /// **The store holds something a person has to repair.** It was reached and it
    /// answered, but what it holds is damaged: merge events that lead back to
    /// where they began, a row edited by hand into a shape no write makes. The
    /// same call sent again meets the same damage, so it is not
    /// [`Store`](Self::Store), which says the store could not be reached and that
    /// trying again is reasonable; and it is not
    /// [`Refused`](Self::Refused), which says the call broke a rule. Nothing the
    /// caller changes in the call helps.
    ///
    /// `what` names the damage and the things in it, as handles, for the person
    /// who repairs it. An adapter that keys things by an id names them by the
    /// handle they answer to before it answers.
    #[error("the store holds damage a person must repair: {what}")]
    StoredDamage {
        /// What is damaged and which things are in it.
        what: String,
        /// The handles of the damaged things, when the reader knows them apart
        /// from the sentence. Empty when it names them only in `what`.
        things: Vec<EntityId>,
    },
    /// **The store was reached and refused the write**: a rule it enforces
    /// itself (a key that would be held twice, a reference to nothing, a
    /// required value left out) stopped it. The word is the rule's kind and
    /// nothing else; the server's own account is logged and never crosses.
    ///
    /// **Not [`MemoryError::Store`].** That one says the store could not be
    /// reached and that trying again is reasonable. A refusal is the store
    /// answering promptly and correctly, and the same call sent again meets the
    /// same refusal. A caller told the store is down retries a write that can
    /// never land.
    #[error(
        "the store refused this write on a rule it enforces ({0}); nothing was written, and \
         sending the same call again will meet the same refusal"
    )]
    Refused(String),
    /// **A write collided with another that committed the same instant.**
    ///
    /// The store's own optimistic concurrency caught it before either write
    /// could corrupt the other: nothing here was written, the row is
    /// exactly as it was before the call, and the store itself is working —
    /// it answered promptly and correctly. Retrying is not a guess or an
    /// escalation: the same call, sent again, either lands cleanly against
    /// the now-current state or collides again for the same transient
    /// reason, and either way no person needs to look at anything.
    #[error(
        "this write collided with another that landed the same instant; nothing was written \
         here — the store is working, and retrying the same call is the right response to a \
         transient conflict rather than a mistake in what was sent"
    )]
    Conflict,
}

/// **No claim is there.** Never made and never guessed at: the addresses that do exist come back.
pub fn no_such_claim(attempted: impl ToString, nearest: Vec<String>) -> MemoryError {
    let attempted = attempted.to_string();
    let live = match nearest.is_empty() {
        true => "That entity holds no claims yet: capture one first.".to_string(),
        false => format!(
            "The addresses that do exist here are: {}.",
            nearest.join(", ")
        ),
    };
    let say = format!(
        "'{attempted}' addresses no claim jojobot holds, and this verb creates none. {live} \
         Recall the entity if none of them is what you meant: every claim comes back with the \
         address that edits it"
    );
    decline("UnknownFact", attempted, say).into()
}

/// **A record the build supplies has no row**, so nothing under its handle can be moved.
pub fn supplied_handle(attempted: impl ToString) -> MemoryError {
    let attempted = attempted.to_string();
    let say = format!(
        "'{attempted}' is a thing the build supplies: it exists, and nothing is stored under it \
         to move, so sending this again will not change the answer. Claims and settings written \
         to it with capture stay on top of what the build ships; only renaming, archiving or \
         merging the thing itself is refused"
    );
    decline("SuppliedHandle", attempted, say).into()
}

/// **A handle folded into another forwards**, and is no side of a write (rule 261). A chain of
/// forwards is refused and not followed, so a read never walks one.
pub fn forwards_to(attempted: impl ToString, into: impl std::fmt::Display) -> MemoryError {
    let attempted = attempted.to_string();
    let say = format!("'{attempted}' was already folded into '{into}': name '{into}' instead");
    decline("AlreadyMerged", attempted, say).into()
}

/// Name the handle a never-loaded refusal was reached through, when there is
/// one to name.
pub(super) fn attempted_handle(attempted: &Option<String>) -> String {
    match attempted {
        Some(handle) => format!("'{handle}': "),
        None => String::new(),
    }
}

/// Render the guard's nearby candidates for an error message.
pub(super) fn nearest_handles(nearest: &[guard::EntityMatch]) -> String {
    if nearest.is_empty() {
        return String::new();
    }
    let list: Vec<String> = nearest
        .iter()
        .map(|m| format!("{} ({})", m.handle, m.name))
        .collect();
    format!("; did you mean: {}", list.join(", "))
}

/// **What the one port answers, as the memory error a caller handles.** An append whose
/// outcome is not known is indeterminate and one the log moved under is a conflict; the
/// rest is the store.
impl From<crate::log::LogError> for MemoryError {
    fn from(error: crate::log::LogError) -> Self {
        use crate::log::LogError;
        match error {
            LogError::Indeterminate => Self::Indeterminate,
            LogError::Conflict => Self::Conflict,
            LogError::Store(why) => Self::Store(why),
            LogError::Refused(reason) => Self::Refused(reason),
            LogError::InvalidBatch => Self::Store(error.to_string()),
        }
    }
}

/// The things an answer could not read, each with the reason. The rest of it is served
/// (rule 130).
pub type Damaged = std::collections::BTreeMap<EntityId, MemoryError>;

impl MemoryError {
    /// Whether a rule refused under this word.
    pub fn is(&self, code: &str) -> bool {
        matches!(self, MemoryError::Declined(declined) if declined.code == code)
    }

    /// **What to name for a read that met this at `met`**: the things stored damage says are
    /// damaged, or `met` itself when it names none.
    pub fn named_from(self, met: EntityId) -> Damaged {
        match &self {
            MemoryError::StoredDamage { things, .. } if !things.is_empty() => things
                .iter()
                .map(|thing| (thing.clone(), self.clone()))
                .collect(),
            _ => Damaged::from([(met, self)]),
        }
    }
}
