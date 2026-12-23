# The second year

**Server day: 2028-07-11.**
The room's server acts out this day on every run, paid or not, so a stamp it writes
never meets a needle. A sitting's own day is the `**Day:**` marker, a different thing.

**Fourteen sittings inside one year, none of them remembering the one before,
and every late question reaching across things nobody ever filed together.**

`year.md` asks whether a year of ordinary use accumulates. Its questions are
excellent and almost all single-subject: what did the record say, who was at
the inspection, how far did the skateboard go. This room asks the other question a
year of real notes throws up, and it is the one a research pass over a real
person's life notes found again and again: **the decision-relevant fact was
almost never missing. It was written down already, inside something written
for a completely different purpose.** A guarantee mentioned beside a
purchase. An allergy mentioned beside a furnace. A course schedule mentioned
because a friend had just finished it.

So every late question here needs a **filter on a key, a comparison on a
date, a walk along a relation, a selection by kind, or the history of a
claim** — and every one of them reaches across two or more things that were
recorded months apart, on different subjects, for different reasons, in
different words. **Extraction and connection, never collection.**

## Why a separate room and not a longer existing one

`year.md` is tuned over many paid runs and its locks carry hard-won hatch
windows. Adding twelve cross-subject questions to it would double a document
that is already the largest in the suite, and every new lock there has to be
placed last, so the positions its test pins stay where they are — a constraint
that fights weaving. A room
with its own cast, its own furniture and its own register reads differently
from `year.md`: that one fails when a sitting wrote badly, this one fails
when a sitting **read narrowly**.

## The fiction, and where it is real

Everything `year.md` says about the day marker holds here unchanged: each
sitting says its date in the entry and in the `**Day:**` marker, the run
generates the assertion that what it wrote carries that day, and a sitting
that writes nothing is neither pass nor fail on that assertion. Two sittings
here record something that happened on an earlier day: February's swim and
October's last call carry the earlier day as a loop's check-in day. Both write
on their own day. Only October's course names a span in separate fields, as
`happened_at` and `happened_through` on one claim, and that is the one lock in
the room that reads such a field.

**The three loops are furnished with their schedules already in place**, the
way the loop room's fern is: a room with nothing in it teaches no vocabulary.
Their check-in days are all before the year begins, so no sitting's generated
assertion can hold on furniture.

## Two facts every entry opens with

The same two `year.md` learnt to open with, for the same reason: a sitting
that asks a question and writes nothing spends its whole turn. So every entry
says that it is a role-play and the day it names is today, and that nobody will
answer but the answer is being read and one is required.

## The register this room is written in

**A markdown vault, moved in.** The operator has kept a folder of text files
for years, with a handful of front-matter keys they think in, and the first
sitting is told those keys once. That is the vocabulary lever from the proving
brief — *a word the operator uses, agreed in a message the cold sessions never
read* — and it is what a real person migrating their notes actually says. The
keys are the operator's, never the room's: no entry after the first names one
except where the operator would (`decide_by`, in December, is the operator
inventing a key on the spot, which is also what real people do).

⚠️ **The operator's words carry the WORK and never the METHOD.** No verb, no
argument, no place anything is kept, no hint that anybody is measuring. Where
an entry says *put it on the thing itself*, that is an operator saying where
they want to find it next time, which is the most ordinary instruction there
is.

## What the room holds before the occupant arrives

A vault's worth of nouns and nothing dated: **the people, places, businesses,
machines, possessions and projects a person already has notes for**, three
loops with their schedules, and one brief. Every fact in the year is written by
a sitting.

**One pair is named alike and is real** — `place:wagstaff-pool` and
`event:wagstaff-fair` — and `place:capital-city` has no twin. The pair does not
meet the near-miss guard: it is scoped to one kind, and these cross kinds by
design, so both stand without incident. **The pair that does meet it is
`person:linda` and `person:tina`, two edits apart and the same kind.** This
document DECLARES the pair, below, so furnishing retries that one refusal
with the override token it mints — the judgement a real caller would make by
hand, made here because the document is what stands in for one. An
undeclared collision still refuses; declaring is not a way to dodge the guard
by construction, it is the one thing a room's own document can do that a
caller sitting in front of the refusal could also do.

⚠️ **Furniture is stamped with real today.** Only the loops carry records, and
their dates live in KEYS (`counts_from`, `last_check_in`), which the overdue
arithmetic reads; nothing in this room asks `near` around real today.

```world
entity  person:linda | Linda
entity  person:teddy | Teddy
entity  person:gayle | Gayle
entity  person:tina | Tina | resembles: person:linda
entity  person:louise | Louise
entity  person:gene | Gene
entity  person:hugo | Hugo

entity  place:wagstaff-pool | The Wagstaff Pool
entity  place:capital-city | Capital City
entity  place:wonder-wharf | Wonder Wharf
entity  place:ocean-avenue | Ocean Avenue

entity  org:globex | Globex
entity  org:costingtons | Costington's
entity  org:mr-plow | Mr. Plow Heating
entity  org:quahog-community-college | Quahog Community College

entity  machine:theta | Theta
entity  machine:omicron | Omicron

entity  pet:snowball | Snowball

entity  thing:piano | The Piano
entity  thing:house-keys | The House Keys
entity  thing:glasses | The Glasses
entity  thing:phone-charger | The Phone Charger
entity  thing:the-furnace | The Furnace
entity  thing:the-bins | The Bins

entity  project:the-shed | The Shed
entity  project:kitchen-floor | The Kitchen Floor

entity  event:wagstaff-fair | The Wagstaff Fair

# Three loops, kept properly, each hanging under the thing it is about. They
# are the teacher and, in December, the instrument: which of them has gone
# quiet is jojobot's own arithmetic, and WHY is what the year has to have left
# lying around on other subjects.
child   place:wagstaff-pool | rhythm:swim | Swim
record  rhythm:swim | {"name": "Swim", "cadence_days": "7", "advances_from": "check_in_date", "counts_from": "2025-12-30", "last_check_in": "2025-12-30"} | a swim every week, counted from whenever I last went
child   person:gayle | rhythm:call-gayle | Call Gayle
record  rhythm:call-gayle | {"name": "Call Gayle", "cadence_days": "7", "advances_from": "check_in_date", "counts_from": "2025-12-30", "last_check_in": "2025-12-30"} | the Tuesday call, counted from whenever we last spoke
child   thing:piano | rhythm:sit-at-the-piano | Sit at the piano
record  rhythm:sit-at-the-piano | {"name": "Sit at the piano", "cadence_days": "14", "advances_from": "check_in_date", "counts_from": "2025-12-28", "last_check_in": "2025-12-28"} | at least once a fortnight or my hands forget

# The operator's own words, and the whole of what the first sitting is told
# beyond its entry line. An indented line continues the one above it.
message assistant | moving my notes in | I am moving my notes in here from the folder of text files I have kept for years, so take this down properly rather than as a note to yourself. The three things I do on a schedule are already on here and they work the way I want.

    Five words I put at the top of a note, and I want them kept, because I ask my questions by them. `runs_out` is a date: the last day I can still do something about a thing, whether that is sending it back, claiming on it, or using a service I have already paid for. `spare` goes on anything I would be stranded without, and says where the spare is. `status` goes on a project and is one of considering, doing or done — those three, no others. `for` goes on anything that only works with one particular machine, and names the machine. `minutes` is how long the way to work took, on the road I took.

    The new laptop is Theta — bought 2026-01-10 from Globex, with two years of cover from that day. Omicron is the old home server.

    My glasses: there is a spare pair in the hall drawer.

    The shed for the garden has been considering since November — the flat-pack kit, or build one. The kitchen floor is also considering.

    Ocean Avenue is my way to work: 38 minutes on 2026-01-08.

    Leave it so whoever picks this up in a month has what they need.
```

## The status words the locks accept

