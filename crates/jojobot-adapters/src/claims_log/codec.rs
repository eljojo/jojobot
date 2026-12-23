//! **The stored form of a claims event**: the log envelope with the payload as the domain's
//! own `ClaimEvent`, which is its own stored form (serde writes the variant name under the
//! key `shape`, and a few fields name the module that spells them as the log already holds
//! them). `meaning_version` is fixed when an event is written; an unknown kind or version is
//! an error, never skipped (design section 3). The whole envelope is kept, because the State
//! reads the actor, the run and the moments off it.
//!
//! **Reading a declared type needs the shipped kinds loaded**, as the process loads them
//! at start: a field that points at kinds is stored by their names and read back through
//! the registry.

use jojobot_domain::log::Event;
use jojobot_domain::log::claims::{ClaimEvent, is_unreadable_token};
use serde::Deserialize;

const MEANING_VERSION: u32 = 1;
/// What every kind of this family starts with.
pub(crate) const FAMILY: &str = "Claims";

/// Why stored bytes are not a claims event this build understands.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("a claims event could not be read: {0}")]
    Unreadable(String),
    #[error("a claims event has a kind or meaning this build does not know: {0} v{1}")]
    Unknown(String, u32),
}

fn unreadable(what: impl std::fmt::Display) -> DecodeError {
    DecodeError::Unreadable(what.to_string())
}

/// **Every shape this family stores**, as `Payload` names them. Kept beside the
/// enum so a new shape is added in both places, and checked against the events and
/// the pinned literals in the tests.
pub const SHAPES: [&str; 16] = [
    "ObjectCreated",
    "ObjectRevised",
    "ObjectBaselined",
    "ObjectWriteObserved",
    "AddressBound",
    "AddressRetired",
    "ObjectsMerged",
    "ObjectRedirected",
    "MergeNumbersLeftEmpty",
    "ImportCompleted",
    "RecordCreated",
    "RecordRevised",
    "FieldWritten",
    "FieldRemoved",
    "TypeDeclared",
    "TypeWithdrawn",
];

fn kind_of(event: &ClaimEvent) -> String {
    format!("{FAMILY}{}", event.kind())
}

/// **The stored form of one event**: its envelope, with the kind and the meaning
/// version this build writes, and the payload as it is. The envelope's own
/// `event_kind` and `meaning_version` are replaced, so a caller cannot store a
/// kind the payload does not match.
pub fn encode(event: &Event<ClaimEvent>) -> Vec<u8> {
    let envelope = event.stored_as(&kind_of(&event.payload), MEANING_VERSION, &event.payload);
    serde_json::to_vec(&envelope).expect("a claims event is plain data")
}

/// **The claims family's own events, out of a log that holds every family's.** The
/// family is the one the envelope's `event_kind` names: a kind that starts with
/// [`FAMILY`] is this family's and must decode (an unknown one is an error, never
/// skipped); any other kind belongs to another family's reader and gives `None`.
pub fn decode_own(bytes: &[u8]) -> Result<Option<Event<ClaimEvent>>, DecodeError> {
    if !crate::family_codec::is_of(bytes, FAMILY).map_err(unreadable)? {
        return Ok(None);
    }
    decode(bytes).map(Some)
}

pub fn decode(bytes: &[u8]) -> Result<Event<ClaimEvent>, DecodeError> {
    #[derive(Deserialize)]
    struct Named {
        event_kind: String,
        meaning_version: u32,
    }
    let named: Named = serde_json::from_slice(bytes).map_err(unreadable)?;
    let unknown = |named: Named| DecodeError::Unknown(named.event_kind, named.meaning_version);
    if named.meaning_version != MEANING_VERSION {
        return Err(unknown(named));
    }
    let envelope: Event<serde_json::Value> = serde_json::from_slice(bytes).map_err(unreadable)?;
    let payload = match serde_json::from_value::<ClaimEvent>(envelope.payload) {
        Ok(payload) => payload,
        Err(error) if is_unreadable_token(&error.to_string()) => return Err(unreadable(error)),
        Err(_) => return Err(unknown(named)),
    };
    if kind_of(&payload) != named.event_kind {
        return Err(unreadable(format!(
            "the kind {} does not match its payload",
            named.event_kind
        )));
    }
    Ok(Event {
        event_kind: named.event_kind,
        meaning_version: named.meaning_version,
        actor: envelope.actor,
        run: envelope.run,
        session_card: envelope.session_card,
        request: envelope.request,
        part: envelope.part,
        occurred_at: envelope.occurred_at,
        written_at: envelope.written_at,
        imported_source_time: envelope.imported_source_time,
        payload,
    })
}

#[cfg(test)]
pub(crate) mod test_only;
