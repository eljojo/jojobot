//! **What a claim may not grow past**: the seats of a bot's rules, the floor of
//! its boot and the one answer a read of the thing serves.
//!
//! The sizes come from the door. Rendering a claim as a read serves it, or a
//! bot's boot, belongs to the served text, so the domain does not render
//! anything twice: it is handed what the server measured and decides "at most
//! the room". **A size the door could not measure for a thing the State holds
//! is refused**, as a failure the same call can be sent again after, because
//! admitting a write whose size nobody read admits a claim no answer may carry.

use super::super::{ClaimEvent, HeldRecord, ObjectId, State};
use crate::actor::Actor;
use crate::memory::{self, EntityKind, MemoryError, RULE_SEATS, Shown, seats};

/// **The claim as a read would serve it, and the room one answer has for it.**
/// `row` is the thing's own row and the room one answer has for it, when the row
/// alone does not fit: then no claim on the thing can, and the cause is the row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimSize {
    pub size: usize,
    pub room: usize,
    pub row: Option<(usize, usize)>,
}

/// **A bot's boot floor, measured with the claim and without it.** `stamp_margin`
/// is what the measure kept back for the moment the store will stamp on a
/// starred rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootFloor {
    pub after: usize,
    pub before: usize,
    pub parts: Vec<(String, usize)>,
    pub stamp_margin: usize,
}

/// The size and parts rendered by the boot's own code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootSize {
    pub total: usize,
    pub parts: Vec<(String, usize)>,
}

impl BootFloor {
    /// A bot already over its ceiling must remain repairable without growth.
    /// `long_purpose` says that a shorter purpose would have let the rule be filed.
    pub fn refusal(self, subject: &str, long_purpose: bool) -> Option<MemoryError> {
        let (floor, budget) = (self.after, crate::text::BOOT_ANSWER.budget);
        if floor <= budget || floor <= self.before {
            return None;
        }
        let over = floor - budget;
        let largest = (self.parts.first()).map(|(part, n)| format!("{part} ({n} characters)"));
        let way = match self.before {
            0 => {
                "Send a shorter name, shorter aliases or a shorter source: they are what the boot \
                  of a new bot carries"
                    .to_string()
            }
            _ => format!(
                "If this call sends a charter, a name, aliases or a source, send a shorter one: a \
                 rule that binds at one moment is better carried by a skill than by the charter. {}",
                seats::ways_down(subject)
            ),
        };
        let mut say = format!(
            "this would leave the boot of '{subject}' with {floor} characters it cannot cut, over \
             the {budget} a boot may carry by {over}. The largest part of the floor is {}; \
             floor_parts lists every part. {way}",
            largest.unwrap_or_default(),
        );
        let mut shown = vec![
            ("floor", Shown::Count(floor)),
            ("budget", Shown::Count(budget)),
            ("over", Shown::Count(over)),
            ("floor_parts", Shown::Sizes(self.parts)),
        ];
        // A rule about this many characters short of the ceiling is refused for room its stamp
        // may not use.
        if self.stamp_margin > 0 {
            say += &format!(
                " The check holds back {} characters for the timestamp the store gives a new \
                 starred rule, so a rule that short of the ceiling is refused.",
                self.stamp_margin
            );
            shown.push(("stamp_margin", Shown::Count(self.stamp_margin)));
        }
        if long_purpose {
            say = format!(
                "the purpose you sent is over {PURPOSE_FILING_MAX} characters, the most a rule \
                 may be filed under while the boot is over its ceiling: send one of \
                 {PURPOSE_FILING_MAX} or fewer, a few words that name the area. As sent, {say}"
            );
            shown.push(("purpose_cap", Shown::Count(PURPOSE_FILING_MAX)));
        }
        let mut refused = memory::decline("BootTooHeavy", subject, say);
        refused.shown = shown;
        Some(refused.into())
    }
}

