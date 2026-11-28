title: Each node of the dependency picture carries its status, blocked_by and waiting_on
for: roles that plan work with recall over the ready or plan view
reach_for_it_when: you ask what a piece of work needs and who has to move first
narrows: true
miss: A bot that counts on a fixed number of nodes finds fewer in a long picture, and reads a missing node as work that does not exist.

## What you can now do

Each node of `dependencies` in a `ready` or `plan` answer now also carries its `status`, its `blocked_by` (capped) and its `waiting_on`. A node is larger, so a long picture fits fewer nodes under the answer ceiling. What does not fit is named under `left_out`.

## Example

Bart's bot asks the plan of `work:theta`, which sits over `work:sigma` and `work:tau`. Each node comes back with its status, the pieces that block it and the person it waits on. A long picture that fitted before now returns fewer nodes and names the rest under `left_out`.

## What to do

Read `left_out` before you conclude that work is missing. Ask for a smaller part of the board, or for one piece of work, when the picture is long.
