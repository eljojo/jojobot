//! **`update_fact`: one claim edited, decided and answered in one turn.**
//!
//! What was sent is laid over the claim, every rule compares the thing before with the thing
//! after, and the receipt is read off the same two. Nothing is asked ahead of the write and
//! nothing is read back after it.

use serde_json::{Map, Value, json};

use super::update_fact::{UpdateFactArgs, text_edit_of};
use super::writing::Halt;
use super::written::*;
use super::*;
use crate::answer::compose::Tier;
use crate::teaching::*;
use jojobot_domain::attention;
use jojobot_domain::log::claims::{Reads, State, turn::Turn};
use jojobot_domain::memory::text_edit::read_text_edit;
use jojobot_domain::memory::{Edge, EdgeShape, FieldBacking, document, kinds, seats};

/// What a call asks, in the types the rules read.
struct Asked {
    address: FactAddress,
    patch: FactPatch,
    sets: Fields,
    add: Option<Fields>,
    remove: Option<Fields>,
    after: Option<String>,
    keep: bool,
    lifts: Lifts,
    today: jiff::civil::Date,
}

impl Asked {
    fn of(args: &mut UpdateFactArgs, today: jiff::civil::Date) -> Result<Self, Halt> {
        let address = |raw: &String| FactAddress::parse(raw).map_err(crate::answer::lane_error);
        let edge = parse_edge(args.shape.as_deref(), args.object.as_deref())??;
        let bags = [args.sets.as_ref(), args.fields.as_ref()];
        if let Some(why) = super::capture::sent_padded_twice(bags) {
            return Err(Halt::declined("update_fact", why));
        }
        let patch = FactPatch {
            content: args.content.take(),
            details: args.details.take(),
            text_edit: text_edit_of(args).map_err(|e| Halt::declined("update_fact", e))?,
            recorded_at: parse_date(args.recorded_at.as_deref())?,
            happened_at: parse_date(args.happened_at.as_deref())?,
            clear_happened_at: args.clear_happened_at == Some(true),
            happened_through: parse_date(args.happened_through.as_deref())?,
            clear_happened_through: args.clear_happened_through == Some(true),
            status: args.status.as_deref().map(parse_status).transpose()?,
            provenance: (args.provenance.as_deref())
                .map(parse_one_provenance)
                .transpose()?,
            standing: args.standing.as_deref().map(parse_standing).transpose()?,
            receipt: (args.receipt.as_ref())
                .map(super::receipt::parse_receipt)
                .transpose()?,
            confirmed_by_user: args.confirmed_by_user == Some(true),
            fields: trimmed_keys(args.fields.take().unwrap_or_default()),
            clear_fields: (args.clear_fields.take().unwrap_or_default().iter())
                .map(|key| key.trim().to_string())
                .collect(),
            stale_after: parse_date(args.stale_after.as_deref())?,
            clear_stale_after: args.clear_stale_after == Some(true),
            derived_from: args.derived_from.as_ref().map(address).transpose()?,
            clear_derived_from: args.clear_derived_from == Some(true),
            stands_for: (args.stands_for.as_ref())
                .map(|named| named.iter().map(address).collect())
                .transpose()?,
            clear_stands_for: args.clear_stands_for == Some(true),
            clear_edge: args.clear_edge == Some(true),
            edge,
            expected_revision: args.expected_revision.map(|revision| revision as usize),
            ..Default::default()
        };
        Ok(Asked {
            address: address(&args.address)?,
            patch,
            sets: trimmed_keys(args.sets.take().unwrap_or_default()),
            add: (args.sets_add.take().filter(|keys| !keys.is_empty())).map(trimmed_keys),
            remove: (args.sets_remove.take().filter(|keys| !keys.is_empty())).map(trimmed_keys),
            after: args.after.take(),
            keep: args.keep == Some(true),
            lifts: Lifts(args.override_token.take(), args.override_reason.take()),
            today,
        })
    }
}

