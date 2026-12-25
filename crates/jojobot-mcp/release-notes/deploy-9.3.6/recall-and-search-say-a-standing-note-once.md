title: recall and search say a standing note once a session
for: roles that read the notes on a recall or a search answer
reach_for_it_when: a note that an earlier recall or search carried is not on the answer
narrows: true
miss: A bot that reads a missing note as a change in the data is wrong, because it was told the note earlier in the session.

## What you can now do

A session is told each of these notes once. A call with no session is told them each time.

A note about a `held` block is now under `held_note` on the answer. It is not in the block of each object. The note about who backs each value is now one `fields_backing_note` on the answer.

A `search` with results tells each different `left_out` list of default exclusions once. An empty `search` carries the list each time.

## Example

Lisa calls `recall` two times on things that carry a `held` block with a `count` of 0. The first answer carries `held_note`. The second answer does not.

## What to do

Keep what a note says when you are first told it. Do not read a missing note as a changed result.
