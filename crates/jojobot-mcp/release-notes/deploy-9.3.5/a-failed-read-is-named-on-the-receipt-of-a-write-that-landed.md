title: A write receipt names the checks a failed read left unmade
for: roles that read a write receipt for a note, a teaching or a question that a write usually returns
reach_for_it_when: a write receipt carries a reads_left entry named moved_to_sets, star_teaching, possible_subject_note, keys_missed_note, near_name_question, echoed_defaults or source_archived_note
miss: A bot that takes a missing note for a check that found nothing may act on a claim that is archived, a key that did not reach a thing, or a thing that resembles the one it made.

## What you can now do

When a read fails after a write has landed, the receipt of `capture`, `update_fact` and `add_entity` names the check it could not make under `reads_left`, with its name under `not_worked_out`. Before, the receipt left the note out and said nothing. The names are `moved_to_sets`, `star_teaching`, `possible_subject_note`, `keys_missed_note`, `near_name_question`, `echoed_defaults` and `source_archived_note`. The write landed and is not refused.

`update_entity` has one change of its own. A mark that reviews a thing now refuses the call when the read of the thing fails. Before, it could write a second standing record beside the first.

## Example

Milhouse's bot captures a claim derived from an archived claim while the claims cannot be read. The claim lands. The receipt has no note that the source is archived, and `reads_left` names `source_archived_note`.

## What to do

Read `reads_left` on a receipt before you take a missing note for a check that found nothing. Call `recall` on the claim or the thing to see what the note would have said. Send a refused mark again.
