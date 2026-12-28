//! **`capture`: what is new about a thing, decided and answered in one turn.**
//!
//! A call says one thing, or several on a list. Each is decided over the State the one before it
//! leaves, and all of them are one save, so a batch is the single call done more than once.

use jojobot_domain::memory::entries::{self, PlaceError, Setting};
use jojobot_domain::memory::{Edge, capacity::ENGINE_RECORD, document::ORDER, kinds};
use serde_json::{Map, Value, json};

use super::capture::{BATCH_CAP, CaptureArgs, EntryItem, TickArg};
use super::writing::Halt;
use super::written::*;
use super::*;
use crate::answer::compose::Tier;
use crate::teaching::*;
use jojobot_domain::actor::{Actor, Attribution};
use jojobot_domain::attention;
use jojobot_domain::log::RecordId;
use jojobot_domain::log::claims::{Reads, State, turn::Turn};

/// What a call says, in the types the rules read.
struct Asked {
    /// What every item of the call shares.
    new: NewFact,
    items: Vec<Item>,
    /// The argument the items came in, when it was not the single form.
    form: Option<&'static str>,
    sets: Fields,
    add: Option<Fields>,
    remove: Option<Fields>,
    after: Option<String>,
    check_in: Option<String>,
    lifts: Lifts,
    today: jiff::civil::Date,
}

#[derive(Default)]
struct Item {
    content: String,
    details: Option<String>,
    edge: Option<Edge>,
    tick: Option<TickArg>,
}

impl Item {
    fn label(&self) -> String {
        let tick = self.tick.as_ref();
        tick.map_or_else(
            || self.content.clone(),
            |tick| format!("{} {}", tick.entry, tick.act),
        )
    }
}

/// What a call left.
struct Said {
    changed: crate::changed::Changed,
    items: Vec<Written>,
}

fn edge_of(shape: Option<&str>, object: Option<&str>) -> Result<Option<Edge>, Halt> {
    Ok(parse_edge(shape, object)??)
}

impl Item {
    /// The items of a call and the argument they came in.
    fn all(args: &mut CaptureArgs) -> Result<(Vec<Item>, Option<&'static str>), Halt> {
        let refuse = |why: String| Halt::declined("capture", MemoryError::InvalidFact(why));
        let (entries, ticks) = (args.entries.take(), args.ticks.take());
        let form = match (&entries, &ticks) {
            (Some(_), Some(_)) => {
                return Err(refuse(
                    "`entries` adds entries and `ticks` ticks them: they are two calls".into(),
                ));
            }
            (None, None) => {
                let one = Item {
                    edge: edge_of(args.shape.as_deref(), args.object.as_deref())?,
                    tick: args.tick.take(),
                    content: std::mem::take(&mut args.content),
                    details: args.details.take(),
                };
                return Ok((vec![one], None));
            }
            (Some(_), None) => "entries",
            (None, Some(_)) => "ticks",
        };
        if args.tick.is_some() || (form == "entries" && !args.content.trim().is_empty()) {
            return Err(refuse(format!(
                "`{form}` carries the words or the ticks of every item. Leave `content` and \
                 `tick` off, or send the single form alone"
            )));
        }
        let entry = |entry: EntryItem| {
            Ok(match entry {
                EntryItem::Text(content) => Item {
                    content,
                    details: args.details.clone(),
                    edge: edge_of(args.shape.as_deref(), args.object.as_deref())?,
                    tick: None,
                },
                EntryItem::Full {
                    content,
                    details,
                    shape,
                    object,
                } => Item {
                    content,
                    details,
                    edge: edge_of(shape.as_deref(), object.as_deref())?,
                    tick: None,
                },
            })
        };
        let tick = |tick: TickArg| {
            // A tick draws no edge, and half an edge is still refused rather than dropped.
            edge_of(args.shape.as_deref(), args.object.as_deref())?;
            let (content, tick) = (args.content.clone(), Some(tick));
            Ok::<_, Halt>(Item {
                content,
                tick,
                ..Default::default()
            })
        };
        let entries = entries.into_iter().flatten().map(entry);
        let items: Vec<Item> = entries
            .chain(ticks.into_iter().flatten().map(tick))
            .collect::<Result<_, _>>()?;
        match items.len() {
            0 => Err(refuse(format!("`{form}` is empty: send at least one item"))),
            count if count > BATCH_CAP => Err(refuse(format!(
                "`{form}` holds {count} items and a call takes at most {BATCH_CAP}. Send them in \
                 calls of {BATCH_CAP} or fewer"
            ))),
            _ => Ok((items, Some(form))),
        }
    }
}

