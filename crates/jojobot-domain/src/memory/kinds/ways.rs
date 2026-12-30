//! **What a kind does that no other kind does**, one value in the file of the kind. The rest of the
//! code asks the value and names no kind.

use std::collections::BTreeMap;

use super::super::EntityId;
use super::super::keys::{KEYS, Row, Writer};
use super::{KINDS, Kind, shipped};

type Fields = BTreeMap<String, String>;

pub struct Ways {
    /// **The keys that mean something on this kind alone.** On another kind the same word is an
    /// ordinary field.
    pub keys: &'static [Row],
    /// The key that names the bot whose chain judges the thing. It is fixed once set.
    pub stands_for: Option<&'static str>,
    /// The key that names the one app that writes the [`Writer::BoundApp`] keys.
    pub bound_by: Option<&'static str>,
    /// The agent that a thing with these fields waits for its bot to start under, if it waits.
    pub expects: fn(&Fields) -> Option<&str>,
    pub says: fn(Say<'_>) -> String,
    /// The item of the kind in the list that `add_entity` serves.
    pub guide: &'static str,
}

/// **Every sentence that a kind says for itself.** The one match that answers them does not compile
/// without all of them.
pub enum Say<'a> {
    /// Who writes the own key of the row on this thing: the bots listed after the sentence, or,
    /// when there are none, nobody. A kind words it for each sort of writer that its keys have, and
    /// a case sees one that it leaves out.
    Whose(&'a Row, &'a EntityId, bool),
    /// The own keys of the first thing do not go to the second.
    StaysPut(&'a EntityId, &'a EntityId, &'a str),
    /// Why an app does not write this key: another app does, or no app.
    AnotherApp(&'a str),
    NoApp(&'a str),
    /// A start names an agent that the thing does not expect.
    AnotherAgent,
}

impl Ways {
    /// The key that holds the number of the spec.
    pub fn numbered(&self) -> Option<&'static str> {
        let number = |row: &&Row| row.writer == Writer::Generation;
        self.keys.iter().find(number).map(|row| row.key)
    }

    /// **Whether a claim's own keys are the number and nothing else**, the
    /// label that marks a generated record aside. Such a claim is the one jojobot
    /// writes beside an act that took a spec claim off; it holds no spec.
    pub fn sets_only_the_number(&self, fields: &Fields) -> bool {
        let label = crate::memory::review::SETTINGS_RECORD;
        let mut keys = fields.keys().filter(|key| *key != label);
        let number = keys.next().map(String::as_str);
        number.is_some() && number == self.numbered() && keys.next().is_none()
    }

    /// **The spec a fold holds**: the spec keys it carries, spaces around a value
    /// aside, and none that is blank.
    pub fn spec_of(&self, fold: &Fields) -> Fields {
        let keys = self.keys.iter().filter(|row| row.writer == Writer::Spec);
        let held = keys.filter_map(|row| Some((row.key.to_string(), fold.get(row.key)?.trim())));
        let held = held.filter(|(_, value)| !value.is_empty());
        held.map(|(key, value)| (key, value.to_string())).collect()
    }
}

/// **The ways of the kind of a subject**, read off its handle. The handle is
/// what the stores hand the check, and a case without the loaded kind set can
/// build one.
pub fn ways_of(subject: &EntityId) -> Option<&'static Ways> {
    shipped(subject.as_str().split_once(':')?.0)?.ways
}

/// The ways of `subject`, when the row is one of its own keys and not only the same word.
pub fn owner(subject: &EntityId, row: &Row) -> Option<&'static Ways> {
    ways_of(subject).filter(|ways| ways.keys.iter().any(|own| std::ptr::eq(own, row)))
}

pub fn with_ways() -> impl Iterator<Item = (&'static Kind, &'static Ways)> {
    KINDS.iter().filter_map(|kind| Some((kind, kind.ways?)))
}

/// Every row: the keys of any kind, then the own ones of each. An own key of another kind bars
/// nobody.
pub fn every_row() -> impl Iterator<Item = &'static Row> {
    KEYS.iter()
        .chain(with_ways().flat_map(|(_, ways)| ways.keys))
}

/// Match the boot's agent against the running requests for its bot: the request whose runtime
/// matches, or the one that refuses the boot.
pub fn request_binding(
    requests: &[(EntityId, Fields)],
    agent: Option<&str>,
) -> Result<Option<EntityId>, EntityId> {
    let mut waiting = (requests.iter()).filter_map(|(request, fields)| {
        let runtime = (ways_of(request)?.expects)(fields)?;
        Some((request, runtime))
    });
    let mismatch = waiting.clone().next();
    match waiting.find(|(_, runtime)| agent.map(str::trim) == Some(*runtime)) {
        Some((request, _)) => Ok(Some(request.clone())),
        None => mismatch.map_or(Ok(None), |(request, _)| Err(request.clone())),
    }
}
