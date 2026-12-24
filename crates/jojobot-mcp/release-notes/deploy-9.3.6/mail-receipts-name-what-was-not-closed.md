title: Mail receipts name what was not closed
for: roles that track replies and quote the operator by address
reach_for_it_when: a reply leaves its answered message open or an old note says to retry a failed kinds read
miss: A bot looking for closed.failed misses why a reply left a message open, or expects a citation-check failure that no longer exists.

## What you can now do

A reply that cannot close its answered message names its id and reason under `closed.not_closed`, formerly `closed.failed`.

Closing many messages with `message_ids` is all or nothing. One refused id closes none. The messages close together, so a store failure no longer leaves some of them closed, as the 9.2.4 note described. If the store cannot finish the call, send the same call again.

Citation parsing reads the kinds from memory. The failed kinds-read refusal described in the 9.3.5 note no longer exists. A post to the operator still checks each cited claim and refuses a missing, unreadable or non-testimony claim.

## Example

Homer replies to a set-aside message. The reply lands, and `closed.not_closed` names the message and says why it stays open.

## What to do

Read `closed.not_closed` to see why a reply left its answered message open. After a `message_ids` call that the store could not finish, send the same call again. For a refused citation, fix the cited claim address or provenance as the refusal directs.