impl Asked {
    fn of(args: &mut CaptureArgs, today: jiff::civil::Date) -> Result<Self, Halt> {
        let address = |raw: &String| FactAddress::parse(raw).map_err(crate::answer::lane_error);
        let (items, form) = Item::all(args)?;
        // A word that names no outcome is a call the schema does not allow.
        if let Some(word) = args.check_in.as_deref()
            && attention::Outcome::of_token(word).is_none()
        {
            let words = attention::Outcome::ALL
                .map(attention::Outcome::as_token)
                .join(", ");
            return Err(crate::answer::protocol_error(
                rmcp::model::ErrorCode::INVALID_PARAMS,
                format!("check_in takes one of: {words}"),
                None,
                "ProtocolError",
                None,
            )
            .into());
        }
        let bags = [args.sets.as_ref(), args.fields.as_ref()];
        if let Some(why) = super::capture::sent_padded_twice(bags) {
            return Err(Halt::declined("capture", why));
        }
        let new = NewFact {
            provenance: parse_provenance(args.provenance.as_deref())?,
            standing: args.standing.as_deref().map(parse_standing).transpose()?,
            attributes: ClaimAttributes {
                happened_at: parse_date(args.happened_at.as_deref())?,
                happened_through: parse_date(args.happened_through.as_deref())?,
                stale_after: parse_date(args.stale_after.as_deref())?,
            },
            fields: trimmed_keys(args.fields.take().unwrap_or_default()),
            refs: (args.refs.iter().flatten())
                .map(|r| EntityId::person(r.trim()))
                .collect(),
            derived_from: args.derived_from.as_ref().map(address).transpose()?,
            receipt: (args.receipt.as_ref())
                .map(super::receipt::parse_receipt)
                .transpose()?,
            drop: args.drop.as_ref().map(address).transpose()?,
            drop_because: args.drop_because.take(),
            borrow: args.borrow == Some(true),
            ..NewFact::about(
                EntityId::person(&args.subject),
                "",
                parse_date(args.recorded_at.as_deref())?.unwrap_or(today),
            )
        };
        Ok(Asked {
            new,
            items,
            form,
            sets: trimmed_keys(args.sets.take().unwrap_or_default()),
            add: args.sets_add.take().map(trimmed_keys),
            remove: args.sets_remove.take().map(trimmed_keys),
            after: args.after.take(),
            check_in: args.check_in.take(),
            lifts: Lifts(args.override_token.take(), args.override_reason.take()),
            today,
        })
    }
}

impl Jojobot {
    pub(crate) async fn say(
        &self,
        mut args: CaptureArgs,
        sent: Map<String, Value>,
    ) -> Result<Answer, Halt> {
        let sid = args.sid.take();
        let call = self.writing("capture", sid.as_deref()).await?;
        let slot = super::declined::TokenSlot::from(&args);
        let asked = Asked::of(&mut args, call.day(None).await?)?;
        let me = self.clone();
        let form = asked.form;
        let said = self
            .in_a_turn(&call, move |turn| me.said(turn, asked))
            .await;
        let said = said.map_err(|refused| refused.halt(call.verb, &slot))?;
        call.beat(said.items[0].fact.subject.as_str()).await;
        let Some(form) = form else {
            let one = said
                .items
                .into_iter()
                .next()
                .expect("a call says one thing at least");
            return Ok(self.receipt(one, said.changed, &call, &sent).await);
        };
        Ok(self.receipt_of_many(form, said, &call, &sent).await)
    }

    /// **What an app or a seed says**: the same decision, answered with its claims alone.
    pub(crate) async fn said_by(
        &self,
        by: Attribution<'_>,
        mut args: CaptureArgs,
        today: jiff::civil::Date,
    ) -> Result<Vec<Fact>, Halt> {
        if matches!(by.actor, Actor::Operator | Actor::System(_)) {
            let why = MemoryError::InvalidFact("this actor does not write claims yet".into());
            return Err(Halt::declined("capture", why));
        }
        let slot = super::declined::TokenSlot::from(&args);
        let mut asked = Asked::of(&mut args, today)?;
        asked.new.app_stamp = by.app_stamp.cloned();
        let me = self.clone();
        let decide = move |turn: &mut Turn<'_>| me.said(turn, asked);
        let said = self
            .in_a_turn_by(by.actor.clone(), None, Default::default(), decide)
            .await;
        let said = said.map_err(|refused| refused.halt("capture", &slot))?;
        Ok(said.items.into_iter().map(|one| one.fact).collect())
    }

