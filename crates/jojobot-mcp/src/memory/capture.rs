//! `capture` — Remember one fact about an entity, with its provenance, at
//! most one edge, and — when it was derived from another claim rather than
//! from an entity — the claim it traces to.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

use std::collections::BTreeMap;

use super::clauses::{happened_at_clause, stale_after_clause};
pub(crate) mod descriptions;

use super::*;

/// **A tick on a list's entry**: which entry, and what was done to it.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub(crate) struct TickArg {
    /// The address of the entry, `list:packing#f2`, exactly as `recall` serves it
    /// under `entries`. It must be an active entry of the list the capture is on.
    pub(crate) entry: String,
    /// One of `done`, `undone`, `rotated` or `dropped`. `done` does what the
    /// list's `tick` setting says: a `sink` list keeps the entry in view at the
    /// bottom, a `leave` list takes it out of the open view, and a `back` list
    /// turns it to the end, still open. `undone` brings a done or dropped entry
    /// back, but never to undo a turn on a `back` list. `rotated` is a turn, for a
    /// `back` list only.
    /// `dropped` says the entry no longer applies, and it never reads as done.
    /// **A tick is refused when it changes nothing, or when the list cannot take
    /// it**: `undone` on an open entry, `done` on an entry that is already done,
    /// `rotated` on a list that is not `back`, and any act but `undone` on a
    /// dropped entry. The refusal names the act that lands instead.
    pub(crate) act: String,
}

/// **One entry of a batch**: a bare string is the entry's words, and an object
/// adds what a single entry can carry beside its words.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub(crate) enum EntryItem {
    /// The entry's words.
    Text(String),
    /// The entry's words, with its own details or its own edge, so a checklist
    /// step can link to a piece of work.
    Full {
        /// The entry's words, one line, as `content` is for a single entry.
        content: String,
        /// The description under the entry, as `details` is for a single entry.
        #[serde(default)]
        details: Option<String>,
        /// This entry's edge shape, as `shape` is for a single entry.
        #[serde(default)]
        shape: Option<String>,
        /// The entity this entry's edge points at, as `object` is for a single entry.
        #[serde(default)]
        object: Option<String>,
    },
}

/// The most items one batch carries. Fifty entries or ticks answer with a
/// receipt of about four kilobytes, far inside the answer ceiling.
pub(crate) const BATCH_CAP: usize = 50;

/// **The refusal for a key sent in both bags.** A key is one of the claim's own
/// fields or a setting on its thing, never both.
pub(crate) fn named_in_both(
    sets: &BTreeMap<String, String>,
    fields: &BTreeMap<String, String>,
) -> Option<MemoryError> {
    let key = sets.keys().find(|key| fields.contains_key(*key))?;
    Some(MemoryError::InvalidFact(format!(
        "'{key}' is named in both `fields` and `sets`. A key is one of the claim's \
         own fields or a setting on its thing, never both: send it in one"
    )))
}

/// **The refusal for a key sent in two spellings that differ only in the space around them.**
/// It reads the keys as sent: after they are trimmed, one of the two values is gone.
pub(crate) fn sent_padded_twice(
    bags: [Option<&BTreeMap<String, String>>; 2],
) -> Option<MemoryError> {
    let mut seen = BTreeMap::new();
    let key = (bags.into_iter().flatten().flat_map(BTreeMap::keys)).find(|key| {
        seen.insert(key.trim(), *key)
            .is_some_and(|sent| sent != *key)
    })?;
    Some(MemoryError::InvalidFact(format!(
        "'{}' is sent twice, with and without space around it. A key is its name without that \
         space: send it once",
        key.trim()
    )))
}

