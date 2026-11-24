title: A need is written on the work that waits and read from both ends
for: roles that file work, questions or plans and read what waits on what
reach_for_it_when: you are about to write `blocks` on a question, or to ask what finishing a piece of work unblocks
miss: A role that keeps the old recipe writes a forward pointer that nothing reads, and a read of the question never shows what waits on it.

## What you can now do

The projects skill no longer teaches `blocks`. The work that waits names the thing it waits for under its own `depends_on`, and a plain read of the thing it waits for carries `needed_by`, the handles of the work whose `depends_on` names it. `needed_by` is computed from those writes and stored nowhere. A write of `needed_by` is refused and names `depends_on` as the route.

## Example

Marge asks which payment provider to use. Marge makes work:phi as a question and writes `state: drafted` on it. Work:handcart waits on the answer, so Marge writes `depends_on: work:phi` on work:handcart. A read of work:phi now carries `needed_by: work:handcart`.

## What to do

Write `depends_on` on the work that waits, never on the thing it waits for. Read `needed_by` on a piece of work to see what finishing it unblocks. A `blocks` key written before this change is kept as written and nothing reads it as a need.
