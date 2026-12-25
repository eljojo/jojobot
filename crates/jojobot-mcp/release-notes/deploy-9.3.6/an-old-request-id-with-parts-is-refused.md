title: A resend does not finish a half write of the former release
for: roles that resend a call with a request_id that was first sent before the upgrade
reach_for_it_when: a resend says the request_id holds a write that the former writer did not finish
narrows: true
miss: A bot that resends the same request_id to finish a half write is refused, and the rest is not written.

## What you can now do

The former release could leave a `capture`, `update_fact` or `update_entity` partly written. A resend of such a `request_id` is now refused.

## Example

A `capture` landed one part before the upgrade. The same call with the same `request_id` is refused, and the refusal says why.

## What to do

Read the thing back to see which parts landed. Send only the missing work under a new `request_id`.
