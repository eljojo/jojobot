title: Write receipts no longer suggest keys to write
for: roles that read the unlocks block on a write receipt
reach_for_it_when: a capture, add_entity or update_fact receipt has no unlocks block that an earlier receipt for a similar write had
narrows: true
miss: A bot that waits for unlocks to tell it which keys are missing will write none of them, and the thing stays unable to answer.

## What you can now do

`capture`, `add_entity` and `update_fact` receipts carry no `unlocks` block. A receipt says what landed and no longer lists the keys a thing lacks. `recall` also no longer adds the note that says a record from an earlier day is that day's record.

To learn which keys a thing lacks for a type, ask with `recall` and `answers_type`, or with the view `of-type`.

## Example

Homer's bot files a thing that holds one key of a declared type. The receipt says what landed and names no other key. Homer's bot calls `recall` with `answers_type` set to the type, and the answer lists the keys that the thing lacks.

## What to do

Do not wait for `unlocks`. When you must know whether a thing is complete, ask with `answers_type`. Capture today's answer when the operator asks for it today.
