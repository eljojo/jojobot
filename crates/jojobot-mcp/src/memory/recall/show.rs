//! **What one thing says of itself**, block by block, all of it read from one moment.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use jojobot_domain::log::ObjectId;
use jojobot_domain::log::claims::{MERGE_LOOP, Moment, Reached, Thing, Unlicensed};
use jojobot_domain::memory::{FactStatus, completion, entries, kinds, review, types};
use serde_json::{Map, Value, json};

use super::list_linked::{Progress, linked_in, progress_under};
use super::list_ticks::TickRead;
use super::one::{Parts, RECORDS, put_related};
use super::trail::Trail;
use super::*;
use crate::answer::any;
use crate::held::Shelf;

/// The least room a thing in parts leaves for the rest of the answer.
const BESIDE_ONE: usize = 4_000;

/// One block of a thing.
type Block<'s> = fn(&Show<'s>, &Known<'_>, &mut Row);

/// **What the call wants of every thing it shows.**
pub(super) struct Show<'a> {
    pub now: &'a Moment,
    pub args: &'a RecallArgs,
    pub query: &'a graph::GraphQuery,
    pub keys: Option<KeyNarrowing<'a>>,
    /// What the asker holds already, which is handed to it as a handle.
    pub shelf: Option<&'a Arc<Shelf>>,
    /// The thing the call named, which says more of itself than one it only met.
    pub named: Option<&'a ObjectId>,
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
}

impl Left {
    /// This, and what another thing of the page left out.
    pub fn and(mut self, more: &Left) -> Left {
        self.keys.extend(more.keys.iter().cloned());
        self.claims |= more.claims;
        self.values |= more.values;
        self.account.add(&more.account);
        self.hidden.extend(more.hidden.iter().cloned());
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
    /// The writes the call asked for, which come in parts.
    pub trail: Option<Trail>,
}

impl Row {
    pub fn of(row: &Entity) -> Self {
        let Value::Object(out) = entity_json(row) else {
            unreachable!("a thing is an object")
        };
        Row {
            out,
            ..Row::default()
        }
    }

    /// What an answer has left beside this thing, its records apart: they come in parts.
    pub fn room_beside(&self) -> usize {
        let kept = self
            .out
            .iter()
            .filter(|(key, value)| !value.is_null() && !RECORDS.contains(&key.as_str()));
        let sizes = kept.map(|(key, value)| key.len() + crate::answer::served_len(value) + 4);
        text::ANSWER_CEILING.saturating_sub(BESIDE_ONE + sizes.sum::<usize>())
    }

    /// Writes a key. An answer drops one that holds null.
    pub fn put(&mut self, key: &str, value: impl Into<Value>) {
        self.out.insert(key.into(), value.into());
    }
}

impl<'s> Show<'s> {
    /// **What the question comes to**: the things it keeps, or the runs and the weeks its asker
    /// may read.
    pub fn answered(&self, asker: Option<&EntityId>) -> Result<Parts, MemoryError> {
        let (now, select) = (self.now, &self.query.select);
        self.query.sound(now)?;
        let named = select.subject.as_ref();
        let kind = named.and_then(EntityId::kind).or(select.kind);
        if kind.is_some_and(EntityKind::is_projected) {
            return self.runs(asker);
        }
        if let Some(graph::Trace::Record(address)) = &self.query.history {
            now.wordings_at(address)?; // an address that names no claim is refused, not empty
        }
        let mut parts = self.kept(match named {
            Some(name) => now.just(&now.thing(name)?),
            None => now.pick(select)?,
        })?;
        // `related` belongs to the read of one thing by its handle: a walk and a view ask
        // something else.
        let reads_now = self.named.is_some()
            && self.query.history.is_none()
            && self.query.follow.is_none()
            && self.args.view.is_none();
        if reads_now && !parts.shown.is_empty() {
            put_related(now, &mut parts);
        }
        Ok(parts)
    }

    /// Whether the view is the board, on which a thing says if it is finished.
    pub fn is_the_board(&self) -> bool {
        let view = self.query.view.as_ref();
        view.is_some_and(|view| view.as_str() == "view:board")
    }

    /// What a thing a walk reached says of itself.
    const REACHED: [Block<'s>; 6] = [
        Self::fields,
        Self::ages,
        Self::counts,
        Self::claims,
        Self::page,
        Self::connected,
    ];

    /// What a thing the call asked for says of itself.
    const ASKED: [Block<'s>; 15] = [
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
    ];

