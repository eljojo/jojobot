title: The instance_unread block is gone from the receipts of four write verbs
for: roles that read a write receipt for instance_unread to learn that the instance record could not be read
reach_for_it_when: a write receipt carries no instance_unread block where an earlier one named due_on, working_on or status_word_note under not_worked_out
narrows: true
miss: A bot that waits for instance_unread on a write receipt to learn that a step was left undone gets no block, and may take the silence for a step that ran.

## What you can now do

The `instance_unread` block is no longer on the receipts of `capture`, `add_entity`, `update_entity` and `update_fact`. The write still lands. When the instance record cannot be read, the due day, the `working_on` fill and the note on a status word are left undone, and the receipt says nothing about them. A read that a write could not make and that the receipt still names is under `reads_left`, with what it left under `not_worked_out`.

## Example

Milhouse's bot moves a work item to `now` while the instance record cannot be read. The write lands. The item gets no due day, the bot's `working_on` is not filled and no status-word note comes back. The receipt has no `instance_unread`.

## What to do

After a write that sets a status or a due day, read the thing again with `recall` to see whether the due day, `working_on` or the note is there. Read `reads_left` on the receipt for the other steps a failed read left off.
