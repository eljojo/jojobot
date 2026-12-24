---
position: 20
when_to_use: When you are about to record a check-in on a loop, or the operator asks to look ahead or back.
offers: CheckIn RHYTHMS_SKILL_TEACHING
---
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
