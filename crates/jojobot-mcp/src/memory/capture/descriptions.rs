//! Named lessons in capture's served description.

macro_rules! field_link_anchor {
    () => {
        "`fields` is a flat bag"
    };
}
pub(crate) use field_link_anchor;

#[cfg(test)]
pub(crate) const FIELD_LINK_ANCHOR: &str = field_link_anchor!();

macro_rules! description {
    () => {
        concat!(
            "Remember one claim about an entity (a handle, or `<collection>/<N>`, the member numbered N): the words, when they became true, and who backs them. PROVENANCE: testimony (the operator said it), observation (you READ it in a system of record, so `read_from` in fields must name the system or the call is refused) or inference (you worked it out; the default, and a hypothesis, not a finding). STANDING (settled or open) is how sure anyone is, apart from provenance, which it follows unless you set it. A NEW THING THAT HAPPENED IS A NEW CLAIM: capture it again, never update_fact. Every entity the call names — the subject, an edge's object, refs — must ALREADY EXIST, or nothing is written and the answer is status: blocked with candidates: add_entity first, then capture. ",
            $crate::memory::capture::descriptions::field_link_anchor!(),
            " that stays on the claim (a handle, or one in a comma list, is a link and must exist; six keys describe their own claim); `sets` sets keys on the thing itself in the same call, the only bag that reaches it. A connection claim with your OWN bot handle as subject is a `thought`, capped in length, content and details together (`thought_body_cap`, else 200 with `thought_capacity`), and in count (`thought_capacity`). In a full room a new thought needs `drop` with `drop_because`, or `borrow` once to land one over; a room over capacity takes none until you archive back under it. ",
            $crate::memory::capture::descriptions::central_other_bot_thought!(),
            " `record_capacity` caps any thing's live claims; a THREAD holds 3 unless a bot above its writers sets it. On a `list`, `after` places an entry and `tick` marks one. `sets_add` and `sets_remove` change a list key by its items. A claim too big to read back whole is refused. ",
            $crate::memory::clauses::receipt_read_back!(),
            ". The receipt's `changed` lists changes, or is `nothing` or `not_read`.",
        )
    };
}
pub(crate) use description;

macro_rules! pass_on_holder {
    () => {
        concat!(
            "- A pass, ticket or membership is a claim on the HOLDER, with `admits`,\n",
            "  `valid_from`, `valid_until` and optionally `tier`, in `sets`. Read what\n",
            "  somebody holds by recalling them with facts, or the event's `held`\n",
            "  block, which ranks who holds what on the day `as_of` names.",
        )
    };
}
pub(crate) use pass_on_holder;

macro_rules! fields {
    () => {
        concat!(
            "**The claim's own keys**, a flat bag that stays on this claim and never\n",
            "reaches the thing (that is `sets`). Any key is kept as written. A value\n",
            "that is a handle, or an item of a comma list that is one, is a link and\n",
            "must name something that exists.\n",
            "\n",
            "- `starred: \"true\"` asks for one of the few rule seats a bot's boot\n",
            "  carries; a star into full seats is refused, naming the seated rules. A\n",
            "  bot's seat count is `rule_seats`, set only by another identity.\n",
            "- `read_from`, `read_ref`, `starred`, `subject`, `purpose` and\n",
            "  `recorded_by` describe the claim itself. Read them with `facts: true`;\n",
            "  find by them with a `fields` filter at `scope: record`.\n",
            $crate::memory::capture::descriptions::pass_on_holder!(),
        )
    };
}
pub(crate) use fields;

#[cfg(test)]
pub(crate) const PASS_ON_HOLDER: &str = pass_on_holder!();

macro_rules! check_in_outcomes {
    () => {
        concat!(
            "**A check-in on a rhythm**: `ran`, `skipped` or `snoozed`; any other\n",
            "subject is refused. `ran` and `skipped` consume the cycle (a skip says it\n",
            "did not happen); `snoozed` does not, and needs `snoozed_until` in `sets`,\n",
            "a day after this check-in's `recorded_at`, or it is refused. The rhythm is\n",
            "not owed before that day; the next `ran` or `skipped` ends the snooze.",
        )
    };
}
pub(crate) use check_in_outcomes;

#[cfg(test)]
pub(crate) const CHECK_IN_OUTCOMES: &str = check_in_outcomes!();

