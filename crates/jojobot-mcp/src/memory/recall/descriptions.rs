//! Named lessons in the argument descriptions served by recall.

/// A filtered answer does not confirm that an earlier write changed its target.
macro_rules! overdue_write_confirmation {
    () => {
        concat!(
            "Leaving this list does not prove an edit landed: read the\n",
            "field back by handle.",
        )
    };
}
pub(crate) use overdue_write_confirmation;

#[cfg(test)]
pub(crate) const OVERDUE_WRITE_CONFIRMATION: &str = overdue_write_confirmation!();

macro_rules! overdue {
    () => {
        concat!(
            "**Keep only what is OWED as of a date**: `as_of`, or ",
            $crate::memory::recall::descriptions::runs_day!(),
            " when you\n",
            "send none. It reads, and never acts.\n",
            "\n",
            "A thing falls due by the keys it carries, whatever its kind: on a schedule\n",
            "(`cadence_days` or `rrule`, with `anchored_on`, `counts_from`,\n",
            "`snoozed_until`), or on the day under `runs_out`, `decide_by` or\n",
            "`promised_by`. Work or a project at `done` owes nothing. For `runs_out`,\n",
            "`decide_by` or `promised_by`, an ending word under `ended` stops it being\n",
            "owed; it does not end a recurring schedule. A thing with none of those\n",
            "keys is never owed. A thing whose due\n",
            "moment cannot be read comes back owed, so you can see which key it lacks.\n",
            "\n",
            "The answer runs oldest due first, each with `overdue_by_days` (`null`\n",
            "where the moment cannot be read). It filters another selection; on its own\n",
            "it is refused. ",
            $crate::memory::recall::descriptions::overdue_write_confirmation!(),
        )
    };
}
pub(crate) use overdue;

macro_rules! view_narrowing {
    () => {
        concat!(
            "A view needs something that narrows it:\n",
            "`selects`, `parent`, `asks: overdue`, `asks: ready`, `asks: plan`,\n",
            "`asks: unreviewed`, `answers_type` or `where`, or it is refused.",
        )
    };
}
pub(crate) use view_narrowing;

#[cfg(test)]
pub(crate) const VIEW_NARROWING: &str = view_narrowing!();

macro_rules! dependency_picture {
    () => {
        concat!(
            "A picture\n",
            "  cut for room names what it did not enter under `unread`, shrinks to a\n",
            "  count under `left_out`, and when not even that fits, `dependencies` is\n",
            "  left out altogether. Retry with `keys` naming fewer fields to leave\n",
            "  room for `dependencies`.",
        )
    };
}
pub(crate) use dependency_picture;

macro_rules! view {
    () => {
        concat!(
            "**A question asked by name**: a view's handle or bare slug. Some ship with\n",
            "jojobot; declare your own with `add_entity` kind `view` (`selects`, `where`,\n",
            "`order`, `scope`, `asks`, `parent`, `answers_type`, `shows_keys`, and\n",
            "`inputs` used as `$name`). ",
            $crate::memory::recall::descriptions::view_narrowing!(),
            " Anything\n",
            "you send beside it wins over the view, and `where`\n",
            "replaces its own. Fill its inputs with `inputs`; recall the view's handle to\n",
            "read what it takes. A name that is no view is refused, naming the views.\n",
            "\n",
            "Shipped views:\n",
            "- `colleagues`: the identities here and what each is for.\n",
            "- `loops`: the rhythms and what each last recorded.\n",
            "- `ready`: unfinished work whose dependencies are finished and that waits\n",
            "  on no one (status is not checked). With `subject` set to one piece of\n",
            "  work it says why it is not ready (`blocked_by`) and carries\n",
            "  `dependencies`, the picture of everything unfinished under it. ",
            $crate::memory::recall::descriptions::dependency_picture!(),
            "\n",
            "- `plan`: all unfinished work, ready or not; with `parent` a project's\n",
            "  whole plan.\n",
            "- `due`: what falls due by `inputs: {by}` (a week ahead by default) and\n",
            "  what is already late, with `overdue_by_days` or `due_in_days`.\n",
            "- `board`: one `project`'s work by status.\n",
            "- `of-type`: the things that answer a declared `type`, with the keys each\n",
            "  lacks.\n",
            "- `unreviewed`: what defrag has not reviewed, oldest change first.\n",
            "- `usage`: each bot's weekly totals; `inputs: {bot}` for one.\n",
            "- `lists`: every list with its tick setting and progress;\n",
            "  `inputs: {under}` for the lists on one thing.",
        )
    };
}
pub(crate) use view;