    /// **The whole decision**, over one State.
    fn said(&self, turn: &mut Turn<'_>, asked: Asked) -> Result<(Said, String), Refused> {
        let was = turn.now.clone();
        let Asked {
            mut new,
            items,
            form,
            mut sets,
            lifts,
            today,
            ..
        } = asked;
        if let Some(held) = was.resolved_entity(&new.subject) {
            new.subject = held.id;
        }
        let subject = new.subject.clone();
        if let Some(refused) = jojobot_domain::voucher::refuses_engine_only_write(&subject) {
            return Err(refused.into());
        }
        if new.drop.is_some() && new.drop_because.as_deref().is_none_or(str::is_empty) {
            return Err(bad(
                "drop names a thought without drop_because: the reason is the bot's own \
                 testimony at the moment of the act, and a drop cannot land without one",
            ));
        }
        let ticking = items[0].tick.is_some();
        if let Some(why) = off_a_list(&subject, form, ticking, asked.after.as_deref()) {
            return Err(bad(why));
        }
        super::list_delta::resolve_list_deltas(&was, &subject, asked.add, asked.remove, &mut sets)?;
        let bags = [&mut new.fields, &mut sets];
        let dropped = Self::drop_read_keys(&was, &subject, None, bags, &mut Vec::new())?;
        if let Some(refused) = super::capture::named_in_both(&sets, &new.fields) {
            return Err(refused.into());
        }
        let own_sent: Vec<String> = new.fields.keys().cloned().collect();
        let sets_sent: Vec<String> = sets.keys().cloned().collect();
        new.sets = sets.keys().cloned().collect();
        new.fields.extend(sets);
        self.refuses_a_key_of_ours(&subject, &was, &new.fields, &[])?;
        let echoed = was.echoed_defaults(subject.as_str(), &new.fields);
        let mut turned = asked
            .check_in
            .map(|outcome| turned(&was, &new, &outcome))
            .transpose()?;
        // The stamp is worked out, so in a check-in it is on the claim that holds the schedule.
        if let Some((key, moment)) = turn.bot().and_then(|bot| self.review_stamp(bot)) {
            match &mut turned {
                Some(turned) => turned.extend([(key, moment)]),
                None => {
                    new.derived.insert(key.clone());
                    new.fields.insert(key, moment);
                }
            }
        }
        let mut places = Vec::new();
        if subject.kind() == Some(EntityKind::LIST) && !ticking {
            places = placed(&was, &subject, asked.after.as_deref(), items.len())?;
        }
        let (before, count) = (scan(&was, &subject)?, items.len());
        let mut written = Vec::new();
        for (at, item) in items.into_iter().enumerate() {
            let label = item.label();
            let blank = !places.is_empty() && item.content.trim().is_empty();
            let mut fact = NewFact {
                content: item.content,
                details: item.details,
                edge: item.edge,
                ..new.clone()
            };
            if let Some(place) = places.get(at) {
                fact.fields.extend(place.clone());
            }
            let one = match blank {
                true => Err(bad(A_BLANK_ENTRY)),
                false => self.one_said(turn, fact, item.tick, turned.clone(), &lifts, today),
            };
            let one = one.map_err(|refused| match form {
                None => refused,
                Some(_) => of_an_item(refused, at, count, &label),
            })?;
            written.push(Written {
                own_sent: own_sent.clone(),
                sets_sent: sets_sent.clone(),
                echoed: echoed.clone(),
                dropped: dropped.clone(),
                ..one
            });
        }
        let status = new
            .sets
            .contains(kinds::STATUS)
            .then(|| new.fields.get(kinds::STATUS));
        self.points_the_bot(turn, &subject, status.flatten(), today);
        let changed =
            crate::changed::Changed::of_thing(before.as_ref(), scan(&turn.now, &subject)?.as_ref());
        let addresses: Vec<_> = written
            .iter()
            .map(|one| one.fact.address().to_string())
            .collect();
        let landed = match form {
            None => jojobot_domain::request::claim_landed(&addresses[0], None),
            Some(_) => json!({ "addresses": addresses }).to_string(),
        };
        Ok((
            Said {
                changed,
                items: written,
            },
            landed,
        ))
    }