macro_rules! check_in {
    () => {
        concat!(
            $crate::memory::capture::descriptions::check_in_outcomes!(),
            "\n\n",
            "jojobot writes `outcome`, `last_check_in` and the new `counts_from` (from\n",
            "`advances_from`); never send them. What the check measured goes in\n",
            "`fields`. A rhythm with no cadence (`cadence_days` or `rrule`) is refused.\n",
            "One short only of `counts_from` is opened by a `ran` or `skipped`\n",
            "check-in, never by `snoozed`.",
        )
    };
}
pub(crate) use check_in;

macro_rules! thought_shape {
    () => {
        concat!(
            "The edge shape this claim draws: `location` (object is a place) ·\n`membership` (an org) · `attendance` (an event) · `about` (any kind) ·\n`connection` (any kind — a link is there and how it relates was not\nrecorded). Requires `object`; neither works alone. Every read and write\nreceipt serves the same shape word that a write takes.\n\n**Draw `connection` with the subject as YOUR OWN bot handle and the\nclaim becomes a thought of yours, not an ordinary claim about an\nentity.** A connection claim another bot writes on your handle is an\nordinary claim: it ",
            $crate::memory::capture::descriptions::other_thought_seat!(),
            " it.\nA thing carrying `thought_capacity` holds only that many\nthoughts at once. A write that would go over is refused, naming how\nmany are held and asking you to name one to drop and why, or to archive\nwhen the room is already over — see `drop`, below. One nobody touches for long enough goes quiet on its\nown: still there, just no longer counted. How long is counted in the\nbot's runs: its own `thought_ages_after_runs` setting, twenty when it\nhas none. `update_fact`'s `keep: true` is the designed way to say one\nstill matters, on purpose, without changing a word of it.\n\n**`thought_capacity` is a ceiling, and the thing it binds cannot set\nit.** Send this key about your own handle and the write is refused,\nwhatever else the call carries — only a different identity may raise\nor lower it. The same holds for `thought_ages_after_runs`.\n\nA thought's content and details together are capped at the bot's own\n`thought_body_cap`; with none, at 200 characters if the bot carries\n`thought_capacity`, and a bot with neither is not capped. A longer one is\nrefused. Put the substance on the thing it points at and keep the thought\nshort. An ordinary claim's details have no cap.",
        )
    };
}
pub(crate) use thought_shape;

#[cfg(test)]
pub(crate) const THOUGHT_SHAPE: &str = thought_shape!();

macro_rules! thought_drop_because {
    () => {
        concat!(
            "**The one-line reason the dropped thought no longer earns its\n",
            "slot** — your own testimony, at the moment of the act. Archived onto\n",
            "the dropped claim as its own `details`. Required whenever `drop` is.",
        )
    };
}
pub(crate) use thought_drop_because;

#[cfg(test)]
pub(crate) const THOUGHT_DROP_BECAUSE: &str = thought_drop_because!();

macro_rules! thought_borrow {
    () => {
        concat!(
            "**The emergency reserve — usable once, and only once.** Set this\n",
            "instead of `drop` and a write that would take a full room over its\n",
            "ceiling lands anyway, over capacity, rather than being refused. A\n",
            "room already over capacity — a borrow already outstanding — refuses\n",
            "this exactly as it would with `borrow` unset: the priority once\n",
            "you're over is steering back to a clean state, never borrowing\n",
            "again on top of it. Bring the room back at or under capacity first\n",
            "— archive a live thought with `update_fact`, not a `drop` here,\n",
            "which swaps one in for one out and leaves the debt exactly where it\n",
            "was. Ignored wherever `drop` already lands the write, or the room is\n",
            "not at capacity to begin with.\n",
            "\n",
            "**A thread holds three live claims unless a bot above its writers\n",
            "sets `record_capacity` on it**, and a capture past that is refused\n",
            "with nothing written. The refusal names four routes: `rewrite` a claim in place with\n",
            "`update_fact`, `archive` one, `split` into a child thread, or move long\n",
            "text to a `document`. `borrow` lands one claim over the ceiling, once.",
        )
    };
}
pub(crate) use thought_borrow;

#[cfg(test)]
pub(crate) const THOUGHT_BORROW: &str = thought_borrow!();

macro_rules! central_other_bot_thought {
    () => {
        "Another bot's such claim is ordinary and takes no seat."
    };
}
pub(crate) use central_other_bot_thought;

#[cfg(test)]
pub(crate) const OTHER_BOT_THOUGHT: &str = central_other_bot_thought!();

macro_rules! other_thought_seat {
    () => {
        "takes no seat and a full room does not refuse"
    };
}
pub(crate) use other_thought_seat;

#[cfg(test)]
pub(crate) const OTHER_THOUGHT_SEAT: &str = other_thought_seat!();
