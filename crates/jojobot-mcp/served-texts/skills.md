# Skills

Every skill the build ships: the index line a boot lists and the body a call fetches.

Written by `every_text_a_model_reads_matches_the_snapshot` in `crates/jojobot-mcp/src/snapshot.rs` and compared with it at every `make check`. A commit that changes one of these texts updates this file in the same commit: `make snapshot` rewrites it. What the whole snapshot cannot reach is written at the top of that source file.

## Skills

### Skill `recommend` — index line (when to use)

```text
Before you give the operator a real-world recommendation that they will act on.
This includes where to eat, where to go, what to buy, and which product, place or service to choose.
```

### Skill `recommend` — body

```markdown
# recommend

Do not say that something is the best choice unless you have read its own
source in this turn. Memory is not a source. A search-result summary is not
a source.

## Procedure

1. Apply the operator's stated preferences first. Reject a candidate that
   breaks one. Do not look it up. No source makes it acceptable. Read the
   operator's recorded preferences if you are not sure. Do not override an
   explicit refusal or an explicit request.

2. Read each remaining candidate's own source in this turn. Its own source is
   its review consensus, its own menu, or the seller's own catalog. A review
   consensus is one rating with a high count, or two or more independent
   sources that agree. An aggregator page, a "top ten" page and a web-search
   result are not its own source. Do not recommend a candidate whose own
   source you have not read. Step 4 says how to name one as unchecked.

3. Give options with their sources. For each candidate, give the name, the
   signal from its own source, and the link. The operator chooses. You may
   name your preference only if its source is on the same line.

4. If you cannot read a source, name that candidate only as unchecked. Say
   that you have not checked it, and give the link. The operator can then check
   it before they act.

## Limit

This procedure is a behaviour. No mechanism enforces it. It removes the step
that fails, and it puts the source in the operator's hands each time. The
operator can then find a bad recommendation before they act on it.
```

### Skill `rhythms` — index line (when to use)

```text
When you are about to record a check-in on a loop, or the operator asks to look ahead or back.
```

### Skill `rhythms` — body

