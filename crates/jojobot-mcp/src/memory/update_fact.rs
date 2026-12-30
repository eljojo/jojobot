//! `update_fact` — Correct an addressed fact in place — the source, never an addendum.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

use jojobot_domain::memory::text_edit::{TextEdit, TextField};

use super::clauses::{happened_at_clause, stale_after_clause};
use super::written::trimmed_keys;
mod descriptions;

use super::*;

/// Arguments to `update_fact`.
#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct UpdateFactArgs {
    // The accepted input preserves omitted keys and explicit nulls for core construction.
    /// The claim's global address, `kind:slug#local-id` — as `recall`
    /// returned it. **A claim cannot change subject:** to move one filed on the
    /// wrong thing, capture it on the right one, re-sending its dates, `fields`, `sets` and
    /// edge, with `derived_from` naming this claim, then archive this one.
    pub(crate) address: String,
    /// Replacement claim.
    ///
    /// Write `@kind:slug` to link to something that already exists, e.g.
    /// `@person:milhouse` — stored as the name that does not move, served as the
    /// handle that thing wears today, even after a rename.
    /// Use `@<collection>/<N>` to link the member holding N; a missing number
    /// is refused with the nearest numbers held.
    /// Text inside backticks or a fenced block is literal: a handle there is
    /// kept as written and never becomes a link.
    ///
    /// An edit that would grow the claim past what one answer can read back whole
    /// is refused with the claim unchanged: shorten it, split it into claims
    /// that each say one thing, or keep the long text on a document (`put_document`)
    /// and write a pointer claim. An edit that does not grow it is allowed, so a
    /// claim already too big can be shortened.
    #[serde(default)]
    pub(crate) content: Option<String>,
    /// Replacement details; pass an empty string to clear them. They may hold
    /// paragraph breaks and read back with every one. Carries `@kind:slug`
    /// mentions exactly as `content` does. **With `status: archived` they are the
    /// reason**: the record keeps it as `archive_reason` and its own details stay.
    #[serde(default)]
    pub(crate) details: Option<String>,
    /// **The day this claim was MADE**, `YYYY-MM-DD` — the day it was said,
    /// decided or worked out. Left alone when omitted — it keeps the
    /// day of the claim it replaces, exactly as any field this patch does
    /// not name.
    ///
    /// **Give this when the correction itself was made on a different day
    /// than the one already on the claim — never the day you happen to be
    /// typing.** Rewriting content with no date given leaves the ORIGINAL day
    /// on the claim, permanently: a correction made months later would
    /// otherwise read back as if it had been made on the original day
    /// forever.
    ///
    /// **Naming a day that differs from your run's stated day is never
    /// refused** — the receipt carries `recorded_at_note`, one sentence
    /// naming both days, so a sitting acting out a different period does not
    /// silently record under the wrong one by mistake.
    #[serde(default)]
    pub(crate) recorded_at: Option<String>,
    // Described by attribute, not a doc comment: the defining clause is shared
    // with `capture` (see `memory::clauses`) and a doc comment cannot take it.
    #[schemars(description = concat!(
        happened_at_clause!(),
        "\n\n",
        "**Learning it late is ordinary**: a claim written when nobody knew the\n",
        "day gains one here. Leaving it off keeps whatever the claim says, like\n",
        "every other field this patch does not name."
    ))]
    #[serde(default)]
    pub(crate) happened_at: Option<String>,
    /// **Take the happened-on day off**, leaving a claim that says nothing
    /// about when the thing happened.
    ///
    /// Its own flag, because an absent `happened_at` means the patch does not
    /// mention it. **This is the repair for a day somebody approximated** — the
    /// guess comes off rather than being replaced by another guess.
    #[serde(default)]
    pub(crate) clear_happened_at: Option<bool>,
    /// **The far end**, `YYYY-MM-DD`, when the thing happened is a stretch of
    /// days rather than one. Leaving it off keeps whatever the claim says.
    #[serde(default)]
    pub(crate) happened_through: Option<String>,
    /// **Take the far end off**, leaving a single-day claim (or an undated
    /// one, alongside `clear_happened_at`) rather than a span.
    #[serde(default)]
    pub(crate) clear_happened_through: Option<bool>,
    #[doc = descriptions::status!()]
    #[serde(default)]
    pub(crate) status: Option<String>,
    /// `testimony`, `observation` or `inference`. Moving a claim TO `testimony`
    /// needs `confirmed_by_user` whichever value it held: a claim you read
    /// somewhere is not a step towards the operator having said it. An
    /// `observation` must carry `read_from`, here as at capture — and **taking
    /// the source off a claim that stays an observation is refused for the same
    /// reason**, because both leave a machine read of a system nobody named.
    /// A claim that already carries one does not have to name it again.
    ///
    /// A session that wrote a claim keeps its provenance when it rewrites the
    /// words and sends none, and any session keeps an inference's. Another
    /// session rewriting an observation's words must restate its provenance,
    /// even when unchanged. An edit that leaves the words alone keeps it,
    /// unless it moves a due day.
    #[serde(default)]
    pub(crate) provenance: Option<String>,
    /// `settled` or `open`. **Moving a claim that is ALREADY open to settled
    /// requires a `receipt`**, and is refused without one. Reopening is free,
    /// and takes the receipt off the claim; the claim's history keeps it.
    ///
    /// That is the whole of the gate: it is on this promotion, not on
    /// declaring a standing. A fresh `capture` may state `settled` and is
    /// taken at its word, the way it is taken at its word about provenance.
    ///
    /// Settling never changes provenance: a settled inference reads back as an
    /// inference, with its receipt. When the operator hedged a claim and no
    /// longer does, settle it with the `confirmed` receipt and leave provenance
    /// alone; the claim was theirs from the start.
    #[serde(default)]
    pub(crate) standing: Option<String>,
    /// Required to promote an EXISTING claim to testimony (inference or
    /// observation alike). Set it only when the operator has actually
    /// confirmed the claim. Nothing else is gated on it — a fresh `capture`
    /// declares its provenance and its standing on honour. Settling an open
    /// claim takes a `receipt` instead, and this flag does not settle it.
    ///
    #[doc = descriptions::confirmation_is_trusted!()]
    #[serde(default)]
    pub(crate) confirmed_by_user: Option<bool>,
    /// **Why this claim is settled**, required to move an open claim to
    /// `settled`. Exactly one of two shapes: `check`, what was checked, written
    /// so another agent can run it again; or `confirmed`, the operator said so,
    /// as `{on: YYYY-MM-DD, at: a message id or the session}`. It records that a
    /// check ran or that the operator confirmed; it never runs the check, and it
    /// never changes who backs the claim.
    #[serde(default)]
    pub(crate) receipt: Option<super::receipt::ReceiptArg>,
    /// The shape of an edge to attach: `location` · `membership` · `attendance` ·
    /// `about` · `connection` (a link is there and how it relates was not
    /// recorded). Requires `object`; neither works alone. Every read and write
    /// receipt serves the same shape word that a write takes.
    #[serde(default)]
    pub(crate) shape: Option<String>,
    /// The entity the edge points at, as `kind:slug`. **It must already exist** —
    /// `add_entity` first if it is genuinely new.
    #[serde(default)]
    pub(crate) object: Option<String>,
    /// **Fields to set**, as key/value pairs. Each key named is written; a key
    /// the claim already carries and this does not name is left alone, so an
    /// edit reaches one field without restating the rest.
    ///
    /// A field you set that equals what jojobot ships as its default today is
    /// stored exactly as you sent it either way, and the receipt's echoes_defaults
    /// names which key that was.
    #[serde(default)]
    pub(crate) fields: Option<std::collections::BTreeMap<String, String>>,
    /// **Fields to set on the thing this claim is about**, as key/value pairs,
    /// apart from `fields`, which are the claim's own. **Naming under `sets` a
    /// key the claim holds as its own field MOVES it to the settings in this
    /// call**, with the value you send, and the receipt says it moved. The other
    /// way is two calls: a setting named under `fields` is refused, so take it
    /// off with `clear_fields`, then write it under `fields`. A key that only
    /// labels the claim is never a
    /// property of the thing and is refused here by name. The keys that make a
    /// thing fall due act on it only when sent here. A list key (`depends_on`)
    /// changes by its items with `sets_add` and `sets_remove`: its whole value
    /// sent here replaces what another session added. Setting `status` to `now`
    /// on work your bot owns also points your bot's `working_on` at it.
    #[serde(default)]
    pub(crate) sets: Option<std::collections::BTreeMap<String, String>>,
    /// **Items to add to a list key on the thing this claim is about**, as
    /// key/value pairs where the value is the items, separated by commas:
    /// `{depends_on: "work:gamma"}`. Accepted only for a key declared a list. The
    /// thing's current value is read inside this call, whichever claim wrote it,
    /// and the items are appended to the end, in the order sent; an item it
    /// already holds is not added twice and every other item stays where it was.
    /// A handle that names nothing is refused with the nearest handles. The answer
    /// is stored as an ordinary whole value. Naming the same key in `sets` is
    /// refused, and so is sending this beside `after`.
    #[serde(default)]
    pub(crate) sets_add: Option<std::collections::BTreeMap<String, String>>,
    /// **Items to take off a list key on the thing this claim is about**, in the
    /// form `sets_add` takes. The rest of the list stays where it was. An item the
    /// list does not hold is no error, and neither is a handle that no longer names
    /// anything, so a reference to a thing that is gone can come off. With
    /// `sets_add` in one call, the removals are applied first.
    #[serde(default)]
    pub(crate) sets_remove: Option<std::collections::BTreeMap<String, String>>,
    /// **Fields to remove**, by key. A blank value in `fields` takes the key off
    /// the thing too, but the claim keeps the blank; this argument takes the key
    /// off the claim as well. A declared list key and a view's declaration keys
    /// keep a blank, so this argument is how they come off.
    ///
    /// **It takes the key off the thing as well as off the claim**, whichever
    /// bag holds it, so this is the way to take a key off a thing. Send it to
    /// the active claim that carries the key: `recall` the thing with
    /// `backing` true and the key names that claim. A clear sent to a claim that
    /// carries the key but does not back it takes the key off that claim only: the
    /// thing keeps the value the backing claim holds, and the receipt says so.
    /// A counter key names none,
    /// because its total has no single claim behind it: `recall` with
    /// `history` set to the key lists the claims that wrote it, oldest first,
    /// and `history_most` widens the list when its count says more exist.
    /// Clearing the key on one of them takes the whole total off the thing.
    ///
    /// To move a value to another key, send the new key in `sets` (or in `fields`
    /// for a key of the claim itself) and `clear_fields` with the old one in the
    /// same call.
    #[serde(default)]
    pub(crate) clear_fields: Option<Vec<String>>,
    // Described by attribute for the reason `happened_at` is.
    #[schemars(description = stale_after_clause!())]
    #[serde(default)]
    pub(crate) stale_after: Option<String>,
    /// **Take the day off**, leaving a claim that makes no promise about how
    /// long it stays good. Its own flag, because leaving it alone and removing
    /// it are two different edits.
    #[serde(default)]
    pub(crate) clear_stale_after: Option<bool>,
    /// **The claim this one was worked out from**, as its address
    /// `kind:slug#local-id`.
    ///
    /// **Lineage is learned late**, so it is set here as well as at capture: a
    /// claim is often written before anybody notices what it rests on. The
    /// named claim must exist.
    #[serde(default)]
    pub(crate) derived_from: Option<String>,
    /// **Take the lineage pointer off.** Its own flag, because leaving it alone
    /// and removing it are two different edits.
    #[serde(default)]
    pub(crate) clear_derived_from: Option<bool>,
    /// **Mark this claim as standing for the claims named here**, each as
    /// its address `kind:slug#local-id`. A synthesis, not a citation: the
    /// named claims stay exactly as they are — active, readable, untouched —
    /// and `recall` returns them with `stood_for: true`. A write
    /// replaces the whole set. Every named address must already exist;
    /// naming this claim's own address, or the same address twice, is
    /// refused — and so is an empty set (clear the mark instead) or a claim
    /// that already stands for others, because a shape cannot name a shape.
    #[serde(default)]
    pub(crate) stands_for: Option<Vec<String>>,
    /// **Take the mark off**, leaving an ordinary claim that stands for
    /// nothing. Its own flag, because leaving it alone and removing it are
    /// two different edits.
    #[serde(default)]
    pub(crate) clear_stands_for: Option<bool>,
    #[schemars(description = concat!(
        "**Take the edge off**, leaving a claim that points at nothing. An edit ",
        "that names neither `shape` nor `object` leaves the edge alone. When ",
        "correcting the wording of the same claim, clear its edge only if that ",
        "edge no longer describes the corrected claim. ",
        crate::memory::clauses::claim_change_rule!(),
    ))]
    #[serde(default)]
    pub(crate) clear_edge: Option<bool>,
    /// **Keep this claim exactly as it stands — the designed way to bump when
    /// it was last touched without changing anything else.** Worth reaching
    /// for on a thought (`capture`'s `connection` on your own bot handle):
    /// one nobody touches for long enough goes quiet on its own, and this is
    /// how you say, on purpose, that one still matters. A quiet thought is
    /// outside the room's count, so keeping it into a full room is refused
    /// like a new thought, until a live thought is archived. The one call
    /// this verb refuses when nothing else is named: naming no change at all
    /// is refused unless this is `true`, and this is refused if anything
    /// else here would actually change the claim. There is no partial keep —
    /// it is this alone, or an ordinary edit naming what changes.
    #[serde(default)]
    pub(crate) keep: Option<bool>,
    /// **Words to find in the claim's text, to change just that part.** Send it
    /// with `replace` and `field`, and nothing else of the text has to be sent
    /// back. The match is exact, case-sensitive and byte for byte; no pattern.
    /// The words have to occur exactly once in the text as it stands now:
    /// none, or more than one, is refused naming the count, and nothing is
    /// written. Not combined with a whole `content` (or `details`) for the
    /// same field; the other field may be sent. Works with `expected_revision`
    /// and without it.
    #[serde(default)]
    pub(crate) find: Option<String>,
    /// **The words that take the place of `find`.** An empty string deletes
    /// them. Sent with `find`, never alone.
    #[serde(default)]
    pub(crate) replace: Option<String>,
    /// **Which text `find` searches: `content` or `details`.** Required with
    /// `find`, and no default, so the edit never lands on the wrong text by
    /// being left out. The receipt's `text_edit` says what was taken out, what
    /// was put in, and the bytes before and after.
    #[serde(default)]
    pub(crate) field: Option<String>,
    /// **Move an entry of a list: `first`, `last`, or the address of the open
    /// entry it should follow**, as `recall` serves it under `entries`. The entry
    /// reads where you put it until it is next ticked; then the list goes on as
    /// its `tick` setting says (a rotation turns, a checklist sinks the done).
    /// Only an open entry moves, and only behind an open one: a done entry sits
    /// where it was done, and a dropped one is out of view. Refused, with nothing
    /// written, and the refusal says what to send instead. The server mints the place
    /// (`order`, `held_turn`, `held_since`); a caller never sends them.
    ///
    /// **Move a section: the address of the section it should follow**, `kind:slug#local-id`
    /// of a live section of the same document. The section goes right behind it,
    /// with every chunk that carries it on. The blank lines in front of a section
    /// that now follows a different section are written (the moved one, the one
    /// after it and the one that closes the gap it left), and no section's
    /// words are.
    /// Refused, with nothing written, when this claim is not a live section of a
    /// document (an ordinary claim has no place to move), when it is a chunk that
    /// carries on the section before it (move that section), or when the target is
    /// not a live section of the same document. A section can be moved and edited
    /// in one call. A move of a long section that stops partway is finished by
    /// sending the same call again. **A move never touches the section's words**:
    /// it changes where the section sits, so it needs no say-so from the session
    /// that wrote them, and an edit of the words sent in the same call is still
    /// held to the rule for them.
    #[serde(default)]
    pub(crate) after: Option<String>,
    /// **The revision you read**, when the edit is only right if nobody has
    /// touched the claim since: the `revision_count` `recall` served for it. A
    /// claim `recall` serves without one has been written once, so it is
    /// revision 1. When the claim has been written since, the edit is refused
    /// with `retry`, naming the revision it is at now, and nothing is written.
    /// Leave it off and the edit lands as it always did. An edit's receipt
    /// carries `revision`, the claim's count after that edit: send it as the
    /// next guarded edit's `expected_revision` without a `recall` between.
    #[serde(default)]
    pub(crate) expected_revision: Option<u32>,
    #[schemars(description = concat!(crate::arguments::clauses::sid_clause!(), " Receipt: `success`, `id`, `address`, `derived`, `changed` and warnings; the calling bot's setting_token_saving=on (off by default) tightens the optional-layer budget and keeps the receipt core; set it with capture sets on that bot and read claims with recall facts:true."))]
    #[serde(default)]
    pub(crate) sid: Option<String>,
    #[schemars(description = crate::arguments::clauses::request_id_clause!())]
    // Read by the dispatch from the raw arguments, before the verb runs; the field
    // is here so the verb publishes the argument.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) request_id: Option<String>,
    /// **The token a refusal of this edit carried**, sent again to land the edit anyway.
    /// An edit that finishes work while what it needs is unfinished is refused with one
    /// (rule 769).
    #[serde(default)]
    pub(crate) override_token: Option<String>,
    /// **Why the edit should land anyway**, sent beside `override_token`. The reason is
    /// kept on the claim.
    #[serde(default)]
    pub(crate) override_reason: Option<String>,
}

