//! What only the cases ask of the saved form.

use super::*;

/// **One family's event, out of a log that holds every family's.** Another family's kind is
/// left to its own reader and gives `None`.
pub fn decode_own<P: FamilyEvent>(bytes: &[u8]) -> Result<Option<Event<P>>, CodecError> {
    #[derive(Deserialize)]
    struct Named {
        event_kind: String,
    }
    let named: Named =
        serde_json::from_slice(bytes).map_err(|error| unreadable(P::FAMILY, "unnamed", error))?;
    if !named.event_kind.starts_with(P::FAMILY) {
        return Ok(None);
    }
    Ok(P::of(decode(bytes)?))
}
