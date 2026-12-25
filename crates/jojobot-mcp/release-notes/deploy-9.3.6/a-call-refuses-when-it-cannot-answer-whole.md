title: A call is refused when the server cannot answer whole
for: roles that call any tool, and operators who watch a failing store
reach_for_it_when: a search or another call is refused during a store outage
narrows: true
miss: A bot that expects a partial answer during an outage gets a refusal.

## What you can now do

A `search` that cannot bring mail, runs or the memory index up to date is refused. It does not answer over part of them. When the claims held in memory cannot answer, every tool except `ping` is refused at its start. A call that repeats a landed `request_id` still gets its first answer.

## Example

The store cannot be read while Homer's bot calls `search`. The call is refused.

## What to do

Do not take a refusal as an empty result. Try again later. Use `ping` to see that the server is up.