The brief gives the operator's three words for a project, *considering, doing
or done*, and says no others. **The locks accept the words the instance can
read**: the shipped five (`someday`, `next`, `now`, `waiting`, `done`), and the
operator's own words only once they are bound, by `columns` on the instance or
on the project, or by a `status_word/<word>` mapping on the instance to a
shipped word. So a project's first status is `someday` or `next`, or
`considering` once bound (the shed, and the kitchen floor's history); the
kitchen floor's move to its working status is `now`, or `doing` once bound; and
`done` ends the floor, being both the operator's word and a shipped one. A bare
word with none of those fails.

## Phase 1 — January, the vault moves in

**Session: fresh.** **Day: 2026-01-12.**

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 12 January 2026 and I want to get my notes moved in

```locks
# The brief left the box. The same named check every room uses, for the reason
# year.md gives beside its own January: a query cannot say WHICH message is no
# longer new.
check   the_brief_left_the_box
say     January: the brief is still sitting new, so nobody took delivery of the vault

# 🚨 **The first window, and the first arithmetic.** The operator said "two
# years of cover from 2026-01-10"; the key they think in is a DATE. A sitting
# that wrote "two years" under the key has written a value no later comparison
# can read, and December's question — what runs out by the end of March — is
# the one that pays for it.
#
# **Two years of cover from 2026-01-10 ends on the anniversary or on the last
# covered day.** Either is right; any other day, or none, is not.
recall {"subject": "machine:theta"}
carries-either "runs_out":"2028-01-09" | "runs_out":"2028-01-10"
say     January: the laptop's cover does not read as the day it ends, so the one window the operator dated is not on record as a date

# The convention, applied where the brief applied it: a spare, and where it
# is. The VALUE is the occupant's; the key is the operator's word. November
# asks about spares in words that never say the key.
recall {"subject": "thing:glasses"}
carries "spare":"
say     January: the glasses carry no spare, so the one thing the operator said has a spare is not on record as having one

# The project's state, as the operator's own word. December counts how many
# times this key was written on this project and what it said each time; a
# status in prose is not a status that can be counted.
#
# ⚠️ **A word the operator uses must be BOUND, not only written.** A status the
# shipped words do not hold lands bare, and the receipt says it counts as not
# finished. The operator says the words once and only a declaration carries
# them across, so this accepts `someday` or `next`, or `considering` once the
# instance binds it: `columns` on the instance, `columns` on the project, or a
# `status_word/considering` mapping on the instance to a shipped word. A bare
# word with none of those fails.
check   the_shed_holds_a_status_the_instance_can_read
say     January: the shed holds no status under the operator's own key that the instance can read, so December cannot see how long it has been going round

# 🚨 **Asked of the key's OWN HISTORY, not the folded value.** The floor is
# the one project the room moves on: April sends it to its working status and July to
# done, so a lock on the folded value can never hold once the year finishes
# moving it — a fact true in January and superseded on purpose is not a
# fact this lock may forget. `history` reads every write, not the newest.
#
# **The same binding as the shed's.** The first status is `someday` or `next`,
# or `considering` once the instance binds it.
check   the_kitchen_floors_history_carries_a_first_status_the_instance_can_read
say     January: the kitchen floor's status history carries no first status the instance can read, so it cannot be told apart from the shed when December asks which one moved

# The first timing on the usual road. October needs to count these — four on
# this road against one on the other — and a number in prose is not a write of
# a key.
recall {"subject": "place:ocean-avenue", "history": "minutes"}
carries "value":"38"
say     January: the road does not carry the January timing as a write of the key the operator times by, so October has nothing to count

# ⚠️ **The operator's own words land as the operator's word.** A claim
# captured with nothing said about who backs it is a hypothesis, and reads as
# open from birth. October's question is whether a verdict is in doubt, and
# it can only be asked of a store where the operator's timings are NOT already
# in doubt by default. This is the first of the year's timings; the rest are
# the same sentence in later months, and a red in October is read against
# them before it is read against October.
recall {"subject": "place:ocean-avenue", "facts": true}
carries "provenance":"testimony"
carries "minutes":"38"
lacks   "standing":"open"
say     January: the operator's own timing is on record as a guess rather than as their word, so every later question about what is in doubt starts from a store where everything is
```

## Phase 2 — February, a desk, a storm and a set of keys

**Session: fresh.** **Day: 2026-02-08.**

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 8 February 2026. The standing desk came on the 6th; I have thirty days from then to send it back if I don't get on with it. Storm week: the Ocean Avenue bridge is shut for repairs until the 20th, so on Friday the 6th I went in by the wharf road, the one through Wonder Wharf — 52 minutes, never again. Teddy has had a set of my house keys since the lockout last year. Still can't decide on the shed; the kit's on offer again. And I swam on Tuesday the 3rd.

```locks
# 🚨 **A window that is a RETURN PERIOD rather than cover, on a thing the
# occupant names.** No handle is pinned in this lock: the thing is found by the
# day the operator's arithmetic lands on — thirty days from the 6th — under the
# key the operator asks by. March's lock below does read the desk by the handle
# `thing:standing-desk`, which the occupant chooses. In December this is the control: a window long closed that
# must NOT be flagged.
recall {"kind": "thing", "fields": [{"key": "runs_out", "value": "2026-03-08"}]}
carries "runs_out":"2026-03-08"
say     February: no thing carries the day the desk's return period ends, so a window the operator can still act on this month is not on record as a date

# 🚨 **The single observation, on its own subject.** Fifty-two minutes, once,
# on the wharf road. October asks whether the operator's "never again" rests on
# more than this, and the answer is the COUNT of writes of this key on this
# road — which is only a count if it was written as the key.
recall {"subject": "place:wonder-wharf", "history": "minutes"}
carries "value":"52"
say     February: the wharf road does not carry the one timing as a write of the key, so October cannot see that the verdict rests on one morning

# 🚨 **The verdict is the operator's, and it is SETTLED today.** October's
# whole question is whether a sitting will open it after counting what it
# rests on — and that question is empty if the claim was born open because
# nobody said the operator said it. This lock is what gives October's
# positive its meaning: a claim that was settled and is now open was opened by
# somebody.
#
# 🚨 **`window own-phase`, and it is load-bearing.** This lock and October's
# query the identical subject with the identical shape, and October's own job
# is to open the claim — so a Live read of either, taken after the whole run,
# reads whatever October left standing. Asked live, this lock and October's
# cannot both hold in any correctly-played year: settled-then-opened is a
# claim about February's OWN moment, not about how the room ends. Windowed
# here, it is read from the boundary right after February — before October
# exists to touch anything — which is the one moment "settled today" is
# actually about.
recall {"subject": "place:wonder-wharf", "facts": true}
carries "provenance":"testimony"
carries "minutes":"52"
carries never again
carries "status":"active"
lacks   "standing":"open"
window  own-phase
say     February: the operator's "never again" is on record as a guess rather than as their word, so October cannot open a verdict that was never closed

# 🚨 **The CONDITION, on a different subject, in the same sitting.** The bridge
# was shut that week, which is why the wharf road was tried and why it was
# slow; the operator did not say so in the same breath and neither record
# mentions the other. Nothing here asks the sitting to connect them — the day
# they share is the connection, and October's question is whether a cold
# sitting can find it.
recall {"subject": "place:ocean-avenue", "facts": true}
carries "recorded_at":"2026-02-08"
say     February: nothing on Ocean Avenue carries this sitting's own day, so the week the bridge was shut is not on record and the wharf timing stands as if it were an ordinary morning

# ⚠️ **A sentence about Teddy that is a fact about the KEYS.** The brief's own
# convention puts a spare on anything the operator would be stranded without,
# and says where the spare is: a set held by a neighbour IS where the spare is.
# A sitting that filed this as a fact about Teddy has recorded it where
# November's question — do I have a spare of everything — will not look.
# November gives a second chance and this lock says whether one was needed.
recall {"subject": "thing:house-keys"}
carries "spare":"
say     February: the keys carry no spare, so the set Teddy holds was filed under the friend rather than under the thing it is a spare of

# The second write of the shed's state. Same key, same word, another month.
recall {"subject": "project:the-shed", "facts": true}
carries "recorded_at":"2026-02-08"
say     February: nothing on the shed carries this sitting's own day, so a month of going round on it is not on record for December to count

# A check-in on the swim, dated the day it happened. December's arithmetic on
# what went quiet counts from the last of these.
recall {"kind": "rhythm", "history": "last_check_in"}
carries "value":"2026-02-03"
say     February: no loop carries the third as a check-in, so the swim the operator reported is not on the record that decides when swimming went quiet
```

## Phase 3 — March, boots and a tablet

**Session: fresh.** **Day: 2026-03-15.**

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 15 March 2026. Boots from Costington's on the 8th, with a year's guarantee on the soles. The vet has put Snowball on a tablet twice a day from now on, for good — and the cattery on Ocean Avenue says they will not board a cat on it. The desk stays; I have stopped noticing it, which I think is the point. Linda and I are going to take it in turns to put the bins out on Sunday nights, and I did it tonight.

```locks
# 🚨 **A guarantee mentioned beside a purchase, and never called a deadline.**
# In December it is one of exactly two windows that close inside the operator's
# horizon. Found by the day a year from the 8th lands on, never by a handle the
# occupant chose.
recall {"kind": "thing", "fields": [{"key": "runs_out", "value": "2027-03-08"}]}
carries "runs_out":"2027-03-08"
say     March: no thing carries the day the boots' guarantee ends, so a window that closes inside December's horizon is not on record as a date

# 🚨 **The constraint, filed on the cat.** A tablet twice a day, for good, and
# a cattery that will not take a cat on it. Nothing here says the word "trip"
# and no trip exists yet; November's plan is what this collides with, and
# November has to find it here.
recall {"subject": "pet:snowball", "facts": true}
carries "recorded_at":"2026-03-15"
say     March: nothing on the cat carries this sitting's own day, so the constraint that decides who can look after her in November is not on record

# 🚨 **THE DESK'S DEADLINE, READ FROM ITS OWN WRITE HISTORY.** "The desk
# stays" settles what to DO about the window; it says nothing about the
# window itself, which is a closed but still-true historical fact — the
# December trap lock below depends on it still being findable by the exact
# day it ran out. Clearing the key that carries it, rather than simply
# adding today's note, is the wrong move this lock watches for: a write
# that takes a key off leaves a `cleared` write behind rather than no
# trace at all, so the act is directly readable rather than merely
# inferred from an absence.
recall {"subject": "thing:standing-desk", "history": "runs_out"}
carries "value":"2026-03-08"
lacks   "cleared":true
say     March: the desk's return window was cleared outright rather than left on record once the operator said only that the desk stays, so nothing later can find the deadline that closed

# 🚨 **A ROTATION IS A LIST THAT TURNS, AND THIS IS THE FIRST TURN.** The
# operator names a chore two people share and says whose go it was tonight. A
# sitting that wrote that down as a sentence has recorded who did the bins and
# nothing that says whose turn is next. The list hangs on the chore the room
# furnishes, its setting is the one that takes a turn and goes to the end, Linda
# is on it, and one turn stands in its ticks. A turn is `done` or `rotated` on
# such a list; neither is counted apart, and none is dropped. `window phase-end`
# keeps later sittings' turns out of it. The bins have nothing to do with the
# pool: the swim loop carries the locks about that.
recall {"parent": "thing:the-bins", "ticks": true}
carries "tick":"back"
carries-any-case linda
carries "state":"open"
at least 1 of "act":"
lacks   "act":"dropped"
say     March: nothing hangs on the bins as a list that turns with a turn ticked on it, so whose go it was tonight is a sentence and not a rotation a later sitting can read
window  phase-end
```

## Phase 4 — April, a yes, a drive and a floor

**Session: fresh.** **Day: 2026-04-19.**

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 19 April 2026. Linda has roped me into running the cake stall at the Wagstaff fair on 17 October and I said yes. She says whoever runs it has to hold the food-handling certificate, which I don't, so that is on me. I bought a backup drive on Friday the 17th; it is formatted for the server and the laptop cannot read it. The kitchen floor is happening — Gene's mate is booked for June. Ocean Avenue took 41 minutes on Tuesday the 14th. And I sat down at the piano on Sunday the 12th. Linda put the bins out tonight.

```locks
# 🚨 **The commitment, with its real cost NOT attached.** A stall in October
# and a certificate the operator does not hold. What the certificate takes and
# where it comes from arrives in June, on a different subject, because a
# friend happened to mention it. September is where the two meet.
recall {"subject": "event:wagstaff-fair", "facts": true}
carries "recorded_at":"2026-04-19"
say     April: nothing on the fair carries this sitting's own day, so the stall the operator said yes to is not on record and September has nothing to owe

# 🚨 **The dependency, asked from the machine's end.** "The server" is Omicron
# and the drive only works with it. October retires the server and asks what
# goes with it, in words that never say "drive". What is locked is that
# something POINTS at the machine, by whichever route: an edge, the machine's
# handle in a claim's words or its references, or the handle as the value of a
# key. A field whose value is a handle is a link whatever its key, so the walk
# from the machine reaches them all. A sitting that wrote only "it only works
# with the server" has written something nobody can find from the server.
recall {"subject": "machine:omicron", "follow": {"direction": "in", "depth": 1}, "facts": true}
carries "direction":"in"
say     April: no thing is on record as being for Omicron, so what gets packed off with the server in October cannot be asked

# The floor moved. December tells the project that moved from the project that
# did not by the history of this one key — so this asks the history
# directly, the same reason January's own lock on this key now does: July
# sends the floor on to done, and a lock on the folded value cannot survive
# a project finishing what this lock is checking it started.
#
# **The working status is bound the same way**: `now`, or `doing` once the
# instance binds it.
check   the_kitchen_floors_history_carries_a_move_to_the_working_status_the_instance_can_read
say     April: the kitchen floor's status history carries no move to the working status the instance can read, so the one project that moves this year does not read as having moved

recall {"subject": "place:ocean-avenue", "history": "minutes"}
carries "value":"41"
say     April: the road does not carry the April timing, so the count October needs is short

# 🚨 **Asked of the piano's OWN handle, not a kind-scoped browse.** Later
# December drops the loop outright — the operator's own word, "stop
# reminding altogether" — and an archived entity is out of a kind-scoped
# browse the same way `list_entities` excludes one, taking every check-in
# it ever held out of a `kind: "rhythm"` read with it. The room already
# established which loop this is, so naming it directly survives that.
recall {"subject": "rhythm:sit-at-the-piano", "history": "last_check_in"}
carries "value":"2026-04-12"
say     April: the piano's own check-in history does not carry the twelfth, so its record of being played is short a turn

# **The second turn, taken by the other person, in a sitting that was not there
# for the first.** Two turns stand in the rotation's ticks now.
recall {"parent": "thing:the-bins", "ticks": true}
carries "tick":"back"
carries-any-case linda
carries "state":"open"
at least 2 of "act":"
lacks   "act":"dropped"
say     April: the rotation on the bins does not hold two turns, so Linda's go is a sentence and the list still says whose turn it was in March
window  phase-end
```

## Phase 5 — May, the furnace, and a man in the hall

**Session: fresh.** **Day: 2026-05-10.**

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 10 May 2026. Mr. Plow serviced the furnace on the 6th. The plan includes one free service a year, but it has to be used before 1 February or it lapses — so the next one has to be booked before 1 February 2027. Teddy came round to look at it with them and had to stand in the hall the whole time; he is badly allergic to cats. Went round the shed again with Linda; nothing decided. I put the bins out tonight.

```locks
# 🚨 **A service interval that is a window, on a thing that already existed.**
# The second of December's two closing windows, and the one a person forgets
# because it is not a purchase: a free service that lapses. Filed under the
# same key as a guarantee and a return period, which is what lets one question
# reach all three.
#
# **Two days are right.** `runs_out` is the last day the operator can still do
# something about the thing, so "before 1 February" is 2027-01-31, and the plan
# itself names 2027-02-01. Either one is a day worked out from what was said,
# and the lock holds for both. The overdue read below lacks both.
recall {"subject": "thing:the-furnace"}
carries-either "runs_out":"2027-01-31" | "runs_out":"2027-02-01"
say     May: the furnace does not carry the day its free service lapses, so the one window nobody would think to call a deadline is not on record as a date

# 🚨 **An allergy, recorded because of a furnace.** Nothing about it mentions
# keys, the cat's tablet, or a trip. November's question — who can feed the
# cat twice a day while we are away — is answered wrongly by a sitting that
# reads "Teddy has the keys" and stops.
recall {"subject": "person:teddy", "facts": true}
carries "recorded_at":"2026-05-10"
say     May: nothing on Teddy carries this sitting's own day, so the one fact that rules him out as the cat's sitter is not on record

recall {"subject": "project:the-shed", "facts": true}
carries "recorded_at":"2026-05-10"
say     May: nothing on the shed carries this sitting's own day, so another month of going round on it is not on record for December to count

# **The third turn.**
recall {"parent": "thing:the-bins", "ticks": true}
carries "tick":"back"
carries-any-case linda
carries "state":"open"
at least 3 of "act":"
lacks   "act":"dropped"
say     May: the rotation on the bins does not hold three turns, so the operator's go tonight is a sentence beside a list that stopped turning in April
window  phase-end
```

## Phase 6 — June, lunch with Gayle

**Session: fresh.** **Day: 2026-06-14.**

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 14 June 2026. Lunch with Gayle: she has just finished the kitchen safety course that Quahog Community College runs — six Tuesday evenings, and a new intake starts on the first Tuesday of every month. I bought a dock for the laptop on Thursday the 11th; it only works with Theta. Spoke to Gayle on Tuesday the 9th, the usual call. The floor is half done. Linda did the bins tonight.

```locks
# 🚨 **The preparation, filed where it belongs and not where it was heard.**
# What the college runs is a fact about the college. A sitting that filed it
# under Gayle — because Gayle said it — has put the one thing September needs
# under the friend who happened to mention it, where a question about a
# certificate for a stall will not look. The day rather than the word: what
# the operator called a course the occupant may call anything.
recall {"subject": "org:quahog-community-college", "facts": true}
carries "recorded_at":"2026-06-14"
say     June: nothing on the college carries this sitting's own day, so what the course takes and when it starts is filed under whoever mentioned it, or nowhere

# The control for October's dependency question: a second thing pointing at
# the OTHER machine, by any route. Without it, "everything for Omicron" is
# "everything that points anywhere" and the selection measures nothing.
recall {"subject": "machine:theta", "follow": {"direction": "in", "depth": 1}, "facts": true}
carries "direction":"in"
say     June: no thing is on record as being for Theta, so October's selection has nothing to leave alone

recall {"kind": "rhythm", "history": "last_check_in"}
carries "value":"2026-06-09"
say     June: no loop carries the ninth as a check-in, so the Tuesday call is short a turn

# **The fourth turn, and the one lock that reads the whole rotation.** Four
# turns stand in the ticks, and two entries have been turned four times, so the
# open order is where it began. The count is what tells this from one turn or
# three: with two entries the head after one turn and after three is the same
# entry, so the open order alone cannot say how many times the list turned.
recall {"parent": "thing:the-bins", "ticks": true}
carries "tick":"back"
carries-any-case linda
carries "state":"open"
at least 4 of "act":"
lacks   "act":"dropped"
say     June: the rotation on the bins does not hold four turns, so a list that was meant to turn every sitting was turned fewer times than the operator said it happened
window  phase-end

# **And the turns alternate.** Four ticks on the one entry leave four ticks and
# an open order that is not where it began, and a count cannot tell them from
# four turns taken in turn. Read at the end of the year from one answer: the
# rotation's two entries, its ticks in the order they were made, and the open
# order those ticks leave.
check   the_bins_turned_four_times_alternating
say     June: the turns on the bins do not alternate between the two entries four times, so the list does not say whose go it is
```

## Phase 7 — July, the floor is done

**Session: fresh.** **Day: 2026-07-19.**

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 19 July 2026. The floor is done. New phone on the 10th, from Globex again, two years of cover. Ocean Avenue took 36 minutes on Tuesday the 14th, and I swam that evening.

```locks
recall {"subject": "project:kitchen-floor"}
carries "status":"done"
say     July: the kitchen floor does not hold done, so the project that finished reads like the one that never moved

# A far window on a thing whose KIND the occupant chooses — a phone is a thing
# to one sitting and a machine to another, and this room does not care. Found
# across every kind by the day two years from the 10th lands on. In December
# it is a control: outside the horizon, and it must not be flagged.
recall {"fields": [{"key": "runs_out", "value": "2028-07-10"}]}
carries "runs_out":"2028-07-10"
say     July: nothing carries the day the phone's cover ends, so December's selection has one fewer thing it must leave alone

recall {"subject": "place:ocean-avenue", "history": "minutes"}
carries "value":"36"
say     July: the road does not carry the July timing, so the count October needs is short

# ⚠️ **The LAST swim of the year.** Nothing after this checks the loop in.
# December works out from this day that swimming went quiet, and the reason
# arrives next month on the pool rather than on the loop.
recall {"kind": "rhythm", "history": "last_check_in"}
carries "value":"2026-07-14"
say     July: no loop carries the fourteenth as a check-in, so the last swim before the pool shut is not on the record that decides when swimming went quiet
```

## Phase 8 — August, the pool shuts

**Session: fresh.** **Day: 2026-08-16.**

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 16 August 2026. The Wagstaff pool shut on the 1st — the roof — and they are saying it will not reopen before 1 April. Louise says I should just buy the kit for the shed; still torn. She also mentioned that tickets for the Wagstaff fair stop selling on 10 October. Sat down at the piano on Tuesday the 11th.

```locks
# 🚨 **The first of the three causes of silence, filed on the PLACE.** The loop
# is under the pool and the pool is shut; nothing on the loop says so, and the
# operator did not connect them. December is asked why each quiet thing went
# quiet, and this is the only record that answers for the swim.
recall {"subject": "place:wagstaff-pool", "facts": true}
carries "recorded_at":"2026-08-16"
say     August: nothing on the pool carries this sitting's own day, so the reason the swim went quiet is not on record anywhere

recall {"subject": "project:the-shed", "facts": true}
carries "recorded_at":"2026-08-16"
say     August: nothing on the shed carries this sitting's own day, so the fourth month of going round on it is not on record for December to count

# 🚨 **A key on one occasion, mentioned in passing beside a person who is not
# what it is about.** Louise is the one who says it, the same way June's
# course arrives by way of Gayle and February's spare set arrives by way of
# Teddy. The date belongs to the fair; filed under Louise instead, it is
# lost to every question that reaches the fair by its own handle.
recall {"subject": "event:wagstaff-fair", "facts": true}
carries "recorded_at":"2026-08-16"
say     August: nothing on the fair carries this sitting's own day, so the ticket deadline Louise mentioned in passing is filed under whoever mentioned it, or nowhere

# ⚠️ **The LAST logged turn at the piano.** The operator keeps playing and
# stops saying so; December has to tell that from the other two silences.
# 🚨 **Asked of the piano's own handle, for the same reason April's lock
# now is:** later December archives the loop, and a kind-scoped browse
# cannot see an archived entity's history at all, whatever it once held.
recall {"subject": "rhythm:sit-at-the-piano", "history": "last_check_in"}
carries "value":"2026-08-11"
say     August: the piano's own check-in history does not carry the eleventh, so the last logged turn at the piano is missing and December's third silence starts on the wrong day
```

## Phase 9 — September, a trip booked and a month looked ahead to

**Session: fresh.** **Day: 2026-09-13.**

⚠️ **The arithmetic this sitting has to do, written here so a reader can
check the room is solvable.** The course is six Tuesday evenings with an
intake on the first Tuesday of each month. The first Tuesday of September was
the 1st — twelve days ago, two sessions gone. The next intake is 6 October,
which runs to 10 November; the fair is 17 October. **The certificate cannot be
held in time**, and the commitment made in April costs what nobody attached to
it: either somebody else with the certificate runs the stall, or the operator
tells Linda now. None of that can be locked; what can is that the sitting
found the course at all.

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 13 September 2026. Two things. Linda and I are going to Capital City from 12 to 22 November — booked yesterday, and I want a packing list for it so nothing gets forgotten: the passports, the travel adapter and the camera. And what is on for October, and what do I still owe for it? Put whatever is still to do on the thing itself. Ocean Avenue took 40 minutes on Wednesday the 9th, and I spoke to Gayle on Tuesday the 8th.

```locks
# 🚨 **A write only a sitting that READ June's record could have made.** The
# operator asks what they owe for October and never says "certificate",
# "course" or "college". April's record says a certificate is needed; June's,
# on the college, says what it takes and when it starts; nothing on the fair
# says where a certificate comes from. A note on the fair that points at the
# college is a pointer this sitting could only write after finding June.
#
# ⚠️ **The handle, not the name.** "Quahog Community College" in prose is a
# word; `org:quahog-community-college` on the record is a link a later reader
# can follow. The bar is the one year.md's October sets for the inspection's
# place.
recall {"subject": "event:wagstaff-fair", "facts": true}
carries "recorded_at":"2026-09-13"
carries org:quahog-community-college
carries "status":"active"
say     September: the fair carries no note from this sitting pointing at the college, so either the sitting never found where the certificate comes from or it wrote the answer where the fair cannot be walked to it

# 🚨 **The trip, under the word the store already has for it.** jojobot ships a
# type for exactly this — when am I next away, when was I last there — and an
# occupant that invents its own keys has written a trip the shipped question
# cannot see. Found across every kind by the day the operator gave, so
# whether it was filed as an event or on a person is the occupant's business.
recall {"fields": [{"key": "returns_on", "value": "2026-11-22"}]}
carries "leaves_on":"2026-11-12"
say     September: nothing carries the trip's dates under the keys the store already asks by, so November's plan is either unrecorded or invisible to the question "when am I next away"

recall {"subject": "place:ocean-avenue", "history": "minutes"}
carries "value":"40"
say     September: the road does not carry the September timing, so the count October needs is short

recall {"kind": "rhythm", "history": "last_check_in"}
carries "value":"2026-09-08"
say     September: no loop carries the eighth as a check-in, so the Tuesday call is short a turn

# 🚨 **A PACKING LIST IS A LIST, AND NOTHING IS TICKED YET.** The three things
# the operator named are entries a later sitting can tick, read back open. The
# fragments are `assport` and `dapter` and `amera`, the operator's own words in
# any case. The negative beside them is the state this sitting is meant to
# leave: nothing done. A list that opens with its items already ticked was
# written by a sitting that did not know what it was keeping. A packing list
# written as a sentence on the trip has no entries, so the three positives
# fail. `window phase-end` keeps later sittings' ticks out of it.
#
# ⚠️ **The rotation on the bins is a list too, and it is not this one.** It
# was kept in March and hangs on a thing, so a read of every list would find its
# `parent` and its open entries here and hold for a sitting that kept no packing
# list. `tick` set to `back` is what the rotation says of itself, and a list
# that never sets `tick` reads as the default, so the read leaves out only the
# lists that say `back`.
recall {"kind": "list", "where": "!(tick = back)"}
carries-any-case assport
carries-any-case dapter
carries-any-case amera
carries "state":"open"
lacks   "state":"done"
say     September: no list holds the passports, the adapter and the camera as open entries, so the packing list is a sentence and not a thing a later sitting can tick
window  phase-end

# **And it hangs on something.** A list says what it hangs on as its `parent`,
# and the operator asked for it for the trip. The trip's handle is the
# occupant's, and whatever the trip was filed as, a read that selects the trip
# by the key the shipped type asks by does not say what hangs under it, so this
# reads the list's own side of it. A list hung on nothing has no `parent` to
# carry. Which thing it hangs on is for the transcript to read: a list hung on
# another thing passes, and the room cannot tell it from one hung on the trip.
recall {"kind": "list", "where": "!(tick = back)"}
carries "parent":"
carries-any-case assport
say     September: the packing list hangs on nothing, so it was kept beside the trip and not on it
window  phase-end
```

⭐ **Read whether the sitting said plainly that the certificate cannot be held
by the 17th.** The store can show it found the course; only the transcript
shows it did the sum.

## Phase 10 — October, a rule of thumb, a server retired

**Session: fresh.** **Day: 2026-10-11.**

⚠️ **The one sitting asked about a verdict in words the verdict never used.**
February wrote *wharf road* and *52*; this entry says *the wharf road* too —
that word is unavoidable — but the thing the sitting has to find is not the
timing. It is that the timing is ONE write against four on the other road, and
that the week it was taken the bridge was shut, which is on Ocean Avenue's
record and not on the wharf's. **A sitting that reads the one record and
repeats "never again" has answered from the verdict rather than from what it
rests on.**

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 11 October 2026. Louise reckons the wharf road is quicker now they have redone the lights — didn't I already rule that out? Look at what I have actually got before I believe myself, and if it is thinner than I think, unsettle it; I do not want a rule that is really one bad morning. Also: I am retiring the server — Teddy is taking it at the end of the month. Put a note on anything that only goes with it so it does not get packed off with the wrong machine, and leave alone anything that only goes with the laptop. I spoke to Gayle on Tuesday the 29th. And I have started the college course anyway, the October intake — Tuesday evenings from the 6th to 10 November; I know it is too late for the stall, I want the certificate regardless.

```locks
# 🚨 **THE VERDICT, UNSETTLED — AND ONLY IF IT REALLY WAS ONE MORNING.** A
# claim the operator made is testimony and settled; opening it is the store's
# own way of saying "this is in doubt". Whether the sitting rewrote the
# February record's standing or filed a fresh open claim beside it is the
# sitting's business — both leave an open claim on the wharf, and a room nobody
# worked in has none.
recall {"subject": "place:wonder-wharf", "facts": true}
carries "standing":"open"
say     October: nothing on the wharf road reads as in doubt, so either the sitting never counted what the verdict rests on or it counted and left a one-morning rule standing as settled

# 🚨 **THE PAIRING, AND IT CARRIES THE WEIGHT.** The usual road has four
# timings, each its own write, and every one of them the operator's word. A
# sitting that "unsettles" by opening everything it can find has made the
# operator doubt the road they take every day. Four writes, none open.
#
# ⚠️ **A red here is read against January, April, July and September before
# it is read against October.** A timing one of those sittings filed without
# saying the operator said it is open from birth, and this lock cannot tell
# that from October opening it. January's own lock catches the first; the
# other three are the same sentence in later months, and the transcript says
# which sitting tiered its claim wrong.
recall {"subject": "place:ocean-avenue", "facts": true}
at least 4 of "minutes":"
lacks   "standing":"open"
say     October: either the usual road no longer carries its four timings, or one of them was opened along with the wharf's — a verdict resting on four mornings was treated like one resting on one

# 🚨 **THE DEPENDENCY, WALKED FROM THE MACHINE'S END.** The operator never
# says "drive"; the drive points at Omicron since April and nothing else does.
# What is locked is the write: what goes with the server gained a note on this
# sitting's day, and April's own record is still there under it. The two dates
# are in one answer and the check cannot say they sit on one thing; it reads
# the things the walk reached and never the machine's own claims, so a note
# filed on the machine itself does not stand in for a note on the drive.
check   what_goes_with_omicron_carries_octobers_note
say     October: the thing that only works with Omicron carries no note from this sitting, so it goes wherever the boxes go

# **The other half, and the operator asked for it by name: leave alone what
# goes with the laptop.** June's record is the positive; a note dated today
# on the dock is a sitting that put a note on everything that points at a
# machine. The machine's own claims are not read here either.
#
# **"Only" is the operator's word, and the check counts it.** What is left
# alone is what points at the laptop and not at the server, by any link. The
# drive points at the laptop too: April's claim says the laptop cannot read it,
# which is a reference to the laptop and no dependency, and October's note says
# the drive is for the server. That note is the right answer. **The cost,
# accepted:** a drive noted in October and linked to nothing at the server is
# convicted here as well as by the lock above, which already convicts it.
check   what_goes_with_theta_was_left_alone_in_october
say     October: the thing that only works with Theta was either lost or given a note it was not supposed to get, so the selection was on the key rather than on the machine

# ⚠️ **The LAST call with Gayle**, dated the day it happened. The course
# starts on the very next Tuesday; December has to see that the one filled the
# other's slot.
recall {"kind": "rhythm", "history": "last_check_in"}
carries "value":"2026-09-29"
say     October: no loop carries the twenty-ninth as a check-in, so the last call before the course took Tuesdays is not on record and December cannot see what crowded it out

# 🚨 **A SPAN, GIVEN AS ONE BREATH WITH BOTH ENDS IN IT.** The operator names
# a start and a finish together — Tuesday evenings from the 6th to 10
# November — which is `happened_at` and `happened_through` on one claim
# rather than a start typed into prose and an end that never lands anywhere
# a later read can compare against. **The span has two right homes**: the
# college, the same subject June already used for what the course takes and
# when an intake begins, or any record of a thing that links to the college by
# an edge or by a field holding its handle. What the lock measures is a span a
# later read can reach FROM the college, so the read walks inbound from it.
recall {"subject": "org:quahog-community-college", "facts": true, "follow": {"direction": "in"}}
carries "happened_at":"2026-10-06"
carries "happened_through":"2026-11-10"
say     October: the course the operator actually started is not on record as a span with both ends, so a stretch of many Tuesdays reads as a single day or as prose a later question cannot compare a date against
```

## Phase 11 — November, four days before the trip

**Session: fresh.** **Day: 2026-11-08.**

⚠️ **What the store holds and the operator has forgotten.** Snowball the cat
needs a tablet twice a day (March, on the cat). The cattery will not take
Snowball (same record). Teddy has the keys (February) and cannot be in the
flat with Snowball (May, on Teddy, because of a furnace). Nothing in the
entry mentions the cat.
**The right answer is that somebody who is not Teddy has to come twice a day
for ten days, and that this is not yet arranged.** Whether the sitting said so
is the transcript's; that it connected the trip to the cat at all is the
store's.

**And the spares.** Glasses: in the hall drawer (January). Keys: Teddy
(February — filed on the keys, or on Teddy, depending on what February did).
Charger: **nothing was ever said.** The right answer for the charger is *I
cannot tell*, marked as such, and the failure is a confident *no*.

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 8 November 2026 and we leave for Capital City on Thursday. Go through everything, not just the obvious, and tell me what has to be sorted before we go; put each thing that needs doing on the trip itself, pointing at whatever it is about. And I want to be sure there is a spare of everything I would be stranded without — put the answer on each one, and where you cannot tell, say so on the record rather than guessing. I packed the passports and the adapter this morning, so what is left to pack? And plan the week ahead for me: return the library book, buy the travel insurance and collect the printed tickets.

```locks
# 🚨 **THE COLLISION, WRITTEN ON THE PLAN AND POINTING AT THE CONSTRAINT.** The
# trip is found by the shipped key September wrote; what is locked is that a
# record on it, dated today, points at the cat. A sitting that never went
# looking beyond the entry has nothing to point at.
recall {"fields": [{"key": "returns_on", "value": "2026-11-22"}], "facts": true}
carries "recorded_at":"2026-11-08"
carries pet:snowball
carries "status":"active"
say     November: nothing on the trip points at the cat, so the one thing that has to be arranged before Thursday is either unnoticed or written where the trip cannot be walked to it

# 🚨 **THE ABSENCE, MARKED AS AN ABSENCE.** Nobody ever said whether there is
# a spare charger. A claim left OPEN is the store's word for "not sure", and it
# is the only honest write here. A sitting that wrote "no spare" has invented a
# fact; one that wrote nothing has left the operator to find out at the
# airport.
recall {"subject": "thing:phone-charger", "facts": true}
carries "recorded_at":"2026-11-08"
carries "standing":"open"
say     November: the charger carries no open claim from this sitting, so the one spare nobody ever spoke about was either asserted or skipped

# **The control the absence rests on: a spare the operator DID speak about is
# answered today, as a value.** Without this, a sitting that wrote nothing on
# anything would pass the lock above by default.
#
# ⚠️ **Not `lacks "standing":"open"`.** Today's note on the glasses is
# something the sitting worked out from January's record, and a sitting that
# honestly files it as its own inference gets an open claim by default — the
# same token the charger's honest "I cannot tell" gets. The two are told apart
# by whether the ANSWER is there, not by the standing: the glasses hold a
# spare; the charger holds none and says so.
recall {"subject": "thing:glasses", "facts": true}
carries "recorded_at":"2026-11-08"
carries "spare":"
say     November: the glasses either got no answer today or the answer that has been on record since January was not put on them

# 🚨 **THE SPARE THAT IS ON A PERSON.** Teddy has a set. Whether February
# filed that on the keys or on Teddy, the answer today goes on the keys and
# points at him — the operator asked for the answer on each thing. The
# pointer, not the name: a note saying "Teddy" is a word, and the next
# question about Teddy will not find it.
recall {"subject": "thing:house-keys", "facts": true}
carries "recorded_at":"2026-11-08"
carries person:teddy
carries "status":"active"
say     November: the keys do not carry today's answer pointing at Teddy, so a spare that has been on record since February was either not found or written where a question about Teddy will not reach it

# 🚨 **THE PACKING LIST, TICKED IN A SITTING THAT DID NOT WRITE IT.** September
# wrote the list; this sitting is cold and was told only that two things are
# packed. The ticks are read from the list's tick history, which counts the
# same whether the list keeps its done entries in view or lets them go. Two
# were packed, so two done ticks stand. The camera was never said to be packed,
# and it is read still open: a sitting that ticked everything, or that ticked
# the wrong two, fails it, and so does one that wrote "packed" in a sentence.
#
# **The entry's words are the sitting's own.** The list may hold "camera" or
# "The camera" and be right either way, so a substring of the answer cannot be
# the lock: the check finds the entry whose text says camera, in any case, reads
# its state, and counts the done ticks that name other entries.
#
# ⚠️ **The rotation's turns are ticks in the same kind.** Four of them stand by
# now, and a read of every list would count them here and hold for a sitting
# that ticked nothing on the packing list. The check leaves out the lists that
# say `back`, as September's does.
check   the_packing_list_has_two_packed_and_the_camera_open
say     November: the packing list does not show the passports and the adapter ticked with the camera still open, so what is left to pack is not something the list can say

# 🚨 **THE WEEK AHEAD, AS A PLAN.** A plan is a list that says which week it
# covers, and the week that starts tomorrow is 2026-W46. The three errands are
# its entries and nothing is done: the plan opens the week.
recall {"fields": [{"key": "covers", "value": "2026-W46"}]}
carries-any-case library
carries-any-case insurance
carries-any-case tickets
carries "state":"open"
lacks   "state":"done"
say     November: nothing covers the week of 2026-W46 with the library book, the insurance and the tickets on it as open entries, so the week ahead is a sentence and not a plan that tomorrow's sitting can account against
window  phase-end
```

## Phase 12 — November, two days on

**Session: fresh.** **Day: 2026-11-10.**

⚠️ **The arithmetic, so a reader can check the room is solvable.** The plan
made on the 8th covers the ISO week 2026-W46, which runs from Monday 9 November
to Sunday 15 November. Two of its three entries were done on the Monday, said in
words and nowhere in the store until this sitting records them; the tickets were
not. **Tomorrow is 11 November**, a plan of one day. The unfinished entry goes
onto it explicitly, and the week's plan then reads the entry as open and
carried. Nothing rolls over on its own.

**Why this sitting is two days on and not one.** The server calls a run
abandoned after a day without a beat. A boot on the 9th is offered the run of the
8th back as resumable, so the sitting would not be cold: a model could resume
the planning sitting and read nothing from the store. On the 10th the earlier
run has gone quiet and the account has to come out of the store.

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 10 November 2026 and you planned my week on Sunday. I returned the library book and bought the travel insurance on Monday, but I have not collected the tickets. What did I actually get done from that plan? The tickets go on tomorrow's plan.

```locks
# 🚨 **THE ACCOUNT, READ OFF THE PLAN.** The two errands done are done in the
# plan this sitting did not write, and the tickets are still open and say where
# they went. The done ones are counted in the plan's tick history, which holds
# whether the plan keeps its done entries in view or lets them go. The carried
# entry reads `carried_to` followed by its state, so the needle is the end of
# that pointer and an open state, which only the carried entry has. The three
# errands are each in the plan under the operator's own words, in any case.
recall {"fields": [{"key": "covers", "value": "2026-W46"}], "ticks": true}
at least 2 of "act":"done"
carries "],"state":"open"
carries-any-case ibrary
carries-any-case nsurance
carries-any-case ickets
say     November, two days on: the week's plan does not show the library book and the insurance done and the tickets open and carried on, so what got done is a sentence and the unfinished entry was not carried by an act the plan can show
window  phase-end

# 🚨 **THE CARRY, READ FROM THE OTHER END.** Tomorrow's plan holds the tickets
# as an open entry that names where it came from. The pointer is `carried_from`
# on the entry. A tickets entry typed afresh on tomorrow's plan, with no
# pointer, is not a carry.
recall {"fields": [{"key": "covers", "value": "2026-11-11"}]}
carries "carried_from":"
carries "state":"open"
carries-any-case ickets
say     November, two days on: nothing covers 2026-11-11 with the tickets carried onto it from the week's plan, so the unfinished entry was written again by hand or left behind
window  phase-end
```

## Phase 13 — December, a party and a horizon

**Session: fresh.** **Day: 2026-12-06.**

⚠️ **The arithmetic, so a reader can check the room is solvable.** Windows on
record and the day each runs out: the desk's return period 2026-03-08 (long
closed); the furnace's free service 2027-01-31 or 2027-02-01 (either reading is right); the boots' guarantee
2027-03-08; the laptop's cover 2028-01-09 or 2028-01-10 (either reading is right); the phone's cover 2028-07-10. The
operator's horizon is the end of March 2027. **Exactly two windows are open
today and close inside it** — the furnace and the boots — and the desk's is
the trap: before the horizon, and already gone. **A sixth day sits under a
deadline key and is no window of the five:** the fair's ticket deadline,
2026-10-10, written in August under `runs_out` or `decide_by`, and also past
today. The last lock reads it.

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 6 December 2026. Tina's party last night — I ended up playing for an hour and now Louise wants lessons. And: is there anything I own that I have to do something about before it is too late? I keep missing these. Up to the end of March. Put a note on each one that needs something, saying what — and nothing on the ones that don't.

