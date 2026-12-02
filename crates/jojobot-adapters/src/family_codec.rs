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
use serde::Serialize;
use serde::de::DeserializeOwned;

/// The meaning version every event of a family written today carries.
pub const MEANING_VERSION: u32 = 1;

/// A family's payload: its own wire form, and the name the kind is built from.
pub trait FamilyEvent: Serialize + DeserializeOwned {
    /// What every kind of this family starts with.
    const FAMILY: &'static str;
    /// The variant name serde writes for this payload.
    fn kind(&self) -> &'static str;
}

impl FamilyEvent for jojobot_domain::log::mail::MailEvent {
    const FAMILY: &'static str = "Mail";
    fn kind(&self) -> &'static str {
        jojobot_domain::log::mail::MailEvent::kind(self)
    }
}

impl FamilyEvent for jojobot_domain::log::sessions::SessionEvent {
    const FAMILY: &'static str = "Sessions";
    fn kind(&self) -> &'static str {
        jojobot_domain::log::sessions::SessionEvent::kind(self)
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
    .map_err(|e| CodecError::Unreadable(e.to_string()))
}

/// **This family's events, out of a log that holds every family's.** A kind that starts
/// with the family prefix is this family's and must decode; any other kind belongs to
/// another reader and gives `None`.
pub fn decode_own<P: FamilyEvent>(bytes: &[u8]) -> Result<Option<Event<P>>, CodecError> {
    #[derive(serde::Deserialize)]
    struct Named {
        event_kind: String,
    }
    let named: Named =
        serde_json::from_slice(bytes).map_err(|e| CodecError::Unreadable(e.to_string()))?;
    if !named.event_kind.starts_with(P::FAMILY) {
        return Ok(None);
    }
    let event: Event<P> =
        serde_json::from_slice(bytes).map_err(|e| CodecError::Unreadable(e.to_string()))?;
    if event.meaning_version != MEANING_VERSION
        || event.event_kind != format!("{}{}", P::FAMILY, event.payload.kind())
    {
        return Err(CodecError::Unknown(event.event_kind, event.meaning_version));
    }
    Ok(Some(event))
}

/// The projection member carried by a family on the shared codec.
pub fn decode_member(
    bytes: &[u8],
) -> Result<Option<jojobot_domain::log::projection::Member>, CodecError> {
    use jojobot_domain::log::projection::Member;
    if let Some(event) = decode_own::<jojobot_domain::log::mail::MailEvent>(bytes)? {
        return Ok(Some(Member::Mail(event)));
    }
    Ok(decode_own::<jojobot_domain::log::sessions::SessionEvent>(bytes)?.map(Member::Sessions))
}

/// The member's own codec. The established families keep their existing wire forms.
pub fn encode_member(
    member: &jojobot_domain::log::projection::Member,
) -> Result<Vec<u8>, CodecError> {
    use jojobot_domain::log::projection::Member;
    match member {
        Member::Teaching(event) => Ok(crate::teaching_log::codec::encode(event)),
        Member::Ledger(event) => Ok(crate::ledger_log::codec::encode(event)),
        Member::Mail(event) => encode(event),
        Member::Sessions(event) => encode(event),
    }
}

#[cfg(test)]
mod tests;
