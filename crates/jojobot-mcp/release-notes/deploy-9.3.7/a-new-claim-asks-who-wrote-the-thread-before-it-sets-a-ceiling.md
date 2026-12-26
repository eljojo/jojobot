title: A new claim cannot set a ceiling on a thread that the caller wrote
for: roles that write threads and set how much a thread can hold
reach_for_it_when: a capture that sets a ceiling on a thread is refused
miss: A bot that made a thread believes that a capture can still raise the ceilings of that thread.
narrows: true

## What you can now do

The ceilings of a thread now hold against the bot that made it. A bot that writes into a thread cannot set `thought_capacity` or `thought_ages_after_runs` on it with `capture`. This now applies when the only record of the writer is the run that made the thread. `update_fact` already refused it, and `capture` now gives the same answer.

A bot above a writer of the thread still sets these keys.

The third ceiling, `record_capacity`, does not change. `capture` already refused it to that writer, on a thread and on any other kind of thing. On a thing that is not a thread, `thought_capacity` and `thought_ages_after_runs` do not change.

## Example

Gamma makes a thread and writes nothing else. Gamma then sends `capture` on the thread with `sets` `{thought_capacity: "50"}`. The answer is a refusal that names the bot above Gamma.

## What to do

Ask a bot above the writers of the thread to set the ceiling.
