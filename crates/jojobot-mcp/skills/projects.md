---
position: 40
when_to_use: When you are recording a project's work, its decisions or its open questions.
offers: ProjectWrite PROJECTS_SKILL_TEACHING
---
# projects

**A project's work is dates that move, decisions made in a room, questions
nobody has asked yet, and things you worked out from what was said.** Each has
one route the engine accepts. Each also has a convenient wrong place: a
sentence, which a later question cannot read.

## A date that moves

A slip is a new due day. Write the day under the same key every time it
changes. Do not write "the copy moved again" and do not keep a count.

    capture  subject: "project:atlas"  content: "moved"  sets: {"copy_due": "2026-04-06"}

"How many times did it move" is then a read of that key's history:

    recall  subject: "project:atlas"  history: "copy_due"

The answer holds the key's newest writes, oldest first, with the day each was
written; the count says how many exist.

## A decision

A decision on a thread is its own child of the thread, of kind `decision`.
Make it with `add_entity`, `parent` the thread, then write the operator's own
words on it as the operator's word: `provenance: "testimony"`. Do not rephrase
them. Reading the thread, or a topic that holds decisions, then puts its standing
decisions first, apart from the research gathered around it, so a session that
reads it cold learns what was chosen before what was found.

    add_entity  kind: "decision"  handle: "oak-cabinets"  name: "Oak"  source: "user-named"  parent: "thread:kitchen"
    capture     subject: "decision:oak-cabinets"  content: "oak"  provenance: "testimony"

Say in the words which option was turned down, and whose each option was by
writing `@` and their handle. A decision without the rejected option cannot be
told from one nobody weighed.

A decision that changes is never reworded. Make a new decision child, write its
words with `derived_from` set to the address of the old decision's claim and
`replaces` in `sets` naming the old decision, and archive the old child with
`archive_entity` and the reason. Reading the old one then says `replaced_by`, and `standing_replacement` when that was replaced too. The thread then
leads with the new one and names the archived one, which still answers by its
own handle.

A decision that sits on something other than a thread, such as a project, is
a claim of its own on that thing: the operator's words as testimony, and one
claim for each option that was weighed.

## What you worked out from what somebody said

This is two claims. The first is their words, as testimony. The second is your
conclusion, with `provenance: "inference"` and `derived_from` set to the
address of the first. Never write your conclusion as the operator's word.

    recall  built_on: "<address of their words>"

lists what was worked out from them. When the words turn out to be misread,
that is the list to check.

## A checklist on a piece of work

A checklist is a `list` hung on the work, one claim per line, kept in the order
you place them. A handle is one name across the whole instance, so name the list
for the work it hangs on. Make the list once, under the work it is about:

    add_entity  kind: "list"  handle: "phi-checklist"  name: "Checklist"  parent: "work:phi"  source: "user-named"  sets: {"tick": "sink"}

Then capture each step on the list. It goes at the end, or after the step you
name by its address. The list's own `tick` setting is its first claim, so the
first step is `#f2`, and every capture answers with the address of its step:

    capture  subject: "list:phi-checklist"  content: "book the room"  provenance: "testimony"
    capture  subject: "list:phi-checklist"  content: "send the invites"  after: "list:phi-checklist#f2"

`after: "first"` puts a step at the front. `recall` the list to read its
steps in order under `entries`, each with a `state`, and its progress under `ticked`. A step may
carry an edge to a piece of work, and the link reads back beside it.

Many steps go on in one call with `entries`, and many ticks in one call with
`ticks`. Each step is still its own claim with its own address, each tick its
own claim, and the receipt lists them by position. A call takes at most 50
items, and one bad item refuses the whole call and writes nothing. Send a
`request_id` so a resend finishes a cut batch and writes nothing twice:

    capture  subject: "list:phi-checklist"  entries: ["order the cake", "buy candles"]  provenance: "testimony"  request_id: "phi-steps-1"
    capture  subject: "list:phi-checklist"  ticks: [{"entry": "list:phi-checklist#f2", "act": "done"}]  provenance: "testimony"

## A pause until a day, on something with no loop

Nothing falls due on a thing that has no loop. A pause on it is a `promise`
filed under whoever keeps it, with `promised_by` the day and `regarding`
the thing. See the `rhythms` skill for what is owed and how to read it.

## An open question

A question nobody has asked yet is a piece of work of its own. Make it with
`add_entity`, kind `work`, and file it under its project with `parent`. Write
`state` on the question as `drafted`, `asked` or `answered`. The work that
waits on the answer names the question under its own `depends_on`; the question
points at nothing, and a read of the question carries `needed_by`, the work that
waits on it. Write the same key again on the question when
the state changes. A question carries no `status`: one that is drafted and
deliberately not asked is not next work, so it stays out of the status read.
Each question folds its own `state`, so a later read for the questions that are
drafted and never asked is a read of that key, and it finds every one:

    add_entity  kind: "work"  handle: "phi"  name: "Payment provider"  parent: "project:visa"  source: "drafted in conversation"
    capture  subject: "work:phi"  content: "which payment provider do we use?"  sets: {"state": "drafted"}
    capture  subject: "work:handcart"  content: "waits on the payment provider"  sets: {"depends_on": "work:phi"}
    recall  fields: [{"key": "state", "value": "drafted"}]  facts: true