impl UpdateFactArgs {
    /// What the call says of its claim, in the types the rules read.
    pub(super) fn claim(&mut self) -> Result<FactPatch, Halt> {
        let edge = parse_edge(self.shape.as_deref(), self.object.as_deref())??;
        let bags = [self.sets.as_ref(), self.fields.as_ref()];
        if let Some(why) = super::capture::sent_padded_twice(bags) {
            return Err(Halt::declined("update_fact", why));
        }
        Ok(FactPatch {
            content: self.content.take(),
            details: self.details.take(),
            text_edit: self
                .text_edit()
                .map_err(|e| Halt::declined("update_fact", e))?,
            recorded_at: parse_date(self.recorded_at.as_deref())?,
            attributes: ClaimAttributes {
                happened_at: parse_date(self.happened_at.as_deref())?,
                happened_through: parse_date(self.happened_through.as_deref())?,
                stale_after: parse_date(self.stale_after.as_deref())?,
            },
            clear_happened_at: self.clear_happened_at == Some(true),
            clear_happened_through: self.clear_happened_through == Some(true),
            status: self.status.as_deref().map(parse_status).transpose()?,
            provenance: (self.provenance.as_deref())
                .map(parse_one_provenance)
                .transpose()?,
            standing: self.standing.as_deref().map(parse_standing).transpose()?,
            receipt: (self.receipt.as_ref())
                .map(super::receipt::parse_receipt)
                .transpose()?,
            confirmed_by_user: self.confirmed_by_user == Some(true),
            fields: trimmed_keys(self.fields.take().unwrap_or_default()),
            clear_fields: (self.clear_fields.take().unwrap_or_default().iter())
                .map(|key| key.trim().to_string())
                .collect(),
            clear_stale_after: self.clear_stale_after == Some(true),
            derived_from: self
                .derived_from
                .as_deref()
                .map(parse_address)
                .transpose()?,
            clear_derived_from: self.clear_derived_from == Some(true),
            stands_for: (self.stands_for.as_ref())
                .map(|named| named.iter().map(|one| parse_address(one)).collect())
                .transpose()?,
            clear_stands_for: self.clear_stands_for == Some(true),
            clear_edge: self.clear_edge == Some(true),
            edge,
            expected_revision: self.expected_revision.map(|revision| revision as usize),
            ..Default::default()
        })
    }