macro_rules! closing_focus {
    () => {
        "focus a run closed on is wrap_session's `closing_focus`, not in it."
    };
}
pub(crate) use closing_focus;

#[cfg(test)]
pub(crate) const CLOSING_FOCUS: &str = closing_focus!();

macro_rules! kind {
    () => {
        concat!(
            "Every entity of one kind. Two kinds are computed when read:\n",
            "\n",
            "**`session` is your own past runs**, never another identity's (those are\n",
            "counted as `withheld`). `prose: true` brings back a run's chronology; the\n",
            $crate::memory::recall::descriptions::closing_focus!(),
            " A run\n",
            "carries its public name as `sid`, which opens nothing, and\n",
            "`served_since_compaction`, `served_lifetime` and `compactions`.\n",
            "\n",
            "**`usage` is each bot's totals per ISO week** (`week`, `from`, `to`,\n",
            "`partial`): runs begun, compactions, `served_chars`, and `calls`,\n",
            "`refused`, `calls_<verb>`, `refused_<verb>` and\n",
            "`refused_<verb>_<retry|change|person>`. A key that was never counted is\n",
            "absent, and a week before `calls_counted_from` or `served_counted_from` is\n",
            "unknown, never zero. You read your own bot's weeks and those of bots below\n",
            "you on the chart.",
        )
    };
}
pub(crate) use kind;

macro_rules! history_record {
    () => {
        concat!(
            "**Every write of one claim, oldest first**: name its address\n",
            "`kind:slug#local-id`. Each write says what the claim said and underneath,\n",
            "who backed it, whether it stood, when, and the `run` that made it. Use it\n",
            "to read what a claim said before a correction. `history` traces one key\n",
            "across claims instead; send one or the other.\n",
            "\n",
            "Or name a thing's own handle, with no `#`, for every write of the thing\n",
            "itself: its name, aliases, prose and archive state, including those of\n",
            "things folded into it.\n",
            "\n",
            "The address is selection enough; a `subject` beside it must be the same\n",
            "thing, or the call is refused.",
        )
    };
}
pub(crate) use history_record;

macro_rules! facts {
    () => {
        concat!(
            "Whether each object's claims come back, each with its wording, provenance\n",
            "and the address that edits it. Off by default: the fields come back\n",
            "always, and an answer that left the claims out says how many there were.\n",
            "A claim rewritten carries `revised` and `revision_count`; `history_record`\n",
            "reads its earlier wordings.\n",
            "\n",
            "A read that names no `keys` also carries a `held` block: the claims that\n",
            "point at the object, best first, each with its `liveness` (`live`,\n",
            "`lapsed`, or `related` when nothing admits anybody), `holder`,\n",
            "`provenance` and `standing`, and what it left out under `left_out`. It\n",
            "never judges whether anybody may go.\n",
            "\n",
            "Asked of a bot with `thought_capacity`, it adds a `room` block when a\n",
            "thought has gone quiet or the room is `over`: the capacity, how many count\n",
            "now, how many are `aged_out` after `ages_after_runs` runs (and\n",
            "`ages_after_from`, which setting gave it), and `bring_back`, the call that\n",
            "returns one.",
        )
    };
}
pub(crate) use facts;

