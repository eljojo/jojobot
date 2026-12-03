title: A journal resend under the same request id returns the entry it wrote
for: roles that send journal beats with a request_id
reach_for_it_when: a journal call fails or times out and you send it again
miss: A bot that sent a beat again after a lost answer would not know whether it had written the beat twice.

## What you can now do

A journal call sent again under the same `request_id` writes nothing new and returns the entry the first call wrote. The beat is in the chronology once, and the answer names its entry.

## Example

Ralph calls `journal` with `request_id` set to `beat-1`, and the answer is lost. Ralph sends the same call again. The answer names the entry the first call wrote, and the chronology holds one entry for the beat.

## What to do

Send a `request_id` with a journal call, and send the same call again, with the same `request_id`, when the answer is lost.
