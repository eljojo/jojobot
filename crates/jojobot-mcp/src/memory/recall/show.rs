//! **What one thing says of itself**, block by block, all of it read from one moment.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use jojobot_domain::log::ObjectId;
use jojobot_domain::log::claims::{Moment, Passes, Reached, Reads, Thing, Unlicensed};
use jojobot_domain::memory::{FactStatus, completion, entries, review, types};
use serde_json::{Map, Value, json};

use super::list_linked::{Progress, linked_in, progress_under};
use super::list_ticks::TickRead;
use super::*;

/// A block reads what it needs, or says why the thing cannot be read.
type Read = Result<(), MemoryError>;

/// One block of a thing.
type Block<'s> = fn(&Show<'s>, &Known<'_>, &mut Row) -> Read;

/// **What the call wants of every thing it shows.**
pub(super) struct Show<'a> {
    pub now: &'a Moment,
    pub args: &'a RecallArgs,
    /// The bot that asks, when one does.
    pub asker: Option<&'a EntityId>,
    pub select: &'a graph::Selection,
    pub include: graph::Include,
    pub keys: Option<KeyNarrowing<'a>>,
    /// How long a thing is once the asker is handed it: what it holds already comes as a handle.
    pub handed: &'a (dyn Fn(&Value) -> usize + Sync),
    /// The thing the call named, which says more of itself than one it only met.
    pub named: Option<&'a ObjectId>,
    pub follow: Option<&'a graph::Follow>,
    /// What the call asks the earlier writes of.
    pub trace: Option<&'a graph::Trace>,
    /// The claim whose dependants the call asks for.
    pub source: Option<&'a FactAddress>,
    /// The day lateness is measured from, when the call asks what is owed.
    pub late_from: Option<jiff::civil::Date>,
    /// The questions that need more of a thing than its values: what is owed, what is ready.
    pub passes: &'a Passes,
    /// Whether each thing says if it is finished, as a board does.
    pub finished: bool,
    /// The operator's own words for done.
    /// The keys some type declared to hold a reference.
    pub links: &'a [String],
    /// The day of the asking run, and the day the question is asked about.
    pub today: jiff::civil::Date,
    pub day: jiff::civil::Date,
    pub frame: DayFrame<'a>,
}

/// **What the things of a page left out**, added up over them and said once by the answer.
#[derive(Clone, Default)]
pub(super) struct Left {
    /// Keys the things hold and the call did not name.
    pub keys: BTreeSet<String>,
    pub claims: bool,
    pub values: bool,
    /// Details, pages and the keys of records, counted for the things a page keeps.
    pub account: wire::Omissions,
    /// Bots whose `working_on` no live session stands behind.
    pub hidden: BTreeSet<EntityId>,
    /// Things a walk would have kept, had their kind declared the key it filters by.
    pub unlicensed: Unlicensed,
    /// Things a walk met that cannot be read, each named with its damage.
    pub damaged: jojobot_domain::memory::Damaged,
}

impl Left {
    /// This, and what another thing of the page left out.
    pub fn and(mut self, more: &Left) -> Left {
        self.keys.extend(more.keys.iter().cloned());
        self.claims |= more.claims;
        self.values |= more.values;
        self.account.add(&more.account);
        self.hidden.extend(more.hidden.iter().cloned());
        self.damaged.extend(
            more.damaged
                .iter()
                .map(|(id, damage)| (id.clone(), damage.clone())),
        );
        for (kind, (things, because)) in &more.unlicensed {
            let of_kind = self.unlicensed.entry(*kind).or_default();
            of_kind.0.extend(things.iter().cloned());
            of_kind.1 = because.clone();
        }
        self
    }
}

/// What the blocks of one thing read: what it holds, and every claim on it.
struct Known<'m> {
    thing: Thing<'m>,
    holds: BTreeMap<String, String>,
    claims: Vec<Fact>,
    hops: usize,
    met: &'m RefCell<BTreeSet<ObjectId>>,
}

/// One thing as the answer carries it, and what it left out.
#[derive(Default)]
pub(super) struct Row {
    pub out: Map<String, Value>,
    pub left: Left,
}

