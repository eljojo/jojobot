//! **The one codec of an event family whose payload is its own wire form.** No mirror of the
//! domain's types is kept here: the payload enum serializes itself, serde writes the
//! variant name, and that name, under the family's prefix, is the event kind. The envelope
//! is the log's [`Event`]. A family adds an `impl` of [`FamilyEvent`] and nothing else, and
//! its golden-bytes table pins what it writes (a payload change is a representation change,
//! rule 677, never a silent one).
//!
//! **A kind this build does not know, or a meaning it does not read, is an error and never
//! skipped**: skipping would drop a fact. A kind under another family's prefix is not an
//! error; it belongs to that family's reader and answers `None`.

use jojobot_domain::log::Event;
use jojobot_domain::log::claims::ClaimEvent;
use jojobot_domain::log::mail::MailEvent;
use jojobot_domain::log::projection::Member;
use jojobot_domain::log::sessions::SessionEvent;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::claims_log::codec as claims;
use crate::ledger_log::codec as ledger;
use crate::teaching_log::codec as teaching;

/// The meaning version every event of a family written today carries.
pub const MEANING_VERSION: u32 = 1;

/// A family's payload: its own wire form, and the name the kind is built from.
pub trait FamilyEvent: Serialize + DeserializeOwned {
    /// What every kind of this family starts with.
    const FAMILY: &'static str;
    /// The variant name serde writes for this payload.
    fn kind(&self) -> &'static str;
}

impl FamilyEvent for MailEvent {
    const FAMILY: &'static str = "Mail";
    fn kind(&self) -> &'static str {
        MailEvent::kind(self)
    }
}

impl FamilyEvent for SessionEvent {
    const FAMILY: &'static str = "Sessions";
    fn kind(&self) -> &'static str {
        SessionEvent::kind(self)
    }
}

/// Why stored bytes are not an event of this family that this build understands.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CodecError {
    #[error("an event could not be read: {0}")]
    Unreadable(String),
    #[error("an event has a kind or meaning this build does not know: {0} v{1}")]
    Unknown(String, u32),
}

/// The stored form of an event, with the kind and meaning version this build writes.
/// Attribution and source times remain those of the supplied envelope.
pub fn encode<P: FamilyEvent>(event: &Event<P>) -> Result<Vec<u8>, CodecError> {
    serde_json::to_vec(&Event {
        event_kind: format!("{}{}", P::FAMILY, event.payload.kind()),
        meaning_version: MEANING_VERSION,
        actor: event.actor.clone(),
        run: event.run.clone(),
        session_card: event.session_card.clone(),
        request: event.request.clone(),
        part: event.part.clone(),
        occurred_at: event.occurred_at,
        written_at: event.written_at,
        imported_source_time: event.imported_source_time,
        payload: &event.payload,
    })
    .map_err(unreadable)
}

/// Whether the event in `bytes` is one of `family`'s, by the kind its envelope names.
pub(crate) fn is_of(bytes: &[u8], family: &str) -> serde_json::Result<bool> {
    Ok(kind_of(bytes)?.starts_with(family))
}

fn kind_of(bytes: &[u8]) -> serde_json::Result<String> {
    #[derive(serde::Deserialize)]
    struct Named {
        event_kind: String,
    }
    Ok(serde_json::from_slice::<Named>(bytes)?.event_kind)
}

/// **This family's events, out of a log that holds every family's.** A kind that starts
/// with the family prefix is this family's and must decode; any other kind belongs to
/// another reader and gives `None`.
pub fn decode_own<P: FamilyEvent>(bytes: &[u8]) -> Result<Option<Event<P>>, CodecError> {
    if !is_of(bytes, P::FAMILY).map_err(unreadable)? {
        return Ok(None);
    }
    decode(bytes).map(Some)
}

fn decode<P: FamilyEvent>(bytes: &[u8]) -> Result<Event<P>, CodecError> {
    let event: Event<P> = serde_json::from_slice(bytes).map_err(unreadable)?;
    if event.meaning_version != MEANING_VERSION
        || event.event_kind != format!("{}{}", P::FAMILY, event.payload.kind())
    {
        return Err(CodecError::Unknown(event.event_kind, event.meaning_version));
    }
    Ok(event)
}

fn unreadable(error: impl std::fmt::Display) -> CodecError {
    CodecError::Unreadable(error.to_string())
}

/// **One member of a stored batch, read.**
#[expect(
    clippy::large_enum_variant,
    reason = "it is taken apart as soon as it is read, and none is kept"
)]
pub(crate) enum Stored {
    Member(Member),
    /// A claims event, or why it could not be read: its reader decides what that stops.
    Claim(Result<Event<ClaimEvent>, String>),
}

/// **The one reader of every family's events.** The kind is read once and names the family,
/// and that family's codec reads the event. A kind of no family this build knows is `None`.
pub(crate) fn decode_stored(bytes: &[u8]) -> Result<Option<Stored>, CodecError> {
    let kind = kind_of(bytes).map_err(unreadable)?;
    let of = |family: &str| kind.starts_with(family);
    Ok(Some(if of(teaching::FAMILY) {
        Stored::Member(Member::Teaching(
            teaching::decode(bytes).map_err(unreadable)?,
        ))
    } else if of(ledger::FAMILY) {
        Stored::Member(Member::Ledger(ledger::decode(bytes).map_err(unreadable)?))
    } else if of(MailEvent::FAMILY) {
        Stored::Member(Member::Mail(decode(bytes)?))
    } else if of(SessionEvent::FAMILY) {
        Stored::Member(Member::Sessions(decode(bytes)?))
    } else if of(claims::FAMILY) {
        Stored::Claim(claims::decode(bytes).map_err(|e| e.to_string()))
    } else {
        return Ok(None);
    }))
}

/// The member's own codec. The established families keep their existing wire forms.
pub fn encode_member(member: &Member) -> Result<Vec<u8>, CodecError> {
    match member {
        Member::Teaching(event) => Ok(teaching::encode(event)),
        Member::Ledger(event) => Ok(ledger::encode(event)),
        Member::Mail(event) => encode(event),
        Member::Sessions(event) => encode(event),
    }
}

#[cfg(test)]
mod tests;
