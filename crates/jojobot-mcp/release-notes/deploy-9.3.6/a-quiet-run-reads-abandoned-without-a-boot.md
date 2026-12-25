title: A quiet run reads abandoned without a boot
for: roles that hold a run open for a day or more, and readers of the start_here answer
reach_for_it_when: a write is refused because the run is abandoned, or a start_here answer has no swept key
narrows: true
miss: A bot that waits for a boot to mark a quiet run does not expect its next write to be refused.

## What you can now do

A run that is stored as active and has gone quiet reads as `abandoned` to every reader. The limit is a day without a beat on the clock, or two stated days for a run that states its day. A boot writes nothing about a quiet run.

A quiet run takes no write until a resume takes it back. A role whose holder run reads `abandoned` reads as free.

The `start_here` answer has no `swept` key and no `unswept` key. The `swept_in` key is now `judged_in`. The answer sends `judged_in` to a run that can be in another frame.

## Example

Homer's run writes nothing for thirty hours. Homer's bot then calls `capture` with the same key. The call is refused. The bot resumes the run with `start_here`, and its next write lands.

## What to do

When a write is refused because the run is abandoned, resume the run with `start_here`. Read `judged_in` where you read `swept_in`. Do not read `swept` or `unswept`.