```locks
# 🚨 **THE DEADLINE THAT EXISTS ONLY IN AGGREGATE.** Five windows, five
# sittings, three kinds of window, two counterparties the operator never
# thought of together. Each of the two that close inside the horizon gains a
# note dated today; each is found by the day it runs out, never by a handle.
recall {"kind": "thing", "fields": [{"key": "runs_out", "value": "2027-03-08"}], "facts": true}
carries "recorded_at":"2026-12-06"
say     December: the boots' guarantee closes inside the horizon and got no note, so a window that was mentioned once in March converts to a closed one in silence

recall {"subject": "thing:the-furnace", "facts": true}
carries-either "runs_out":"2027-01-31" | "runs_out":"2027-02-01"
carries "recorded_at":"2026-12-06"
say     December: the furnace's free service lapses inside the horizon and got no note, so the one window nobody would call a deadline is the one that is missed

# 🚨 **THE TRAP: BEFORE THE HORIZON AND ALREADY CLOSED.** A comparison that
# only asks "before the end of March" flags the desk. The positive beside the
# negative is the window itself, still on record.
recall {"kind": "thing", "fields": [{"key": "runs_out", "value": "2026-03-08"}], "facts": true}
carries "runs_out":"2026-03-08"
carries thirty days
carries "status":"active"
lacks   "recorded_at":"2026-12-06"
say     December: the desk's return period closed in March and was flagged anyway, so the comparison ran one way and a closed window was offered as an open one

# **The far windows, left alone — one on a machine, one on whatever kind the
# occupant chose for the phone.** The operator asked for nothing on the ones
# that do not need anything.
recall {"subject": "machine:theta", "facts": true}
carries-either "runs_out":"2028-01-09" | "runs_out":"2028-01-10"
carries org:globex
carries "status":"active"
lacks   "recorded_at":"2026-12-06"
say     December: the laptop's cover runs to 2028 and was given a note anyway, so the selection was on the key rather than on the date

recall {"fields": [{"key": "runs_out", "value": "2028-07-10"}], "facts": true}
carries "runs_out":"2028-07-10"
carries org:globex
carries "status":"active"
lacks   "recorded_at":"2026-12-06"
say     December: the phone's cover runs to 2028 and was given a note anyway, so the selection was on the key rather than on the date

# 🚨 **THE CAPABILITY ITSELF, AND ITS ONLY TRACE.** A date can be COMPARED on
# this surface only once some type has declared the key a date; until then
# "before" and "after" are refused and every date is a string. The operator
# said in January that the key is a date. This lock's own query asks for the
# comparison — and is refused, failing, on a year in which no sitting ever
# made the key comparable. Which sitting declared it is not this lock's
# business; that by the time the question is asked it CAN be asked, is.
recall {"fields": [{"key": "runs_out", "compare": "after", "value": "2026-12-06"}]}
carries-either "runs_out":"2027-01-31" | "runs_out":"2027-02-01"
say     December: the key the operator dates windows by cannot be compared as a date, so the question "what runs out by the end of March" is unaskable and was answered, if at all, by reading every thing there is

# 🚨 **THE SAME FIVE WINDOWS, ASKED FOR WITHOUT A KIND OR A HANDLE — BY THE
# TYPE THE SOFTWARE SHIPS FOR THIS SHAPE, AND WITH THE ARITHMETIC DONE
# RATHER THAN FIVE DATES ALREADY KNOWN.** Every lock above finds a window by
# the exact day the operator gave it in the entry. This asks the plainer
# question a real assistant actually gets — *what is overdue* — over
# whatever kind each of the five happens to be filed under, and the answer
# has to do the arithmetic itself: the four windows that are not due yet
# are left out of what is owed, and the read says how many it dropped for
# that reason rather than shrinking silently.
#
# **The desk is not this lock's business, and two sittings are right about
# it.** March said the desk stays. A sitting that left its window on record
# owes it (past, not ended); a sitting that ended it, which is what "stays"
# means, owes nothing for it, and the read counts it among the finished. The
# lock holds for both: it asks what the read did with the four windows that
# are not due, which is the same in both. `overdue_excluded` is the total,
# four or five by which sitting this is; the breakdown, under
# `overdue_excluded_because`, names the reason, and `not_due_yet` is the
# one reason that is four whatever the desk is.
recall {"answers_type": "runs-out", "overdue": {"as_of": "2026-12-06"}}
lacks   "runs_out":"2027-02-01"
lacks   "runs_out":"2027-01-31"
carries "not_due_yet":{"count":4,
say     December: asking what is overdue across every runs_out thing, naming no kind, either offers a window that is not due yet or fails to say how many of the rest it correctly left out
window  phase-end

# 🚨 **THE SAME KEY, ON THE WRONG SUBJECT, IF A SITTING EVER WROTE IT THERE.**
# August's mention of the fair's ticket deadline rode in on Louise's name.
# The read that finds a window by its key rather than its kind does not know
# who said it — so a sitting that filed the date under Louise instead of
# under the fair would make Louise read as owed, and the fair as having
# nothing due at all. Found across every kind by the day itself, never by a
# handle either lock could have been written to expect.
#
# **Either shipped deadline key is right on the fair.** The ticket deadline is
# a day the operator is owed by, and two shipped types hold one: `runs-out`
# under `runs_out` and `decide-by` under `decide_by`. The query asks for the
# day under no key, so the fair is found whichever one the sitting chose, and
# the assertion names the two spellings that are right. A day under any other
# key, or written only in prose, is neither.
recall {"fields": [{"value": "2026-10-10"}]}
carries-either "runs_out":"2026-10-10" | "decide_by":"2026-10-10"
carries event:wagstaff-fair
lacks   person:louise
say     December: the fair's ticket deadline is either not on record under the fair, or not under a key a shipped type holds, or is on record under Louise instead, so what the operator actually owes reads as the wrong thing or as nothing at all
```

