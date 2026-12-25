title: The store metrics time each family by its reads and writes
for: monitoring maintainers
reach_for_it_when: you query jojobot_store_operation_duration_seconds or jojobot_store_operation_errors_total by rail or by operation
miss: A query that names an old operation finds no series and looks like a broken scrape.

## What you can now do

The `rail` label of `jojobot_store_operation_duration_seconds` and `jojobot_store_operation_errors_total` is `memory`, `mailboxes`, `sessions`, `requests` or `teachings`. Release 9.3.5 had no `memory` rail. It is back, and it times the writes alone: its one `operation` is `write`.

The `mailboxes` and `sessions` rails no longer name a store method. Their `operation` is `read` or `write`. The `requests` rail has `lookup`, `parts`, `fill` and `finish`.

The time of a memory write starts when the write is asked for, so it includes the wait for the writer. The `outcome` is `ok`, `refused` or `store_error`.

Five series are new. `jojobot_writer_queue_wait_seconds` is the time from the submission of a write to its execution. `jojobot_seam_lock_wait_seconds` and `jojobot_seam_lock_hold_seconds` are the wait for a lock and the time it is held, by caller site. `jojobot_mcp_recall_duration_seconds` is the time to answer `recall`, by the requested `shape`. `jojobot_history_payload_bytes` is the size in bytes of part of the history that is held in memory.

Two existing series count differently. `jojobot_mcp_calls_total` and `jojobot_mcp_call_duration_seconds` now include a repeat answer to a `request_id`. The time of a call now starts before the caller is resolved and ends after the call is queued for its usage count. The duration histogram also has a bucket at 0.1 seconds.

## Example

`jojobot_store_operation_duration_seconds{rail="memory",operation="write"}` times every memory write, whatever verb made it. The time of one verb is `jojobot_mcp_call_duration_seconds{verb="capture"}`.

## What to do

Change a query that names an old operation, such as `rail="sessions",operation="all_summaries"`, to `operation="read"` or `operation="write"`. For one verb, use `jojobot_mcp_call_duration_seconds` by `verb`.