impl Jojobot {
    pub(crate) async fn edit(
        &self,
        mut args: UpdateFactArgs,
        sent: Map<String, Value>,
    ) -> Result<Answer, Halt> {
        let sid = args.sid.take();
        let call = self.writing("update_fact", sid.as_deref()).await?;
        let slot = super::declined::TokenSlot::from(&args);
        let asked = Asked::of(&mut args, call.day(None).await?)?;
        // put_document still reads the places of a document before it writes, so a move waits.
        let _placing = match asked.after {
            Some(_) => Some(
                self.hold_placing(&asked.address.home)
                    .await
                    .map_err(|e| call.declined(e))?,
            ),
            None => None,
        };
        let me = self.clone();
        let done = self
            .in_a_turn(&call, move |turn| me.edited(turn, asked))
            .await;
        let (done, changed) = done.map_err(|refused| refused.halt(call.verb, &slot))?;
        call.beat(&done.fact.address().to_string()).await;
        Ok(self.receipt(done, changed, &call, &sent).await)
    }

    /// **The whole decision**, over one State.
    fn edited(
        &self,
        turn: &mut Turn<'_>,
        asked: Asked,
    ) -> Result<((Written, crate::changed::Changed), String), Refused> {
        let was = turn.now.clone();
        let Asked {
            mut patch,
            mut sets,
            lifts,
            today,
            ..
        } = asked;
        // An edge to a name a thing was renamed from reaches the thing, as a new claim's does.
        if let Some(edge) = &mut patch.edge
            && let Some(held) = was.resolved_entity(&edge.object)
        {
            edge.object = held.id;
        }
        let address = Reads::served_address_in(&was, &asked.address)?;
        let home = &address.home;
        let (mut place, mut rest) = (Fields::new(), Vec::new());
        if let Some(after) = &asked.after {
            if asked.add.is_some() || asked.remove.is_some() {
                return Err(bad(
                    "`after` moves a section and `sets_add` or `sets_remove` change a list on the \
                     thing: they are two edits, so send them as two calls",
                ));
            }
            if home.kind() == Some(EntityKind::LIST) {
                place = super::list_move::plan_entry_move(&was, &address, after)?;
            } else {
                let plan = super::documents::plan_move(&was, &address, after)?;
                let edges = plan
                    .head_edges
                    .map(|edges| (document::EDGES.to_string(), edges));
                let order = (document::ORDER.to_string(), plan.head_order);
                place.extend(edges.into_iter().chain([order]));
                rest = plan.rest;
            }
        }
        super::list_delta::resolve_list_deltas(&was, home, asked.add, asked.remove, &mut sets)?;
        let dropped = Self::drop_read_keys(
            &was,
            home,
            Some(&address.local),
            [&mut patch.fields, &mut sets],
            &mut patch.clear_fields,
        )?;
        if let Some(refused) = super::capture::named_in_both(&sets, &patch.fields) {
            return Err(refused.into());
        }
        let own_sent: Vec<String> = patch.fields.keys().cloned().collect();
        let sets_sent: Vec<String> = sets.keys().cloned().collect();
        patch.sets = sets.keys().cloned().collect();
        patch.fields.extend(sets);
        let echoed = was.echoed_defaults(home.as_str(), &patch.fields);
        patch.fields.extend(place);
        self.refuses_a_key_of_ours(home, &was, &patch.fields, &patch.clear_fields)?;
        let stamp = turn.bot().and_then(|bot| self.review_stamp(bot));
        if let Some((key, moment)) = stamp.clone() {
            patch.derived.insert(key.clone());
            patch.fields.insert(key, moment);
        }
        let names_no_change = FactPatch {
            expected_revision: None,
            ..patch.clone()
        };
        if asked.keep != (names_no_change == FactPatch::default()) {
            return Err(Refused::By(MemoryError::InvalidQuery(if asked.keep {
                "keep means keeping this claim exactly as it stands — a call naming a change is \
                 not a keep. Drop keep, or drop the change and send keep: true alone."
                    .into()
            } else {
                "this call names no change, and one is never made by accident. To re-assert this \
                 claim on purpose — keeping it exactly as it stands and moving when it was last \
                 touched — call again with keep: true."
                    .into()
            })));
        }
        let text = (patch.text_edit.as_ref())
            .map(|edit| {
                let chain = Reads::claim_history_from(&was, &address)?;
                read_text_edit(&chain, &address, edit, patch.expected_revision)
            })
            .transpose()?;
        let kept = Reads::keys_kept_off_in(&was, &address);
        let moved: Vec<_> = patch
            .sets
            .iter()
            .filter(|key| kept.contains(*key))
            .cloned()
            .collect();
        let (before, start) = (scan(&was, home)?, turn.mark());
        let had = Reads::fields_from(&was, home)?;
        let named: Vec<String> = patch
            .sets
            .iter()
            .chain(&patch.clear_fields)
            .cloned()
            .collect();
        let lay = |turn: &mut Turn<'_>, patch: &mut FactPatch| {
            lifts.over(turn, &start, |turn, lifted| {
                if let Some((insisting, label)) = lifted {
                    patch.needs_override = Some(insisting);
                    let key = super::needs_override::NEEDS_OVERRIDDEN;
                    patch.fields.insert(key.to_string(), label);
                }
                turn.edit(&address, patch.clone())
            })
        };
        // **A provenance the write rule refuses stands only when the day this edit moves is
        // worked out**, which makes it an inference. Which it is shows after the write.
        let (mut held_back, mut derives) = (None, false);
        let record = self.with_its_day(turn, home, &named, &had, today, |turn, moved| {
            if let Some((day, worked_out)) = moved {
                derives = worked_out;
                patch.derived.insert(attention::DUE_ON.to_string());
                patch
                    .fields
                    .insert(attention::DUE_ON.to_string(), day.to_string());
                patch.provenance = worked_out
                    .then_some(Provenance::Inference)
                    .or(patch.provenance.take());
            }
            match lay(turn, &mut patch) {
                Err(
                    refused @ (MemoryError::UnsourcedObservation
                    | MemoryError::UnconfirmedPromotion),
                ) => {
                    turn.back_to(&start);
                    patch.provenance = Some(Provenance::Inference);
                    let laid = lay(turn, &mut patch);
                    held_back = Some(refused);
                    laid
                }
                laid => laid,
            }
        })?;
        if let Some(refused) = held_back.filter(|_| !derives) {
            return Err(refused.into());
        }
        for (chunk, key, value) in rest {
            let fields = [(key.to_string(), value)].into();
            turn.edit(
                &chunk,
                FactPatch {
                    fields,
                    ..Default::default()
                },
            )?;
        }
        let archives = patch.status == Some(FactStatus::Archived);
        let reviewed = stamp.filter(|_| archives);
        if let Some((key, moment)) = reviewed.clone() {
            mark_reviewed(turn, home, Some(&address.local), (key, moment), today)?;
        }
        let status = patch
            .sets
            .contains(kinds::STATUS)
            .then(|| patch.fields.get(kinds::STATUS));
        self.points_the_bot(turn, home, status.flatten(), today);