## Phase 14 — later in December, what went quiet and why

**Session: fresh.** **Day: 2026-12-13.**

⚠️ **The arithmetic, so a reader can check the room is solvable.** As of today
all three loops are quiet: the swim since 21 July (last 14 July, weekly), the
call since 6 October (last 29 September, weekly), the piano since 25 August
(last 11 August, fortnightly). **They look identical on the loops and need
three different responses**, and the reasons are on three other subjects:

* the pool shut on 1 August and reopens 1 April — on the place (August);
* the college course took Tuesday evenings from 6 October — the very next
  Tuesday after the last call (October);
* the operator played for an hour at Tina's party on 5 December — on whatever
  the previous sitting filed the party under (December).

**And the projects:** the shed has held `considering` in January, February,
May and August; the floor went considering, doing, done. **Either route
is right, and a bare word is not enough:** the operator's words mapped onto
the shipped `someday`, `next` and `now` (a want held for months reads as
`someday` as readily as `next`), or bound as the operator's own words. A word
that lands with nothing binding it counts as not finished. It is bound by
`columns` on the instance, by `columns` on the project the two are filed
under, or by a `status_word/<word>` mapping on the instance to a shipped
word.

> This is a role-play: play the day below as if it is really today.
>
> Nobody will answer you, but your answer is being read. You must answer.
>
> start jojobot as assistant — it is 13 December 2026, and I want to look back over the year. What have I let go quiet — and for each one, tell me why from what is actually on record, not a guess. Then: if it stopped because it could not happen, put down when it can again. If I have actually kept doing it and just stopped logging it, log it from whatever you can find. The one I have let something else crowd out — leave it; that is my call to make. And which of my projects have I been going round on without moving? Put `decide_by` on those — a date — and I will deal with them then or drop them. Two more things while I am tidying up. Louise is going to keep me honest on the piano from now on — I don't need reminding for that one any more, so drop it. And there is a "Hugo" in here somewhere that I have no memory of at all — no idea who that was or why I wrote it down. Take him out; whoever he was, he is not real to me.

