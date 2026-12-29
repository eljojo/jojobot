title: A due day follows an edit of the date in an old claim
for: roles that keep dates on things that run out, are promised or wait for a decision
reach_for_it_when: you move a date with `update_fact` on a claim that is older than `sets`
miss: A bot moves the due day by hand after the edit, or is surprised that the claim is now an inference.

## What you can now do

An old claim can hold `runs_out`, `decide_by` or `promised_by` among its own `fields`, and the date still reaches the thing. When you edit that date, the day the thing falls due moves with it. Before, the old due day stayed.

The claim then reads as an `inference`, because jojobot works out the due day. A date under `sets` always worked this way. The earlier wording, and who backed it, stay in the history of the claim.

The rule for the words of the operator does not change. Only the session that wrote such a claim edits it in place.

## Example

An old claim says that a permit runs out on 1 March. The session that wrote it changes `runs_out` to 1 April with `update_fact`. The thing falls due on 1 April.

## What to do

Edit the date and read the thing back. You do not have to move the due day yourself.
