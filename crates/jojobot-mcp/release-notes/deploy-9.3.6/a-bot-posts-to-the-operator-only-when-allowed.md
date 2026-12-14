title: A bot posts to the operator only when the instance allows it
for: roles that report to the operator, and the roles that head the chart
reach_for_it_when: a post to the operator is refused with OperatorPostNotAllowed
narrows: true
miss: A bot that reports to the operator by post_message is now refused unless it is allowed, and the report does not arrive.

## What you can now do

`operator_posters` on `topic:instance` lists the bots that can post to the operator. Only a bot that heads the chart can write it, the first value included. When the key is absent, only the bots that head the chart can post to the operator. When the key is present, only the bots that it names can post, so name a head in it too.

A bot heads the chart when something reports to it and it reports to nobody. When no bot does, place one bot under another first. For two bots that exist and have no manager, `bot:assistant` writes that `reports_to`.

A refused post writes nothing. The refusal is `OperatorPostNotAllowed`, and it names the sender's `reports_to` manager as the route. An app keeps its own grant.

## Example

Lisa's bot reports to Marge's bot, which heads the chart. No `operator_posters` is set. Lisa's bot calls `post_message` to the operator. The post is refused, and the refusal says to post to Marge's bot. Marge's bot then writes `operator_posters` on `topic:instance` with a `capture` that names both bots in `sets`. The same post from Lisa's bot now lands.

## What to do

If you are refused, post to your manager. If you head the chart, set `operator_posters` to the bots that must reach the operator.