/// Arguments to `capture`.
#[derive(Debug, Clone, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct CaptureArgs {
    // The accepted input preserves omitted keys and explicit nulls for core construction.
    /// The entity the claim is on — any `kind:slug` id (a bare handle is read
    /// as a person), or `<collection>/<N>` for the member of a numbered
    /// collection holding the number N. **It must already exist**: a subject jojobot doesn't know
    /// comes back with candidates and nothing is written. Create it with
    /// `add_entity` first if it is genuinely new.
    pub(crate) subject: String,
    /// The crisp claim to remember — single line, no line breaks. Put the rest in
    /// `details`.
    ///
    /// Write `@kind:slug` to link to something that already exists, e.g.
    /// `@person:milhouse` — stored as the name that does not move, served as the
    /// handle that thing wears today, even after a rename.
    /// Use `@<collection>/<N>` to link the member holding N; a missing number
    /// is refused with the numbers held.
    /// Text inside backticks or a fenced block is literal: a handle there is
    /// kept as written and never becomes a link.
    ///
    /// A claim too big to be read back whole in one answer is refused with nothing
    /// written: shorten it, split it into claims that each say one thing, or keep
    /// the long text on a document (`put_document`) and write a pointer claim.
    ///
    /// Required for one claim. Leave it off when you send `entries` or `ticks`.
    #[serde(default)]
    pub(crate) content: String,
    /// Nuance, the why, merge notes — the description under the claim. It may
    /// hold paragraph breaks and reads back with every one; the claim above
    /// it stays one line. Carries `@kind:slug` mentions exactly as `content`
    /// does.
    #[serde(default)]
    pub(crate) details: Option<String>,
    /// `testimony` (the operator said it), `observation` (you read it in a system
    /// of record) or `inference` (you derived it). Defaults to `inference`:
    /// anything not tied to the operator's words is a hypothesis.
    ///
    /// **`observation` must say where it was read** — the field `read_from`
    /// naming the system, and `read_ref` for what was read there if you have
    /// one. Without it the call is refused, because a claim that reads back
    /// settled and cannot be gone back to is worse than one filed as a guess.
    ///
    /// **What another bot instructed or decided within its own remit is an
    /// `observation` read from it** — `read_from` its handle, `read_ref` the
    /// message id, read back settled and never naming the operator — **but a
    /// world fact a bot only reported is not covered** and stays `inference`
    /// until you read it at its own source.
    #[serde(default)]
    pub(crate) provenance: Option<String>,
    /// `settled` or `open` — **how sure anyone is**, which is a different
    /// question from `provenance`'s *who backs it*.
    ///
    /// Leave it off and it follows the provenance: the operator's word is
    /// `settled`, a claim you worked out is `open`. Set it only when the two
    /// come apart — and the case that matters is **the operator saying
    /// something first-hand and hedging it**: that is
    /// `provenance: testimony` with `standing: open`.
    ///
    /// **Declared on honour, exactly as `provenance` is.** Nothing here asks
    /// you to confirm a standing. `update_fact` is where the gate sits, on two
    /// moves of an EXISTING claim: anything to `testimony`, and an open
    /// standing to `settled`, which takes a `receipt`.
    #[serde(default)]
    pub(crate) standing: Option<String>,
    /// **The day the claim was MADE**, `YYYY-MM-DD` — the day it was said,
    /// decided or worked out. Defaults to the day your run is in.
    ///
    /// Not the day the thing happened: that is `happened_at`, and it is
    /// separate because one field answering both is how a vague answer becomes
    /// an invented date.
    ///
    /// **Naming a day that differs from your run's stated day is never
    /// refused** — the receipt carries `recorded_at_note`, one sentence
    /// naming both days, so a sitting acting out a different period does not
    /// silently record under the wrong one by mistake.
    #[serde(default)]
    pub(crate) recorded_at: Option<String>,
    // Described by attribute, not a doc comment: the defining clause is shared
    // with `update_fact` (see `memory::clauses`) and a doc comment cannot take it.
    #[schemars(description = concat!(
        happened_at_clause!(),
        "\n\n",
        "⛔️ **Leave it off unless you were told a day.** *Over the summer* is not\n",
        "a day: a claim that says nothing about when the thing happened is a\n",
        "complete claim, and approximating one puts a date nobody stated on a\n",
        "claim that may carry the operator's own authority. **jojobot never\n",
        "fills this in.**"
    ))]
    #[serde(default)]
    pub(crate) happened_at: Option<String>,
    /// **The far end, when the thing happened is a stretch of days rather
    /// than one** — a festival, a course — `YYYY-MM-DD`. Send it alongside
    /// `happened_at`, which is the start; an end with no start names a span
    /// nobody can read.
    #[serde(default)]
    pub(crate) happened_through: Option<String>,
    #[doc = descriptions::thought_shape!()]
    #[serde(default)]
    pub(crate) shape: Option<String>,
    /// The entity the edge points at, as `kind:slug`. **It must already exist**,
    /// exactly as `subject` must — an edge into a node nobody else references is
    /// how a cross-entity question quietly starts coming back empty. **A list
    /// entry whose `content` mentions exactly one thing links it without
    /// `object`; send `object` when it mentions several.**
    #[serde(default)]
    pub(crate) object: Option<String>,
    /// **The claim this one was derived from**, as its address
    /// (`kind:slug#local-id`), when it was derived from another claim rather
    /// than from an entity. An edge's object is an entity; this is not an
    /// edge, because a claim has no entity to point at when what it came from
    /// is itself a claim.
    #[serde(default)]
    pub(crate) derived_from: Option<String>,
    #[doc = descriptions::fields!()]
    #[serde(default)]
    pub(crate) fields: Option<std::collections::BTreeMap<String, String>>,
    /// **What this claim sets on its thing**, as key/value pairs: the keys that
    /// are properties of the thing the claim is about, apart from `fields`, which
    /// are the claim's own. One call records the claim and sets the thing. A key
    /// belongs to one of the two for as long as this claim holds it, so a key
    /// named here and in `fields` is refused, and a key the claim already holds
    /// in the other is refused with the way to move it. A key that only labels
    /// the claim (`read_from`, `read_ref`, `starred`, `subject`, `purpose`,
    /// `recorded_by`) is never a property of the thing and is refused here by name.
    /// The keys that make a thing fall due act on it only when sent here. A list
    /// key (`depends_on`) changes by its items with `sets_add` and `sets_remove`:
    /// its whole value sent here replaces what another session added. A `depends_on`
    /// is written on the work that waits and read from both ends: the work it
    /// names carries `needed_by`. A blank
    /// value takes its key off the thing, except on a key a declared type holds
    /// as a list, which an emptied list leaves holding an empty list, and on a
    /// view's declaration keys (`selects`, `answers_type`, `follow_shape`,
    /// `follow_relation`, `follow_direction`, `follow_fits_type`), which keep a
    /// blank. `update_fact`'s `clear_fields` on the claim that backs a key
    /// (`recall` with `backing: true` names it) takes the key off the thing; on any
    /// other claim it takes the key off that claim only. Setting `status` to `now` on work your bot owns
    /// also points your bot's `working_on` at it.
    /// A write whose status words could not be read from `topic:instance` still lands. Its receipt names each step it could not work out under `reads_left.not_worked_out`: `due_on`, `working_on_fill` or `status_word_note`, with the read named `instance_fields`.
    ///
    /// **A container numbers what it holds** when its `sets` carries `numbers_by`
    /// naming a key, `{numbers_by: "number"}`. Every thing under it, at any depth,
    /// that sets that key holds a whole number no other holds, and keeps it after
    /// it is archived. Number a member in its own `sets` (`{number: "32"}`) and
    /// recall it by the container's handle, a slash and the number
    /// (`topic:all-rules/32`). The container's own recall says its `next_number`,
    /// and a number already held is refused naming its holder and the free number.
    #[serde(default)]
    pub(crate) sets: Option<std::collections::BTreeMap<String, String>>,
    /// **Items to add to a list key on the thing**, as key/value pairs where the
    /// value is the items, separated by commas: `{depends_on: "work:gamma"}`.
    /// Accepted only for a key declared a list. The thing's current value is read
    /// inside this call and the items are appended to the end, in the order sent;
    /// an item it already holds is not added twice, and every other item stays
    /// where it was, so nothing is resent. A handle that names nothing is refused
    /// with the nearest handles, as under `sets`. The answer is stored as an
    /// ordinary whole value. Naming the same key in `sets` is refused.
    #[serde(default)]
    pub(crate) sets_add: Option<std::collections::BTreeMap<String, String>>,
    /// **Items to take off a list key on the thing**, in the form `sets_add`
    /// takes. The rest of the list stays where it was. An item the list does not
    /// hold is no error, and neither is a handle that no longer names anything,
    /// so a reference to a thing that is gone can come off. With `sets_add` in one
    /// call, the removals are applied first.
    #[serde(default)]
    pub(crate) sets_remove: Option<std::collections::BTreeMap<String, String>>,
    /// The entities this claim touches, as `kind:slug` — **each must already
    /// exist**, exactly as `subject` must.
    ///
    /// These are links whose MEANING is deliberately not recorded: the pointer
    /// is real and searchable, and what the connection was is left unsaid
    /// rather than guessed. That is why they are not `about` edges — `about`
    /// asserts the claim is about that entity, and this only admits that it
    /// touches it.
    #[serde(default)]
    pub(crate) refs: Option<Vec<String>>,
    #[doc = descriptions::check_in!()]
    #[serde(default)]
    pub(crate) check_in: Option<String>,
    // Described by attribute for the reason `happened_at` is.
    #[schemars(description = concat!(
        stale_after_clause!(),
        "\n\n",
        "Optional, and most claims never carry one. **The claim does not stop being\n",
        "true, it stops being trusted.** **A claim carrying no day made no\n",
        "promise**, which is neither fresh nor stale."
    ))]
    #[serde(default)]
    pub(crate) stale_after: Option<String>,
    /// **Why this claim is settled**, when you declare `settled` on an
    /// inference. Exactly one of two shapes: `check`, what was checked, written
    /// so another agent can run it again; or `confirmed`, the operator said so,
    /// as `{on: YYYY-MM-DD, at: a message id or the session}`. Never required
    /// here: a capture is not a promotion. Provenance stays what you declared.
    #[serde(default)]
    pub(crate) receipt: Option<super::receipt::ReceiptArg>,
    /// **The address of a thought to drop, when this capture is what fills
    /// the last free slot in a thing's own room** — the capped set of live
    /// thoughts `thought_capacity` bounds; see `shape`, above, for what
    /// makes a claim one. `kind:slug#local-id`,
    /// exactly as `recall` serves one. Archived in the SAME act as the
    /// claim lands — never a separate call — because a drop with
    /// nothing yet written in its place is a state the room must never
    /// reach. Ignored when the room this write would join is not full:
    /// naming one costs nothing until it is actually spent. Requires
    /// `drop_because`.
    #[serde(default)]
    pub(crate) drop: Option<String>,
    #[doc = descriptions::thought_drop_because!()]
    #[serde(default)]
    pub(crate) drop_because: Option<String>,
    /// **Where a new entry goes on a list**, when `subject` is a thing of kind
    /// `list`: the address of an entry the new one follows
    /// (`list:packing#f2`, exactly as `recall` serves it), or the word `first`
    /// for the front or `last` for the end. Absent means the end. The server mints each entry's
    /// order key, so there is no number to pick.
    /// Refused on any subject that is not a list, and refused when the address is
    /// not an open entry of this list; the refusal says what to send instead.
    #[serde(default)]
    pub(crate) after: Option<String>,
    /// **Tick an entry of a list**, instead of adding one: `{entry, act}`. The
    /// subject is the list. One claim lands on the list naming the entry, the
    /// act, the session and the day; the entry itself is never edited, so its
    /// words, author and provenance stay as they were. The list's own `tick`
    /// setting says what `done` does, and `recall` of the list serves the order
    /// and each entry's `state` computed from its ticks. `content` is the note
    /// that goes with the tick. The receipt's `ticked` names the entry and the
    /// act, and for an entry that points at a piece of work, `linked` says
    /// whether that work is still open: a tick says the list item is done, never
    /// that the work is, and the work's status is left as it was. A tick that
    /// changes nothing is refused, with the act that lands named in its place (see
    /// `act`). When that work could not be read, the tick still landed and the
    /// receipt carries `linked_unread` in place of `linked`: an absent `linked` is
    /// not work with no state. A retried tick
    /// under one `request_id` lands once, so a rotation never turns twice. `recall` with `ticks` true reads the
    /// ticks. Refused on any subject that is not a list, beside `after`, and for
    /// an entry that is not an active entry of the list.
    #[serde(default)]
    pub(crate) tick: Option<TickArg>,
    /// **Add many entries to a list in one call**, instead of `content`: each
    /// item is the entry's words, or an object with `content` and, if the entry
    /// needs them, `details`, `shape` and `object`. The subject is the list.
    /// Every entry is a claim of its own with its own address and shares this
    /// call's provenance and standing, and they land in the order sent: at the
    /// end, or as one run behind the entry `after` names. The receipt lists the
    /// address of each, by position.
    ///
    /// **All or nothing.** Every item is checked first,
    /// by the same rules a single entry meets; one that fails refuses the whole
    /// call, names the item by its position and writes nothing. At most 50 items
    /// a call. The entries commit together or none are written. Send `request_id`
    /// on the first call: a resend returns its first receipt and writes none twice. Not beside
    /// `content`, `tick` or `ticks`.
    #[serde(default)]
    pub(crate) entries: Option<Vec<EntryItem>>,
    /// **Tick many entries of a list in one call**, instead of `tick`: each item
    /// is `{entry, act}` exactly as `tick` takes one. The subject is the list.
    /// Each item is one tick claim, as a single tick is, and each is judged
    /// against the list as the ticks before it in the batch leave it. One item that fails refuses
    /// the whole call, names it by its position and writes nothing: that includes
    /// a tick that changes nothing, such as `done` twice on one entry with no
    /// `undone` between, which is refused whole, while `done`, `undone`, `done` in
    /// that order lands as three ticks. At most 50
    /// items a call. A retried batch under one `request_id` lands once, so a
    /// rotation never turns twice. Not beside `entries`, `tick` or `after`.
    #[serde(default)]
    pub(crate) ticks: Option<Vec<TickArg>>,
    #[doc = descriptions::thought_borrow!()]
    #[serde(default)]
    pub(crate) borrow: Option<bool>,
    #[schemars(description = concat!(crate::arguments::clauses::sid_clause!(), " Receipt: `success`, `id`, address, `derived` and warnings; the calling bot's setting_token_saving=on (off by default) tightens the optional-layer budget and keeps the receipt core; set it with capture sets on that bot and read claims with recall facts:true."))]
    #[serde(default)]
    pub(crate) sid: Option<String>,
    #[schemars(description = crate::arguments::clauses::request_id_clause!())]
    // Read by the dispatch from the raw arguments, before the verb runs; the field
    // is here so the verb publishes the argument.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) request_id: Option<String>,
    /// **The token a refusal of this write carried**, sent again to land the write anyway.
    /// A write that finishes work while what it needs is unfinished is refused with one
    /// (rule 769).
    #[serde(default)]
    pub(crate) override_token: Option<String>,
    /// **Why the write should land anyway**, sent beside `override_token`. The reason is
    /// kept on the claim.
    #[serde(default)]
    pub(crate) override_reason: Option<String>,
}