impl Row {
    /// What an answer has left beside this thing, its records apart: they come in parts.
    pub fn room_beside(&self) -> usize {
        let records = super::one::RECORDS;
        let kept = self
            .out
            .iter()
            .filter(|(key, _)| !records.contains(&key.as_str()));
        let size =
            |(key, value): (&String, &Value)| key.len() + crate::answer::served_len(value) + 4;
        text::ANSWER_CEILING.saturating_sub(super::many::BESIDE_ONE + kept.map(size).sum::<usize>())
    }

    pub fn put(&mut self, key: &str, value: impl Into<Value>) {
        self.out.insert(key.into(), value.into());
    }
}

impl<'s> Show<'s> {
    /// What a thing a walk reached says of itself.
    const REACHED: [Block<'s>; 7] = [
        Self::fields,
        Self::ages,
        Self::counts,
        Self::claims,
        Self::page,
        Self::connected,
        Self::envelope,
    ];

    /// What a thing the call asked for says of itself.
    const ASKED: [Block<'s>; 16] = [
        Self::fields,
        Self::ages,
        Self::counts,
        Self::claims,
        Self::page,
        Self::kind_of_answer,
        Self::due,
        Self::list,
        Self::bundle,
        Self::numbering,
        Self::replacement,
        Self::held,
        Self::backing,
        Self::connected,
        Self::ready,
        Self::envelope,
    ];

    /// **One thing, whole.** One folded into another holds nothing of its own, and says where
    /// it went.
    pub fn show(&self, thing: Thing<'_>) -> Result<Row, MemoryError> {
        let met = RefCell::new(BTreeSet::from([thing.object.clone()]));
        self.show_at(thing, 0, &met)
    }

    /// A thing `hops` away from the one asked for. `met` is every thing already in the answer
    /// of that one, so a circle ends.
    fn show_at(
        &self,
        thing: Thing<'_>,
        hops: usize,
        met: &RefCell<BTreeSet<ObjectId>>,
    ) -> Result<Row, MemoryError> {
        let Value::Object(out) = entity_json(&thing.row) else {
            unreachable!("a thing is an object")
        };
        let mut row = Row {
            out,
            left: Left::default(),
        };
        self.trail(&thing, &mut row)?;
        if hops > 0 {
            self.newest_writes(&thing.row.id, &mut row);
        }
        if let Some(survivor) = &thing.row.merged_into {
            row.put("status", "merged");
            row.put("merged_into", survivor.as_str());
            row.put("how_to_proceed", format!(
                "{} was folded into {survivor} and holds nothing of its own. Recall {survivor} to \
                 read everything that was recorded about it, including the account of the merge.",
                thing.row.id
            ));
            // A list's entries and ticks went with the merge, and a read by its old name
            // still serves them.
            if hops == 0 {
                let known = Known {
                    holds: thing.fields()?,
                    claims: thing.survivor_claims()?,
                    thing,
                    hops,
                    met,
                };
                self.list(&known, &mut row)?;
            }
            return Ok(row);
        }
        let known = Known {
            holds: thing.fields()?,
            claims: thing.claims()?,
            thing,
            hops,
            met,
        };
        let blocks: &[Block<'s>] = if hops == 0 {
            &Self::ASKED
        } else {
            &Self::REACHED
        };
        blocks
            .iter()
            .try_for_each(|block| block(self, &known, &mut row))?;
        Ok(row)
    }

    /// The most writes, or ticks, one part of a history carries.
    pub fn part(&self) -> usize {
        self.args
            .history_most
            .map_or(graph::WRITES_SHOWN, |most| most as usize)
    }

    fn wants(&self, key: &str) -> bool {
        wants_key(self.keys, key)
    }

    fn is_named(&self, known: &Known<'_>) -> bool {
        self.named == Some(&known.thing.object)
    }

    /// Writes a block the call wants, or notes the key of one it did not name.
    fn block(&self, row: &mut Row, key: &str, block: impl Into<Value>) {
        match self.wants(key) {
            true => row.put(key, block),
            false => drop(row.left.keys.insert(key.into())),
        }
    }

    fn fields(&self, known: &Known<'_>, row: &mut Row) -> Read {
        self.holds(&known.holds, row);
        if known.thing.hides_working_on() {
            row.left.hidden.insert(known.thing.row.id.clone());
        }
        Ok(())
    }

