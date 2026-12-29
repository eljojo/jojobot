title: A thing is not moved under what sits under it
for: roles that file things under a parent
reach_for_it_when: a move with `rename_entity` is refused with `MoveUnderDescendant`, or a thing is missing from the roots and from every tree
miss: A bot that turns two levels of a tree round sends the moves in the wrong order and is refused.
narrows: true

## What you can now do

`rename_entity` refuses a `parent` that sits under the thing itself, however deep. Before, the move landed. The two things then sat under each other, and no list of roots and no tree showed them.

The refusal names every thing on the way up from the parent you gave to the thing you move.

## Example

Alpha holds sigma, and sigma holds tau. A move of alpha under tau is refused. The refusal names tau, sigma and alpha. Gamma first moves tau under another parent, and then the move of alpha lands.

## What to do

Make the move that the refusal names, then send your move again. If a thing is missing from every tree, read it by its handle and move it under a parent that is in the tree.
