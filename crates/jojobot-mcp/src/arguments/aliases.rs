//! Accepted guesses stay outside the published schema's canonical vocabulary.

use super::*;

type Name = (&'static str, &'static str, &'static str);

pub(super) const NAMES: &[Name] = &[
    ("read_message", "id", "message_id"),
    ("mark_processed", "message", "message_id"),
    ("mark_processed", "ids", "message_ids"),
    ("mark_processed", "note", "notes"),
    ("recall", "handle", "subject"),
    ("read_document", "handle", "document"),
    ("read_document", "subject", "document"),
    ("add_entity", "slug", "handle"),
    ("set_charter", "charter", "prose"),
];

/// Conflicting names stay unknown, so validation refuses them before any verb
/// runs. Equal alias and canonical values collapse before fingerprinting: a
/// retry using only the canonical spelling is still the same request.
pub(crate) fn accept_names(request: &mut CallToolRequestParams) -> Vec<Name> {
    let mut accepted = Vec::new();
    let Some(arguments) = request.arguments.as_mut() else {
        return accepted;
    };
    for &(verb, sent, canonical) in NAMES {
        if verb == request.name
            && arguments
                .get(canonical)
                .is_none_or(|value| arguments.get(sent) == Some(value))
            && !NAMES.iter().any(|&(v, other, target)| {
                v == verb && target == canonical && other != sent && arguments.contains_key(other)
            })
            && let Some(value) = arguments.remove(sent)
        {
            arguments.insert(canonical.to_string(), value);
            accepted.push((verb, sent, canonical));
        }
    }
    accepted
}

pub(crate) fn teaching(verb: &str, canonical: &str) -> String {
    format!("Use `{canonical}` on {verb}.")
}

pub(crate) fn teaching_layers(names: &[Name]) -> Vec<crate::answer::compose::Layer> {
    names
        .iter()
        .map(|&(verb, sent, canonical)| {
            answer::teaching_layer(
                sent,
                crate::answer::compose::Tier::Medium,
                "recall",
                &teaching(verb, canonical),
            )
            .taught_once(format!("argument-name:{verb}:{sent}"))
            .outside_the_budget()
        })
        .collect()
}