    /// What a thing holds, one value for each key.
    pub fn holds(&self, holds: &BTreeMap<String, String>, row: &mut Row) {
        let (kept, rest): (Vec<_>, Vec<_>) = holds.iter().partition(|(key, _)| self.wants(key));
        let rest = rest
            .into_iter()
            .map(|(key, _)| key)
            .filter(|key| !review::is_bookkeeping_key(key));
        row.left.keys.extend(rest.cloned());
        let kept: Map<_, _> = kept
            .into_iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect();
        row.put("fields", kept);
        if let Some(snooze) = attention::snooze_standing(holds) {
            row.put(
                "snooze",
                json!({ "until": snooze.until, "in_force": snooze.in_force }),
            );
        }
    }

    /// The day the memory last learned anything of the thing, and of each key that is older.
    fn ages(&self, known: &Known<'_>, row: &mut Row) -> Read {
        let ages = known.thing.ages();
        let Some(newest) = ages.newest else {
            return Ok(());
        };
        let day = self.frame.day(newest);
        row.put("as_of", day.to_string());
        if self.include.counted {
            row.put("written_at", newest.to_string());
        }
        let days = ages
            .keys
            .into_iter()
            .map(|(key, at)| (key, self.frame.day(at)));
        let older: Map<_, _> = days
            .filter(|(key, own)| *own != day && self.wants(key))
            .map(|(key, own)| (key, json!(own.to_string())))
            .collect();
        if !older.is_empty() {
            row.put("fields_as_of", older);
        }
        Ok(())
    }

    /// What sits under the thing, and for the one that was named the call that lists it.
    fn counts(&self, known: &Known<'_>, row: &mut Row) -> Read {
        let named = self.is_named(known);
        let Some(under) = known
            .thing
            .counts()
            .filter(|_| named || self.include.counted)
        else {
            return Ok(());
        };
        let mut block = json!({
            "count": under.live, "archived": under.archived, "subtree": under.subtree,
        });
        if named {
            block["how_to_list"] = json!(format!(
                "recall with parent: \"{}\" lists the {} that stand; the archived ones are left \
                 out of that list and counted there under archived_excluded",
                under.parent, under.live
            ));
        }
        row.put("children", block);
        Ok(())
    }

    /// **The claims of the thing**, or how many there are. Each reason that leaves one out is
    /// counted, with the call that brings it back.
    fn claims(&self, known: &Known<'_>, row: &mut Row) -> Read {
        let held = known.claims.len();
        if !self.include.facts {
            row.left.claims |= held > 0;
            if held > 0 && !names_keys(self.keys) {
                row.put(
                    "records",
                    format!(
                        "{held} records are behind these fields and are not here — ask again with \
                     facts: true to read them, each with the address that edits it"
                    ),
                );
            }
            return Ok(());
        }
        let mut listed: Vec<&Fact> = known.claims.iter().collect();
        let mut leave_out = |out: &dyn Fn(&Fact) -> bool| {
            let before = listed.len();
            listed.retain(|claim| !out(claim));
            before - listed.len()
        };
        let status = self.include.status.filter(|_| known.hops == 0);
        let scoped_out = leave_out(&|claim| !self.keeps(known, claim));
        let other_status = leave_out(&|claim| !graph::lists(status, claim));
        let marks = self.args.review_marks == Some(true);
        let reviews = leave_out(&|claim| !marks && review::is_review_mark(&claim.fields));
        let told = leave_out(&|claim| !marks && review::is_release_notes_record(&claim.fields));
        let shapes = listed.iter().filter(|_| !self.include.stood_for);
        let sources: BTreeSet<_> = shapes
            .flat_map(|claim| &claim.stands_for)
            .map(ToString::to_string)
            .collect();
        listed.retain(|claim| !sources.contains(&claim.address().to_string()));
        let stood_for = held - scoped_out - other_status - reviews - told - listed.len();

        let whole = self.args.details == Some(true) || self.args.record_keys.is_some();
        let room = super::room::room_of(self.now, &known.thing.row.id, &known.claims, &known.holds);
        let room = room.filter(|room| room.count.worth_a_block());
        let mut facts = Vec::with_capacity(listed.len());
        for claim in listed {
            let written = known.thing.times_written(claim)?;
            let mut fact = wire::listed_json(claim, self.today, Some(written), whole);
            if let Some(keys) = &self.args.record_keys {
                wire::narrow_record(&mut fact, keys, &mut row.left.account.keys);
            } else {
                row.left.account.records([claim].into_iter(), whole);
            }
            if room
                .iter()
                .flat_map(|room| &room.count.aged_out)
                .any(|aged| aged.id == claim.id)
            {
                fact["aged_out"] = true.into();
            }
            if known.thing.hides_working_on()
                && claim
                    .sets
                    .contains(jojobot_domain::memory::kinds::WORKING_ON)
            {
                fact["working_on_stale"] = true.into();
            }
            facts.push(fact);
        }
        row.put("facts", facts);
        if let Some(room) = room {
            row.put("room", room.block());
        }
        let (left_out, other) = match status {
            Some(FactStatus::Active) => ("archived_left_out", "archived"),
            _ => ("active_left_out", "active"),
        };
        if let Some(status) = status {
            row.put("facts_status", status.as_token());
        }
        for (key, count, how) in [
            (
                left_out,
                other_status,
                format!(
                    "recall again with status: \"{other}\" to read them, or with no status to read \
                 every record"
                ),
            ),
            (
                "review_marks_left_out",
                reviews,
                "recall again with review_marks: true to list them".into(),
            ),
            (
                "release_notes_record_left_out",
                told,
                "the record of the release notes this bot was \
              told; recall again with review_marks: true to list it"
                    .into(),
            ),
        ] {
            if count > 0 {
                row.put(key, json!({ "count": count, "how_to_read": how }));
            }
        }
        if stood_for > 0 {
            row.put(
                "stood_for",
                format!(
                    "{stood_for} records are a shape's sources and are not here — ask again with \
                 stood_for: true to read them"
                ),
            );
        }
        if scoped_out > 0 {
            row.put("scoped_out", format!(
                "{scoped_out} more records exist on this thing and do not answer the record filter \
                 — ask again with a broader one, or none, to read them"
            ));
        }
        let unserved = self.now.unmapped_claims_of(&known.thing.object);
        if !unserved.is_empty() {
            row.put("claims_left_out", json!({
                "count": unserved.len(),
                "claims": unserved.iter().map(|claim| json!({
                    "address": claim.address.to_string(), "reason": claim.reason(),
                })).collect::<Vec<_>>(),
                "how_to_proceed": "recall with history_record set to an address here reads that \
                                   claim where it is stored",
            }));
        }
        Ok(())
    }