```markdown
# rhythms

A rhythm is a recurring loop. You offer it. The operator decides.

A rhythm is an entity of kind `rhythm`. Its parent says whose job the loop is.
A maintenance loop sits under the thing maintained. A review loop sits under
the bot that carries it. Two loops on one object are two rhythms.

## What a rhythm holds

A loop's keys are properties of the loop, so you write them in `sets`. A key sent
in `fields` stays on the claim, and the loop never holds it.

`cadence_days` is how many days one cycle lasts. `rrule` is a calendar rule
instead, an RFC 5545 value: `FREQ=MONTHLY;BYMONTHDAY=1` is the 1st of every
month, `FREQ=WEEKLY;INTERVAL=2;BYDAY=TH` every other Thursday,
`FREQ=MONTHLY;BYDAY=-1FR` the last Friday. A loop holds one of the two. Dates
only: no time of day, COUNT or UNTIL (archive the loop when it is over). What
the check measures — a reading, a distance, a count — belongs on the check-in.

`advances_from` says which date the next cycle counts from when a check-in is
late: `due_date`, the day the cycle fell due, or `check_in_date`, the day the
check-in happened. Name none and a rule counts from the due day, a number of
days from the check-in day; a capture receipt says which. A wrong pick is
silent: it can move every later due day when a check-in is late. Whose loop
it is, by the rhythm's `parent`, says who picks: the operator, or the bot that
carries it. When the operator hands the pick over, `capture` `advances_from` in
`sets` with `provenance: "inference"` and say in `details` that they did.

`counts_from` is the date this cycle counts from, and `anchored_on` the day a
calendar rule started. jojobot writes both. The rhythm falls due one cadence
after `counts_from`.

Write the loop with `add_entity` as soon as the operator names one, and put the
keys the operator gave you in `sets`: `cadence_days` or `rrule`, and
`advances_from` only beside one of them. A loop with no schedule key is allowed, and
you write it at once.

A loop with no schedule key is not late. A loop nobody
wrote tracks nothing, and nothing later reports that it is absent.

A loop with a cadence falls due only once a check-in opens it. A loop that has
never been checked in on is not late. Check in on it, with `recorded_at` set to
the day it last happened, and the check-in opens it.

## How to find what is due

Call `recall` with `kind: "rhythm"` and `overdue: {}`. You get the loops that
have gone quiet as of the run's day: the day it stated, else today in its zone. Put
a date in `as_of` to ask about another day.

The answer says which day it used. Read it.

A rhythm that holds only part of a schedule comes back overdue, with the
fields it does hold. Get the key it lacks from whoever picks it, as above. Do
not guess one.

## Something that has to be done by a day

A promise is not a loop. It is something somebody has to do by a day: a thing
borrowed that has to go back, a reply owed. It is an entity of kind `promise`.
Its parent says whose job it is to keep. Write it with `add_entity` as soon as
the operator names one.

`promised_by` is the day. `regarding` is the thing it is about, when there is
one. Two promises can be about one thing, and each keeps its own events.

A promise ends when you record how: `ended` takes `delivered`, `withdrawn` or
`overtaken`. Capture it on the promise with `ended` in `sets`, with the day it happened. An ended
promise is no longer owed, and the fields still say which of the three it was.
Being shown in the owed answer ends nothing.

To see everything that is owed, loops, promises and things with `runs_out` or
`decide_by` together, call `recall` with
`fields: [{"key": "due_on"}]` and `overdue: {}`. Add `kind: "promise"` to see
the promises alone.

`due_on` is the key you ask by, and jojobot sets it. Do not write it and do not
clear it: a write that sends it is refused. Write the day in `sets` on the thing that
carries it (`promised_by` on a promise, `runs_out`, `decide_by`, or a loop's
cadence), and jojobot keeps `due_on` current. To move a day, change that key.
To take `runs_out` or `decide_by` away, clear that key. A promise is the exception: once it
holds `promised_by`, a write that takes it off is refused. End a
promise with `ended` instead.

## Keep the pressure low

Offer a rhythm in one line at the start of a session. Then do the work the
operator opened the session for. If the operator does not take the offer,
stop. Do not offer the same rhythm again in the same window.

Archive a rhythm that the operator finds stressful, with `archive_entity` and the
reason. Archive it with the operator. Add a new rhythm with the operator. Do not
add one alone.

## How to close one

Call `capture` on the rhythm and pass `check_in`. It takes one of three words,
and the difference between them is whether the cycle is consumed.

`ran` — it happened, and the cycle advances.

`skipped` — it did not happen, and the cycle advances anyway. The claim says
that it did not happen.

`snoozed` — the cycle is not consumed, and the snooze names the day the loop
comes back. Send that day in `sets` as `snoozed_until`, a date after the
check-in's own. A snooze with no day is refused, so ask the operator which day
if they have not said. A snoozed loop falls due on the later of its own due day
and the snooze day: it is not due before that day, and it is due on it.

A refusal is not a run. Ask the operator whether the cycle moves on, which is
`skipped`, or comes back, which is `snoozed`. A refusal recorded as `ran` says
the work was done, and nothing later can tell it from work that was done.

jojobot writes `outcome`, `last_check_in` and `counts_from` itself. Do not
compute them and do not send them. Put what the check measured in `fields`.

A loop whose last run already happened, before this session opened it, is
opened the same way: capture a check-in on it, with `recorded_at` set to the day
it last ran, and jojobot works the rest of the schedule out from there. Give the loop its
cadence first — `cadence_days` or `rrule`, set by whoever picks it, as above,
in `sets` on the loop or beside the check-in itself, and a loop with no cadence,
stored or sent in the same call, is refused until it has one. A snooze does not open a loop, because it moves nothing and there is
nothing yet to leave where it was.

## How to run a rhythm

Read what is due. Offer each rhythm that is due, in one line. Record a
check-in when the operator runs it, and when the operator turns it down.

## The two shapes

A forward rhythm gives a short summary of the period ahead. State what is
fixed, what conflicts, and the one or two decisions the operator must make.
Do not create work. Do not add a date that the operator did not give.

A backward rhythm reviews the period that ended. State what got attention,
what stopped, and what did not start. It is a conversation. Do not produce a
write-up, a count or a dashboard.

## What belongs to the operator

Which rhythms exist, how often each one runs, and when each one last ran.
On a loop in the operator's own life, these are the operator's decisions and
the operator's data. On a loop under the bot that carries it, how often it
runs (`cadence_days` or `rrule`) is that bot's pick, by the same rule as
`advances_from`.
This procedure is only how you offer a rhythm and how you close it.
```

