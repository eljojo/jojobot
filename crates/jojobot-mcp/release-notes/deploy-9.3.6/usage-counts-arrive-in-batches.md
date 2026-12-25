title: Usage counts arrive a moment after the call
for: roles that read usage records or served character counts
reach_for_it_when: a count does not include a call that just returned
miss: A bot that reads a count right after a call takes the missing call as not counted.

## What you can now do

The counts of calls and served characters are written in batches, about once a second. A read shows the last batch written. A shutdown writes the waiting counts. A batch that fails is logged and is not written again. A process that dies loses the counts that were not yet written.

## Example

Gamma calls `recall` and reads its usage at once. The call is not in the count yet.

## What to do

Read again after a moment. Do not treat a count as exact to the last call.