    /// Whether a claim answers the filters of the call, or of the walk that led here.
    fn keeps(&self, known: &Known<'_>, claim: &Fact) -> bool {
        match self.follow.filter(|_| known.hops > 0) {
            Some(follow) => follow.keeps(claim),
            None => self.select.keeps(claim),
        }
    }

    /// The page of the thing. A bot's is its charter, which is asked for by that name.
    fn page(&self, known: &Known<'_>, row: &mut Row) -> Read {
        let (bot, has) = (known.thing.is(EntityKind::BOT), known.thing.has_prose());
        let charter = bot && self.args.charter == Some(true);
        let page = if charter || self.include.prose {
            known.thing.prose()?
        } else {
            String::new()
        };
        if bot {
            row.put("charter_elided", has && !charter);
        }
        if charter {
            let page = page.trim();
            row.put("charter", (!page.is_empty()).then_some(page));
        } else if bot && has {
            row.put(
                "charter_note",
                "the charter is not here — recall again naming this handle with \
                                     charter: true to read it",
            );
        }
        match self.include.prose {
            true => row.put("prose", page),
            false => row.left.account.prose += usize::from(has && !bot),
        }
        Ok(())
    }

    /// How the thing answers the type the call named.
    fn kind_of_answer(&self, known: &Known<'_>, row: &mut Row) -> Read {
        self.answers(&known.holds, row);
        Ok(())
    }

    pub fn answers(&self, holds: &BTreeMap<String, String>, row: &mut Row) {
        let asked = self.select.answers_type.as_ref();
        if let Some(found) = asked.and_then(|declared| declared.matched_by(holds)) {
            row.put("answers", wire::answers_json(&found));
        }
    }

    /// How late the thing is, how far off, or which keys keep it from saying.
    fn due(&self, known: &Known<'_>, row: &mut Row) -> Read {
        let Some(from) = self.late_from else {
            return Ok(());
        };
        let days = match known.thing.owes(&known.holds)? {
            attention::Owes::Due(due) => due.days_overdue(from),
            attention::Owes::Finished => None,
        };
        match days {
            Some(days) if days < 0 => row.put("due_in_days", -days),
            days => row.put("overdue_by_days", days),
        }
        if let Some(why) = known.thing.lacks(&known.holds).filter(|_| days.is_none()) {
            row.put(
                "unreadable_because",
                json!({
                    "lacks": why.lacks, "will_not_parse": why.will_not_parse,
                }),
            );
        }
        Ok(())
    }