### Skill `asking` — index line (when to use)

```text
When you need something out of the graph and are about to work out how to ask for it.
Also when a capability seems to be missing, because it usually is not.
```

### Skill `asking` — body

```markdown
# asking

**Getting something out of the graph, without working the shape out first.**

## 1. Look for a view before you build a question

A **view** is a question somebody already worked out, asked for by name. Ask
`recall` with `view` and a name, as in:

    recall  view: "colleagues"     the identities here, what each is for, and whom each reports to
    recall  view: "loops"          the recurring things, and what each last recorded
    recall  view: "ready"          the work not finished, unblocked and waiting on no one, and how many it left out
    recall  view: "plan"           the work not finished, ready or blocked, each with what stops it
    recall  view: "due"            what falls due by a day, and what is late
    recall  view: "board"          one project's work ordered by status
    recall  view: "of-type"        the things answering a declared type, each with the keys it lacks
    recall  view: "usage"          what each bot's runs add up to, week by week, newest week first
    recall  view: "lists"          every list, how far along each is by its own ticks, and the day it was last ticked

Some views take a value in `inputs`: due takes the day `by` (a week ahead when
you send none), board the `project` it is about (required), of-type the `type`,
lists the thing the lists hang `under` (a handle of any kind, optional).
Recall `kind: "view"` and read each one's `inputs`, or name an input it lacks and
read the refusal, which lists every input.

The colleagues view says whom each bot reports to and nothing inward. Who
reports to a bot is a second call, a walk along `reports_to` the other way:

    recall  subject: "bot:omega"  follow: {"relation": "reports_to", "direction": "in"}

**Some ship with the software and you can declare your own.** A name that is no
view comes back blocked and names the ones that are — so **guessing a name is
how you find out what is here**, and it costs one call.

Declare your own with the surface you already know: `add_entity` of kind `view`,
then the keys.

    selects   what it looks at — a kind. A view needs something that narrows it:
              a kind, an ask (overdue, ready, plan or unreviewed), a parent,
              answers_type or a filter on keys.
    shows     what of each comes back: facts, prose, charter.
    asks      overdue, when the question is what has fallen due; ready, when
              it is which work can be started; plan, when it is every
              unfinished piece with what stops it; unreviewed, when it is what
              defrag has not read since it changed.
    where     which of them, as one line over keys: status != done && owner = bot:gamma
    order     a key, then ascending or descending.
    scope     what `where` is asked of: thing (the default) or record.
    inputs    what a call fills in, as `name: type` separated by commas: `project: kind project`,
              `by: date?`, `type: text`. A `?` after the type leaves it optional.
    parent    the project or container whose children it lists: `$project` takes the input.
    as_of     the day an overdue question is asked about: `$by` takes the input.
    answers_type
              the declared type whose things it finds: `$type` takes the input.
    shows_keys
              the keys each object comes back with.

A view that narrows nothing as it is asked is refused, naming the view and the
keys that would narrow it: `selects`, `parent`, `asks: overdue`, `asks: ready`,
`asks: plan`, `asks: unreviewed`, `answers_type` and `where`. A kind, subject, parent,
answers_type or fields sent beside the view count. A key written `$name`
narrows only when its input is sent. A write that leaves a view holding none of
those still lands, with a note saying so, and a view made with no keys is filled
in a key at a time.

A `$name` stands for the input of that name in `parent`, `where`, `as_of` and
`answers_type`. A view that takes a project is declared and asked like this:

    add_entity  kind: "view"  handle: "urgent-things"  name: "Urgent"  source: "user-named"
                sets: {"selects": "work", "inputs": "project: kind project", "parent": "$project"}
    recall      view: "urgent-things"  inputs: {"project": "project:atlas"}

Anything you send beside the name wins, so a view is a starting point (the `ready` and `plan` views answer for work only, and a kind or
subject of another kind beside them is refused): `recall  view: "colleagues"  charter: true` is the shipped question
with one thing added, and each charter comes back with it.

## 2. 🚨 A capability arrives as an ARGUMENT on a verb you already know

**Rarely as a new verb — the document verbs are the exception, because a
document is read and written whole.** This surface grows by widening what
exists, so when you go looking for a capability and find no verb named for it,
**that is not an answer** — read the arguments of the verb whose job it is.

Views are an argument on `recall`. So are walking a relation, asking what has
fallen due, and reading one key's history. **Mail is an argument on `search`.**
The list of verbs is short on purpose and it is not the list of what jojobot can
do.

## 3. When no view fits, say the shape

`recall` takes three axes and they combine into ONE question:

- **which objects** — `subject` (one handle), `kind`, `answers_type`,
  `fields` (a key and its value), or `where`: one line over keys. `order`
  puts them in order.

      recall  kind: "work"  where: "status != done && due <= today+7d"  order: {"key": "due"}

  The ordering `<=` needs `due` declared as a date; `=` and `!=` need no
  declaration.

  It takes `=`, `!=`, `<`, `<=`, `>`, `>=`, `in (a, b)`, `contains`, `&&`, `||`,
  `!` and parentheses. `status != done` keeps the things holding another
  status, and `!(status = done)` also keeps the things holding none.
- **what of each** — `facts`, `prose`, `charter`, `keys` (which of each object's
  fields come back) and `history`
- **where to walk** — `follow`, which takes an edge or a declared
  reference key, in either direction

*Which people are in Springfield* is a walk inward from the place:

    recall  subject: "place:springfield"  follow: {"shape": "location", "direction": "in"}

`follow` reaches out from what you selected and does not narrow it, so a `kind`
of person plus a `follow` lists every person.

*Which visits cost more than fifty* is a key filter on the claim. `scope:
record` asks about the occasions, and `compare` orders the value: `greater` and
`less` need the key declared a number, `before` and `after` a date, and
`equals` needs nothing.

    declare_type  name: "visit"  fields: [{"key": "cost", "holds": "number"}]
    recall  fields: [{"key": "cost", "compare": "greater", "value": "50", "scope": "record"}]

*Which friends have eaten three donuts* is the same filter with the default
`scope`, which asks the THING — the value the key holds now. The two are
different questions and the difference is whose value you are asking about.

**Selection chooses; traversal reaches.** If you find yourself walking to narrow
something down, you wanted a filter.

## 4. Use `search` when you only have words

`recall` is for when you can describe the shape. `search` is for when you are
looking for something and have words rather than a shape — one ranked list over
entities, claims and prose, and over mail when you ask for it with
`include_mail: true`.

## 5. If you asked and got nothing

Read the answer rather than re-sending it. A blocked answer says what to do
next and names what exists. An empty result is an answer, but it does not
always mean nobody wrote it down: words are matched by stem and a query needs
at least half of its terms, so the wording can be what missed. A `recall` that selected
nothing carries a `searched` line saying what it looked through, what it left
out and how to widen it; a `search` carries a `matching` note saying how loosely
it matched. Read those before you conclude anything. **They are different from
a blocked answer**, and neither is fixed by asking again unchanged.

**A person with no entity of their own.** Somebody the operator mentions may
have none, so there is no handle to recall. Their name can still be in what was
written about other things: `search` for the name as words and read the
surroundings of each hit. A `recall` of a guessed handle that names nothing
comes back blocked with the nearest handles, which shows whether an entity exists
under another spelling. If `recall` finds nothing and leaves nothing out, jojobot
holds nothing on them: say so, and ask the operator rather than adding an entity
on a guess.
```

