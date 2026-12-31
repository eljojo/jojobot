//! **What an act did to a whole thing**: it got a new name, another kind or another place, was
//! folded into another thing, was put away or came back. Asked once of the finished change, so no
//! verb has a list of questions of its own, and none can forget one.

use std::collections::BTreeSet;

use super::super::prepare::{chart::Chart, kind};
use super::super::who::{Asked, Barred};
use super::*;
use crate::log::claims::Room;
use crate::log::claims::entity_write::app_owned;
use crate::log::mail::Post;
use crate::memory::kinds::{self, Say};
use crate::memory::{EntityKind, Shown, Writer, capacity, review};
use crate::session::{ROLE_CLAIMED_AT, ROLE_HOLDER};

#[cfg(test)]
mod tests;

/// One thing as an act found it and left it.
struct Act<'a> {
    object: &'a ObjectId,
    /// The thing that holds what this one held: itself, or the one it was folded into.
    into: &'a ObjectId,
    from: EntityId,
    to: EntityId,
    folded: bool,
}

impl Act<'_> {
    /// A refusal with the code of the act.
    fn refuse(
        &self,
        merge: &'static str,
        other: &'static str,
        say: String,
    ) -> Box<memory::Declined> {
        memory::decline(if self.folded { merge } else { other }, &self.to, say)
    }
}