    /// Whether the work can be started and what stops it, and on a board whether it is finished.
    fn ready(&self, known: &Known<'_>, row: &mut Row) -> Read {
        if self.passes.ready.is_some() {
            let blockers = known.thing.blockers(&known.holds)?;
            let mut verdict = json!({});
            ready::render(&mut verdict, &blockers, row.room_beside());
            row.out
                .extend(verdict.as_object().cloned().into_iter().flatten());
        }
        if self.finished {
            let kind = known.thing.row.kind.as_token();
            row.put(
                "finished",
                completion::is_met(kind, &known.holds, self.now.instance()?),
            );
        }
        Ok(())
    }

    /// **A list's own blocks**: its entries, how far along it is by its ticks and by the work
    /// it links, and the ticks themselves when the call asks for them.
    fn list(&self, known: &Known<'_>, row: &mut Row) -> Read {
        if !known.thing.is(EntityKind::LIST) {
            return Ok(());
        }
        let claims = &known.claims;
        let setting = entries::Setting::of(&known.holds);
        let links = entries::counted_links(claims, setting);
        let linked = match self.wants("entries") || self.wants("progress") {
            true => linked_in(self.now, &links)?,
            false => BTreeMap::new(),
        };
        let seen = entries::view(claims, setting);
        let period = known
            .holds
            .get("covers")
            .and_then(|covers| types::period_span(covers.trim()));
        let shown: Vec<_> = seen
            .entries
            .iter()
            .map(|entry| {
                let mut shown = json!({
                    "address": entry.fact.address().to_string(),
                    "text": entry.fact.content,
                    "state": entry.state,
                });
                if let Some(edge) = &entry.fact.edge {
                    shown["link"] = wire::edge_json(edge);
                    if let Some(work) = linked.get(&edge.object) {
                        shown["linked"] = work.as_read();
                    }
                }
                if period.is_some() {
                    if let Some(source) = &entry.fact.derived_from {
                        shown["carried_from"] = source.to_string().into();
                    }
                    let carried = self.now.built_on(&entry.fact.address());
                    let carried = carried
                        .iter()
                        .filter(|to| to.status == FactStatus::Active && entries::is_entry(to));
                    let carried: Vec<_> = carried.map(|to| to.address().to_string()).collect();
                    if !carried.is_empty() {
                        shown["carried_to"] = carried.into();
                    }
                }
                shown
            })
            .collect();
        self.block(row, "entries", shown);
        if let Some(period) = period {
            // Only a browse of a kind answers with the pointer. A read by parent works each out.
            let browsed = self.select.kind.is_some() && self.named.is_none() && self.keys.is_none();
            let plan = match self.wants("plan") {
                true if browsed => json!({
                    "how_to_read": "recall this list by subject, or name plan in keys",
                }),
                true => super::list_plan::plan_of(self.now, &known.holds["covers"], period)?,
                false => Value::Null,
            };
            self.block(row, "plan", plan);
        }
        if self.wants("entries") && seen.done_left_out + seen.dropped_left_out > 0 {
            row.put("entries_left_out", json!({
                "done": seen.done_left_out,
                "dropped": seen.dropped_left_out,
                "read_with": "recall this list again with ticks: true; every tick names its entry \
                              and the act",
            }));
        }
        if !self.wants("progress") && !links.is_empty() {
            row.left.keys.insert("progress".into());
        } else if let Some(progress) = Progress::of(&links, &linked) {
            row.put("progress", progress.as_read());
        }
        let mut ticked = Map::new();
        TickRead::of(claims, setting).write_into(&mut ticked);
        for (key, block) in ticked {
            self.block(row, &key, block);
        }
        if self.args.ticks == Some(true) {
            self.ticks(known, row);
        }
        Ok(())
    }