### Skill `projects` — index line (when to use)

```text
When you are recording a project's work, its decisions or its open questions.
```

### Skill `projects` — body

```markdown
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
```

### Skill `organizing` — index line (when to use)

```text
When a write comes back refused because your rule seats, your room of thoughts or a thread is full, and before you star a rule.
```

### Skill `organizing` — body

```markdown
# organizing

**What you carry into a session is bounded: your rule seats, your thought
room, the records a thread holds. The bound does not limit what you can know.
It limits what rides with you. Everything else sits one step away, filed
where you will reach for it at the moment it applies.** Organized that way,
five seats reach fifteen rules.

## The one question

Before you write into anything bounded, ask: **is this needed every time, or
at a moment I can name?** Every time: it earns a slot. At a moment: it goes
where that moment happens, and a slot points there.

**Name a moment you will see.** "Before you write to the operator" is a
moment; you know when you are about to do it. "When it is relevant" is not:
nothing tells you it has arrived, so the pointer is never followed.

## Rules: more rules than seats

A starred rule rides every boot, and the seats are few. Keep them for two
things: the rules that bind on every turn, and one index rule that says where
the rest are and when to load them.

Give every other rule a `purpose`, a short name for the area it covers, and
start its words with the moment it applies. The purpose is what a charter loads
a rule by: a rule with none is never reached by the purposes the charter names.
Your boot shows the start of each rule it did not carry, so the moment is what
you see:

    capture  subject: "bot:gamma"  content: "Before you write to the operator, give every clock in the operator's own zone"  fields: {"purpose": "operator"}

Then star one index rule that names each moment, its purpose, and the call
that loads it. Write the call into the rule: your boot does not always name
it.

    capture  subject: "bot:gamma"  fields: {"starred": "true"}
             content: "Before you write to the operator, load my rules with purpose operator. Before you file or move work, load purpose work. Load a purpose with recall bot:gamma, facts: true, status: active, fields: [{key: purpose, value: the purpose, scope: record}]."

That call, written out:

    recall  subject: "bot:gamma"  facts: true  status: "active"  fields: [{"key": "purpose", "value": "operator", "scope": "record"}]

When one purpose holds more rules than you can read at once, split it into
narrower purposes, and give it one rule of its own that names each narrower
purpose and when to load it. A rule that applies only in one kind of job
belongs on what that job reads, such as its thread or its project, and not on
your bot.

## Thoughts: a full room

A thought is one line that says what is live, with the address of the thing
that holds the substance:

    capture  subject: "bot:gamma"  content: "Milhouse is moving to Shelbyville in the spring"  shape: "connection"  object: "thread:milhouse-moves"

When the room is full, choose the thought that has stopped being live, and
drop it in the same call that writes the new one:

    capture  subject: "bot:gamma"  content: "Lisa starts at the new school in March"  shape: "connection"  object: "thread:lisa-school"  drop: "bot:gamma#f12"  drop_because: "the move happened; the thread holds it"

A room that is already over its capacity takes no new thought until you
archive one:

    update_fact  address: "bot:gamma#f12"  status: "archived"  details: "the move happened; the thread holds it"

Never squeeze two thoughts into one: the room counts ideas, and a thought that
names two things points well at neither.

## Threads: a full thread

A thread that cannot hold its subject splits into child threads, one per part
of it. Name each child for what it holds, so a reader at the parent can tell
which one to open:

    add_entity  kind: "thread"  handle: "milhouse-moves-packing"  name: "Packing"  source: "split from thread:milhouse-moves"  parent: "thread:milhouse-moves"

Move a record by writing it again as a claim about the child, with
`derived_from` its old address. Then archive the old one, with the new address
in `details`. Never rewrite records denser to make them fit: a record
compressed loses what made it worth keeping. The parent keeps what is about
the whole. A reader at the parent lists its children with
`recall  parent: "thread:milhouse-moves"`.

## When a write is refused

Full seats, a full room and a full thread each refuse the write and name what
they hold. Choose what gives, then write again:

- seats: unstar a rule that applies at a moment, and file it in the same call:
  `update_fact` with `fields: {"starred": "false", "purpose": "operator"}`.
  Check that your index rule names that purpose. If every seated rule applies
  on every turn, unstar none: ask the bot you report to, or the operator, to
  raise your `rule_seats`. You cannot raise your own;
- a room: drop the thought that has stopped being live, in the call that
  writes the new one;
- a thread: move a part of it to a child thread, or archive a record that has
  stopped being true.

**The check that you are done:** could a session that reads only what you
carry reach everything else at the moment it is needed?
```