impl Turn<'_> {
    /// **No act on a whole thing goes around a rule.** A thing that this change made is asked
    /// about its name alone.
    pub(in crate::log::claims) fn stays_licensed(&self) -> Result<(), MemoryError> {
        let mut touched = BTreeSet::new();
        for event in &self.change.events {
            match &event.payload {
                ClaimEvent::AddressBound { object, address } => {
                    self.is_no_bots_former_name(object, address)?;
                    touched.insert(object);
                }
                ClaimEvent::ObjectRevised { object, .. }
                | ClaimEvent::ObjectsMerged { folded: object, .. } => {
                    touched.insert(object);
                }
                _ => {}
            }
        }
        touched
            .into_iter()
            .try_for_each(|object| self.asks_of(object))
    }

    /// **A name that a bot has had goes to nothing else**: what was written under it, and what is
    /// granted to its spelling, are that bot's.
    fn is_no_bots_former_name(&self, object: &ObjectId, name: &str) -> Result<(), MemoryError> {
        let (was, name) = (&self.before.claims, EntityId(name.to_string()));
        let wore = was.wearer_of(name.as_str());
        let wore = wore.filter(|wore| was.survivor(wore) != object);
        // jojobot makes the bots it ships at a start, and a start is not refused.
        let asked = name.kind() == Some(EntityKind::BOT) && self.by.bot().is_some();
        let Some(wore) = wore.filter(|_| asked) else {
            return Ok(());
        };
        let say = format!(
            "'{name}' is a name that '{}' has had, and it goes to nothing else. Choose another name",
            was.called(wore)
        );
        Err(memory::decline("FormerNameOfABot", &name, say).into())
    }

    fn asks_of(&self, object: &ObjectId) -> Result<(), MemoryError> {
        let (was, now) = (&self.before.claims, &self.now);
        let bodies = was.objects.get(object).zip(now.objects.get(object));
        let Some((before, after)) = bodies.filter(|_| was.survivor(object) == object) else {
            return Ok(());
        };
        let into = now.survivor(object);
        let act = &Act {
            object,
            into,
            from: was.handle_worn_by(object),
            to: now.handle_worn_by(into),
            folded: into != object,
        };
        let (from, to) = (&act.from, &act.to);
        let retyped = from.kind() != to.kind();
        let put_away = after.archived && !before.archived;
        let left = act.folded || retyped;
        let placed = from != to || before.parent != after.parent;
        let refuse = |code, on: &EntityId, say: String| -> Result<(), MemoryError> {
            Err(memory::decline(code, on, say).into())
        };

        let settings = was.settings_record();
        if (placed || put_away) && (settings == Some(object) || settings == Some(into)) {
            let handle = was.handle_worn_by(settings.expect("one of the two"));
            let say = format!(
                "'{handle}' holds the instance's settings, so it is not renamed, moved under a \
                 thing, merged or archived"
            );
            return refuse("SettingsRecordStays", &handle, say);
        }
        if from != to && [memory::ASSISTANT, review::DEFRAG].contains(&from.as_str()) {
            let say = format!(
                "jojobot ships '{from}' and knows it by this handle, so it keeps it. \
                 update_entity changes the name it is shown by"
            );
            return refuse("ShippedBotKeepsItsHandle", from, say);
        }
        let declared = now.declared_types();
        let mut runs = self.runs(from);
        runs.extend(self.runs(to));
        let chart = Chart::new(was, &declared, &runs);
        if left && Post::from(self.before).changes_readers(from, to) {
            let codes = (
                "MergeWouldChangeWhoMayReadMail",
                "MailboxRenameWouldChangeWhoMayRead",
            );
            let say = if from.kind() == Some(EntityKind::BOT) {
                format!(
                    "'{from}' is a bot, and a bot stays a bot. To have something else in its \
                     place, archive '{from}', then add the thing with add_entity"
                )
            } else {
                format!(
                    "Who may read mail goes by kind: a person's mail is private, and a bot's mail \
                     is for that bot. Keep '{from}' in its kind, or leave it as it is"
                )
            };
            return Err(act.refuse(codes.0, codes.1, say).into());
        }
        let operator = settings.and_then(|record| chart.held_by(record).remove(memory::OPERATOR));
        if (left || put_away) && operator.is_some_and(|held| held.trim() == from.as_str()) {
            let say = format!(
                "'{from}' is the instance's operator, a person of their own, and this would leave \
                 the instance with none. Rename it within the person kind, or name another person \
                 as operator first"
            );
            return Err(match put_away {
                true => memory::decline("ArchiveWouldUnseatTheOperator", from, say),
                false => act.refuse(
                    "MergeWouldUnseatTheOperator",
                    "RenameWouldUnseatTheOperator",
                    say,
                ),
            }
            .into());
        }
        let is = |thing: &EntityId, kind| thing.kind() == Some(kind);
        let ended = left || after.archived != before.archived;
        if let Some(app) = before.bound_to.as_ref().filter(|_| ended)
            && self.by != Actor::App(app.clone())
        {
            return Err(app_owned(from, app));
        }

        let what = match (act.folded, before.parent == after.parent) {
            (true, _) => "merge it",
            _ if after.archived != before.archived => "archive or restore it",
            (_, true) => "rename or retype it",
            _ => "move it to another bot",
        };
        // A role answers for its name and its place too. The one that stays answers for a merge of
        // a bot, whose mail it gets, and a role always.
        let mut sides = Vec::new();
        sides.extend((ended || placed && is(from, EntityKind::ROLE)).then_some(from));
        let both = is(from, EntityKind::BOT) || is(to, EntityKind::ROLE);
        sides.extend((act.folded && both).then_some(to));
        if let Some(caller) = self.by.bot() {
            let mut sides = sides.into_iter();
            laid::told(sides.find_map(|side| chart.refuses_an_end(side, caller, what)))?;
            let after = Chart::new(now, &declared, &runs);
            let keys = left.then(|| self.keys_come_along(act, &chart, &after, caller));
            laid::told(keys.flatten())?;
        }
        if !left {
            return Ok(());
        }
        let holds = now.fields_served(into, &declared);
        let mut held = match act.folded {
            true => was.fields_served(into, &declared),
            // All that it holds is new to its kind.
            false => BTreeMap::new(),
        };
        if !is(from, EntityKind::ROLE) {
            // A lease is claimed: what was no role gives a role none, and ends none.
            let lease = [ROLE_HOLDER, ROLE_CLAIMED_AT].map(String::from);
            let moved = lease.iter().filter(|key| holds.get(*key) != held.get(*key));
            laid::told(memory::refuses_role_fields(to, moved))?;
        }
        if !act.folded {
            // What does not fit the new kind comes along and is mended after. Only a finish is
            // asked about, and work and a project are finished by one rule: what was finished as
            // the one stays finished as the other.
            let finishes = |side: &EntityId| memory::kinds::holds_columns(side.kind_token());
            held = holds.clone();
            if finishes(to) && !finishes(from) {
                held.remove(memory::kinds::STATUS);
            }
        }
        let sent = kind::Sent {
            said: &holds,
            status_reaches: true,
            overriding: None,
        };
        laid::told(kind::refuses_a_kind_change(
            now, &declared, into, &held, &holds, sent,
        ))?;
        laid::told(self.overfills(act, &runs))
    }

    /// **A guarded key does not come along where the caller may not write it.** It is asked under
    /// the kind the thing leaves and under the one it joins. In a merge the thing that stays is the
    /// one written on, and a ceiling that does not outlive the merge is taken off the other. The
    /// own keys of a kind are judged on the thing that has them, whatever it is folded into, so
    /// none that holds its number is folded.
    fn keys_come_along(
        &self,
        act: &Act<'_>,
        was: &Chart<'_>,
        now: &Chart<'_>,
        caller: &EntityId,
    ) -> Option<MemoryError> {
        let (state, from, to) = (&self.before.claims, &act.from, &act.to);
        let mut held = was.held_by(act.object);
        let (had, stands) = (held.clone(), now.held_by(act.into));
        let lost = |row: &memory::Row| {
            let had = had
                .get(row.key)
                .filter(|_| matches!(row.writer, Writer::Ceiling(_)));
            had.is_some_and(|had| stands.get(row.key) != Some(had))
        };
        if act.folded {
            // The two histories interleave, and the last write of a key may be a clear. The
            // placeholder names no manager and still counts as held.
            let records = state.active_records(act.object).into_iter();
            for (_, key) in records.flat_map(|record| state.streams_written_by(record)) {
                held.entry(key.0).or_insert_with(|| "-".to_string());
            }
        }
        let leaves = Asked {
            chart: was,
            thing: from,
            home: act.object,
            named: None,
            creating: false,
        };
        let joins = Asked {
            chart: if act.folded { was } else { now },
            thing: to,
            home: act.into,
            named: memory::named_in(to, &held),
            creating: false,
        };
        let own_ways = |row| kinds::owner(from, row);
        let (mut barred, mut said) = (Vec::new(), Vec::new());
        for row in kinds::every_row().filter(|row| held.contains_key(row.key)) {
            let own = own_ways(row).is_some();
            let on_leaving = (own || !act.folded || lost(row)).then(|| leaves.bars(row, caller));
            let on_joining = (!own || !act.folded).then(|| joins.bars(row, caller));
            said.extend(on_leaving.iter().flatten().filter(|_| own).map(|_| row.key));
            match on_leaving.flatten().or(on_joining.flatten()) {
                // A change that would invert the chart is the chart's own refusal.
                Some(Barred::Cycle(manager)) => {
                    return Some(memory::chart_cycle(to, &manager, act.folded));
                }
                Some(Barred::NotYours { who, say, .. }) => barred.push((row, who, say)),
                None => {}
            }
        }
        // Of two kinds that share a word, the one that is left says it.
        barred.retain(|(row, ..)| own_ways(row).is_some() || !said.contains(&row.key));
        let (first, allowed, who) = barred.first()?;
        let keys: Vec<_> = barred.iter().map(|(row, ..)| row.key).collect();
        // The way of taking the keys off is named only when it opens: it meets the same licence.
        let clear = (barred.iter()).all(|(row, ..)| leaves.bars(row, caller).is_none());
        let keys = keys.join(", ");
        let ask = match allowed.is_empty() {
            true if first.writer == memory::Writer::Chart => ". Then send this call again",
            true => "",
            false => ". Ask one who may to send this call",
        };
        let mut say = format!(
            "'{from}' carries {keys}, which would come along to '{to}' or be lost: {who}{ask}"
        );
        if let Some(ways) = own_ways(first) {
            say = (ways.says)(Say::StaysPut(from, to, &keys));
        } else if clear {
            // Archived and not cleared: a clear is a write, and every key a claim wrote is judged.
            say += &format!(
                ". Or archive the claim that sets {keys} on '{from}' first: update_fact it with \
                 status archived, then send this call again"
            );
        }
        let mut refused = act.refuse("MergeCarriesGuardedKeys", "RetypeCarriesGuardedKeys", say);
        refused.about = from.to_string();
        let allowed = allowed.iter().map(ToString::to_string).collect();
        Some(refused.showing("who_may", Shown::Words(allowed)).into())
    }

    /// **The two limits, of the thing as it stands now.** One that is over is refused when
    /// something counts in it that did not count before, so a thing that was over is not stuck. A
    /// thought that counts for the first time meets the length its thing allows.
    fn overfills(&self, act: &Act<'_>, runs: &RunBots) -> Option<MemoryError> {
        let (was, now, from, to) = (&self.before.claims, &self.now, &act.from, &act.to);
        // A merge is held to the numbers for thoughts that the one that stays had, and has now.
        let numbers = [now, if act.folded { was } else { now }];
        // In a merge, a thought of the bot that is folded was another bot's and takes no seat.
        let (_, thoughts_stood) = was.thoughts(act.into, runs, None);
        let (_, mut thoughts) = now.thoughts(act.into, runs, None);
        thoughts.retain(|id| {
            let mut held = was.record(id).into_iter().filter(|_| act.folded);
            held.all(|held| !was.is_another_bots(act.into, held, runs))
        });
        for id in thoughts.iter().filter(|id| !thoughts_stood.contains(id)) {
            let Some(held) = was.record(id) else {
                continue;
            };
            let too_long = |state: &&State| state.over_its_cap(act.into, &held.claim);
            if let Some((len, cap)) = numbers.iter().find_map(too_long) {
                let thought = format!("{}#{}", act.from, held.claim.label);
                let say = format!(
                    "'{to}' would hold the thought {thought}, {len} characters long and over its \
                     cap of {cap}. Move the substance of {thought} onto the thing it points at \
                     with capture, archive {thought} with update_fact (status: archived, details \
                     saying where the substance went), and capture a pointer at or under {cap} \
                     characters with {thought} as its derived_from. Then send this call again. {}",
                    memory::CAP_IS_DELIBERATE
                );
                let refused = act.refuse("MergeThoughtTooLong", "ThoughtTooLong", say);
                return Some(refused.into());
            }
        }
        // A merge may bring the number, and what stood there before it is no news. A thing that
        // becomes a thread is bound anew, with all that it holds.
        let bound = act.folded || was.claim_room(act.into).is_some();
        let claims_stood = bound.then(|| was.live_claims(act.into));
        let thought_room = numbers
            .iter()
            .filter_map(|state| state.thought_room(act.into, runs, None))
            .min_by_key(|room| room.limit);
        let thought_room = thought_room.map(|room| Room {
            live: thoughts,
            ..room
        });
        // The last write of the two numbers wins, and either may be the last. The lower one holds,
        // or the thing that stays could be over its number and take no write.
        let own = |thing| was.limit(thing, capacity::RECORD_CAPACITY, 1);
        let mut claim_room = now.claim_room(act.into);
        if act.folded {
            let stays = was.claim_room(act.into);
            let brought = own(act.object).filter(|own| stays.iter().all(|room| own < &room.limit));
            let limit = brought.or(stays.as_ref().map(|room| room.limit));
            claim_room = limit.map(|limit| Room {
                limit,
                set: brought.is_some() || stays.is_some_and(|room| room.set),
                live: now.live_claims(act.into),
                quiet: Vec::new(),
            });
        }
        let rooms = [
            (thought_room, Some(thoughts_stood)),
            (claim_room, claims_stood),
        ];
        for (which, (room, stood)) in rooms.into_iter().enumerate() {
            let Some(room) = room.filter(Room::over) else {
                continue;
            };
            let stood = stood.unwrap_or_default();
            let (held, new): (Vec<_>, Vec<_>) =
                (room.live.iter().cloned()).partition(|id| stood.contains(id));
            if new.is_empty() {
                continue;
            }
            // Shown under the names that stand, since this change does not.
            let (limit, over) = (room.limit, room.live.len() - room.limit);
            return Some(match which {
                0 => {
                    let raised = match act.folded && limit > 0 {
                        true => format!(
                            " Or ask a bot that may write {} to raise it first, where '{from}' or \
                             '{to}' holds {limit}.",
                            memory::THOUGHT_CAPACITY
                        ),
                        false => String::new(),
                    };
                    let say = format!(
                        "'{to}'s room holds {} of {limit}, and this change brings {} more \
                         thoughts. {}{raised}",
                        held.len(),
                        new.len(),
                        memory::make_room(to, limit, over)
                    );
                    let refused = act
                        .refuse("MergeOverfillsRoom", "RoomFull", say)
                        .showing("room", Shown::Claims(was.all_shown(&held)))
                        .showing("incoming", Shown::Count(new.len()));
                    match limit {
                        0 => refused.into(),
                        _ => refused.showing("archive_needed", Shown::Count(over)).into(),
                    }
                }
                _ => {
                    // A retype brings nothing: all that it holds counts from now on.
                    let (held, more) = match act.folded {
                        true => (&held, new.len()),
                        false => (&room.live, 0),
                    };
                    let held = was.all_shown(held);
                    capacity::past_its_ceiling(to, &room, held, more, act.folded).into()
                }
            });
        }
        None
    }
}