    /// The ticks of a list, newest first, in parts.
    fn ticks(&self, known: &Known<'_>, row: &mut Row) {
        let ticks = entries::active_ticks(&known.claims);
        let from = (self.args.ticks_offset.unwrap_or(0) as usize).min(ticks.len());
        let part: Vec<_> = ticks.iter().rev().skip(from).take(self.part()).map(|(tick, act)| json!({
            "address": tick.address().to_string(),
            "entry": format!("{}#{}", known.thing.row.id, tick.fields[entries::TICK_ENTRY].trim()),
            "act": act.as_token(),
            "at": tick.inserted_at.map_or_else(|| tick.recorded_at.to_string(), |at| at.to_string()),
            "session": tick.fields.get(entries::TICK_SESSION).cloned().unwrap_or_default(),
            "note": tick.content,
        })).collect();
        let next = from + part.len();
        row.put("ticks", part);
        row.put("ticks_total", ticks.len());
        if next < ticks.len() {
            row.put(
                "ticks_left_out",
                json!({
                    "count": ticks.len() - next,
                    "read_with": format!(
                        "recall this list again with ticks: true and ticks_offset: {next}"
                    ),
                }),
            );
        }
    }

    /// How far along each list under a named piece of work is.
    fn bundle(&self, known: &Known<'_>, row: &mut Row) -> Read {
        if self.is_named(known) && known.thing.is(EntityKind::WORK) && self.wants("progress") {
            let rows = progress_under(&known.thing)?;
            if !rows.is_empty() {
                row.put("progress", rows);
            }
        }
        Ok(())
    }

    /// The number the next member of a numbered collection takes.
    fn numbering(&self, known: &Known<'_>, row: &mut Row) -> Read {
        if let Some(next) = known.thing.next_number() {
            row.put("next_number", next);
        }
        Ok(())
    }

