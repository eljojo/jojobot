//! `capture` with `entries` or `ticks` — many entries or many ticks on one list
//! in one call.
//!
//! Every item uses the single capture's guarded preparation (rule 498), then
//! the writer commits the captures as one batch. A refused item leaves none.
//! Only a companion due clear keeps a group part for the paired-write path.

use super::capture::{BATCH_CAP, CaptureArgs, EntryItem, Mode, TickArg};
use super::*;
use jojobot_domain::memory::entries;

/// **Every note the items of a batch earned**, gathered into one block for the
/// receipt (rule 498: one place builds a receipt's notes). A teaching line is kept
/// once, the possible-subject notes of the items are kept apart, and the unlocks
/// steps are merged by what they ask for, with the newest count of what the thing
/// holds. Every other key of an item's answer that is not the item's own
/// ([`ITEM_OWN`]) is kept too, by one rule.
#[derive(Default)]
struct Notes {
    teaching: Vec<String>,
    possible_subject: Vec<String>,
    unlocks: Option<serde_json::Value>,
    /// Every other note an item's answer carried, merged by key.
    others: serde_json::Map<String, serde_json::Value>,
}

/// **What an item's answer holds that is the item's own and not a note**: the
/// record it wrote, which a batch lists by address, the parts of a receipt
/// the batch builds itself, and the two lists that say which keys of the item
/// reached its thing. Every other key of an item's answer is a note, and
/// the batch carries it (rule 598).
const ITEM_OWN: &[&str] = &[
    "address",
    "changed",
    "content",
    "content_bytes",
    "content_elided",
    "content_head",
    "derived_from",
    "details",
    "details_bytes",
    "details_elided",
    "details_head",
    "edge",
    "fields",
    "fields_count",
    "fields_elided",
    "happened_at",
    "happened_through",
    "how_to_read",
    "inserted_at",
    "postcondition",
    "provenance",
    "reached_the_thing",
    "receipt",
    "recorded_at",
    "recorded_by",
    "refs",
    "revised",
    "revision_count",
    "sets",
    "sets_count",
    "sets_elided",
    "stale",
    "stale_after",
    "stale_note",
    "standing",
    "stands_for",
    "status",
    "stayed_on_the_record",
    "subject",
    "ticked",
];