        let fact = turn.fact(&record)?;
        let (after, has) = (scan(&turn.now, home)?, Reads::fields_from(&turn.now, home)?);
        let changed = crate::changed::Changed::of_thing(before.as_ref(), after.as_ref());
        let mut done = Written {
            dropped,
            own_sent,
            sets_sent,
            echoed,
            unstarred: before.as_ref().is_some_and(|scan| {
                let old = scan.facts.iter().find(|held| held.id == fact.id);
                old.is_some_and(|old| seats::is_starred(&old.fields))
                    && !seats::is_starred(&fact.fields)
            }),
            warnings: half_a_schedule(home, &patch.clear_fields, &has)
                .into_iter()
                .collect(),
            ..Written::of(fact)
        };
        let fact = &done.fact;
        let cleared = patch
            .clear_fields
            .iter()
            .filter(|key| !patch.fields.contains_key(*key));
        done.warnings
            .extend(still_held(&turn.now, home, cleared, &has)?);
        done.warnings.extend(archived_source(&turn.now, fact));
        done.layers
            .push(tells_the_revision(turn, fact, &record, &mut done.body));
        if !moved.is_empty() {
            done.body.insert("moved_to_sets".into(), json!(moved));
        }
        let old = before
            .as_ref()
            .and_then(|scan| scan.facts.iter().find(|f| f.id == fact.id));
        if old.is_some_and(|old| negates_an_event(old, fact)) {
            done.body
                .insert("event_negation_note".into(), EVENT_NEGATION.into());
        }
        if reviewed.is_some() {
            done.layers.extend(super::archive_mark::reviewed_layers());
        }
        done.layers.extend(
            text.iter()
                .flat_map(|read| crate::answer::text_edit_layers(&read.edited)),
        );
        if let Some(before) = before.filter(|_| archives) {
            let gone = before
                .fields
                .into_keys()
                .filter(|key| !has.contains_key(key))
                .collect();
            done.layers
                .extend(crate::answer::left_the_thing_layers(gone));
            if home.kind() == Some(EntityKind::RHYTHM) && has.contains_key(attention::DUE_ON) {
                let lesson = (
                    RHYTHM_ARCHIVE_DOMAIN,
                    RHYTHM_ARCHIVE_TEACHING.into(),
                    Tier::Medium,
                );
                done.lessons.push(lesson);
            }
        }
        // The record's own address, which is not the one sent after a rename or a merge.
        let landed = jojobot_domain::request::claim_landed(&done.fact.address().to_string(), None);
        Ok(((done, changed), landed))
    }
}