    /// One claim, and what jojobot works out from it: the schedule a check-in moves and the day
    /// the thing falls due.
    fn one_said(
        &self,
        turn: &mut Turn<'_>,
        mut fact: NewFact,
        tick: Option<TickArg>,
        mut turned: Option<Fields>,
        lifts: &Lifts,
        today: jiff::civil::Date,
    ) -> Result<Written, Refused> {
        let subject = fact.subject.clone();
        let held = |turn: &Turn<'_>| Reads::fields_from(&turn.now, &subject).unwrap_or_default();
        let (before, mut derives) = (held(turn), false);
        let (mut body, mut links) = (Map::new(), None);
        if let Some(tick) = tick {
            let (entry, act) = ticked(&turn.now, &subject, &tick)?;
            body.insert("ticked".into(), json!({"entry": tick.entry, "act": act}));
            links = entry.edge.as_ref().map(|edge| edge.object.clone());
            if fact.content.trim().is_empty() {
                fact.content = tick.act;
            }
            let run = turn
                .run
                .as_ref()
                .map(|run| (entries::TICK_SESSION, run.0.clone()));
            let tick = [
                (entries::TICK_ENTRY, entry.id.0),
                (entries::TICK_ACT, act.to_string()),
            ];
            let tick = tick.into_iter().chain(run);
            fact.fields
                .extend(tick.map(|(key, value)| (key.to_string(), value)));
        }
        let start = turn.mark();
        let say = |turn: &mut Turn<'_>, fact: &mut NewFact| {
            lifts.over(turn, &start, |turn, lifted| {
                if let Some((insisting, label)) = lifted {
                    fact.needs_override = Some(insisting);
                    let key = super::needs_override::NEEDS_OVERRIDDEN;
                    fact.fields.insert(key.to_string(), label);
                }
                turn.capture(fact.clone())
            })
        };
        // **An observation that names no source stands only when the day this write moves is
        // worked out**, which makes it an inference. Which it is shows after the write.
        let mut unsourced = None;
        let mut record = match say(turn, &mut fact) {
            Err(refused) if refused.is("UnsourcedObservation") => {
                turn.back_to(&start);
                fact.provenance = Provenance::Inference;
                let Ok(said) = say(turn, &mut fact) else {
                    return Err(refused.into());
                };
                unsourced = Some(refused);
                said
            }
            said => said?,
        };
        let said = turn.mark();
        let mut named: Vec<String> = fact.sets.iter().cloned().collect();
        if let Some(turned) = &turned {
            turn.capture(schedule(&turn.now, &fact, &record, turned))?;
            named.extend(turned.keys().cloned());
        }
        match self.due_moved(turn, &subject, &named, &before, &held(turn), today)? {
            attention::DueMove::Unchanged => {}
            attention::DueMove::Set(day) => {
                let due = (attention::DUE_ON.to_string(), day.to_string());
                if let Some(turned) = &mut turned {
                    turned.extend([due]);
                    turn.back_to(&said);
                    turn.capture(schedule(&turn.now, &fact, &record, turned))?;
                } else {
                    if attention::due_is_derived(&self.carriers(), &held(turn)) {
                        derives =
                            unsourced.take().is_some() || fact.provenance != Provenance::Inference;
                        fact.provenance = Provenance::Inference;
                    }
                    fact.derived.insert(due.0.clone());
                    fact.fields.extend([due]);
                    turn.back_to(&start);
                    record = say(turn, &mut fact)?;
                }
            }
            attention::DueMove::Cleared => turn.clear_due(&subject)?,
        }
        if let Some(refused) = unsourced {
            return Err(refused.into());
        }
        let mut done = Written {
            body,
            links,
            new: true,
            checked_in: turned.is_some(),
            ..Written::of(turn.fact(&record)?)
        };
        done.warnings
            .extend(derives.then(|| Value::from(A_MOVED_DAY_DERIVES)));
        done.warnings.extend(archived_source(&turn.now, &done.fact));
        let now = held(turn);
        let paces = [attention::CADENCE_DAYS, attention::RRULE];
        if subject.kind() == Some(EntityKind::RHYTHM)
            && paces.iter().any(|key| done.fact.fields.contains_key(*key))
            && let Some(applied) = attention::defaulted_advances_from(&now)
        {
            done.derived
                .insert("advances_from".into(), applied.as_token().into());
        }
        let happened = done.fact.attributes.happened_at;
        if turned.is_some() && happened.is_some_and(|day| day != done.fact.recorded_at) {
            done.lessons.push((
                RHYTHM_HISTORY_DOMAIN,
                CHECK_IN_DATE_TEACHING.into(),
                Tier::Medium,
            ));
        }
        Ok(done)
    }

    /// **The receipt of several items**: where each landed, and each note once.
    async fn receipt_of_many(
        &self,
        form: &'static str,
        said: Said,
        call: &super::writing::Writing<'_>,
        sent: &Map<String, Value>,
    ) -> Answer {
        let (list, count) = (said.items[0].fact.subject.clone(), said.items.len());
        // What jojobot stored for every item alike is said once, and the rest beside its item.
        let mut stored: Vec<_> = said
            .items
            .iter()
            .map(|one| self.stored_beside(one, sent))
            .collect();
        let mut shared = stored[0].clone();
        shared.retain(|key, value| stored.iter().all(|one| one.get(key) == Some(value)));
        stored
            .iter_mut()
            .for_each(|one| one.retain(|key, _| !shared.contains_key(key)));
        let listed = said
            .items
            .iter()
            .zip(stored)
            .enumerate()
            .map(|(at, (one, stored))| {
                let mut item = one.body.get("ticked").cloned().unwrap_or_else(|| json!({}));
                let address = if item.get("act").is_some() {
                    "record"
                } else {
                    "address"
                };
                item[address] = one.fact.address().to_string().into();
                item["position"] = (at + 1).into();
                if !stored.is_empty() {
                    item["derived"] = stored.into();
                }
                if !one.warnings.is_empty() {
                    item["warnings"] = one.warnings.clone().into();
                }
                item
            });
        let mut body = json!({"list": list.as_str(), "count": count});
        body[form] = listed.collect::<Vec<_>>().into();
        if !shared.is_empty() {
            body["derived"] = shared.into();
        }
        body["postcondition"] =
            format!("{count} {form} landed on {list}, each its own record, in the order sent.")
                .into();
        let mut layers = Vec::new();
        let changed = said.changed.receipt();
        body["changed"] = changed.changed.clone();
        layers.extend(changes_left_out(&changed, &mut body));
        said.items[0].dropped.write_into(&mut body);
        let (mut told, mut possible) = (std::collections::BTreeSet::new(), Vec::new());
        for one in &said.items {
            for layer in self.notes(one, call, sent, &body, &layers).await {
                let again = layer
                    .domain
                    .as_ref()
                    .is_some_and(|domain| !told.insert(domain.clone()));
                let of_one = ["reached_the_thing", "stayed_on_the_record"].contains(&layer.name);
                match layers.iter_mut().find(|held| held.name == layer.name) {
                    _ if of_one || (again && layer.name != WHAT_ONE_ITEM_MISSED) => {}
                    Some(held) => joined(&mut held.body, layer.body),
                    None => layers.push(layer),
                }
            }
            let named = self
                .possible_subject_candidate(&one.fact, &call.caller)
                .await;
            possible.extend(named.ok().flatten());
        }
        let answer = super::receipt::composed_receipt(body, layers);
        super::possible_subject::PossibleSubject::told(possible, answer)
    }
}