impl super::declined::AcceptsOverride for CaptureArgs {
    fn override_token(&self) -> Option<&str> {
        self.override_token.as_deref()
    }
    fn override_reason(&self) -> Option<&str> {
        self.override_reason.as_deref()
    }
}

/// Remember a fact about an entity. Returns the stored fact including the
/// address a later `update_fact` can edit it through.
impl Jojobot {
    pub(crate) fn capture_router() -> ToolRouter<Self> {
        ToolRouter::new().with_input_route((Self::capture_tool_attr(), Self::capture_with_input))
    }

    fn capture_with_input(
        &self,
        args: Parameters<CaptureArgs>,
        input: serde_json::Map<String, serde_json::Value>,
    ) -> crate::answer::routes::Answered<'_> {
        Box::pin(async move { super::Halt::settle(Box::pin(self.say(args.0, input)).await) })
    }

    #[tool]
    #[doc = descriptions::description!()]
    pub(crate) async fn capture(
        &self,
        Parameters(args): Parameters<CaptureArgs>,
    ) -> Result<Answer, McpError> {
        super::Halt::settle(Box::pin(self.say(args, Default::default())).await)
    }
}

impl Jojobot {
    /// **The bots that head the chart**: each manager something reports to that
    /// has no manager of its own. Read through the store's folded fields one
    /// thing at a time, as the chain is. **This is the stores' own definition**,
    /// archived bots included: a report held by an archived bot still makes its
    /// manager a head, as the fake and the real store read it, so the guard here
    /// and the guard inside the write cannot disagree. The reading that skips
    /// archived entities is the domain's
    /// [`jojobot_domain::log::claims::turn::chart_heads`], a different question.
    pub(crate) async fn chart_heads(&self) -> Result<Vec<EntityId>, MemoryError> {
        let mut managers = std::collections::BTreeSet::new();
        for other in self.reads.list_entities(None)? {
            let held = self.reads.fields(&other.id)?;
            if let Some(manager) = held
                .get(jojobot_domain::memory::REPORTS_TO)
                .and_then(|value| jojobot_domain::memory::manager_in(value))
            {
                managers.insert(manager);
            }
        }
        let mut heads = Vec::new();
        for manager in managers {
            if self.chain_above(&manager).await?.is_empty() {
                heads.push(manager);
            }
        }
        Ok(heads)
    }

    /// The bots above `start` on its `reports_to` chain, nearest first.
    pub(crate) async fn chain_above(&self, start: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        let mut walk = jojobot_domain::memory::ChainWalk::from(start);
        while let Some(at) = walk.at().cloned() {
            let held = self.reads.fields(&at)?;
            walk.step(
                held.get(jojobot_domain::memory::REPORTS_TO)
                    .map(String::as_str),
            );
        }
        Ok(walk.above())
    }
}

#[cfg(test)]
mod former_handle_size_tests;
#[cfg(test)]
mod retyped_subject_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod surface_tests;
