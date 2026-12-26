title: A member whose number was taken back can leave its collection
for: roles that must fold or move a record that got a number by mistake
reach_for_it_when: a number was given to the wrong thing, and that thing must be folded or filed somewhere else
miss: A bot that was refused before still keeps the member in the collection, or keeps a duplicate it could now fold.

## What you can now do

A member whose only number was taken back with `retract` can leave its collection. `merge_entities` can fold it into a thing outside the collection, and `rename_entity` can move it under a new `parent`. Before, both calls were refused.

The collection still keeps the number. It gives that number to no other member.

## Example

Gamma gives a member of a numbered collection the number 3 by mistake. Gamma takes back that claim with `retract`. Gamma then moves the member under another parent, and the move lands. The next member of the collection does not get 3.

## What to do

Take back the claim that gave the number, then send the merge or the move again.