macro_rules! history {
    () => {
        concat!(
            "**Every write of one key, oldest first**, each with the claim it arrived\n",
            "in, its day, and its `writer` and `run` when recorded. The number of\n",
            "writes answers \"how many times\". A write that took the key off reads as no\n",
            "value (a blank leaves a declared list empty); a key never written reads as\n",
            "no writes, not a refusal. The newest twenty come back; `history_most`\n",
            "raises it. Omit it for the normal read, one value per key.\n",
            "\n",
            "On a session it traces the run's own fields (focus, timezone, stated_day,\n",
            "wrap_window, state, served_chars, charter_told, key), and `journal`\n",
            "returns each re-worded entry's wordings, newest first in parts:\n",
            "`history_most` sizes a part, `offset` reads on, and each change carries\n",
            "its `position`.",
        )
    };
}
pub(crate) use history;

macro_rules! follow_args_anchor {
    () => {
        "a field link (an entity"
    };
}
pub(crate) use follow_args_anchor;

#[cfg(test)]
pub(crate) const FOLLOW_ARGS_ANCHOR: &str = follow_args_anchor!();

macro_rules! follow_args {
    () => {
        concat!(
            "The `follow` argument of a `recall` — which edges to walk, and how far.\n",
            "Leave both `shape` and `relation` unset and a walk also reaches a\n",
            "mention (an entity named in a claim's own words), a ref (an entity a\n",
            "claim touches with no claim about how) and ",
            $crate::memory::recall::descriptions::follow_args_anchor!(),
            " whose\n",
            "handle a thing holds as a whole field value, or as an item of a comma\n",
            "list, under any key) — each\n",
            "labelled mention, ref or field, never as an edge. Naming a shape or a\n",
            "relation narrows to that alone: none has one.",
        )
    };
}
pub(crate) use follow_args;

macro_rules! follow_anchor {
    () => {
        "FIELD LINK"
    };
}
pub(crate) use follow_anchor;

#[cfg(test)]
pub(crate) const FOLLOW_ANCHOR: &str = follow_anchor!();

macro_rules! follow {
    () => {
        concat!(
            "Which edges to walk. Omit to walk none, and the answer is flat.\n",
            "\n",
            "**Walking.** The answer nests: a walked object carries the objects it\n",
            "reached, each carrying its own, so one call answers 'these objects, and what\n",
            "each is connected to'. Each hop is bounded: a wide fan-in comes back cut to\n",
            "what fits, in the order the walk reached it, and `connected_left_out` on the\n",
            "object above says how many did not fit (recall that handle again, or narrow\n",
            "with `keeping`). An object that draws edges the walk did not follow says so;\n",
            "an empty `connected` with no such note is an object with nothing beyond it.\n",
            "With `shape` and `relation` both unset a walk also reaches a MENTION (an\n",
            "entity named in a claim's own words), a REF (an entity a claim touches with\n",
            "no claim about how) and a ",
            $crate::memory::recall::descriptions::follow_anchor!(),
            " (an entity whose handle a thing holds\n",
            "as a whole field value, or as an item of a comma list, under any key),\n",
            "each labelled mention, ref or field rather than as an edge; naming a shape\n",
            "or a relation answers only that. For one kind of thing, SELECT it (`kind`\n",
            "plus a `fields` filter on the key) rather than walking: traversal reaches,\n",
            "selection chooses. A key's declared value type licenses how you compare it\n",
            "(`before`/`after` on a date, `less`/`greater` on a number, `equals` on\n",
            "anything), and nothing is gated by a declaration: an undeclared thing is\n",
            "still found by the keys it carries.",
        )
    };
}
pub(crate) use follow;

macro_rules! claim_status_anchor {
    () => {
        "claims of EVERY status"
    };
}
pub(crate) use claim_status_anchor;

#[cfg(test)]
pub(crate) const CLAIM_STATUS_ANCHOR: &str = claim_status_anchor!();

