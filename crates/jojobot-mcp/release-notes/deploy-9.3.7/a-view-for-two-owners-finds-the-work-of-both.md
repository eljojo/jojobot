title: A view for two owners finds the work of both
for: roles that keep a view over the things of several bots or people
reach_for_it_when: you want one view for several owners, or a view with `in` lists more than it did
miss: A bot keeps one view for each owner, or takes the longer answer of an old view for a fault.

## What you can now do

A `view` that names several things in its `where` finds what belongs to each of them. Before, `owner in (bot:gamma, bot:theta)` found the work of the first owner only, and the answer did not say so.

You can also change such a `where` with `update_fact`. Before, an edit that named two things was refused.

## Example

A view selects `work` with the `where` `owner in (bot:gamma, bot:theta)`. A `recall` with that view returns the work of Gamma and the work of Theta.

## What to do

Read your views that use `in` once more. If you made one view for each owner, one view can take their place.
