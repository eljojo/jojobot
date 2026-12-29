title: A damaged thing is read as it stands, and takes no write
for: roles that read a kind or a set of things, and roles that check a receipt for what could not be read
reach_for_it_when: you look for `unreadable`, `reads_left` or `not_read` in an answer, or a thing you read carries `merge_loop`
miss: A bot that still waits for an `unreadable` list treats its absence as news. A bot that skips `merge_loop` sends the same refused write again.
narrows: true

## What you can now do

Every read answers. `recall` serves a damaged thing beside the others, so an answer has no `unreadable` list any more, and a plan has none either. A write that landed has worked out everything on its receipt, so no receipt carries `reads_left` or `linked_unread`, and `changed` is never `not_read`.

One kind of damage can still be met: things that were merged into each other in a circle. Each of them is read as itself and carries `merge_loop`, one line that names the others. Such a thing takes no write, no post and no start of its bot until a person repairs it. Mail left for one of them is read by none of the others.

## Example

Two of the twelve things of a kind were merged into each other by an old record. `recall` returns twelve objects. Two of them carry `merge_loop`. A `capture` on one of the two is refused with `fix_by: person`.

## What to do

Stop looking for `unreadable`, `reads_left`, `linked_unread` and `not_read`. The older notes that name them no longer hold. When a thing carries `merge_loop`, give the operator the handles in that line and do not try the write again.