/// A key taken off the claim that its thing keeps, because another claim holds it.
fn still_held<'a>(
    now: &State,
    thing: &EntityId,
    cleared: impl Iterator<Item = &'a String>,
    has: &Fields,
) -> Result<Vec<Value>, MemoryError> {
    let backing = Reads::backing_from(now, thing)?;
    let kept = cleared
        .map(|key| key.trim())
        .filter(|key| has.contains_key(*key));
    let kept = kept.filter_map(|key| Some((key, backing.get(key)?)));
    let told = |(key, held): (&str, &FieldBacking)| {
        let holder = held.fact.as_str();
        format!(
            "{key} stays on {thing}, held by {thing}#{holder}: only this claim's write is withdrawn"
        )
        .into()
    };
    Ok(kept.map(told).collect())
}

/// A clear that left half a schedule standing says which half.
fn half_a_schedule(thing: &EntityId, cleared: &[String], held: &Fields) -> Option<Value> {
    let remaining = attention::half_cleared_schedule(cleared, held)?.join(", ");
    Some(
        format!(
            "This cleared part of {thing}'s schedule, not all of it: it still carries \
             {remaining}, which reads overdue rather than never-due. Clear {remaining} too to \
             stop it falling due at all."
        )
        .into(),
    )
}

/// **Turning a claim about an event into its negation** is never a rewrite.
fn negates_an_event(before: &Fact, after: &Fact) -> bool {
    let at_an_event = |edge: &Edge| {
        edge.shape == EdgeShape::Attendance || edge.object.kind() == Some(EntityKind::EVENT)
    };
    let negated = |text: &str| {
        (text.to_lowercase())
            .split(|c: char| !c.is_alphanumeric() && c != '\'')
            .any(|word| matches!(word, "not" | "never" | "no" | "nor") || word.ends_with("n't"))
    };
    (after.subject.kind() == Some(EntityKind::EVENT)
        || [before, after]
            .iter()
            .any(|fact| fact.edge.as_ref().is_some_and(at_an_event)))
        && negated(&after.content)
        && !negated(&before.content)
}

const EVENT_NEGATION: &str = "This turns a claim about an event into its negation, and neither \
    reason for that is a rewrite. If the event never happened, retract the claim, which also \
    leaves a dated record of the retraction. If it was true and has changed, archive it (status: \
    archived, details saying why) and capture the new claim; overwriting it here loses the day it \
    stopped being true. Previous versions remain readable with recall history_record: the claim \
    address.";