/// **The widest moment the store can stamp a record with**, on the second after
/// `now`. A timestamp drops its trailing zeros, so a stamp renders anywhere from
/// 20 to 30 characters, and the store takes its moment later than any check
/// does: the check cannot know which width it will get. A fraction with a
/// nonzero last digit renders the most, so a rule that fits with this stamp fits
/// with any stamp the store can give it. **The second after, and not the second
/// of**, so a record not yet written is newer than every record already stored,
/// which is what the boot's seats order by age.
pub fn widest_stamp(now: jiff::Timestamp) -> jiff::Timestamp {
    jiff::Timestamp::new(now.as_second() + 1, 123_456_789).unwrap_or(now)
}

/// The label a bot already over the ceiling may add while it files its rules.
pub const PURPOSE_FILING_MAX: usize = 80;

/// Judge the complete write. Unstarring and retractions never add a check.
pub fn refuses_boot(
    view: &crate::log::projection::Memory,
    events: &[crate::log::Event<ClaimEvent>],
    at: jiff::Timestamp,
    measure: &super::super::job::BootMeasure,
) -> Option<MemoryError> {
    use super::super::FieldValue;
    let state = &view.claims;
    let mut bots = std::collections::BTreeSet::new();
    let mut changed = Vec::new();
    let mut new_stars = std::collections::BTreeSet::new();
    for event in events {
        match &event.payload {
            ClaimEvent::ObjectCreated { object, .. } | ClaimEvent::AddressBound { object, .. } => {
                bots.insert(object.clone());
            }
            ClaimEvent::ObjectRevised { object, body }
                if state.object(object).is_some_and(|old| {
                    old.name != body.name
                        || old.aliases != body.aliases
                        || old.metadata.get(super::super::entity_write::PROSE)
                            != body.metadata.get(super::super::entity_write::PROSE)
                }) =>
            {
                bots.insert(object.clone());
            }
            ClaimEvent::ObjectsMerged { survivor, .. } => {
                bots.insert(survivor.clone());
            }
            ClaimEvent::FieldWritten { subject, key, .. } if key.0 == RULE_SEATS => {
                bots.insert(subject.clone());
            }
            ClaimEvent::RecordCreated { record, claim }
            | ClaimEvent::RecordRevised { record, claim } => {
                let starred = events
                    .iter()
                    .rev()
                    .find_map(|event| match &event.payload {
                        ClaimEvent::FieldWritten {
                            record: writer,
                            key,
                            write,
                            ..
                        } if writer == record && key.0 == "starred" => {
                            Some(matches!(write, FieldValue::Set(value) if value == "true"))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| {
                        state
                            .fact(record)
                            .is_some_and(|fact| seats::is_starred(&fact.fields))
                    });
                if starred {
                    bots.insert(claim.home.clone());
                    changed.push(record.clone());
                    if matches!(event.payload, ClaimEvent::RecordCreated { .. }) {
                        new_stars.insert(record.clone());
                    }
                }
            }
            _ => {}
        }
    }
    bots.retain(|bot| {
        state.object(bot).is_some_and(|body| body.kind.0 == "bot")
            || events.iter().any(|event| {
                matches!(
                    &event.payload,
                    ClaimEvent::ObjectCreated { object, body }
                        | ClaimEvent::ObjectRevised { object, body }
                        if object == bot && body.kind.0 == "bot"
                )
            })
    });
    if bots.is_empty() {
        return None;
    }
    let widest = widest_stamp(at);
    let claims = crate::log::projection::stage_claims(
        state,
        events.iter().cloned().map(|mut event| {
            if let ClaimEvent::RecordCreated { record, claim } = &mut event.payload
                && new_stars.contains(record)
            {
                claim.inserted_at = Some(widest);
            }
            event
        }),
    );
    let after_view = crate::log::projection::Memory {
        claims,
        ..view.clone()
    };
    let after = &after_view.claims;
    for bot in bots {
        let Some(handle) = after
            .handle(&bot)
            .filter(|handle| handle.kind() == Some(EntityKind::BOT))
        else {
            continue;
        };
        let Some(heavier) = measure(&after_view, &handle) else {
            continue;
        };
        if heavier.total <= crate::text::BOOT_ANSWER.budget {
            continue;
        }
        let before = match state.handle(&bot) {
            Some(old) if old.kind() == Some(EntityKind::BOT) => match measure(view, &old) {
                Some(size) => size.total,
                None => continue,
            },
            _ => 0,
        };
        let filing = changed
            .iter()
            .filter_map(|record| {
                let (mut old, mut new) = (state.fact(record)?, after.fact(record)?);
                if old.home != handle
                    || !memory::seats::is_unfiled(&old)
                    || memory::seats::is_unfiled(&new)
                {
                    return None;
                }
                let length = new.fields.remove("purpose")?.chars().count();
                old.fields.remove("purpose");
                old.field_links.remove("purpose");
                new.field_links.remove("purpose");
                (old == new).then_some(length)
            })
            .find(|_| changed.iter().all(|record| record == &changed[0]));
        if before > crate::text::BOOT_ANSWER.budget
            && filing.is_some_and(|length| length <= PURPOSE_FILING_MAX)
        {
            continue;
        }
        let margin = changed.iter().any(|record| {
            new_stars.contains(record)
                && after
                    .record(record)
                    .is_some_and(|record| after.survivor(&record.claim.home) == &bot)
        });
        let floor = BootFloor {
            after: heavier.total,
            before,
            parts: heavier.parts,
            stamp_margin: if margin {
                widest_stamp(jiff::Timestamp::UNIX_EPOCH).to_string().len()
                    - jiff::Timestamp::UNIX_EPOCH.to_string().len()
            } else {
                0
            },
        };
        let long_purpose = before > crate::text::BOOT_ANSWER.budget && filing.is_some();
        if let Some(refused) = floor.refusal(handle.as_str(), long_purpose) {
            return Some(refused);
        }
    }
    None
}

pub(in crate::log::claims) fn is_a_bot(state: &State, home: &ObjectId) -> bool {
    state.object(home).is_some_and(|body| body.kind.0 == "bot")
}

pub(in crate::log::claims) fn whole(
    held: &std::collections::BTreeMap<String, String>,
    key: &str,
) -> Option<usize> {
    held.get(key).and_then(|value| value.trim().parse().ok())
}

/// **Whether another bot wrote a claim already in the state**: the bot its first
/// write names, else the bot its run belongs to, when that bot is not the thing.
pub(in crate::log::claims) fn record_by_another(
    state: &State,
    home: &ObjectId,
    record: &super::super::Record,
    runs: &std::collections::BTreeMap<super::super::RunId, memory::EntityId>,
) -> bool {
    let writer = match &record.first_writer {
        Some(Actor::Bot(bot)) => Some(bot),
        _ => record.first_run.as_ref().and_then(|run| runs.get(run)),
    };
    is_a_bot(state, state.survivor(home))
        && writer
            .and_then(|bot| writer_object(state, bot))
            .is_some_and(|bot| state.survivor(&bot) != state.survivor(home))
}

/// **The object a writer is**: a writer is kept as the id its bot is filed under or
/// as a handle.
pub(super) fn writer_object(state: &State, named: &memory::EntityId) -> Option<ObjectId> {
    let filed = ObjectId(named.0.clone());
    match state.object(&filed) {
        Some(_) => Some(filed),
        None => state.resolve(named.as_str()).cloned(),
    }
}

/// **The thoughts of `home` among live records**: each draws a `connection` edge and
/// no other bot wrote it.
pub(in crate::log::claims) fn thoughts(
    state: &State,
    home: &ObjectId,
    live: &[HeldRecord],
    runs: &std::collections::BTreeMap<super::super::RunId, memory::EntityId>,
) -> Vec<HeldRecord> {
    live.iter()
        .filter(|held| {
            state.record(&held.record).is_some_and(|record| {
                record
                    .claim
                    .edge
                    .as_ref()
                    .is_some_and(|(shape, _)| *shape == memory::EdgeShape::Connection.to_string())
                    && !record_by_another(state, home, record, runs)
            })
        })
        .cloned()
        .collect()
}
