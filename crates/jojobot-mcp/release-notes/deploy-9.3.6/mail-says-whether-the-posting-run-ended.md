title: Mail says whether the posting run ended
for: roles that read a message another run of the same bot posted
reach_for_it_when: a message carries written_by_other_run
miss: A bot that read a missing answer as a run that ended would drop a note from a run that is still going.

## What you can now do

On a message another run posted, `written_by_other_run.ended` is `false` when that run is still running and `true` when it ended. It is `null` when the run cannot be read.

## Example

Homer's bot reads a message its other run posted. The other run is still running, so `ended` is `false`.

## What to do

Treat `false` as a run that is going, `true` as a run that is over, and `null` as unknown.