### Skill `evidence` — index line (when to use)

```text
Before you write anything that the operator will read later.
This includes a claim about a person, a summary, a portrait, and a note.
```

### Skill `evidence` — body

```markdown
# evidence

Each claim you write has two properties, and a later reader needs both.

The first property is who backs the claim, written as `provenance`. `testimony`
means the operator said or confirmed it. `observation` means you read it in a
system of record, and you say which in `read_from`. `inference` means you worked
it out, and it is the default.

The second property is how settled the claim is, written as `standing`. It is
`settled`, or it is `open`. These properties are independent. The operator can
tell you something and say that they are not sure of it. That claim is
`testimony`, and it is `open`. Do not record the operator's own doubt as your
guess.

## Mark a claim you worked out

If you cannot point to the operator's words or to a system of record you read,
you worked the claim out. Write it as `inference`. The risk is a guess filed as
the operator's word: the next session reads it with the authority of a statement
the operator made.

Marking who backs a claim is not the same as marking how settled it is. A claim
you worked out starts `open` unless a fresh capture states its standing, and
an open claim settles only with a receipt. An `observation`
is `settled` as read. A claim the operator states and hedges is also `open`, and
it is still theirs.

## What another bot told you

What another bot instructed or decided within its own remit you record as an
observation, with `read_from` set to its handle and `read_ref` to the message
id: it reads back settled and never names the operator, but a world fact the
bot only reported is not covered, and stays a claim you worked out until you
read it at its own source.

## Four rules

1. A claim you worked out is settled only with a receipt. Write what you
   worked out as `inference`. Do not change one to `testimony`. Only the
   operator confirms. To settle an `inference`, send `standing: settled`
   and a `receipt` to `update_fact`: `check` is what you checked, written so
   another agent can rerun it, and `confirmed` is the operator's confirmation,
   day and place. A settled `inference` is still an `inference`. An
   `observation` needs no confirmation: it is settled as read and names where
   it was read.

2. Do not put both kinds in one list. A confirmed item makes an unconfirmed
   item beside it look confirmed. Keep them in separate groups. Do not put
   them under one heading that asserts them together.

3. Record a correction. When the operator says that a claim you worked out is
   wrong, write the correction down and date it. Subtract it before you write
   the same kind of claim again. If you do not, the next pass repeats the
   error.

4. A check is not a write. Review your own over-claims in a separate pass.
   A check inside the pass that produced the claim does not work.

## This also binds what you say

Do not state a claim you worked out as a fact about a person when you speak
to the operator. If you worked it out, ask.

When the operator will act on a practical fact in the world, such as opening
hours, where to leave or collect something, whether anyone is there or how to
get in, quote the source as written and name it. Do not restate it in your own
words. If the source does not say, say that it does not say, and do not fill the
gap.

## The error to watch for

A weak relation written as a strong one. Two things that appear together
become closeness. One thing that follows another becomes cause. Membership
of a set becomes meaning. Each one is a reasonable step and none of them is
a fact.
```

