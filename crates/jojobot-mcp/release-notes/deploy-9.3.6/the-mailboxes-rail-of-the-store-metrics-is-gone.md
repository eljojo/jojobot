title: The mailboxes rail of the store metrics is gone
for: monitoring maintainers
reach_for_it_when: you query store-operation metrics with rail="mailboxes"
miss: An absent series is mistaken for a broken scrape.

## What you can now do

The series of `jojobot_store_operation_duration_seconds` and `jojobot_store_operation_errors_total` no longer carry `rail="mailboxes"`. The rails that remain are `sessions`, `teachings` and `requests`. Mail reads the State and writes through the event log. There is no mailbox store port to time.

The served mail verbs have their timing in `jojobot_mcp_call_duration_seconds` and their call counts in `jojobot_mcp_calls_total`, by `verb`. Mail State counts remain in `jojobot_mail_messages`; `jojobot_scrape_read_ok{read="mail"}` reports whether the scrape could read them.

## Example

A dashboard queries `jojobot_store_operation_duration_seconds{rail="mailboxes",operation="post_message"}` and finds no series. The served post's timing is `jojobot_mcp_call_duration_seconds{verb="post_message"}`.

## What to do

Remove the `rail="mailboxes"` series from dashboards and alerts. Use the served verb metrics for calls and the Mail State gauges for queue counts.
