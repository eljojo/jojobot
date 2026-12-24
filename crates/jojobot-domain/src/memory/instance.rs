//! The instance's day frame, selected from the claims State.

/// The key on the instance record that holds the zone, as an IANA name.
pub const ZONE_KEY: &str = "timezone";

/// **The frame an unzoned read is answered in, from the instance's folded
/// fields** a reader already holds: UTC when they hold no zone or one this build
/// cannot resolve. The same frame `unzoned_frame` answers.
pub fn frame_of_fields(fields: &std::collections::BTreeMap<String, String>) -> jiff::tz::TimeZone {
    fields
        .get(ZONE_KEY)
        .map(|raw| raw.trim())
        .filter(|raw| !raw.is_empty())
        .and_then(|raw| jiff::tz::TimeZone::get(raw).ok())
        .unwrap_or(jiff::tz::TimeZone::UTC)
}

/// The instance's current frame. An absent record has no zone to name.
pub fn frame_of_state(state: &crate::log::claims::State) -> jiff::tz::TimeZone {
    let Some(subject) = state.resolve(super::INSTANCE_RECORD) else {
        return jiff::tz::TimeZone::UTC;
    };
    frame_of_fields(&state.fields_served(subject, &state.declared_types_shared()))
}
