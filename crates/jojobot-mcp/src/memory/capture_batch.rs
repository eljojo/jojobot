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
/// once, and each possible-subject candidate keeps its own teaching domains.
/// Every other key of an item's answer that is not the item's own
/// ([`ITEM_OWN`]) is kept too, by one rule.
#[derive(Default)]
pub(super) struct Notes(Vec<Answer>);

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

/// A review list owns no single entity's identity or claim revision. Operational
/// notes and the teaching of an edit still belong to the whole call.
const REVIEW_MARK_OWN: &[&str] = &[
    "success",
    "id",
    "type",
    "name",
    "alternateName",
    "aliases",
    "source",
    "crm",
    "boot",
    "parent",
    "archived",
    "claim",
    "derived",
    "revision",
    "revision_note",
];

/// **The notes whose text is about the one item that earned it.** Each names that
/// item's own things, so a batch joins them all. A session that was told one
/// before is still not told again.
const SAYS_ITS_OWN_ITEM: &[&str] = &["keys_missed_note"];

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
    pub(super) fn collect(&mut self, answer: Answer) {
        self.0.push(answer);
    }

    pub(super) fn deliver(
        self,
        verb: &str,
        input: Option<&serde_json::Map<String, serde_json::Value>>,
        mut body: serde_json::Value,
        layers: Vec<crate::answer::compose::Layer>,
    ) -> Answer {
        use crate::answer::compose::Layer;
        let reviewing = verb == "update_entity";
        let item_own = move |key: &str| {
            ITEM_OWN.contains(&key) || (reviewing && REVIEW_MARK_OWN.contains(&key))
        };
        let domains = self.0.iter().flat_map(Answer::domains).collect();
        let own: std::collections::BTreeSet<_> = layers.iter().map(|layer| layer.name).collect();
        let mut others = serde_json::Map::new();
        let mut exclusions = body
            .as_object_mut()
            .expect("a batch core")
            .remove("left_out");
        for answer in &self.0 {
            let core = answer.core();
            if let Some(account) = core.get("left_out") {
                exclusions = Some(match exclusions {
                    None => account.clone(),
                    Some(held) => {
                        let mut entries = match held {
                            serde_json::Value::Array(entries) => entries,
                            entry => vec![entry],
                        };
                        let more = match account {
                            serde_json::Value::Array(entries) => entries.clone(),
                            entry => vec![entry.clone()],
                        };
                        for entry in more {
                            if !entries.contains(&entry) {
                                entries.push(entry);
                            }
                        }
                        entries.into()
                    }
                });
            }
            for (key, value) in core.as_object().expect("an item's core") {
                if key == "left_out"
                    || item_own(key)
                    || body.get(key).is_some()
                    || own.contains(key.as_str())
                {
                    continue;
                }
                match others.get_mut(key) {
                    Some(held) => fold_note(held, value),
                    None => {
                        others.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        if let Some(exclusions) = exclusions {
            body["left_out"] = exclusions;
        }
        let answer = super::receipt_core::answer(verb, input, body, layers);
        answer.with_gated_layers(domains, move |taught| {
            let mut layers: Vec<(Layer, Vec<serde_json::Value>)> = Vec::new();
            let mut teachings = Vec::new();
            let mut teaching_domains = std::collections::BTreeSet::new();
            let mut seen = std::collections::BTreeSet::new();
            for answer in &self.0 {
                let unavailable = taught
                    .iter()
                    .copied()
                    .chain(seen.iter().map(String::as_str))
                    .collect();
                let mut native = answer.eligible(&unavailable);
                let mut notes = native.take_layers();
                notes.sort_by_key(|layer| {
                    (
                        layer.kind != crate::answer::compose::Kind::Core,
                        layer.tier,
                        layer.cost,
                    )
                });
                for mut layer in notes {
                    if item_own(layer.name)
                        || own.contains(layer.name)
                        || layer.domain.as_deref().is_some_and(|domain| {
                            taught.contains(domain)
                                || (!seen.insert(domain.to_string())
                                    && !SAYS_ITS_OWN_ITEM.contains(&layer.name))
                        })
                    {
                        continue;
                    }
                    seen.extend(layer.teaching_domains().map(str::to_string));
                    if layer.slot == Some("teaching") {
                        if !teachings.contains(&layer.body) {
                            teachings.push(layer.body.clone());
                        }
                        teaching_domains.extend(layer.teaching_domains().map(str::to_string));
                        continue;
                    }
                    if let Some((held, values)) =
                        layers.iter_mut().find(|(held, _)| held.name == layer.name)
                    {
                        let domains = held
                            .teaching_domains()
                            .chain(layer.teaching_domains())
                            .map(str::to_string)
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .collect();
                        let mut body = held.body.clone();
                        if !values.contains(&layer.body) {
                            fold_note(&mut body, &layer.body);
                            values.push(layer.body.clone());
                        }
                        *held = held.clone().with_body(body).with_domains(domains);
                        held.domain = None;
                    } else {
                        let domains = layer.teaching_domains().map(str::to_string).collect();
                        layer.domain = None;
                        let body = layer.body.clone();
                        layers.push((layer.with_domains(domains), vec![body]));
                    }
                }
            }
            let mut layers: Vec<_> = layers.into_iter().map(|(layer, _)| layer).collect();
            if !teachings.is_empty() {
                layers.push(
                    Layer::core("batch_teaching", teachings.into())
                        .in_slot("teaching")
                        .with_domains(teaching_domains.into_iter().collect()),
                );
            }
            if !others.is_empty() {
                layers.push(Layer::core("item_notes", others.clone().into()).at_root());
            }
            layers
        })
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
fn marked_landed(answered: Answer, landed: Vec<serde_json::Value>) -> Answer {
    let mut body = answered.core();
    body["wrote"] = true.into();
    body["landed"] = landed.into();
    answered.with_core(body)
}

/// **The answer for a batch whose items all landed and whose last step did not**:
/// the step's own answer, with the items that landed named.
fn landed_and_unfinished(
    unfinished: Answer,
    written: &[(usize, String)],
    labels: &[String],
) -> Answer {
    let landed = written
        .iter()
        .map(|(at, address)| {
            serde_json::json!({"position": at + 1, "item": labels[*at], "address": address})
        })
        .collect();
    marked_landed(unfinished, landed)
}

/// The JSON body of an answer.
fn read_body(answered: &Answer) -> serde_json::Value {
    answered.core()
}

/// **The sentence every refusal ends with**, which the batch says once for the
/// whole call and not again for the item it names.
const NOTHING_MISSING: &str = " Nothing is missing from the store";

/// Read one pass's answer as a body, and tell a refusal from a success.
fn read_item(answered: &Answer) -> Option<String> {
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
    pub(super) async fn capture_batch(&self, args: CaptureArgs) -> Result<Answer, McpError> {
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
                    super::needs_override::capture_many_lifting(
                        &self.writes,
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
        // Items keep native candidates; the final answer owns their teaching rows.
        let mut notes = Notes::default();
        let mut plans = plans.into_iter();
        for (at, (fact, (one, _))) in facts.into_iter().zip(items).enumerate() {
            written.push((at, fact.address().to_string()));
            let answer = match plans.next() {
                Some(plan) => {
                    self.capture_receipt(
                        one,
                        true,
                        caller.clone(),
                        plan.with_record(fact, fold_behind),
                    )
                    .await?
                }
                None => {
                    let reads = super::reads_left::ReadsLeft::default();
                    let possible = match self.possible_subject_candidate(&fact, &caller).await {
                        Ok(possible) => possible,
                        Err(error) => {
                            reads.left(
                                super::reads_left::POSSIBLE_SUBJECT_NOTE,
                                "list_entities",
                                &error,
                            );
                            None
                        }
                    };
                    let mut core = serde_json::json!({});
                    reads.note(&mut core);
                    let answer = Answer::new(core, Vec::new());
                    match possible {
                        Some(possible) => possible.on_answer(answer),
                        None => answer,
                    }
                }
            };
            notes.collect(answer);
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
        let mut layers = Vec::new();
        // A carry hint spends its row only when the final selection keeps it.
        if args.ticks.is_some()
            && let Some(carry) = self
                .pending_carry_teaching_after_ticks(&subject, &caller)
                .await
        {
            layers.extend(
                crate::answer::hint_layers(
                    carry.to_string(),
                    crate::answer::compose::Tier::Medium,
                    "recall",
                )
                .into_iter()
                .map(|layer| layer.taught_once(super::list_carry::PLAN_CARRY_DOMAIN)),
            );
        }
        let changed = self.changed_on(&before, &subject).await;
        layers.extend(changed.layers());
        layers.extend(crate::answer::postcondition_layers(format!(
            "{count} {form} landed on {subject}, each its own record, in the order sent."
        )));
        let answer = notes.deliver("capture", None, body, layers);
        jojobot_domain::request::finished();
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::harness::*;
    use crate::memory::testing::*;

    #[tokio::test]
    async fn sealed_batch_a_list_store_refusal_keeps_every_entry_unwritten() {
        let (healthy, world) = handler_staged();
        ensure(&healthy, "list:alpha").await;
        let failing = handler_on(&world.over(FailsFromCommit::wrapping(1)));
        let answered = failing
            .capture(Parameters(CaptureArgs {
                entries: Some(vec![
                    EntryItem::Text("alpha".into()),
                    EntryItem::Text("beta".into()),
                    EntryItem::Text("gamma".into()),
                ]),
                ..capture_args("list:alpha", "")
            }))
            .await;
        assert!(
            answered.is_err() || json_of(&answered.unwrap())["wrote"] != true,
            "the refused group is not answered as landed"
        );
        assert!(
            world
                .reads
                .recall(&EntityId("list:alpha".into()))
                .await
                .unwrap()
                .is_empty(),
            "a store refusal leaves no entry from its call"
        );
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
        let jojobot = handler_with_mentions();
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
            let parts = jojobot_domain::request::Ledger::parts(
                &ledger,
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
        let parts = jojobot_domain::request::Ledger::parts(
            &ledger,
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

    /// **A resumed batch says which check it did not make.** Its entries were
    /// written by the cut call, so the resume checks each for a wrong subject,
    /// and a listing that fails is named on the receipt (rule 130). Each
    /// listing the resume makes fails once in turn, over its own cut batch.
    #[tokio::test]
    async fn sealed_batch_a_resumed_group_says_a_failed_listing_on_its_receipt() {
        let mut said = false;
        for failing_listing in 0..12 {
            let (healthy, world) = crate::harness::handler_staged();
            let ledger = world.requests();
            let healthy = healthy.with_requests(ledger.clone());
            ensure(&healthy, "bot:otto").await;
            ensure(&healthy, "list:alpha").await;
            ensure(&healthy, "thing:the-furnace").await;
            capture_ok(
                &healthy,
                CaptureArgs {
                    sets: Some([("runs_out".into(), "2026-11-01".into())].into()),
                    ..capture_args("list:alpha", "the list runs out in november")
                },
            )
            .await;
            let failing = crate::harness::handler_on(&world.over(FailsFromCommit::wrapping(2)))
                .with_requests(ledger.clone());
            let args = serde_json::json!({
                "subject": "list:alpha",
                "entries": ["The furnace's service is due in March"],
                "sets": {"ended": "2026-10-20"}, "request_id": "listing-alpha",
            });
            let cut = served(&failing, "capture", args.clone()).await;
            assert_eq!(cut["wrote"], true, "{cut}");

            let listings = std::sync::atomic::AtomicUsize::new(0);
            let blind = crate::harness::handler_on(&world)
                .with_reads(world.reads.clone().with_read_fault(move |asked| {
                    let fails = asked == "list_entities"
                        && listings.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                            == failing_listing;
                    match fails {
                        true => Err(MemoryError::Store("a read fails".into())),
                        false => Ok(()),
                    }
                }))
                .with_requests(ledger.clone());
            let finished = served(&blind, "capture", args).await;
            if finished["finished_a_cut_batch"]["already_written"] != 1 {
                continue;
            }
            let noted = finished.get("possible_subject_note").is_some();
            let left = finished["reads_left"]["not_worked_out"]
                .to_string()
                .contains("possible_subject_note");
            assert!(
                noted || left,
                "listing {failing_listing} failed and the receipt neither notes nor says it did \
                 not check: {finished}"
            );
            said |= left;
        }
        assert!(said, "no failed listing reached the check");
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
        let world = jojobot_adapters::testing::TestStore::open(store.pool()).await;
        world
            .writes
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
            crate::MemoryPorts {
                reads: world.reads.clone(),
                writes: world.writes.clone(),
                sessions: world.mail.door("sessions"),
                counting: Arc::new(jojobot_adapters::counting::Counting::new(
                    world.mail.door("sessions"),
                    jojobot_domain::clock::Clock::Real,
                )),
            },
            Arc::new(SpySearch::default()),
            Arc::new(
                jojobot_domain::log::mail::Mail::over_log(
                    world.writer().family_port(),
                    jojobot_domain::clock::Clock::Real,
                )
                .serialised_by(world.writer().serial()),
            ),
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
    async fn handler_with_ledger() -> (Jojobot, Arc<jojobot_domain::request::Ledger>) {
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
        let first_contact = jojobot
            .capture(Parameters(capture_args("person:marge", "plays go")))
            .await
            .expect("the first capture answers");
        delivered(&jojobot, first_contact, Some(TEST_SID), "capture").await;

        let first = jojobot
            .capture(Parameters(entries_of(&["call marge", "email marge"], None)))
            .await
            .expect("the batch answers");
        let first = delivered(&jojobot, first, Some(TEST_SID), "capture").await;
        assert!(
            first["possible_subject_note"]
                .as_str()
                .is_some_and(|note| note.contains("person:marge")),
            "the batch names the person its items name: {first}"
        );
        assert_eq!(note_paragraphs(&first), 1, "once, not once for each item");

        let repeat = jojobot
            .capture(Parameters(entries_of(&["phone marge", "text marge"], None)))
            .await
            .expect("the batch answers");
        let repeat = delivered(&jojobot, repeat, Some(TEST_SID), "capture").await;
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
                let (healthy, blind) = healthy_and_down(Down::WritesAfter(0, cause));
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