    /// **One thing, whole.** One folded into another holds nothing of its own, and says where
    /// it went.
    pub fn show(&self, thing: Thing<'_>) -> Row {
        let met = RefCell::new(BTreeSet::from([thing.object.clone()]));
        self.show_at(thing, 0, &met)
    }

    /// A thing `hops` away from the one asked for. `met` is every thing already in the answer
    /// of that one, so a circle ends.
    fn show_at(&self, thing: Thing<'_>, hops: usize, met: &RefCell<BTreeSet<ObjectId>>) -> Row {
        let mut row = Row::of(&thing.row);
        row.trail = self.trail(&thing, &mut row);
        if let Some(survivor) = &thing.row.merged_into {
            row.put("status", "merged");
            // The reader goes on from this row to the survivor, so it says the damage. A
            // moved claim's history is read here too, and it follows the claim.
            let damage = match &self.query.history {
                Some(graph::Trace::Record(address)) => self.now.merge_loop_at(address),
                _ => self.now.merge_loop_of(&thing.row.id),
            };
            if let Some(damage) = damage {
                row.put(jojobot_domain::log::claims::MERGE_LOOP, damage);
            }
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
                    holds: thing.survivor_fields(),
                    claims: thing.survivor_claims(),
                    thing,
                    hops,
                    met,
                };
                self.list(&known, &mut row);
            }
            // Every object of a read that ships the block carries it, and nothing points
            // at a thing that was folded away.
            if hops == 0
                && ships_held(
                    self.args.held,
                    self.query.include.facts,
                    names_keys(self.keys),
                )
            {
                row.put("held", held_json(&[], self.day));
            }
            return row;
        }
        let known = Known {
            holds: thing.fields(),
            claims: thing.claims(),
            thing,
            hops,
            met,
        };
        let blocks: &[Block<'s>] = match hops {
            0 => &Self::ASKED,
            _ => &Self::REACHED,
        };
        for block in blocks {
            block(self, &known, &mut row);
        }
        self.narrowed(&mut row);
        row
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

    fn fields(&self, known: &Known<'_>, row: &mut Row) {
        self.holds(&known.holds, row);
        if known.thing.hides_working_on() {
            row.left.hidden.insert(known.thing.row.id.clone());
        }
    }

    /// What a thing holds, one value for each key.
    pub fn holds(&self, holds: &BTreeMap<String, String>, row: &mut Row) {
        let mut kept = Map::new();
        for (key, value) in holds {
            if self.wants(key) || key == MERGE_LOOP {
                kept.insert(key.clone(), value.as_str().into());
            } else if !review::is_bookkeeping_key(key) {
                row.left.keys.insert(key.clone());
            }
        }
        row.put("fields", kept);
        let snooze = attention::snooze_standing(holds);
        let snooze = snooze.map(|to| json!({ "until": to.until, "in_force": to.in_force }));
        row.put("snooze", snooze);
    }

    /// The day the memory last learned anything of the thing, and of each key that is older.
    fn ages(&self, known: &Known<'_>, row: &mut Row) {
        let ages = known.thing.ages();
        let Some(newest) = ages.newest else {
            return;
        };
        let day = self.frame.day(newest);
        row.put("as_of", day.to_string());
        let written = self.query.include.counted.then(|| newest.to_string());
        row.put("written_at", written);
        let own = ages
            .keys
            .into_iter()
            .map(|(key, at)| (key, self.frame.day(at)));
        let older = own.filter(|(key, own)| *own != day && self.wants(key));
        let older = older.map(|(key, own)| (key, own.to_string().into()));
        row.put("fields_as_of", any(older.collect::<Map<_, _>>()));
    }

    /// What sits under the thing, and for the one that was named the call that lists it.
    fn counts(&self, known: &Known<'_>, row: &mut Row) {
        let named = self.is_named(known);
        let under = known
            .thing
            .counts()
            .filter(|_| named || self.query.include.counted);
        let children = under.map(|under| json!({
            "count": under.live,
            "archived": under.archived,
            "subtree": under.subtree,
            "how_to_list": named.then(|| format!(
                "recall with parent: \"{}\" lists the {} that stand; the archived ones are left \
                 out of that list and counted there under archived_excluded",
                under.parent, under.live
            )),
        }));
        row.put("children", children);
    }