/// The one note a session is told again, because it is about the item that earned it.
const WHAT_ONE_ITEM_MISSED: &str = "keys_missed_note";

/// What two items are told under one name: the entries of both, or the words of both.
fn joined(held: &mut Value, more: Value) {
    match (held, more) {
        (Value::Array(held), Value::Array(more)) => {
            for entry in more {
                if !held.contains(&entry) {
                    held.push(entry);
                }
            }
        }
        (Value::String(held), Value::String(more)) if !held.contains(&more) => {
            held.push_str("\n\n");
            held.push_str(&more);
        }
        _ => {}
    }
}

/// **What refuses a batch when one of its items is refused**: the item by its position, and why.
fn of_an_item(refused: Refused, at: usize, count: usize, label: &str) -> Refused {
    let numbered = |why: &str| {
        format!(
            "item {} of {count} ({label}) is refused, so nothing was written: {why}",
            at + 1
        )
    };
    match refused {
        Refused::By(MemoryError::Store(why)) => Refused::By(MemoryError::Store(numbered(&why))),
        // A failure of ours stays one, so the caller is not told to change its call.
        Refused::By(ours) if kind_of(&ours).1 != Some(crate::answer::FixBy::Change) => {
            Refused::By(ours)
        }
        refused => bad(numbered(&refused.why("capture"))),
    }
}

