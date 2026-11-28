title: Each node of the dependency picture carries its status, blocked_by and waiting_on
for: roles that plan work with recall over the ready or plan view of one piece of work
reach_for_it_when: you ask what a piece of work needs and who has to move first
narrows: true
miss: A bot that reads the picture for the handles only asks again for each piece, and a bot that expects a fixed number of nodes reads a cut picture as work that does not exist.

## What you can now do

The `dependencies` picture of a `ready` or `plan` answer given a `subject` now carries on each node its `status` and its `waiting_on`, when the piece holds them, and its `ready`. A node that is not ready also carries `blocked_by`, a list of what stops it. The list keeps whole entries up to 3,000 characters, always keeps the first, and counts the rest under `blocked_by_left_out`. The picture is cut to what the rest of the answer leaves under the ceiling, so a long picture holds fewer nodes. The pieces it cuts are counted under `unread`, which lists some of their handles when there is room. A picture with room for a count only comes back as `left_out`, and a picture with no room is left out of the answer.

## Example

Bart's bot asks the `plan` view with `subject` set to `work:theta`, which sits over `work:sigma` and `work:tau`. Each node comes back with its status, and a node that waits comes back with `blocked_by` and `waiting_on`. When the picture is long, the tail comes back as a count under `unread`.

## What to do

Read `unread` and `left_out` before you conclude that work is missing. Read `blocked_by_left_out` before you take the blockers of a node as the whole list: the work's own `depends_on` lists every dependency. Send `keys` on the same call to give the picture room.
