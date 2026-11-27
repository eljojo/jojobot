title: The instance_unread block is gone from the receipts of four write verbs
for: roles that read a write receipt for instance_unread to learn that the instance record could not be read
reach_for_it_when: a write receipt carries no instance_unread block where an earlier one named due_on, working_on or status_word_note under not_worked_out
narrows: true
miss: A bot that looks only for instance_unread misses the reads_left entries naming steps the write could not work out.

## What you can now do

The `instance_unread` block is no longer on the receipts of `capture`, `add_entity`, `update_entity` and `update_fact`. The write still lands. When an unreadable instance record prevents a step, the receipt names it under `reads_left.not_worked_out`: `due_on` for the due day, `working_on_fill` for pointing the bot at its work, or `status_word_note` for the note on a status word. Each entry names the read as `instance_fields`. A step the write can work out without the record needs no entry.

## Example

Milhouse's bot moves work it owns to `doing`, a word the instance maps to `now`. The work has a decision day. The instance record cannot be read, so the write lands without working out its due day, filling the bot's `working_on` or judging the status word. The receipt has no `instance_unread`. Its `reads_left.not_worked_out` entries name `due_on`, `working_on_fill` and `status_word_note`, each with `read: "instance_fields"`.

## What to do

Read `reads_left.not_worked_out` on the receipt to see which steps a failed read left undone. An entry says the step was not worked out; it does not say the write failed or that the thing has no value. Use `recall` to read the values the thing holds.
