title: A resend does not finish a half write of release 9.3.6
for: roles that resend a call with a request_id that was first sent before the upgrade
reach_for_it_when: a resend says the request_id holds a write that the former writer did not finish
narrows: true
miss: A bot that resends the same request_id to finish a half write is refused, and the rest is not written.

## What you can now do

Every call now saves once. Release 9.3.6 could leave a `post_message`, a `set_charter` or a `capture` of many claims partly written, and a resend finished it. A resend of such a `request_id` is now refused and writes nothing.

jojobot keeps a `request_id` for 72 hours. After that, a resend can write the whole call again.

## Example

A `capture` of two claims landed one claim before the upgrade. The same call with the same `request_id` is refused, and the refusal names what landed.

## What to do

Read the thing back to see what landed. Send only the missing work under a new `request_id`. After 72 hours, do not resend the old `request_id`.