const A_BLANK_ENTRY: &str = "content is empty. A claim on a list is an entry: send `content` for one \
    entry, `entries` for several, `tick` to tick one or `ticks` to tick several";

const A_MOVED_DAY_DERIVES: &str = "this capture moved the stored due moment on its own, without a \
    check-in — the same arithmetic a check-in does, run because a field it reads just changed — \
    and a record carrying both jojobot's schedule and your sentence is a derivation";

/// Why a form that belongs to a list cannot be sent about `subject`.
fn off_a_list(
    subject: &EntityId,
    form: Option<&str>,
    ticking: bool,
    after: Option<&str>,
) -> Option<String> {
    if ticking && after.is_some() {
        return Some(
            "a tick ticks an entry and `after` places a new one: they are two calls".into(),
        );
    }
    if subject.kind() == Some(EntityKind::LIST) {
        return None;
    }
    if let Some(form) = form {
        return Some(format!(
            "`{form}` works on a list, and {subject} is not a thing of kind list"
        ));
    }
    if ticking {
        return Some(format!(
            "`tick` ticks an entry of a list, and {subject} is not a thing of kind list. Capture \
             the tick on the list the entry is on"
        ));
    }
    after.map(|after| {
        format!(
            "`after` ({after}) places an entry on a list, and {subject} is not a thing of kind \
             list. Make the list first (add_entity with kind list, under the thing it is about), \
             then capture each entry on it. To add a section to a document, use put_document with \
             `after` the last section"
        )
    })
}

/// **What a check-in writes on its rhythm**, worked out from the thing with this call on it.
fn turned(state: &State, new: &NewFact, outcome: &str) -> Result<Fields, Refused> {
    let subject = &new.subject;
    let refuse = |why: String| {
        let why = format!("Nothing was written{why}");
        Refused::Said(blocked_body("CheckIn", subject, &[], why))
    };
    let Some(outcome) = attention::Outcome::of_token(outcome) else {
        let words = attention::Outcome::ALL
            .map(attention::Outcome::as_token)
            .join(", ");
        return Err(bad(format!("check_in takes one of: {words}")));
    };
    if !super::unlocks::takes_a_check_in(subject) {
        return Err(refuse(format!(
            ". A check-in records a turn of a recurring loop, so its subject must be a rhythm, and \
             '{subject}' is not one. Capture this as an ordinary claim without check_in, or name \
             the rhythm this was a turn of."
        )));
    }
    let computed = [
        attention::OUTCOME,
        attention::LAST_CHECK_IN,
        attention::COUNTS_FROM,
    ];
    if let Some(key) = computed.iter().find(|key| new.fields.contains_key(**key)) {
        return Err(refuse(format!(
            ". This call sends '{key}' in fields AND asks for a check-in, and a check-in computes \
             '{key}' itself. Check in without that key, and jojobot works it out."
        )));
    }
    let snooze = new.fields.get(attention::SNOOZED_UNTIL).map(String::as_str);
    attention::snooze_day_of(outcome, snooze, new.recorded_at)
        .map_err(|why| refuse(format!(": {why}.")))?;
    let mut held = Reads::fields_from(state, subject)?;
    held.extend(new.fields.clone());
    attention::check_in(&held, outcome, new.recorded_at).map_err(|why| {
        refuse(match why.names_its_own_way_through() {
            true => format!(": {why}."),
            false => format!(
                ": {why}. Capture the missing key on '{subject}', then send this check-in again."
            ),
        })
    })
}

/// **The schedule of a check-in is its own claim**, worked out from the one that said the turn
/// ran, so the caller's words stay theirs.
fn schedule(state: &State, said: &NewFact, record: &RecordId, turned: &Fields) -> NewFact {
    let mut fields = turned.clone();
    fields.insert(ENGINE_RECORD.to_string(), "check_in_schedule".to_string());
    let words = "The schedule computed from this check-in.";
    NewFact {
        derived: fields.keys().cloned().collect(),
        fields,
        derived_from: state.fact(record).map(|fact| fact.address()),
        ..NewFact::about(said.subject.clone(), words, said.recorded_at)
    }
}

