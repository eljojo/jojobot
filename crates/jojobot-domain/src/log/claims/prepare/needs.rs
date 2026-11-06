//! **A need may not close a loop.** A write that sets `depends_on` on a thing is
//! refused when the things it names, followed through what each needs now, lead
//! back to the thing itself. The rule is `readiness::closes_a_loop`; this reads
//! the State for it and tells the loop in the handles the caller knows.
//!
//! Judged on the State alone, with no query per hop (rule 767). The State
//! answers each link as its merge survivor, so a loop through a merged thing is
//! a loop.

use std::collections::BTreeMap;

use super::{CaptureRequest, KeyId, ObjectId, Refusal, State};
use crate::memory::readiness::{DEPENDS_ON, closes_a_loop};

/// The refusal a write of needs meets when it would close a loop. `targets` are
/// the things the request's fields name, by key.
pub(super) fn refuses_a_loop(
    state: &State,
    home: &ObjectId,
    request: &CaptureRequest,
    targets: &BTreeMap<String, Vec<ObjectId>>,
) -> Option<Refusal> {
    // A label on the claim names a thing without setting a need on its subject.
    if !request.sets.contains(DEPENDS_ON) {
        return None;
    }
    // `home` and the targets are what `resolve` answered, so each is already a
    // merge survivor.
    let written = targets.get(DEPENDS_ON)?;
    let path = closes_a_loop(DEPENDS_ON, home, written, |thing, key| {
        state.links_from_key(thing, &KeyId(key.to_string()))
    })?;
    let names: Vec<String> = path
        .iter()
        .map(|object| {
            state
                .handle_of(object)
                .map_or_else(|| object.0.clone(), |handle| handle.to_string())
        })
        .collect();
    Some(Refusal::Malformed(format!(
        "{DEPENDS_ON} would close a loop of needs: {}. Take one of these needs off.",
        names.join(" -> ")
    )))
}
