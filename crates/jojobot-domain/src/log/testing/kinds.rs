//! The events a fixture declares or retires one kind with.

use crate::log::Event;
use crate::log::claims::import::{kind_body, kind_identity, plain};
use crate::log::claims::{ClaimEvent, KIND_ORIGIN_KEY, State};
use crate::memory::types::Origin;

/// **The events one kind write leaves in the State's kind objects.** `held` is the
/// origin the kind's row holds after the write, or `None` once the row is gone. A State
/// that holds no kind object yet gets none: the boot's reconcile reads the table then.
pub fn kind_object_events(
    state: &State,
    token: &str,
    held: Option<Origin>,
) -> Vec<Event<ClaimEvent>> {
    if state.kind_objects().next().is_none() {
        return Vec::new();
    }
    let identity = kind_identity(token);
    let current = state.object(&identity);
    match (held, current) {
        (Some(origin), None) => vec![plain(ClaimEvent::ObjectCreated {
            object: identity,
            body: kind_body(token, origin, false),
        })],
        (Some(origin), Some(body))
            if body.archived
                || body.metadata.get(KIND_ORIGIN_KEY).map(String::as_str)
                    != Some(origin.as_token()) =>
        {
            vec![plain(ClaimEvent::ObjectRevised {
                object: identity,
                body: kind_body(token, origin, false),
            })]
        }
        (None, Some(body)) if !body.archived => {
            let mut archived = body.clone();
            archived.archived = true;
            vec![plain(ClaimEvent::ObjectRevised {
                object: identity,
                body: archived,
            })]
        }
        _ => Vec::new(),
    }
}