macro_rules! description {
    () => {
        concat!(
            "The graph query: say the shape you want and get that shape back. Use it for a handle, a kind, a type or a key and its value; search is for words. THREE AXES COMBINE INTO ONE QUESTION. WHICH OBJECTS: subject (one handle or `<collection>/<N>`; a named handle that names nothing is blocked with the nearest), kind, parent, answers_type, fields (a key and the value it holds), where (one line over keys, status != done && owner = bot:gamma) or view (a question worked out, asked by name; start with one if it fits). ",
            $crate::memory::recall::descriptions::selector_anchor!(),
            ": name one of ",
            $crate::memory::recall::descriptions::selector_list!(),
            ", or a claim's address (history_record, built_on). WHAT OF EACH: every object comes back as its FIELDS, what the thing HOLDS: every write on it folded, the newest write of each key winning (a snoozed rhythm also carries `snooze` {until, in_force}). facts, prose, charter, history, history_record, values, backing, stood_for and review_marks ask for more, each off by default; `keys` asks for less, list blocks too, and `record_keys` for less of each fact record (`records_narrowed` names what it hid; `fields_left_out` does for a view's shows_keys). A merged thing carries `foldedNames` and can carry `claims_left_out`: claims under a thing merged into it that it cannot serve, each with a reason and an address that history_record reads with no subject (records reads several). An app's claim carries a server-set `recorded_by` {app, grant, received_at}, not the describing key; archive and re-capture it, never rewrite it. WHICH EDGES: follow {shape or relation, direction, depth, keeping, fits_type}, and the answer nests. Unlike search, recall returns ",
            $crate::memory::recall::descriptions::claim_status_anchor!(),
            " unless you pass `status`. Your own past runs are kind session. AN ANSWER STOPS AT THE CEILING, never mid-record: `limit` sizes pages; not_shown names the next offset. Empty answers name what they searched.",
        )
    };
}
pub(crate) use description;

macro_rules! view_keys_anchor {
    () => {
        "ask again without"
    };
}
pub(crate) use view_keys_anchor;

#[cfg(test)]
pub(crate) const VIEW_KEYS_ANCHOR: &str = view_keys_anchor!();

macro_rules! view_keys_kind {
    () => {
        "its kind"
    };
}
pub(crate) use view_keys_kind;

#[cfg(test)]
pub(crate) const VIEW_KEYS_KIND: &str = view_keys_kind!();

macro_rules! keys {
    () => {
        concat!(
            "**Only these keys of each object's fields come back**, with its handle and\n",
            "name and what the read computes; its other identity fields\n",
            "(`alternateName`, `archived`, `boot`, `crm`, `source`, `type`, `parent`,\n",
            "`as_of`) come back only if named, and `connected` only where something was\n",
            "reached. Omit it for every key. It narrows what each object says, never\n",
            "which objects come back.\n",
            "\n",
            "The answer says once, in `narrowed`, what it left out (`left_out_keys`,\n",
            "and the claims, `held` block and backing, each with the argument that\n",
            "returns it). When a view supplied the keys, each object names them in\n",
            "`fields_left_out`: ",
            $crate::memory::recall::descriptions::view_keys_anchor!(),
            " the view, sending ",
            $crate::memory::recall::descriptions::view_keys_kind!(),
            ", or with\n",
            "`keys` naming the ones left out. A list's\n",
            "blocks (`entries`, `plan`, `progress`, `ticked`, `last_ticked`, `ticks`)\n",
            "are keys too, and a view's `shows_keys` yields to what you send. A bot's\n",
            "`working_on` is a field only while its session is live; after it the\n",
            "answer carries `working_on_note`. `as_of` (the day the store last took a\n",
            "write about the object) comes back only when named; `fields_as_of` still\n",
            "dates the older keys returned. Those are days the store saw, while\n",
            "`overdue`'s `as_of` is the day an overdue question is asked about.",
        )
    };
}
pub(crate) use keys;

macro_rules! runs_day {
    () => {
        "the run's day"
    };
}
pub(crate) use runs_day;

#[cfg(test)]
pub(crate) const RUNS_DAY: &str = runs_day!();

macro_rules! selector_anchor {
    () => {
        "A call that narrows nothing is refused"
    };
}
pub(crate) use selector_anchor;

#[cfg(test)]
pub(crate) const SELECTOR_ANCHOR: &str = selector_anchor!();

macro_rules! selector_list {
    () => { "subject, kind, parent, roots (the things under nothing standing), answers_type, fields, where, view, unreviewed or near" };
}
pub(crate) use selector_list;

#[cfg(test)]
pub(crate) const SELECTOR_LIST: &str = selector_list!();
