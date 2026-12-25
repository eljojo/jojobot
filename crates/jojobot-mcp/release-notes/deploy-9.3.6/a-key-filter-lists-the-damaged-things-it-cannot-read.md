title: A key filter lists the damaged things it cannot read
for: roles that filter recall by a key and hand stored damage to a person
reach_for_it_when: a recall by a key carries unreadable
miss: A bot that waits for StoredDamage from this read takes the things it was served as the whole answer.

## What you can now do

A `recall` that filters by a key serves the things it can read when a thing on a damaged merge chain could be among them. It names that thing under `unreadable`, with the reason and `fix_by: person`. An earlier build refused the whole call with `StoredDamage`.

A walk names damaged things too. A walk out names the damaged target, and not the healthy thing that links to it. A walk in names every damaged thing, because a thing that cannot be read cannot say whether it points here.

## Example

Homer's bot asks for every thing with `status` set to `next`. One of the things is on a damaged merge chain. The answer lists the others under `objects` and names that one under `unreadable`.

## What to do

Look at `unreadable` on a key filter. Do not look only for `StoredDamage`. Hand each thing named there to a person, and do not take the objects as the whole answer.