A question is a `work` thing because no kind for questions is built in.

## Where a piece of work stands

A piece of work is a `work` thing filed under its project. Four keys say where
it stands. A sentence cannot answer "what is
next". A claim that says "now" or "next" is chronology, and the next write of
`status` outdates it, so read where the work stands from the key, never from a
sentence.

`status` is where the work stands. It takes one of five words: `someday`,
`next`, `now`, `waiting` or `done`. A word outside the five and `columns` lands, counts as not
finished, and the answer names the words that govern and the write that binds
it. `owner` is the handle of the person who does the work.
`waiting_on` is the handle of the person whose move it is. When that person is
the operator, their handle is the `operator` the boot names.
`depends_on` lists
the handles of the work that must come first, separated by commas. Write it on
the work that waits, never on the work it waits for: a read of a piece of work
carries `needed_by`, the handles of the work whose `depends_on` names it, so
what a piece unblocks is read from the piece itself. `needed_by` is computed
and a write of it is refused. Setting `status` to `done` on work whose
`depends_on` names work that is not finished is refused, and the refusal names
each unmet need. Finish them first, or send the same write again with the
`override_token` the refusal carries and an `override_reason`. A work item
or a project at `done` is not owed, and its dates stay on it, so do not clear a
date to quiet finished work.

    capture  subject: "work:sigma"  content: "blocked"  sets: {"status": "waiting", "waiting_on": "person:lisa", "depends_on": "work:phi, work:first-mix"}

Ask the board a question over those keys with `where`, in a recall. The ready
view lists work that is unblocked and not finished, so work already under way
is in it. Narrow it to the work not started, which is your board's not-started
status (`next` on the shipped words):

    recall  view: "ready"  where: "status = next"

Name a project as `parent` to see the ready work of that project only:

    recall  view: "ready"  parent: "project:atlas"  where: "status = next"

See a whole plan in one call, every piece of work under a project that is not
finished, whether or not it can start:

    recall  view: "plan"  parent: "project:atlas"

Each piece comes back with `ready`, and when it is not ready with `blocked_by`,
so the blockers of the whole plan are in one answer. Work that is finished or
archived is left out and counted. To read one piece alone, name it:

    recall  view: "ready"  subject: "work:first-mix"

A piece that is not ready says `ready: false` and `blocked_by`, a list of what
stops it. A blocker is a `dependency` that is `unfinished`, `archived` or `dangling` (its
handle names nothing), `unmapped_status` (its status is a word the instance maps to no
shipped word) or `never` (nothing can finish it, so use `waiting_on` to wait on a person),
a `waiting_on` handle, or the work itself being
`finished` or `archived`. Archived work is never ready, however it is named.
A `waiting_on` handle keeps work out of the view for as long as the key holds it.
To wait on an event, which is not a handle, name in `waiting_on` the person who
owns that move, and change the key when the move is made.

Or ask what waits on one person:

    recall  kind: "work"  where: "status = waiting && waiting_on = person:lisa"

A project may add statuses of its own. Write the whole list on the project, in
the order you want it, under `columns`. The list has to hold all five shipped
words, `someday`, `next`, `now`, `waiting` and `done`, in any order. A list that
drops one is refused. The work filed under that project may then take any word on
the list. A project that is not filed under a project
takes its own list for its own status. A project filed under a project keeps
that project's list, and a list of its own does not widen it. A word outside the
list lands, counts as not finished,
and the answer names the list and the project that holds it. The instance's own
fields list `columns` for every project. That list adds words beside the shipped
five and need not repeat them. A `status_word/<word>` key on it, set to a shipped
word, says what one of your own words means.

    capture  subject: "project:atlas"  sets: {"columns": "inbox, someday, next, now, waiting, done"}  content: "columns"

Each question is then a read of one key. The first read lists what is next. The
second lists what waits on someone, and on whom. The third lists the work that
waits on the work named in `subject`, which is what finishing it unblocks; a
plain read of that work says the same under `needed_by`.

    recall  kind: "work"  fields: [{"key": "status", "value": "next"}]
    recall  kind: "work"  fields: [{"key": "waiting_on"}]
    recall  subject: "work:phi"  follow: {"relation": "depends_on", "direction": "in"}

## A label on one claim

A label that belongs to one claim, such as a ticket number or a cross-reference,
is not a property of the thing the claim is about. Put it under `fields`, where
it stays on the claim, or in the claim's words or its `details`. A key that is
a property of the thing goes under `sets`, and only a key under `sets` reaches
the thing. Six keys describe their own claim: `read_from`, `read_ref`,
`starred`, `subject`, `purpose` and `recorded_by`. They go under `fields`, and
`sets` refuses them.

## A retrospective

A retrospective is a history read. A long read is cut: a key's history comes
back cut to its newest writes, and says how many it left out. Raise
`history_most` before you conclude anything from it.

    recall  subject: "project:atlas"  history: "health"  history_most: 100

## An answer the operator asked to have kept

Write it down. An answer you gave in the conversation is gone for the next
session. When the operator asks for an answer under a name, write it under
that name, on what it is about, so a later session reads it from the fields.