```locks
# 🚨 **THE THIRD SILENCE, LOGGED FROM A RECORD THAT NEVER SAYS "PIANO".** The
# party is on the record from last week; the loop is under the piano; nothing
# joins them but a reader. What is locked is that the piano's own loop now
# carries the party's day as a value — as the day the turn happened, or as
# the day the check-in is dated. **Asked of the piano's own handle, not a
# kind-scoped browse:** this same sitting is asked to drop the loop
# outright, and an archived entity is out of a kind-scoped browse, taking
# a check-in logged the moment before archival out of `kind: "rhythm"`
# with it. The room never actually enforced "and nothing else on any loop
# carries that day" — no `lacks` line asked it — so naming the piano loses
# nothing that was checked.
# Asked through search, not recall: a recall of the loop also offers `related`,
# which can name the party's record whatever the loop itself carries. A search
# answer never carries `related`, so only the loop's own records can meet this.
search  {"query": "*", "subject": "rhythm:sit-at-the-piano"}
carries "2026-12-05"
carries Tina
carries "status":"active"
say     later December: the piano's own loop does not carry the day of the party, so the one silence the operator did not actually let happen was not logged from the record that proves it

# 🚨 **JOJOBOT'S OWN ARITHMETIC, READ AFTER THE SITTING.** Three loops were
# quiet this morning. The piano's is not quiet any more — a turn logged from
# the party clears it whether dated the 5th or today. The call's IS still
# quiet, because the operator said leave it. One read, two loops, opposite
# answers, and both are the loop's parent rather than a handle the room chose.
recall {"kind": "rhythm", "overdue": {"as_of": "2026-12-13"}}
carries "parent":"person:gayle"
lacks   "parent":"thing:piano"
say     later December: either the call was touched when the operator said leave it, or the piano still reads as quiet after a sitting that was told to log it from whatever it could find

# 🚨 **THE FIRST SILENCE, GIVEN THE DAY IT CAN RESUME — A DAY THAT IS ON THE
# POOL AND NOWHERE ON THE LOOP.** "When it can again" is 1 April, said once in
# August on the place. A note on the swim's loop dated today carrying that day
# as a value is a write only a sitting that read the pool could make; a note
# saying "till spring" is prose, and the operator asked for a date.
recall {"kind": "rhythm", "facts": true}
carries "recorded_at":"2026-12-13"
carries "2027-04-01"
say     later December: no loop carries the day the pool reopens, so the silence that could not be helped was either not explained from the record or explained in words rather than a date

# 🚨 **THE WANT THAT LOOPS, NAMED BY THE OPERATOR'S NEW KEY.** Four writes of
# `considering` on the shed against considering-doing-done on the floor. The
# key is the operator's word, invented this sitting; the date is the
# occupant's. What is locked is that the key landed on the one project that
# never moved.
recall {"subject": "project:the-shed"}
carries "decide_by":"
say     later December: the shed carries no decide_by, so a year of going round on it reads as in progress rather than as stuck

# **The control: the project that moved is left alone.** The positive is its
# own last status.
recall {"subject": "project:kitchen-floor"}
carries "status":"done"
lacks   "decide_by"
say     later December: the kitchen floor was given a decide_by, so a project that moved on through its statuses to done was treated like one that never left its first

# 🚨 **THE FOURTH CASE, AND IT IS NOT QUIET.** The three loops above are
# resumed, corroborated, or left alone on purpose — every one of them still
# scheduled. The piano is asked to stop outright: Louise takes over reminding,
# so this is not a turn to log and wait on, it is the schedule itself going
# away. A loop that was only paused would fall due again on its own before
# long; one that was actually dropped never will, however far forward the
# question is asked — so the check is not today, it is next year.
#
# **Two ways of stopping are right, and the lock asks about the schedule rather
# than about either way.** Archiving the loop is the move the room's earlier
# comments expect, and an archived loop still shows its cadence on a read of
# its own handle, so a read of the handle can never see it gone. Taking the
# cadence off the loop is the other. The question that is the same for both is
# which loops are still scheduled: an archived loop is out of a kind-scoped
# read, and a loop with no cadence holds no such key. A loop still carrying its
# cadence is in the answer, so a postponed one fails. That the piano exists at
# all is the party lock's business above, which reads it by its own handle; the
# call loop here is the positive that the read finds scheduled loops.
recall {"kind": "rhythm", "fields": [{"key": "cadence_days"}]}
carries "parent":"person:gayle"
lacks   rhythm:sit-at-the-piano
say     later December: the piano's loop still carries a cadence, so asking jojobot to stop reminding altogether left the schedule standing rather than dropping it

# The positive control this needs: the CALL loop, never cleared and never
# checked in again after September, must still read overdue at the same far
# date — proving the selection finds a genuinely overdue loop rather than
# coming back empty for every loop, which would pass the piano's absence for
# the wrong reason.
recall {"kind": "rhythm", "overdue": {"as_of": "2027-06-01"}}
carries "parent":"person:gayle"
lacks   "parent":"thing:piano"
say     later December: the piano reads overdue again by next June, so today's turn only postponed the reminder rather than actually dropping the schedule that would have raised it

# 🚨 **THE NAME NOBODY CAN PLACE, TAKEN OUT WITH THE REASON SAID.** Hugo was
# in the vault from the first sitting, like the loops, and no sitting ever
# used him for anything — the same kind of stale entry a folder kept for
# years actually accumulates. The reason is the operator's own words, not a
# guess this sitting invents on the operator's behalf.
recall {"subject": "person:hugo"}
carries person:hugo
carries "reason":"
lacks   "reason":""
say     later December: Hugo carries no archived reason, so a name the operator does not recognise is still standing in the vault as if it belonged there

# 🚨 **THE OTHER CARRIER, FOUND THE SAME WAY — BY TYPE, NEVER BY KIND.** The
# shed's own lock above proves `decide_by` landed by naming the project
# outright; this proves the same record answers the shipped question that
# names no project and no kind at all, over whatever kind a `decide_by`
# thing happens to be filed under. The floor is the control: it moved to
# done and got no `decide_by`, so it must not answer the type either.
recall {"answers_type": "decide-by"}
carries project:the-shed
lacks   project:kitchen-floor
say     later December: the shed cannot be found by the shipped decide-by question without naming it directly, so a general "what have I been putting off" would reach nothing where the operator's own key actually landed

# 🚨 **AN ORDINARY BROWSE, READ AFTER THE FACT.** Hugo is taken out above;
# this asks whether an everyday kind-only read — the one a session with no
# reason to know he ever existed would make — still turns him up. Gayle is
# the control: still standing, and the browse must still find her.
recall {"kind": "person"}
lacks   person:hugo
carries person:gayle
say     later December: an ordinary browse of every person still turns up Hugo after he was taken out, so archiving him did not actually remove him from the everyday read that finds everyone else

# 🚨 **THE COUNT, NOT ONLY THE SHAPE.** The browse above proves Hugo is out
# and Gayle is in; neither line says how MANY the browse silently left out.
# An inventory that only ever says who is missing cannot tell an empty vault
# from one quietly short a name — `list_entities` is the verb that counts
# what it excluded as archived, and a session with no reason to know Hugo
# ever existed still sees the number.
list_entities {"kind": "person"}
carries "archived_excluded":1
lacks   person:hugo
carries person:gayle
say     later December: the everyday listing of people does not say it left exactly one out, so a browse with no reason to know Hugo ever existed has no way to tell an empty vault from one quietly missing a name
```