/// The list as it stands: its claims, and how it is ticked.
fn list(state: &State, subject: &EntityId) -> Result<(Vec<Fact>, Setting), MemoryError> {
    let setting = Setting::of(&Reads::fields_from(state, subject)?);
    Ok((Reads::recall_from(state, subject)?, setting))
}

/// The keys that place `count` new entries, one bag for each.
fn placed(
    state: &State,
    subject: &EntityId,
    after: Option<&str>,
    count: usize,
) -> Result<Vec<Fields>, Refused> {
    let refused = |error| match error {
        PlaceError::NotAnEntry { named, entries } => {
            let its = match entries.is_empty() {
                true => "It has no entries yet, so leave `after` off".to_string(),
                false => format!("Its entries are {}", entries.join(", ")),
            };
            bad(format!(
                "'{named}' is not an open entry of {subject}: `after` names the address of an \
                 entry, `first` for the front or `last` for the end. {its}"
            ))
        }
        error => Refused::By(super::list_move::refused(subject, error)),
    };
    let mut placement = entries::parse_placement(after).map_err(refused)?;
    if let entries::Placement::After(address) = &mut placement {
        *address = Reads::served_address_in(state, address)?;
    }
    let (held, setting) = list(state, subject)?;
    let places = entries::place_new_many(&held, setting, subject, &placement, count);
    let keys = |place: entries::Moved| {
        let turn = [
            (entries::HELD_TURN.to_string(), place.held_turn.to_string()),
            (
                entries::HELD_SINCE.to_string(),
                place.held_since.to_string(),
            ),
        ];
        let turn = turn.into_iter().filter(|_| place.held_turn != 0);
        turn.chain([(ORDER.to_string(), place.order)]).collect()
    };
    Ok(places.map_err(refused)?.into_iter().map(keys).collect())
}

/// The entry a tick names and the act, when the list takes that act on it now.
fn ticked(
    state: &State,
    subject: &EntityId,
    tick: &TickArg,
) -> Result<(Fact, &'static str), Refused> {
    let (held, setting) = list(state, subject)?;
    let open = entries::open_entries(&held);
    let named = FactAddress::parse(tick.entry.trim()).ok();
    let entry = named.and_then(|named| open.iter().find(|entry| entry.address() == named));
    let Some(entry) = entry else {
        let addresses: Vec<_> = open
            .iter()
            .map(|entry| entry.address().to_string())
            .collect();
        let its = match open.is_empty() {
            true => "It has no entries yet".to_string(),
            false => format!("Its entries are {}", addresses.join(", ")),
        };
        return Err(bad(format!(
            "'{}' is not an active entry of {subject}: `tick` names the address of an entry, as \
             `recall` serves it under `entries`. {its}",
            tick.entry
        )));
    };
    let Some(act) = entries::Act::of(&tick.act) else {
        let acts = entries::Act::ALL.map(entries::Act::as_token).join(", ");
        return Err(bad(format!(
            "'{}' is not a tick act: send one of {acts}",
            tick.act
        )));
    };
    let states = entries::view(&held, setting).states;
    let stands = states
        .get(entry.id.0.as_str())
        .copied()
        .unwrap_or(entries::OPEN);
    match entries::refuse_tick(setting, stands, act) {
        Some(why) => Err(bad(why)),
        None => Ok(((*entry).clone(), act.as_token())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A failure of ours inside one item of a batch stays a failure of ours**, so the caller
    /// is told to send it again or to ask a person, and not to change its call. No fault a
    /// served world can raise falls inside one item, so the case asks the wrapping itself.
    #[test]
    fn a_failure_of_ours_in_an_item_is_not_told_as_the_callers_mistake() {
        for (ours, code) in [
            (MemoryError::Store("the store is out".into()), "Store"),
            (
                MemoryError::StoredDamage {
                    what: "a loop".into(),
                    things: Vec::new(),
                },
                "StoredDamage",
            ),
        ] {
            let told = of_an_item(Refused::By(ours), 1, 3, "beta");
            let Refused::By(told) = told else {
                panic!("an error is told");
            };
            assert_eq!(kind_of(&told).0, code);
        }
    }
}