    /// **The find/replace this call asks for, or the refusal of a call that asks for
    /// half of one.** `find`, `replace` and `field` go together; `field` names the
    /// text and has no default, and a whole replacement of that same text in the
    /// same call is two edits to one text.
    fn text_edit(&self) -> Result<Option<TextEdit>, MemoryError> {
        let (Some(find), Some(replace), Some(field)) = (&self.find, &self.replace, &self.field)
        else {
            if self.find.is_none() && self.replace.is_none() && self.field.is_none() {
                return Ok(None);
            }
            return Err(MemoryError::InvalidFact(
                "`find`, `replace` and `field` go together: send all three, or none. `replace` \
                 may be an empty string, which deletes the found words"
                    .into(),
            ));
        };
        let Some(field) = TextField::parse(field) else {
            return Err(MemoryError::InvalidFact(format!(
                "`field` is '{field}', and it is `content` or `details`: the text `find` searches"
            )));
        };
        Ok(Some(TextEdit {
            field,
            find: find.clone(),
            replace: replace.clone(),
        }))
    }
}

impl super::declined::AcceptsOverride for UpdateFactArgs {
    fn override_token(&self) -> Option<&str> {
        self.override_token.as_deref()
    }
}

/// Edit one addressed fact in place — fix the source, never an addendum.
impl Jojobot {
    pub(crate) fn update_fact_router() -> ToolRouter<Self> {
        ToolRouter::new()
            .with_input_route((Self::update_fact_tool_attr(), Self::update_fact_with_input))
    }

    fn update_fact_with_input(
        &self,
        args: Parameters<UpdateFactArgs>,
        input: serde_json::Map<String, serde_json::Value>,
    ) -> crate::answer::routes::Answered<'_> {
        Box::pin(async move { Halt::settle(Box::pin(self.edit(args.0, input)).await) })
    }

    #[tool]
    #[doc = descriptions::description!()]
    pub(crate) async fn update_fact(
        &self,
        Parameters(args): Parameters<UpdateFactArgs>,
    ) -> Result<Answer, McpError> {
        Halt::settle(Box::pin(self.edit(args, Default::default())).await)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod surface_tests;