    /// The decision that took this one's place, and the one that stands now when that is another.
    fn replacement(&self, known: &Known<'_>, row: &mut Row) -> Read {
        let Some(by) = known.thing.replacer() else {
            return Ok(());
        };
        let said = |by: &Thing<'_>| -> Result<Value, MemoryError> {
            let mut words = by.claims()?;
            words.retain(|claim| claim.status == FactStatus::Active);
            words.sort_by_key(|claim| claim.recorded_at);
            let words: Vec<_> = words.into_iter().map(|claim| claim.content).collect();
            Ok(json!({ "handle": by.row.id.as_str(), "words": words }))
        };
        if by.row.archived.is_some()
            && let Some(standing) = by.standing_replacer()
        {
            row.put("standing_replacement", said(&standing)?);
        }
        row.put("replaced_by", said(&by)?);
        Ok(())
    }

    /// Who holds what gets them into the thing, best first.
    fn held(&self, known: &Known<'_>, row: &mut Row) -> Read {
        if ships_held(self.args.held, self.include.facts, names_keys(self.keys)) {
            let widen = match self.args.follow {
                Some(_) => entitlement::Widen::Never,
                None => entitlement::Widen::WhenEmpty,
            };
            let pointing = known.thing.pointing(&mut row.left.damaged);
            let id = &known.thing.row.id;
            let held = entitlement::ranked(&pointing, id, self.day, self.links, widen);
            row.put("held", held_json(&held, self.day));
        }
        Ok(())
    }

    /// The claim behind each value, and who backs it. A claim's note is said once.
    fn backing(&self, known: &Known<'_>, row: &mut Row) -> Read {
        if self.args.backing != Some(true) {
            row.left.values |= !known.holds.is_empty();
            return Ok(());
        }
        let ages = known.thing.ages();
        let (mut backing, mut notes) = (Map::new(), Map::new());
        let backed = known.thing.backing()?;
        for (key, from) in backed.into_iter().filter(|(key, _)| self.wants(key)) {
            let mut entry = json!({
                "claim": from.fact.as_str(),
                "provenance": from.provenance.as_token(),
                "standing": from.standing.as_token(),
            });
            if let Some(stamp) = &from.recorded_by {
                entry["recorded_by"] = wire::recorded_by_json(stamp);
            }
            if let Some(at) = ages.keys.get(&key) {
                entry["written_at"] = at.to_string().into();
            }
            if let Some(note) = from.note {
                notes.insert(from.fact.as_str().into(), note.into());
            }
            backing.insert(key, entry);
        }
        row.put("fields_backing", backing);
        if !notes.is_empty() {
            row.put("fields_backing_notes", notes);
        }
        Ok(())
    }

    /// **The things this one leads to**, each with its own, as many as fit. A link the walk did
    /// not follow is told: it ran out of hops, a filter left the thing out, or it is in the
    /// answer already.
    fn connected(&self, known: &Known<'_>, row: &mut Row) -> Read {
        let Some(follow) = self.follow else {
            row.put("connected", Vec::<Value>::new());
            return Ok(());
        };
        let claims: Vec<_> = known
            .claims
            .iter()
            .filter(|claim| self.keeps(known, claim))
            .collect();
        let hops = known
            .thing
            .neighbours(&claims, follow, &mut row.left.damaged);
        let (mut unwalked, mut omitted) = (known.hops == follow.depth && !hops.is_empty(), 0);
        let (mut reached, mut room) = (Vec::new(), text::CONNECTED_CONTEXT.room());
        for (via, thing) in hops.into_iter().filter(|_| known.hops < follow.depth) {
            match thing.kept_by(follow)? {
                Reached::Kept if known.met.borrow_mut().insert(thing.object.clone()) => {}
                Reached::Unlicensed(because) => {
                    let of_kind = row.left.unlicensed.entry(thing.row.kind).or_default();
                    of_kind.0.insert(thing.object);
                    of_kind.1 = because.to_string();
                    unwalked = true;
                    continue;
                }
                _ => {
                    unwalked = true;
                    continue;
                }
            }
            if omitted > 0 {
                omitted += 1;
                continue;
            }
            let mut one = self.show_at(thing, known.hops + 1, known.met)?;
            one.put("via", via_json(&via));
            let one_out = Value::Object(one.out);
            let size = one_out.to_string().chars().count();
            if size > room && !reached.is_empty() {
                omitted += 1;
                continue;
            }
            room = room.saturating_sub(size);
            reached.push(one_out);
            row.left = std::mem::take(&mut row.left).and(&one.left);
        }
        row.put("connected", reached);
        if omitted > 0 {
            row.put("connected_left_out", format!(
                "{omitted} more objects are connected here and are not in this answer, in the order \
                 the walk reached them rather than any ranking — recall this handle again, or \
                 narrow the walk with keeping, to reach the rest"
            ));
        }
        if unwalked {
            row.put(
                "unwalked",
                "this object draws edges the walk did not follow — recall it by \
                                 handle, or ask again with a deeper follow",
            );
        }
        Ok(())
    }

    fn envelope(&self, _: &Known<'_>, row: &mut Row) -> Read {
        self.narrowed(row);
        Ok(())
    }

    /// **A read that names its keys gets those and no more of the envelope**; one a view
    /// narrowed says on the thing what the view did not show.
    pub fn narrowed(&self, row: &mut Row) {
        if names_keys(self.keys) {
            let alone = row.out["connected"].as_array().is_some_and(Vec::is_empty);
            let wanted = |key: &str| {
                !(IDENTITY.contains(&key) || key == "connected" && alone) || self.wants(key)
            };
            row.out.retain(|key, _| wanted(key));
        } else if self.keys.is_some() && !row.left.keys.is_empty() {
            let left_out: Vec<_> = row.left.keys.iter().map(String::as_str).collect();
            row.put(
                "fields_left_out",
                fields_left_out_text(&left_out, self.keys),
            );
        }
    }

    /// **The claims that were worked out from the one the call named**, wherever they are filed.
    pub fn built_on(&self, left: &mut Left) -> Result<Option<Value>, MemoryError> {
        let Some(source) = self.source else {
            return Ok(None);
        };
        let whole = self.args.details == Some(true);
        let claims = Reads::built_on_from(self.now, source)?;
        left.account.records(claims.iter(), whole);
        Ok(Some(json!({
            "source": source.to_string(),
            "count": claims.len(),
            "claims": claims.iter()
                .map(|claim| wire::listed_json(claim, self.today, None, whole))
                .collect::<Vec<_>>(),
        })))
    }
}

/// How the walk got to a thing: an edge by its shape, a relation by its key, and a weaker link
/// under its own name, so nobody reads it as an edge somebody drew.
fn via_json(via: &graph::Via) -> Value {
    let mut link = match &via.link {
        graph::Link::Edge(shape) => wire::edge_shape_json(*shape),
        graph::Link::Relation(name) => json!({ "relation": name }),
        weaker => json!({ weaker.token(): true }),
    };
    link["direction"] = via.direction.as_token().into();
    if via.retracted {
        link["retracted"] = "the claim drawing this link is archived now — taken back outright, or \
                             replaced by one that changed what it said; the record's own note says \
                             which. The link is here so it can be told from one nobody ever drew. A \
                             replacement, if there is one, is an ordinary fact naming this one as \
                             derived_from.".into();
    }
    link
}