/// **Fold one note into the one the batch holds under its key.** Arrays keep
/// each item once, objects fold key by key, and two different texts are kept
/// apart; anything else keeps the first.
fn fold_note(held: &mut serde_json::Value, found: &serde_json::Value) {
    match (held, found) {
        (serde_json::Value::Array(kept), serde_json::Value::Array(more)) => {
            for item in more {
                if !kept.contains(item) {
                    kept.push(item.clone());
                }
            }
        }
        (serde_json::Value::Object(kept), serde_json::Value::Object(more)) => {
            for (key, value) in more {
                match kept.get_mut(key) {
                    Some(there) => fold_note(there, value),
                    None => {
                        kept.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (serde_json::Value::String(kept), serde_json::Value::String(more)) if kept != more => {
            kept.push_str("\n\n");
            kept.push_str(more);
        }
        _ => {}
    }
}

impl Notes {
    /// Take the notes one item's answer carried.
    fn collect(&mut self, answer: &serde_json::Value) {
        for line in answer["teaching"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|line| line.as_str())
        {
            if !self.teaching.iter().any(|kept| kept == line) {
                self.teaching.push(line.to_string());
            }
        }
        if let Some(note) = answer["possible_subject_note"].as_str()
            && !self.possible_subject.iter().any(|kept| kept == note)
        {
            self.possible_subject.push(note.to_string());
        }
        if let Some(found) = answer.get("unlocks") {
            match &mut self.unlocks {
                None => self.unlocks = Some(found.clone()),
                Some(held) => {
                    if let Some(steps) = found["steps"].as_array() {
                        let kept = held["steps"].as_array_mut();
                        if let Some(kept) = kept {
                            for step in steps {
                                if !kept.contains(step) {
                                    kept.push(step.clone());
                                }
                            }
                        }
                    }
                    if let Some(holds) = found.get("holds") {
                        held["holds"] = holds.clone();
                    }
                }
            }
        }
        for (key, found) in answer.as_object().into_iter().flatten() {
            if ITEM_OWN.contains(&key.as_str())
                || ["teaching", "possible_subject_note", "unlocks"].contains(&key.as_str())
            {
                continue;
            }
            match self.others.get_mut(key) {
                Some(held) => fold_note(held, found),
                None => {
                    self.others.insert(key.clone(), found.clone());
                }
            }
        }
    }

    /// Put the gathered notes on the batch's receipt.
    fn deliver(self, body: &mut serde_json::Value) {
        if !self.teaching.is_empty() {
            body["teaching"] = self.teaching.into();
        }
        if !self.possible_subject.is_empty() {
            body["possible_subject_note"] = self.possible_subject.join("\n\n").into();
        }
        if let Some(unlocks) = self.unlocks {
            body["unlocks"] = unlocks;
        }
        for (key, note) in self.others {
            if body.get(&key).is_none() {
                body[key] = note;
            }
        }
    }
}

/// **The local id of the entry a tick names**, when it names one on this list.
fn entry_of(list: &EntityId, tick: &TickArg) -> Option<String> {
    FactAddress::parse(tick.entry.trim())
        .ok()
        .filter(|address| &address.home == list)
        .map(|address| address.local.0)
}

/// **An answer that says the items in it landed**: `wrote` true and each item with
/// its words and address.
fn marked_landed(mut answered: CallToolResult, landed: Vec<serde_json::Value>) -> CallToolResult {
    let mut body = read_body(&answered);
    body["wrote"] = true.into();
    body["landed"] = landed.into();
    answered.content = vec![ContentBlock::text(body.to_string())];
    answered
}

/// **The answer for a batch whose items all landed and whose last step did not**:
/// the step's own answer, with the items that landed named.
fn landed_and_unfinished(
    unfinished: CallToolResult,
    written: &[(usize, String)],
    labels: &[String],
) -> CallToolResult {
    let landed = written
        .iter()
        .map(|(at, address)| {
            serde_json::json!({"position": at + 1, "item": labels[*at], "address": address})
        })
        .collect();
    marked_landed(unfinished, landed)
}

/// The JSON body of an answer.
fn read_body(answered: &CallToolResult) -> serde_json::Value {
    answered
        .content
        .first()
        .and_then(|block| block.as_text())
        .and_then(|text| serde_json::from_str(&text.text).ok())
        .unwrap_or_default()
}

/// **The sentence every refusal ends with**, which the batch says once for the
/// whole call and not again for the item it names.
const NOTHING_MISSING: &str = " Nothing is missing from the store";

/// Read one pass's answer as a body, and tell a refusal from a success.
fn read_item(answered: &CallToolResult) -> Option<String> {
    let body = read_body(answered);
    if body["status"] == "blocked" {
        let said = body["how_to_proceed"]
            .as_str()
            .unwrap_or("it was refused")
            .trim_start_matches("Nothing was written: ")
            .trim_start_matches("Nothing was written. ");
        // **The reason, without the tail every refusal ends with.** The batch's own
        // refusal carries that tail once, so the item's is cut here, and the full
        // stop that ended the reason goes with it: the batch adds its own.
        let reason = said
            .split_once(NOTHING_MISSING)
            .map_or(said, |(reason, _)| reason);
        let why = reason
            .trim_start_matches("bad claim: ")
            .trim_end()
            .trim_end_matches('.')
            .to_string();
        return Some(why);
    }
    None
}

impl Jojobot {
    /// **The tick setting of a list and the state each of its entries reads as**,
    /// by the entry's local id: what the first tick of a batch is judged against.
    async fn tick_standing(
        &self,
        list: &EntityId,
    ) -> Result<
        (
            entries::Setting,
            std::collections::BTreeMap<String, &'static str>,
        ),
        MemoryError,
    > {
        let held = self.reads.recall(list).await?;
        let setting = entries::Setting::of(&self.reads.fields(list).await?);
        let states = entries::view(&held, setting).states;
        Ok((setting, states))
    }

    /// **Add many entries to a list, or tick many, in one call.**
    pub(super) async fn capture_batch(
        &self,
        args: CaptureArgs,
    ) -> Result<CallToolResult, McpError> {
        let refuse = |why: String| memory_declined("capture", MemoryError::InvalidFact(why));
        let subject = match self.row_handle(&EntityId::person(&args.subject)).await {
            Ok(subject) => subject,
            Err(e) => return memory_declined("capture", e),
        };
        let ticking = args.ticks.is_some();
        let form = if ticking { "ticks" } else { "entries" };
        if args.entries.is_some() && ticking {
            return refuse(
                "`entries` adds entries and `ticks` ticks them: they are two calls".into(),
            );
        }
        if args.tick.is_some() || (!ticking && !args.content.trim().is_empty()) {
            return refuse(format!(
                "`{form}` carries the words or the ticks of every item. Leave `content` and \
                 `tick` off, or send the single form alone"
            ));
        }
        if ticking && args.after.is_some() {
            return refuse(
                "`ticks` tick entries and `after` places new ones: they are two calls".into(),
            );
        }
        let subject_kind = match self.kind_now(&subject).await {
            Ok(kind) => kind,
            Err(e) => return memory_declined("capture", e),
        };
        if subject_kind != Some(EntityKind::LIST) {
            return refuse(format!(
                "`{form}` works on a list, and {subject} is not a thing of kind list"
            ));
        }
        let count =
            args.entries.as_ref().map_or(0, Vec::len) + args.ticks.as_ref().map_or(0, Vec::len);
        if count == 0 {
            return refuse(format!("`{form}` is empty: send at least one item"));
        }
        if count > BATCH_CAP {
            return refuse(format!(
                "`{form}` holds {count} items and a call takes at most {BATCH_CAP}. Send them \
                 in calls of {BATCH_CAP} or fewer"
            ));
        }

        // **One single-form call per item**, sharing everything else the call sent.
        let mut items: Vec<(CaptureArgs, String)> = Vec::with_capacity(count);
        for entry in args.entries.iter().flatten() {
            let mut one = args.clone();
            one.entries = None;
            one.request_id = None;
            let label = match entry {
                EntryItem::Text(text) => {
                    one.content = text.clone();
                    text.clone()
                }
                EntryItem::Full {
                    content,
                    details,
                    shape,
                    object,
                } => {
                    one.content = content.clone();
                    one.details = details.clone();
                    one.shape = shape.clone();
                    one.object = object.clone();
                    content.clone()
                }
            };
            items.push((one, label));
        }
        for tick in args.ticks.iter().flatten() {
            let mut one = args.clone();
            one.ticks = None;
            one.request_id = None;
            if one.content.trim().is_empty() {
                one.content = tick.act.clone();
            }
            one.tick = Some(tick.clone());
            items.push((one, format!("{} {}", tick.entry, tick.act)));
        }

        // **The caller is identified once for the whole batch**, and every item
        // reuses that read of the run.
        let caller = match self.identified_for_write(args.sid.as_deref()).await {
            Ok(caller) => caller,
            Err(refused) => return Ok(refused),
        };
        // **Held for the whole batch**, so no other caller's entry lands between
        // two of ours.
        let _placing = match self.hold_placing(&subject).await {
            Ok(guard) => guard,
            Err(e) => return memory_declined("capture", e),
        };
        if (0..count).any(|at| jojobot_domain::request::recorded(&format!("item-{at}")).is_some()) {
            return Ok(crate::caller::handle_declined(
                "capture",
                crate::answer::WayForward::person(
                    "This request_id holds entries from the former per-item writer. Read the list and send only its missing entries under a new request_id.",
                ),
            ));
        }
        let resuming = jojobot_domain::request::skip("captures");
        let prepared = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ends_later =
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(resuming.is_some()));

        // **The ceiling is asked once for the items still to write**, before any is
        // checked or written: an item an earlier call wrote already holds its slot.
        let adding = if resuming.is_some() { 0 } else { count };
        if let Some(refused) = self
            .refuses_a_batch_over_the_ceiling(
                &subject,
                subject_kind,
                adding,
                args.borrow.unwrap_or(false),
            )
            .await
        {
            return refused;
        }

        // **Every item is checked before any is written**, by the path that writes
        // it. An item an earlier call already wrote is not checked again: its
        // tick would now read as already made.
        // **Each tick is judged against the list as the ticks before it leave
        // it**, by the one tick judge, so a batch that cannot stand is refused
        // whole and one that only stands in order is not.
        let mut standing = if ticking && resuming.is_none() {
            match self.tick_standing(&subject).await {
                Ok(standing) => Some(standing),
                Err(e) => return memory_declined("capture", e),
            }
        } else {
            None
        };
        // **An entry's address names the list by the handle it wears now**, so a tick
        // sent through a former handle is matched against that one, as a single tick is.
        let list_now = if ticking {
            match self.current_handle(&subject).await {
                Ok(now) => now,
                Err(e) => return memory_declined("capture", e),
            }
        } else {
            subject.clone()
        };
        let places = if !ticking && resuming.is_none() {
            let held = match self.reads.recall(&subject).await {
                Ok(held) => held,
                Err(error) => return memory_declined("capture", error),
            };
            let fields = match self.reads.fields(&subject).await {
                Ok(fields) => fields,
                Err(error) => return memory_declined("capture", error),
            };
            let placement = match entries::parse_placement(args.after.as_deref()) {
                Ok(entries::Placement::After(address)) => match self.served_address(&address).await
                {
                    Ok(address) => entries::Placement::After(address),
                    Err(error) => return memory_declined("capture", error),
                },
                Ok(placement) => placement,
                Err(error) => {
                    return memory_declined("capture", super::list_move::refused(&subject, error));
                }
            };
            match entries::place_new_many(
                &held,
                entries::Setting::of(&fields),
                &subject,
                &placement,
                count,
            ) {
                Ok(places) => places,
                Err(error) => {
                    return memory_declined("capture", super::list_move::refused(&subject, error));
                }
            }
        } else {
            Vec::new()
        };
        for (at, (one, label)) in items.iter().enumerate() {
            if resuming.is_some() {
                break;
            }
            let named = one.tick.as_ref().and_then(|tick| entry_of(&list_now, tick));
            let tick_state = standing
                .as_ref()
                .zip(named.as_ref())
                .and_then(|((_, states), local)| states.get(local).copied());
            let checked = self
                .capture_one(
                    one.clone(),
                    Mode {
                        check_only: true,
                        placing_held: true,
                        tick_state,
                        ends_later: Some(ends_later.clone()),
                        prepared: Some(prepared.clone()),
                        placement: places.get(at).cloned(),
                    },
                    Some(caller.clone()),
                )
                .await?;
            if let Some(why) = read_item(&checked) {
                return refuse(format!(
                    "item {} of {count} ({label}) is refused, so nothing was written: {why}",
                    at + 1
                ));
            }
            if let (Some((setting, states)), Some(local), Some(act)) = (
                standing.as_mut(),
                named,
                one.tick
                    .as_ref()
                    .and_then(|tick| entries::Act::of(&tick.act)),
            ) {
                states.insert(local, entries::state_after(*setting, act));
            }
        }

        let labels: Vec<String> = items.iter().map(|(_, label)| label.clone()).collect();
        let before = self.as_it_stands(&subject).await;
        let mut written: Vec<(usize, String)> = Vec::with_capacity(count);
        let (facts, plans, fold_behind, already_written) = match resuming {
            Some(recorded) => {
                let unreadable = || {
                    Ok(crate::caller::handle_declined(
                        "capture",
                        crate::answer::WayForward::person(
                            "The stored capture group cannot be read, so its companion cannot be finished. Repair this request_id's receipt before retrying.",
                        ),
                    ))
                };
                let body: serde_json::Value = match serde_json::from_str(&recorded.landed) {
                    Ok(body) => body,
                    Err(_) => return unreadable(),
                };
                let addresses: Vec<String> = match serde_json::from_value(body["addresses"].clone())
                {
                    Ok(addresses) => addresses,
                    Err(_) => return unreadable(),
                };
                if addresses.len() != count {
                    return unreadable();
                }
                let held = self.reads.recall(&subject).await.map_err(memory_error)?;
                let mut facts = Vec::with_capacity(count);
                for named in addresses {
                    let address = match FactAddress::parse(&named) {
                        Ok(address) => address,
                        Err(_) => return unreadable(),
                    };
                    let address = self.served_address(&address).await.map_err(memory_error)?;
                    let Some(fact) = held.iter().find(|fact| fact.address() == address).cloned()
                    else {
                        return unreadable();
                    };
                    facts.push(fact);
                }
                (facts, Vec::new(), None, count)
            }
            None => {
                let plans: Vec<super::capture::Captured<NewFact>> = std::mem::take(
                    &mut *prepared
                        .lock()
                        .expect("the prepared captures are not poisoned"),
                );
                let facts = plans.iter().map(|plan| plan.captured.clone()).collect();
                let job = self.capture_job(
                    &jojobot_domain::actor::Actor::Bot(caller.bot.clone()),
                    std::sync::Arc::new(super::reads_left::ReadsLeft::default()),
                );
                let work = jojobot_domain::log::claims::job::within(
                    job,
                    super::must_override::capture_many_lifting(
                        &self.writes,
                        &self.reads,
                        facts,
                        Default::default(),
                        args.override_token.as_deref(),
                        args.override_reason.as_deref(),
                    ),
                );
                let result = if ends_later.load(std::sync::atomic::Ordering::SeqCst) {
                    jojobot_domain::request::armed_part(
                        "captures",
                        Some(super::due::CLEARS_DUE_ON.into()),
                        work,
                    )
                    .await
                } else {
                    jojobot_domain::request::armed(work).await
                };
                match result {
                    Ok(Guarded::Written(facts)) => (facts, plans, None, 0),
                    Err(MemoryError::FoldBehind {
                        landed: Landed::Facts(facts),
                        behind,
                        ..
                    }) => (facts, plans, Some(behind), 0),
                    Ok(Guarded::Blocked {
                        attempted,
                        candidates,
                    }) => {
                        return Ok(blocked_result(
                            &attempted,
                            &candidates,
                            Blocked::MustExist("capture"),
                        ));
                    }
                    Err(error) => return memory_declined("capture", error),
                }
            }
        };
        // **The notes the items earn are held back and delivered together**: each
        // item's ledger spends wait in `spends`, and the receipt carries the notes.
        let spends = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        // **What the items served, by key**, so a key another call spends first
        // takes out only the part it bought.
        let served = std::sync::Arc::new(std::sync::Mutex::new(
            super::receipt_owner::ServedParts::default(),
        ));
        let mut notes = Notes::default();
        let mut plans = plans.into_iter();
        for (at, (fact, (one, _))) in facts.into_iter().zip(items).enumerate() {
            written.push((at, fact.address().to_string()));
            let said = match plans.next() {
                Some(plan) => {
                    let answered = crate::teaching::BATCH_SERVED
                        .scope(
                            served.clone(),
                            crate::teaching::BATCH_SPENDS.scope(
                                spends.clone(),
                                self.capture_receipt(
                                    one,
                                    true,
                                    caller.clone(),
                                    plan.with_record(fact, fold_behind),
                                ),
                            ),
                        )
                        .await?;
                    read_body(&answered)
                }
                None => {
                    let mut said = serde_json::json!({});
                    crate::teaching::BATCH_SERVED
                        .scope(
                            served.clone(),
                            crate::teaching::BATCH_SPENDS.scope(
                                spends.clone(),
                                self.note_possible_subject(&fact, &caller, &mut said),
                            ),
                        )
                        .await;
                    said
                }
            };
            notes.collect(&said);
        }
        // **Every item has landed. What they ended is taken off once.** A failure
        // here leaves all of them written and the same call to finish it.
        if ends_later.load(std::sync::atomic::Ordering::SeqCst)
            && let Some(unfinished) = self.end_what_is_owed("capture", &subject, &caller).await
        {
            return Ok(landed_and_unfinished(unfinished, &written, &labels));
        }
        let listed: Vec<serde_json::Value> = written
            .iter()
            .map(
                |(at, address)| match args.ticks.as_ref().and_then(|t| t.get(*at)) {
                    Some(tick) => serde_json::json!({
                        "position": at + 1, "record": address, "entry": tick.entry, "act": tick.act,
                    }),
                    None => serde_json::json!({ "position": at + 1, "address": address }),
                },
            )
            .collect();
        let mut body = serde_json::json!({
            "list": subject.as_str(),
            "count": count,
            form: listed,
        });
        if already_written > 0 {
            body["finished_a_cut_batch"] = serde_json::json!({
                "already_written": already_written,
                "written_now": count - already_written,
            });
        }
        notes.deliver(&mut body);
        let mut held_back: Vec<String> =
            std::mem::take(&mut *spends.lock().expect("a batch's spends are poisoned"));
        // **The carry hint is peeked here and its row is written with the others**,
        // so a hint the owner drops stays owed.
        if args.ticks.is_some()
            && let Some(carry) = self
                .pending_carry_teaching_after_ticks(&subject, &caller)
                .await
        {
            crate::answer::note_hint(&mut body, carry.to_string());
            held_back.push(super::list_carry::PLAN_CARRY_DOMAIN.to_string());
        }
        // **The merged receipt goes through the owner once**, since each item was
        // composed alone and the merge can hold more than one suggestion. A
        // suggestion it drops spends nothing.
        // **The notes are delivered, so their ledger rows are written now**, and
        // never before: a batch cut partway never reaches this line. A row another
        // call spent first takes out the part it bought, and only that part.
        let parts = served
            .lock()
            .expect("a batch's served parts are poisoned")
            .clone();
        body = self
            .deliver_batch_receipt(body, held_back, &parts, &caller)
            .await;
        jojobot_domain::request::finished();
        let changed = self.changed_on(&before, &subject).await;
        crate::changed::note_changed(&mut body, changed);
        crate::answer::note_postcondition(
            &mut body,
            format!("{count} {form} landed on {subject}, each its own record, in the order sent."),
        );
        json_result(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::harness::*;
    use crate::memory::testing::*;
    use jojobot_domain::memory::testing::InMemoryMemory;

    #[tokio::test]
    async fn sealed_batch_a_list_store_refusal_keeps_every_entry_unwritten() {
        let inner = Arc::new(InMemoryMemory::seeded());
        let healthy = handler_over(inner.clone());
        ensure(&healthy, "list:alpha").await;
        let store = Arc::new(FailsOnCapture {
            inner: inner.clone(),
            fails_from: 2,
            seen: Default::default(),
            edits_fail_from: usize::MAX,
            edits_seen: Default::default(),
        });
        let failing = Jojobot::new(
            crate::MemoryPorts::over(store.clone()),
            Arc::new(SpySearch::default()),
            Arc::new(jojobot_domain::mailbox::testing::InMemoryMailboxes::knowing_any_owner()),
            Arc::new(jojobot_domain::session::testing::InMemorySessions::new()),
            Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
            seeded_registry(),
        );
        let _answered = failing
            .capture(Parameters(CaptureArgs {
                entries: Some(vec![
                    EntryItem::Text("alpha".into()),
                    EntryItem::Text("beta".into()),
                    EntryItem::Text("gamma".into()),
                ]),
                ..capture_args("list:alpha", "")
            }))
            .await;
        assert!(store.seen.load(std::sync::atomic::Ordering::SeqCst) >= 2);
        assert!(
            inner
                .recall(&EntityId("list:alpha".into()))
                .await
                .unwrap()
                .is_empty(),
            "a store refusal leaves no entry from its call"
        );
    }

    /// **A batch lifts a `must` refusal exactly as the single door does** (rule 498):
    /// the same call carrying the token the refusal minted and a written reason lands
    /// every entry, and the call without them writes none. The rule is enforced by a
    /// double, since a type's `must` is switched off in this release.
    #[tokio::test]
    async fn sealed_batch_a_must_refusal_is_lifted_by_the_token_and_reason_as_a_single_entry_is() {
        let world = Served::plain();
        let healthy = handler_on(&world);
        ensure(&healthy, "list:alpha").await;
        let server =
            handler_on(&crate::memory::testing::must_refusing::refusing(&world, false).await);
        let token = jojobot_domain::memory::must::override_token(
            "list:alpha",
            crate::memory::testing::must_refusing::TYPE,
            crate::memory::testing::must_refusing::RULE,
        );
        let held = || async {
            world
                .reads
                .recall(&EntityId("list:alpha".into()))
                .await
                .unwrap()
                .len()
        };
        let batch = |lifted: bool| CaptureArgs {
            entries: Some(vec![
                EntryItem::Text("alpha".into()),
                EntryItem::Text("beta".into()),
            ]),
            override_token: lifted.then(|| token.clone()),
            override_reason: lifted.then(|| "the list is meant to read so".to_string()),
            ..capture_args("list:alpha", "")
        };

        let refused = server.capture(Parameters(batch(false))).await;
        assert!(
            refused.is_err() || format!("{refused:?}").contains("rule"),
            "the batch without the token is refused: {refused:?}"
        );
        assert_eq!(held().await, 0, "a refused batch writes nothing of itself");

        server
            .capture(Parameters(batch(true)))
            .await
            .expect("the call answers");
        assert_eq!(
            held().await,
            2,
            "the same batch with the token and the reason lands, as a single entry does"
        );

        // Control: the same unlifted batch over the world with no decision fault lands, so the
        // refusal above is the fault's and not the batch's.
        healthy
            .capture(Parameters(batch(false)))
            .await
            .expect("the call answers");
        assert_eq!(
            held().await,
            4,
            "without the decision fault the unlifted batch lands"
        );
    }

    /// **Only the entry the override lifted carries the label.** A group of two: one
    /// entry breaks the rule and one meets it. Retried with the token and the reason,
    /// the group lands, and `must_overridden` is on the entry that broke the rule and
    /// not on the one that never needed lifting: a reader of the claim is not told of
    /// an override that did not happen.
    #[tokio::test]
    async fn sealed_batch_a_lifted_group_labels_only_the_entry_the_override_lifted() {
        let world = Served::plain();
        let healthy = handler_on(&world);
        ensure(&healthy, "list:alpha").await;
        let refusing = crate::memory::testing::must_refusing::refusing(&world, false).await;
        let token = jojobot_domain::memory::must::override_token(
            "list:alpha",
            crate::memory::testing::must_refusing::TYPE,
            crate::memory::testing::must_refusing::RULE,
        );
        let entry = |words: &str, fields: &[(&str, &str)]| NewFact {
            fields: fields
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            ..NewFact::about(
                EntityId("list:alpha".into()),
                words,
                jiff::civil::date(2026, 11, 20),
            )
        };
        let breaking = entry("breaks the rule", &[]);
        let meeting = entry("meets the rule", &[("a", "carried")]);
        let writes = refusing.writes.clone();

        let refused = in_a_job(super::super::must_override::capture_many_lifting(
            &writes,
            &healthy.reads,
            vec![breaking.clone(), meeting.clone()],
            Default::default(),
            None,
            None,
        ))
        .await;
        assert!(
            matches!(refused, Err(MemoryError::BreaksMust { .. })),
            "without the token the entry that breaks the rule is refused: {refused:?}"
        );

        // Control: with no decision fault the same group lands without a token.
        let unfaulted = in_a_job(super::super::must_override::capture_many_lifting(
            &healthy.writes,
            &healthy.reads,
            vec![breaking.clone(), meeting.clone()],
            Default::default(),
            None,
            None,
        ))
        .await
        .expect("the group answers")
        .written();
        assert!(
            unfaulted.is_some(),
            "without the decision fault the group is not refused"
        );

        let landed = in_a_job(super::super::must_override::capture_many_lifting(
            &writes,
            &healthy.reads,
            vec![breaking, meeting],
            Default::default(),
            Some(&token),
            Some("kept as it is, on purpose"),
        ))
        .await
        .expect("the retried group answers")
        .written()
        .expect("not blocked");
        let labelled = |at: usize| {
            landed[at]
                .fields
                .contains_key(super::super::must_override::MUST_OVERRIDDEN)
        };
        assert!(labelled(0), "the entry the override lifted says so");
        assert!(
            !labelled(1),
            "the entry that met its rule is not labelled as overridden: {:?}",
            landed[1].fields
        );
    }

    /// **A token for the second rule lifts both rules, and every entry it lifted says so.**
    /// Two rules are declared, the first and then the second. One entry fails both and
    /// one fails only the second; retried with the second rule's token, which lifts the
    /// first rule too, the group lands and both entries carry `must_overridden`.
    #[tokio::test]
    async fn sealed_batch_a_token_for_the_second_rule_labels_every_entry_it_lifted() {
        let world = Served::plain();
        let healthy = handler_on(&world);
        ensure(&healthy, "list:alpha").await;
        let refusing = crate::memory::testing::must_refusing::refusing(&world, true).await;
        let token = jojobot_domain::memory::must::override_token(
            "list:alpha",
            crate::memory::testing::must_refusing::SECOND_TYPE,
            crate::memory::testing::must_refusing::SECOND_RULE,
        );
        let entry = |words: &str, fields: &[(&str, &str)]| NewFact {
            fields: fields
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            ..NewFact::about(
                EntityId("list:alpha".into()),
                words,
                jiff::civil::date(2026, 11, 20),
            )
        };
        let fails_both = entry("fails both rules", &[]);
        let fails_the_second = entry("fails the second rule", &[("a", "carried")]);

        let writes = refusing.writes.clone();
        // Control: with no decision fault the same group lands without a token.
        let unfaulted = in_a_job(super::super::must_override::capture_many_lifting(
            &healthy.writes,
            &healthy.reads,
            vec![fails_both.clone(), fails_the_second.clone()],
            Default::default(),
            None,
            None,
        ))
        .await
        .expect("the group answers")
        .written();
        assert!(
            unfaulted.is_some(),
            "without the decision fault the group is not refused"
        );
        let landed = in_a_job(super::super::must_override::capture_many_lifting(
            &writes,
            &healthy.reads,
            vec![fails_both, fails_the_second],
            Default::default(),
            Some(&token),
            Some("kept as it is, on purpose"),
        ))
        .await
        .expect("the retried group answers")
        .written()
        .expect("the token lifts both rules of both entries");
        for (at, what) in [
            (0, "the entry that failed both"),
            (1, "the entry that failed the second"),
        ] {
            assert!(
                landed[at]
                    .fields
                    .contains_key(super::super::must_override::MUST_OVERRIDDEN),
                "{what} was lifted and says so: {:?}",
                landed[at].fields
            );
        }
    }

    /// **A group captured in the admission job a verb makes for it**, which the log path asks of
    /// a capture group and the verbs supply: the helper under test is called as they call it.
    async fn in_a_job<F: std::future::Future>(work: F) -> F::Output {
        let job = jojobot_domain::log::claims::job::test_job(
            &jojobot_domain::actor::Actor::System("jojobot".into()),
        );
        Box::pin(jojobot_domain::log::claims::job::within(job, work)).await
    }

    async fn served(
        server: &Jojobot,
        verb: &str,
        mut args: serde_json::Value,
    ) -> serde_json::Value {
        use rmcp::{RoleServer, model::*, service::serve_directly, transport::OneshotTransport};
        args["sid"] = TEST_SID.into();
        let request = serde_json::from_value(serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": verb, "arguments": args}
        }))
        .unwrap();
        let (transport, mut replies) = OneshotTransport::<RoleServer>::new(request);
        let running = serve_directly(server.clone(), transport, Some(ClientInfo::default()));
        let reply = replies.recv().await.unwrap();
        let reply = serde_json::to_value(reply).unwrap();
        running.cancel().await.unwrap();
        if let Some(error) = reply.get("error") {
            return serde_json::json!({"error": error});
        }
        let text = reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("a tool body: {reply}"));
        serde_json::from_str(text).unwrap()
    }

    #[tokio::test]
    async fn sealed_batch_grouped_captures_keep_the_overlay_key_guard() {
        let jojobot = handler_over_mentions(Arc::new(InMemoryMemory::seeded()));
        ensure(&jojobot, "list:alpha").await;
        let single = served(
            &jojobot,
            "capture",
            serde_json::json!({
                "subject": "list:alpha", "content": "alpha",
                "fields": {"overlay_name": "Alpha"},
            }),
        )
        .await;
        assert_eq!(single["status"], "blocked", "{single}");
        assert!(
            single["how_to_proceed"]
                .as_str()
                .unwrap()
                .contains("overlay_name"),
            "the refusal identifies the protected key: {single}"
        );
        let grouped = served(
            &jojobot,
            "capture",
            serde_json::json!({
                "subject": "list:alpha", "entries": ["alpha", "beta"],
                "fields": {"overlay_name": "Alpha"},
            }),
        )
        .await;
        assert_eq!(
            grouped["status"], "blocked",
            "grouped captures must keep the overlay-key guard: {grouped}"
        );
        assert!(
            grouped["how_to_proceed"]
                .as_str()
                .unwrap()
                .contains("overlay_name"),
            "a generic bulk refusal is not the overlay-key guard: {grouped}"
        );
        assert!(
            jojobot
                .reads
                .recall(&EntityId("list:alpha".into()))
                .await
                .unwrap()
                .is_empty(),
            "a refused group writes none of its entries"
        );
        let ordinary = served(
            &jojobot,
            "capture",
            serde_json::json!({"subject": "list:alpha", "entries": ["alpha", "beta"]}),
        )
        .await;
        assert_eq!(ordinary["count"], 2, "{ordinary}");
    }

    #[tokio::test]
    async fn sealed_batch_a_legacy_document_chunk_receipt_blocks_duplicate_replay() {
        use jojobot_domain::memory::document;
        use jojobot_domain::request::RequestId;

        let (jojobot, ledger) = handler_with_ledger().await;
        ensure(&jojobot, "document:alpha").await;
        let anchor = served(
            &jojobot,
            "put_document",
            serde_json::json!({
                "document": "document:alpha", "markdown": "# Gamma\n\nanchor\n",
            }),
        )
        .await;
        assert_eq!(anchor["sections"], 1, "{anchor}");
        let anchored = jojobot
            .reads
            .recall(&EntityId("document:alpha".into()))
            .await
            .unwrap();
        assert_eq!(anchored.len(), 1);
        let markdown = "# Alpha\n\nfirst\n\n# Beta\n\nsecond\n";
        let args = serde_json::json!({
            "document": "document:alpha", "markdown": markdown,
            "after": anchor["first"],
            "request_id": "legacy-document-alpha", "sid": TEST_SID,
        });
        let call = serde_json::from_value(serde_json::json!({
            "name": "put_document", "arguments": args.clone(),
        }))
        .unwrap();
        let crate::request::Begun::Fresh(scope, flight) =
            jojobot.begin_request(&call, Some(TEST_SID)).await
        else {
            panic!("a new document request has a scope");
        };
        let sections = document::split(markdown).unwrap();
        let orders = jojobot_domain::memory::order::spread(
            Some(&anchored[0].fields["order"]),
            None,
            sections.len(),
        )
        .unwrap();
        let plan = serde_json::json!({
            "orders": orders,
            "ordinal": anchored.len() + markdown.len(),
            "edges": sections.iter().map(|section| document::record_fields(section, "V")[document::EDGES].clone()).collect::<Vec<_>>(),
        }).to_string();
        let section = &sections[0];
        let mut new = NewFact::about(
            EntityId("document:alpha".into()),
            section.first_line.clone(),
            jiff::civil::Date::constant(2026, 11, 18),
        );
        new.details = Some(section.body.clone());
        new.fields = document::record_fields(section, &orders[0]);
        new.session = Some(TEST_SID.into());
        // The former put writer sent computed section fields straight to the
        // memory port. The public capture door correctly refuses those fields.
        let first = jojobot_domain::request::within(
            scope,
            jojobot_domain::request::armed_part("chunk-0", Some(plan), jojobot.writes.capture(new)),
        )
        .await
        .unwrap()
        .written()
        .expect("the former section writer lands its first chunk");
        drop(flight);
        let parts = ledger
            .parts(
                &jojobot.registry.lookup_key(TEST_SID).unwrap().bot,
                &RequestId::parse("legacy-document-alpha").unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(parts.len(), 1, "{parts:?}");
        assert_eq!(parts[0].part, "chunk-0");
        let landed: serde_json::Value = serde_json::from_str(&parts[0].recorded.landed).unwrap();
        assert_eq!(landed["address"], first.address().to_string());
        let before = jojobot
            .reads
            .recall(&EntityId("document:alpha".into()))
            .await
            .unwrap();
        assert_eq!(before.len(), 2);
        let repeated = served(&jojobot, "put_document", args).await;
        assert_eq!(
            repeated["status"], "blocked",
            "a pending legacy chunk receipt must block a new grouped put: {repeated}"
        );
        assert_eq!(
            jojobot
                .reads
                .recall(&EntityId("document:alpha".into()))
                .await
                .unwrap(),
            before,
            "a legacy receipt must never duplicate the document's first section"
        );
    }

    #[tokio::test]
    async fn sealed_batch_same_request_returns_the_first_receipt_for_both_doors() {
        let (jojobot, ledger) = handler_with_ledger().await;
        ensure(&jojobot, "list:alpha").await;
        ensure(&jojobot, "document:beta").await;
        for (verb, subject, args) in [
            (
                "capture",
                "list:alpha",
                serde_json::json!({
                    "subject": "list:alpha", "entries": ["alpha", "beta", "gamma"],
                    "request_id": "list-alpha",
                }),
            ),
            (
                "put_document",
                "document:beta",
                serde_json::json!({
                    "document": "document:beta", "markdown": "# Alpha\n\nfirst\n\n# Beta\n\nsecond\n\n# Gamma\n\nthird\n",
                    "request_id": "document-alpha",
                }),
            ),
        ] {
            let mut first = served(&jojobot, verb, args.clone()).await;
            assert!(first.get("error").is_none(), "{first}");
            assert_ne!(first["status"], "blocked", "{first}");
            let mut repeated = served(&jojobot, verb, args.clone()).await;
            assert_eq!(repeated["repeat"], true, "{repeated}");
            for key in ["repeat", "repeat_note", "held_changed", "status_bar"] {
                first.as_object_mut().unwrap().remove(key);
                repeated.as_object_mut().unwrap().remove(key);
            }
            assert_eq!(repeated, first, "{verb} replays the receipt");
            let facts = jojobot
                .reads
                .recall(&EntityId(subject.into()))
                .await
                .unwrap();
            assert_eq!(facts.len(), 3, "{verb} writes once");
            let orders: std::collections::BTreeSet<_> = facts
                .iter()
                .map(|fact| fact.fields["order"].clone())
                .collect();
            assert_eq!(orders.len(), 3, "each item has its own place");
            let parts = jojobot_domain::request::Requests::parts(
                &*ledger,
                &jojobot.registry.lookup_key(TEST_SID).unwrap().bot,
                &jojobot_domain::request::RequestId::parse(args["request_id"].as_str().unwrap())
                    .unwrap(),
            )
            .await
            .unwrap();
            assert!(
                parts.is_empty(),
                "an ordinary group keeps no request parts: {parts:?}"
            );
        }
    }

    #[tokio::test]
    async fn sealed_batch_the_due_clear_resumes_the_group_without_new_entries() {
        let (healthy, world) = crate::harness::handler_staged();
        let ledger = world.requests();
        let healthy = healthy.with_requests(ledger.clone());
        ensure(&healthy, "bot:otto").await;
        ensure(&healthy, "list:alpha").await;
        capture_ok(
            &healthy,
            CaptureArgs {
                sets: Some([("runs_out".into(), "2026-11-01".into())].into()),
                ..capture_args("list:alpha", "the list runs out in november")
            },
        )
        .await;
        let entries_before = world
            .reads
            .recall(&EntityId("list:alpha".into()))
            .await
            .unwrap()
            .iter()
            .filter(|fact| entries::is_entry(fact))
            .count();
        assert_eq!(entries_before, 1, "the setup claim is also a list entry");
        // The group of entries commits first; the commit that takes the due moment off is the
        // second, and it is the one that fails.
        let failing = crate::harness::handler_on(&world.over(FailsFromCommit::wrapping(2)))
            .with_requests(ledger.clone());
        let args = serde_json::json!({
            "subject": "list:alpha", "entries": ["alpha", "beta", "gamma"],
            "sets": {"ended": "2026-10-20"}, "request_id": "ending-alpha",
        });
        let cut = served(&failing, "capture", args.clone()).await;
        assert_eq!(cut["wrote"], true, "{cut}");
        let parts = jojobot_domain::request::Requests::parts(
            &*ledger,
            &healthy.registry.lookup_key(TEST_SID).unwrap().bot,
            &jojobot_domain::request::RequestId::parse("ending-alpha").unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(
            parts
                .iter()
                .map(|part| part.part.as_str())
                .collect::<Vec<_>>(),
            ["captures"]
        );
        let after_group: std::collections::BTreeSet<_> = world
            .reads
            .recall(&EntityId("list:alpha".into()))
            .await
            .unwrap()
            .into_iter()
            .map(|fact| fact.address().to_string())
            .collect();
        assert_eq!(after_group.len(), entries_before + 3);
        let finished = served(&healthy, "capture", args.clone()).await;
        assert_eq!(finished["count"], 3, "{finished}");
        assert_eq!(finished["finished_a_cut_batch"]["already_written"], 3);
        let facts = world
            .reads
            .recall(&EntityId("list:alpha".into()))
            .await
            .unwrap();
        assert_eq!(
            facts.iter().filter(|fact| entries::is_entry(fact)).count(),
            entries_before + 3
        );
        assert_eq!(
            facts
                .iter()
                .map(|fact| fact.address().to_string())
                .collect::<std::collections::BTreeSet<_>>(),
            after_group,
            "resuming the companion changes no capture address"
        );
        assert!(
            !world
                .reads
                .fields(&EntityId("list:alpha".into()))
                .await
                .unwrap()
                .contains_key("due_on")
        );
        let repeated = served(&healthy, "capture", args).await;
        assert_eq!(repeated["repeat"], true, "{repeated}");
    }

    #[tokio::test]
    async fn sealed_batch_over_the_real_writer_a_refusal_keeps_the_log_unchanged() {
        let scratch = jojobot_adapters::testing::Scratch::new("sealed-batch-alpha");
        let store =
            jojobot_adapters::dolt::Dolt::start(&scratch.0, jojobot_adapters::testing::free_port())
                .await
                .unwrap();
        jojobot_adapters::dolt::migrate::run(store.pool())
            .await
            .unwrap();
        let memory = jojobot_adapters::testing::TestStore::open(store.pool())
            .await
            .folded;
        memory
            .add_entity(jojobot_domain::memory::NewEntity::new(
                EntityId("bot:gamma".into()),
                "Gamma",
                "fixture",
            ))
            .await
            .unwrap()
            .written()
            .unwrap();
        let jojobot = Jojobot::new(
            crate::MemoryPorts::over(memory),
            Arc::new(SpySearch::default()),
            Arc::new(jojobot_domain::mailbox::testing::InMemoryMailboxes::knowing_any_owner()),
            Arc::new(jojobot_domain::session::testing::InMemorySessions::new()),
            Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
            seeded_registry(),
        );
        ensure(&jojobot, "document:alpha").await;
        ensure(&jojobot, "document:beta").await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some([("record_capacity".into(), "3".into())].into()),
                ..capture_args("document:alpha", "the document holds three records")
            },
        )
        .await;
        let before = jojobot
            .reads
            .recall(&EntityId("document:alpha".into()))
            .await
            .unwrap();
        assert_eq!(before.len(), 1);
        let count = || async {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM event_log WHERE first_position IS NOT NULL",
            )
            .fetch_one(store.pool())
            .await
            .unwrap()
        };
        let before_log = count().await;
        let text = "# Alpha\n\nfirst\n\n# Beta\n\nsecond\n\n# Gamma\n\nthird\n";
        let refused = served(
            &jojobot,
            "put_document",
            serde_json::json!({
                "document": "document:alpha", "markdown": text,
            }),
        )
        .await;
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert_eq!(count().await, before_log, "a refusal appends no batch");
        assert_eq!(
            jojobot
                .reads
                .recall(&EntityId("document:alpha".into()))
                .await
                .unwrap(),
            before
        );
        let written = served(
            &jojobot,
            "put_document",
            serde_json::json!({
                "document": "document:beta", "markdown": text,
            }),
        )
        .await;
        assert_eq!(written["sections"], 3, "{written}");
        assert_eq!(
            count().await,
            before_log + 1,
            "all three sections share one sealed batch"
        );
        let facts = jojobot
            .reads
            .recall(&EntityId("document:beta".into()))
            .await
            .unwrap();
        assert_eq!(
            facts
                .iter()
                .map(|fact| fact.id.0.as_str())
                .collect::<Vec<_>>(),
            ["f1", "f2", "f3"]
        );
    }

    /// A handler whose writes under a `request_id` are kept in the ledger its world holds, so
    /// a case can read the parts and the spent ids back. The bot the id belongs to is made.
    async fn handler_with_ledger() -> (Jojobot, Arc<dyn jojobot_domain::request::Requests>) {
        let (jojobot, world) = crate::harness::handler_staged();
        let ledger = world.requests();
        let jojobot = jojobot.with_requests(ledger.clone());
        ensure(&jojobot, "bot:otto").await;
        (jojobot, ledger)
    }

    /// A list with two chores, and their addresses.
    async fn two_chores(jojobot: &Jojobot) -> (String, String) {
        let mut addresses = Vec::new();
        for text in ["mow the lawn", "wash the car"] {
            let landed = capture_ok(
                jojobot,
                CaptureArgs {
                    provenance: Some("testimony".into()),
                    ..capture_args("list:homer-chores", text)
                },
            )
            .await;
            addresses.push(
                landed["address"]
                    .as_str()
                    .unwrap_or_else(|| panic!("a capture answers with its address: {landed}"))
                    .to_string(),
            );
        }
        (addresses[0].clone(), addresses[1].clone())
    }

    fn ticking(ticks: &[(&str, &str)], request_id: Option<&str>) -> CaptureArgs {
        CaptureArgs {
            provenance: Some("testimony".into()),
            ticks: Some(
                ticks
                    .iter()
                    .map(|(entry, act)| TickArg {
                        entry: entry.to_string(),
                        act: act.to_string(),
                    })
                    .collect(),
            ),
            request_id: request_id.map(str::to_string),
            ..capture_args("list:homer-chores", "")
        }
    }

    /// The ticks the list holds and the state each entry reads, by text.
    async fn the_list(jojobot: &Jojobot) -> (usize, Vec<String>) {
        let read = json_of(
            &jojobot
                .recall(Parameters(RecallArgs {
                    ticks: Some(true),
                    ..recall_args("list:homer-chores")
                }))
                .await
                .expect("recall ok"),
        );
        let object = &read["objects"][0];
        let ticks = object["ticks"].as_array().map_or(0, Vec::len);
        let states = object["entries"]
            .as_array()
            .unwrap_or_else(|| panic!("a list answers with its entries: {read}"))
            .iter()
            .map(|entry| {
                format!(
                    "{}:{}",
                    entry["text"].as_str().unwrap_or_default(),
                    entry["state"].as_str().unwrap_or_default()
                )
            })
            .collect();
        (ticks, states)
    }

    /// A batch of entries on the chores list, as one call.
    fn entries_of(words: &[&str], request_id: Option<&str>) -> CaptureArgs {
        CaptureArgs {
            provenance: Some("testimony".into()),
            entries: Some(
                words
                    .iter()
                    .map(|text| crate::memory::capture::EntryItem::Text(text.to_string()))
                    .collect(),
            ),
            request_id: request_id.map(str::to_string),
            ..capture_args("list:homer-chores", "")
        }
    }

    /// The paragraphs of a batch's `possible_subject_note`, none when it has none.
    fn note_paragraphs(answered: &serde_json::Value) -> usize {
        answered["possible_subject_note"]
            .as_str()
            .map_or(0, |note| note.split("\n\n").count())
    }

    /// **A whole batch spends a note once and delivers it once; a repeat batch
    /// naming the same person spends nothing.** Two entries name Marge: the receipt
    /// carries one note about her, not two and not none. The same words sent as a
    /// second batch are told nothing, because the first delivered what it spent.
    #[tokio::test]
    async fn a_whole_batch_spends_a_note_once_and_a_repeat_batch_spends_nothing() {
        let (jojobot, _) = handler_with_ledger().await;
        ensure(&jojobot, "list:homer-chores").await;
        ensure(&jojobot, "person:marge").await;
        // The session's first-contact teaching is outside the budget and crowds
        // a suggestion out of a receipt; an earlier capture says it, so the batch
        // under test carries the note and nothing else.
        jojobot
            .capture(Parameters(capture_args("person:marge", "plays go")))
            .await
            .expect("the first capture answers");

        let first = json_of(
            &jojobot
                .capture(Parameters(entries_of(&["call marge", "email marge"], None)))
                .await
                .expect("the batch answers"),
        );
        assert!(
            first["possible_subject_note"]
                .as_str()
                .is_some_and(|note| note.contains("person:marge")),
            "the batch names the person its items name: {first}"
        );
        assert_eq!(note_paragraphs(&first), 1, "once, not once for each item");

        let repeat = json_of(
            &jojobot
                .capture(Parameters(entries_of(&["phone marge", "text marge"], None)))
                .await
                .expect("the batch answers"),
        );
        assert_eq!(
            note_paragraphs(&repeat),
            0,
            "a batch that was already told spends nothing: {repeat}"
        );
    }

    /// **Each tick of a batch is judged against the list the ticks before it
    /// leave**, so a batch that cannot stand is refused whole, naming the item,
    /// and one that only stands in order lands in order.
    #[tokio::test]
    async fn ticks_are_judged_in_order_and_a_batch_that_cannot_stand_writes_nothing() {
        let (jojobot, _) = handler_with_ledger().await;
        let (lawn, car) = two_chores(&jojobot).await;

        for second in ["dropped", "done"] {
            let refused = blocked(
                &jojobot
                    .capture(Parameters(ticking(
                        &[(&lawn, "dropped"), (&lawn, second)],
                        None,
                    )))
                    .await
                    .expect("a refusal is an answer"),
            );
            assert_eq!(refused["wrote"], false, "{refused}");
            assert!(
                refused["how_to_proceed"]
                    .as_str()
                    .is_some_and(|how| how.contains("item 2")),
                "the refusal names the second item: {refused}"
            );
            assert_eq!(
                the_list(&jojobot).await.0,
                0,
                "dropped then {second} wrote nothing"
            );
        }

        // The pair: ticks that stand only in order land.
        capture_ok(
            &jojobot,
            CaptureArgs {
                tick: Some(TickArg {
                    entry: lawn.clone(),
                    act: "dropped".into(),
                }),
                provenance: Some("testimony".into()),
                ..capture_args("list:homer-chores", "not the lawn")
            },
        )
        .await;
        capture_ok(
            &jojobot,
            ticking(&[(&lawn, "undone"), (&lawn, "done")], None),
        )
        .await;
        capture_ok(&jojobot, ticking(&[(&car, "done"), (&car, "undone")], None)).await;
        let (ticks, states) = the_list(&jojobot).await;
        assert_eq!(ticks, 5);
        assert_eq!(states, ["wash the car:open", "mow the lawn:done"]);
    }
    /// **A single capture under a request id wears the class of the store error
    /// that refused it**, as it does without one: a rule the store enforces is a
    /// `change`, an outage is a `retry`, and damage is a `person`. The id changes
    /// none of the three. Paired in one case so a build that answered every cause
    /// the same word would not pass.
    #[tokio::test]
    async fn a_capture_under_an_id_wears_the_class_of_the_store_error() {
        use crate::memory::testing::{Cause, ensure};
        for (cause, word) in [
            (Cause::Outage, "retry"),
            (Cause::Refusal("a constraint"), "change"),
            (Cause::Damage("a row edited by hand"), "person"),
        ] {
            for id in [None, Some("single-r1")] {
                let (healthy, blind) =
                    healthy_and_down(Down::WritesAfter(0, Default::default(), cause));
                ensure(&healthy, "person:homer").await;
                let call = blind.capture(Parameters(CaptureArgs {
                    request_id: id.map(Into::into),
                    ..capture_args("person:homer", "likes donuts")
                }));
                let answered = match id {
                    Some(id) => {
                        let scope =
                            jojobot_domain::request::Scope::new(jojobot_domain::request::Request {
                                bot: jojobot_domain::memory::EntityId("bot:gamma".into()),
                                id: jojobot_domain::request::RequestId::parse(id)
                                    .expect("a valid id"),
                                verb: "capture".into(),
                                digest: "digest".into(),
                            });
                        jojobot_domain::request::within(scope, call).await
                    }
                    None => call.await,
                };
                let said = match answered {
                    Ok(answer) => json_of(&answer)["fix_by"].clone(),
                    Err(error) => error.data.expect("a stamped error")["fix_by"].clone(),
                };
                assert_eq!(said, word, "{id:?} under {word}");
            }
        }
    }
}

mod admission;
#[cfg(test)]
mod capacity_cases;
#[cfg(test)]
mod due_cases;
#[cfg(test)]
mod notes_cases;
#[cfg(test)]
mod refusal_cases;
