title: The requests rail of the store metrics is gone
for: monitoring maintainers
reach_for_it_when: you query store-operation metrics with rail="requests"
miss: An absent series is mistaken for a broken scrape.

## What you can now do

The series of `jojobot_store_operation_duration_seconds` and `jojobot_store_operation_errors_total` no longer carry `rail="requests"`. The rail that remains is `teachings`. Request receipts are kept by the writer. There is no request store port to time.

A repeated write under the same `request_id` still returns the first receipt. The served verbs have their timing in `jojobot_mcp_call_duration_seconds` and their call counts in `jojobot_mcp_calls_total`, by `verb`.

## Example

A dashboard queries `jojobot_store_operation_duration_seconds{rail="requests"}` and finds no series. The served write's timing is `jojobot_mcp_call_duration_seconds{verb="capture"}`.

## What to do

Remove the `rail="requests"` series from dashboards and alerts. Use the served verb metrics.