    /// **The claims of the thing**, or how many there are. Each reason that leaves one out is
    /// counted, with the call that brings it back.
    fn claims(&self, known: &Known<'_>, row: &mut Row) {
        let held = known.claims.len();
        if !self.query.include.facts {
            row.left.claims |= held > 0;
            let said = (held > 0 && !names_keys(self.keys)).then(|| format!(
                "{held} records are behind these fields and are not here — ask again with facts: \
                 true to read them, each with the address that edits it"
            ));
            row.put("records", said);
            return;
        }
        let mut listed: Vec<&Fact> = known.claims.iter().collect();
        let status = self.query.include.status.filter(|_| known.hops == 0);
        let marks = self.args.review_marks == Some(true);
        let (left_out, other) = match status {
            Some(FactStatus::Active) => ("archived_left_out", "archived"),
            _ => ("active_left_out", "active"),
        };
        type Says<'a> = &'a dyn Fn(usize) -> Value;
        let mut leave_out = |key: &str, out: &dyn Fn(&Fact) -> bool, says: Says<'_>| {
            let before = listed.len();
            listed.retain(|claim| !out(claim));
            let count = before - listed.len();
            row.put(key, (count > 0).then(|| says(count)));
        };
        let read_by = |how: &str| {
            let how = how.to_string();
            move |count| json!({ "count": count, "how_to_read": how })
        };
        leave_out("scoped_out", &|claim| !self.keeps(known, claim), &|count| {
            let left_out = format!(
                "{count} more records exist on this thing and do not answer the record filter \
                     — ask again with a broader one, or none, to read them"
            );
            left_out.into()
        });
        leave_out(
            left_out,
            &|claim| !graph::lists(status, claim),
            &read_by(&format!(
                "recall again with status: \"{other}\" to read them, or with no status to read \
                 every record"
            )),
        );
        leave_out(
            "review_marks_left_out",
            &|claim| !marks && review::is_review_mark(&claim.fields),
            &read_by("recall again with review_marks: true to list them"),
        );
        leave_out(
            "release_notes_record_left_out",
            &|claim| !marks && review::is_release_notes_record(&claim.fields),
            &read_by(
                "the record of the release notes this bot was told; recall again with \
                 review_marks: true to list it",
            ),
        );
        // The sources of a shape that is listed. One that a filter left out speaks for nothing.
        let shape = |claim: &&Fact| self.keeps(known, claim) && graph::lists(status, claim);
        let shapes = known
            .claims
            .iter()
            .filter(|_| !self.query.include.stood_for);
        let sources = shapes.filter(shape).flat_map(|claim| &claim.stands_for);
        let sources: BTreeSet<_> = sources.map(ToString::to_string).collect();
        leave_out(
            "stood_for",
            &|claim| sources.contains(&claim.address().to_string()),
            &|count| {
                let left_out = format!(
                    "{count} records are a shape's sources and are not here — ask again with \
                     stood_for: true to read them"
                );
                left_out.into()
            },
        );

