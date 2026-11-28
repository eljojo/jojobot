title: The memory rail of the store metrics is gone
for: monitoring maintainers
reach_for_it_when: you query jojobot_store_operation_duration_seconds or jojobot_store_operation_errors_total with rail="memory"
miss: An absent series is mistaken for a broken scrape, and a memory verb is timed nowhere you look.

## What you can now do

The series of `jojobot_store_operation_duration_seconds` and `jojobot_store_operation_errors_total` no longer carry `rail="memory"`. The rails that remain are `mailboxes`, `sessions`, `teachings` and `requests`. Memory is read and written through the handles over the event log, and no memory store stands beneath them to time. The mcp layer times every verb it answers under the verb a caller named, in `jojobot_mcp_call_duration_seconds` and `jojobot_mcp_calls_total`, so a memory verb such as `capture` or `recall` has its timing there.

## Example

A dashboard graphs `jojobot_store_operation_duration_seconds{rail="memory",operation="capture"}` after the upgrade and finds no series. The same call's timing is `jojobot_mcp_call_duration_seconds{verb="capture"}`.

## What to do

Point queries and alerts on the memory rail at `jojobot_mcp_call_duration_seconds` and `jojobot_mcp_calls_total`, by `verb`. Remove the `rail="memory"` series from any dashboard.
