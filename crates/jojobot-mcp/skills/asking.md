---
position: 30
when_to_use: When you need something out of the graph and are about to work out how to ask for it. Also when a capability seems to be missing, because it usually is not.
---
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