        let whole = self.args.details == Some(true) || self.args.record_keys.is_some();
        let room = self.now.view().thought_room(&known.thing.object);
        let quiet = room.iter().flat_map(|room| &room.quiet);
        let quiet = quiet.filter_map(|record| Some(self.now.fact(record)?.id));
        let quiet: BTreeSet<_> = quiet.collect();
        let stale = known.thing.hides_working_on();
        let mut facts = Vec::with_capacity(listed.len());
        for claim in listed {
            let written = known.thing.times_written(claim);
            let mut fact = wire::listed_json(claim, self.today, Some(written), whole);
            if let Some(keys) = &self.args.record_keys {
                wire::narrow_record(&mut fact, keys, &mut row.left.account.keys);
            } else {
                row.left.account.records([claim].into_iter(), whole);
            }
            let says_what_it_did = stale && claim.sets.contains(kinds::WORKING_ON);
            fact["aged_out"] = quiet.contains(&claim.id).then_some(true).into();
            fact["working_on_stale"] = says_what_it_did.then_some(true).into();
            facts.push(fact);
        }
        row.put("facts", facts);
        let block = room.and_then(|room| super::room::block(self.now, &known.thing.object, &room));
        row.put("room", block);
        row.put("facts_status", status.map(|status| status.as_token()));
        let unserved = self.now.unmapped_claims_of(&known.thing.object);
        let claims = unserved
            .iter()
            .map(|claim| json!({ "address": claim.address.to_string(), "reason": claim.reason() }));
        row.put("claims_left_out", (!unserved.is_empty()).then(|| json!({
            "count": unserved.len(),
            "claims": claims.collect::<Vec<_>>(),
            "how_to_proceed": "recall with history_record set to an address here reads that claim \
                               where it is stored",
        })));
    }

    /// Whether a claim answers the filters of the call, or of the walk that led here.
    fn keeps(&self, known: &Known<'_>, claim: &Fact) -> bool {
        match self.query.follow.as_ref().filter(|_| known.hops > 0) {
            Some(follow) => follow.keeps(claim),
            None => self.query.select.keeps(claim),
        }
    }

    /// The page of the thing. A bot's is its charter, which is asked for by that name.
    fn page(&self, known: &Known<'_>, row: &mut Row) {
        let (bot, has) = (known.thing.is(EntityKind::BOT), known.thing.has_prose());
        let charter = bot && self.query.include.charter;
        let page = match charter || self.query.include.prose {
            true => known.thing.prose(),
            false => String::new(),
        };
        let written = Some(page.trim()).filter(|page| charter && !page.is_empty());
        row.put("charter", written);
        row.put("charter_elided", bot.then_some(has && !charter));
        row.put("charter_note", (bot && has && !charter).then_some(
            "the charter is not here — recall again naming this handle with charter: true to read \
             it",
        ));
        match self.query.include.prose {
            true => row.put("prose", page),
            false => row.left.account.prose += usize::from(has && !bot),
        }
    }

    /// How the thing answers the type the call named.
    fn kind_of_answer(&self, known: &Known<'_>, row: &mut Row) {
        self.answers(&known.holds, row);
    }

    pub fn answers(&self, holds: &BTreeMap<String, String>, row: &mut Row) {
        let asked = self.query.select.answers_type.as_ref();
        let found = asked.and_then(|declared| declared.matched_by(holds));
        row.put("answers", found.as_ref().map(wire::answers_json));
    }

    /// How late the thing is, how far off, or which keys keep it from saying.
    fn due(&self, known: &Known<'_>, row: &mut Row) {
        let Some(from) = self.query.late_from.or(self.query.passes.owed_on) else {
            return;
        };
        let days = match known.thing.owes(&known.holds) {
            attention::Owes::Due(due) => due.days_overdue(from),
            attention::Owes::Finished => None,
        };
        match days {
            Some(days) if days < 0 => row.put("due_in_days", -days),
            days => row.put("overdue_by_days", days),
        }
        let why = known.thing.lacks(&known.holds).filter(|_| days.is_none());
        let why =
            why.map(|why| json!({ "lacks": why.lacks, "will_not_parse": why.will_not_parse }));
        row.put("unreadable_because", why);
    }

    /// Whether the work can be started and what stops it, and on a board whether it is finished.
    fn ready(&self, known: &Known<'_>, row: &mut Row) {
        if self.query.passes.ready.is_some() {
            let blockers = known.thing.blockers(&known.holds);
            let mut verdict = json!({});
            ready::render(&mut verdict, &blockers, row.room_beside());
            row.out
                .extend(verdict.as_object().cloned().into_iter().flatten());
        }
        if self.is_the_board() {
            let (kind, instance) = (known.thing.row.kind.as_token(), self.now.instance());
            row.put("finished", completion::is_met(kind, &known.holds, instance));
        }
    }

    /// **A list's own blocks**: its entries, how far along it is by its ticks and by the work
    /// it links, and the ticks themselves when the call asks for them.
    fn list(&self, known: &Known<'_>, row: &mut Row) {
        if !known.thing.is(EntityKind::LIST) {
            return;
        }
        let claims = &known.claims;
        let setting = entries::Setting::of(&known.holds);
        let links = entries::counted_links(claims, setting);
        let linked = match self.wants("entries") || self.wants("progress") {
            true => linked_in(self.now, &links),
            false => BTreeMap::new(),
        };
        let seen = entries::view(claims, setting);
        let covers = known.holds.get("covers");
        let period = covers.and_then(|covers| types::period_span(covers.trim()));
        let carried_to = |entry: &Fact| {
            let to = self.now.built_on(&entry.address());
            let to = to
                .iter()
                .filter(|to| to.status == FactStatus::Active && entries::is_entry(to));
            let to: Vec<_> = to.map(|to| to.address().to_string()).collect();
            (!to.is_empty()).then_some(to)
        };
        let carried = period.is_some();
        let shown = seen.entries.iter().map(|seen| {
            let (entry, edge) = (&seen.fact, seen.fact.edge.as_ref());
            json!({
                "address": entry.address().to_string(),
                "text": entry.content,
                "state": seen.state,
                "link": edge.map(wire::edge_json),
                "linked": edge.and_then(|edge| Some(linked.get(&edge.object)?.as_read())),
                "carried_from": entry.derived_from.as_ref().filter(|_| carried).map(ToString::to_string),
                "carried_to": carried.then(|| carried_to(entry)).flatten(),
            })
        });
        self.block(row, "entries", shown.collect::<Value>());
        if let Some(period) = period {
            // Only a browse of a kind answers with the pointer. A read by parent works each out.
            let browsed =
                self.query.select.kind.is_some() && self.named.is_none() && self.keys.is_none();
            let plan = match self.wants("plan") {
                true if browsed => json!({
                    "how_to_read": "recall this list by subject, or name plan in keys",
                }),
                true => super::list_plan::plan_of(self.now, &known.holds["covers"], period),
                false => Value::Null,
            };
            self.block(row, "plan", plan);
        }
        let left_out = self.wants("entries") && seen.done_left_out + seen.dropped_left_out > 0;
        row.put("entries_left_out", left_out.then(|| json!({
            "done": seen.done_left_out,
            "dropped": seen.dropped_left_out,
            "read_with": "recall this list again with ticks: true; every tick names its entry and \
                          the act",
        })));
        if self.wants("progress") {
            let progress = Progress::of(&links, &linked);
            row.put("progress", progress.map(|progress| progress.as_read()));
        } else if !links.is_empty() {
            row.left.keys.insert("progress".into());
        }
        let mut ticked = Map::new();
        TickRead::of(claims, setting).write_into(&mut ticked);
        for (key, block) in ticked {
            self.block(row, &key, block);
        }
        if self.args.ticks == Some(true) {
            self.ticks(known, row);
        }
    }

    /// The ticks of a list, newest first, in parts.
    fn ticks(&self, known: &Known<'_>, row: &mut Row) {
        let ticks = entries::active_ticks(&known.claims);
        let from = (self.args.ticks_offset.unwrap_or(0) as usize).min(ticks.len());
        let part: Vec<_> = ticks.iter().rev().skip(from).take(self.part()).map(|(tick, act)| json!({
            "address": tick.address().to_string(),
            "entry": format!("{}#{}", tick.home, tick.fields[entries::TICK_ENTRY].trim()),
            "act": act.as_token(),
            "at": tick.inserted_at.map_or_else(|| tick.recorded_at.to_string(), |at| at.to_string()),
            "session": tick.fields.get(entries::TICK_SESSION).cloned().unwrap_or_default(),
            "note": tick.content,
        })).collect();
        let next = from + part.len();
        row.put("ticks", part);
        row.put("ticks_total", ticks.len());
        row.put("ticks_left_out", (next < ticks.len()).then(|| json!({
            "count": ticks.len() - next,
            "read_with": format!("recall this list again with ticks: true and ticks_offset: {next}"),
        })));
    }

    /// How far along each list under a named piece of work is.
    fn bundle(&self, known: &Known<'_>, row: &mut Row) {
        if self.is_named(known) && known.thing.is(EntityKind::WORK) && self.wants("progress") {
            let rows = progress_under(&known.thing);
            row.put("progress", (!rows.is_empty()).then_some(rows));
        }
    }

    /// The number the next member of a numbered collection takes.
    fn numbering(&self, known: &Known<'_>, row: &mut Row) {
        row.put("next_number", known.thing.next_number());
    }

    /// The decision that took this one's place, and the one that stands now when that is another.
    fn replacement(&self, known: &Known<'_>, row: &mut Row) {
        let Some(by) = known.thing.replacer() else {
            return;
        };
        let said = |by: &Thing<'_>| {
            let mut words = by.claims();
            words.retain(|claim| claim.status == FactStatus::Active);
            words.sort_by_key(|claim| claim.recorded_at);
            let words: Vec<_> = words.into_iter().map(|claim| claim.content).collect();
            json!({ "handle": by.row.id, "words": words })
        };
        if by.row.archived.is_some()
            && let Some(standing) = by.standing_replacer()
        {
            row.put("standing_replacement", said(&standing));
        }
        row.put("replaced_by", said(&by));
    }

    /// Who holds what gets them into the thing, best first.
    fn held(&self, known: &Known<'_>, row: &mut Row) {
        if ships_held(
            self.args.held,
            self.query.include.facts,
            names_keys(self.keys),
        ) {
            let widen = match self.query.follow {
                Some(_) => entitlement::Widen::Never,
                None => entitlement::Widen::WhenEmpty,
            };
            let pointing = known.thing.pointing();
            let id = &known.thing.row.id;
            let held = entitlement::ranked(&pointing, id, self.day, self.links, widen);
            row.put("held", held_json(&held, self.day));
        }
    }

    /// The claim behind each value, and who backs it. A claim's note is said once.
    fn backing(&self, known: &Known<'_>, row: &mut Row) {
        if self.args.backing != Some(true) {
            row.left.values |= !known.holds.is_empty();
            return;
        }
        let ages = known.thing.ages();
        let (mut backing, mut notes) = (Map::new(), Map::new());
        let backed = known.thing.backing();
        for (key, from) in backed.into_iter().filter(|(key, _)| self.wants(key)) {
            let entry = json!({
                "claim": from.fact.as_str(),
                "provenance": from.provenance.as_token(),
                "standing": from.standing.as_token(),
                "recorded_by": from.recorded_by.as_ref().map(wire::recorded_by_json),
                "written_at": ages.keys.get(&key).map(ToString::to_string),
            });
            if let Some(note) = from.note {
                notes.insert(from.fact.as_str().into(), note.into());
            }
            backing.insert(key, entry);
        }
        row.put("fields_backing", backing);
        row.put("fields_backing_notes", any(notes));
    }

    /// **The things this one leads to**, each with its own, as many as fit. A link the walk did
    /// not follow is told: it ran out of hops, a filter left the thing out, or it is in the
    /// answer already.
    fn connected(&self, known: &Known<'_>, row: &mut Row) {
        let Some(follow) = &self.query.follow else {
            row.put("connected", Vec::<Value>::new());
            return;
        };
        let claims = known.claims.iter().filter(|claim| self.keeps(known, claim));
        let claims: Vec<_> = claims.collect();
        let hops = known.thing.neighbours(&claims, follow);
        let (mut unwalked, mut omitted) = (known.hops == follow.depth && !hops.is_empty(), 0);
        let (mut reached, mut room) = (Vec::new(), text::CONNECTED_CONTEXT.room());
        for (via, thing) in hops.into_iter().filter(|_| known.hops < follow.depth) {
            let reaches = thing.kept_by(follow);
            if let Reached::Unlicensed(because) = &reaches {
                let of_kind = row.left.unlicensed.entry(thing.row.kind).or_default();
                of_kind.0.insert(thing.object.clone());
                of_kind.1 = because.to_string();
            }
            if !matches!(reaches, Reached::Kept if known.met.borrow_mut().insert(thing.object.clone()))
            {
                unwalked = true;
                continue;
            }
            if omitted > 0 {
                omitted += 1;
                continue;
            }
            let mut one = self.show_at(thing, known.hops + 1, known.met);
            self.beside(&mut one);
            one.put("via", via_json(&via));
            let one_out = Value::Object(one.out);
            let size = crate::answer::served_len(&one_out);
            if size > room && !reached.is_empty() {
                omitted += 1;
                continue;
            }
            room = room.saturating_sub(size);
            reached.push(one_out);
            row.left = std::mem::take(&mut row.left).and(&one.left);
        }
        row.put("connected", reached);
        row.put("connected_left_out", (omitted > 0).then(|| format!(
            "{omitted} more objects are connected here and are not in this answer, in the order the \
             walk reached them rather than any ranking — recall this handle again, or narrow the \
             walk with keeping, to reach the rest"
        )));
        row.put("unwalked", unwalked.then_some(
            "this object draws edges the walk did not follow — recall it by handle, or ask again \
             with a deeper follow",
        ));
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
    pub fn built_on(&self, left: &mut Left) -> Option<Value> {
        let source = self.query.built_on.as_ref()?;
        let whole = self.args.details == Some(true);
        let claims = self.now.claims_built_on(source);
        left.account.records(claims.iter(), whole);
        Some(json!({
            "source": source.to_string(),
            "count": claims.len(),
            "claims": claims.iter()
                .map(|claim| wire::listed_json(claim, self.today, None, whole))
                .collect::<Vec<_>>(),
        }))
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
    link["retracted"] = json!(via.retracted.then_some(
        "the claim drawing this link is archived now — taken back outright, or replaced by one \
         that changed what it said; the record's own note says which. The link is here so it can be \
         told from one nobody ever drew. A replacement, if there is one, is an ordinary fact naming \
         this one as derived_from."
    ));
    link
}