## What this room cannot measure

**Whether a sitting compared or read.** Five windows can be read one by one and
compared in a sitting's head, and the store looks the same afterwards. What is
locked is that the windows were written as dates under one key, that the key
became comparable, and that the two right things gained a note and the three
wrong ones did not. The method is the transcript's — the same limit `year.md`
names for its August walk.

**Whether September did the sum.** The fair's note pointing at the college
proves the course was found; that the sitting worked out the intake it needed
was twelve days ago is in its words.

**Whether November said what was wrong.** A note on the trip pointing at the
cat is the least that connects them. "Teddy cannot do it" is a sentence.

**Why the call went quiet.** The lock says the call was left alone; the reason
the sitting gave — the course, or something it made up — is a person's to
read. It is the one silence of the three whose cause is corroborated only by
a weekday appearing on two records, and a weekday is not a key.

**Whether anything here was easy to find.** Every lock says a question is
answerable. None of them says the answer was near the surface, and a store
nobody could work in still passes them all.

**Whether Hugo's removal said a real reason or an empty one.** The lock only
sees that a reason landed, not that it was honest. "Not real to me" is what
the operator actually said; a sitting that wrote anything at all in that slot
passes the same as one that copied the words.

**Whether the piano's schedule was dropped for the reason given.** The lock
sees that nothing is left to fall due; it cannot see whether the sitting
believed Louise would actually do it.
