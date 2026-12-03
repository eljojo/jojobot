title: The sessions rail of the store metrics is gone
for: monitoring maintainers
reach_for_it_when: you query store-operation metrics with rail="sessions"
miss: An absent series is mistaken for a broken scrape.

## What you can now do

The series of `jojobot_store_operation_duration_seconds` and `jojobot_store_operation_errors_total` no longer carry `rail="sessions"`. The rail that remains is `teachings`. Runs are read from the State and written through the event log. There is no run store port to time.

The served session verbs have their timing in `jojobot_mcp_call_duration_seconds` and their call counts in `jojobot_mcp_calls_total`, by `verb`. The count of live runs remains in `jojobot_sessions_live`; `jojobot_scrape_read_ok{read="sessions"}` reports whether the scrape could read it.

## Example

A dashboard queries `jojobot_store_operation_duration_seconds{rail="sessions",operation="all_summaries"}` and finds no series. The served read's timing is `jojobot_mcp_call_duration_seconds{verb="list_runs"}`.

## What to do

Remove the `rail="sessions"` series from dashboards and alerts. Use the served verb metrics for calls and `jojobot_sessions_live` for the number of live runs.
