title: A start refuses to drop the old ledger tables unless the log holds each of their rows
for: operators who upgrade a store that still holds the request and app ledger tables
reach_for_it_when: a start stops with a message that the old ledger tables hold rows the log does not
narrows: true
miss: An operator reads a stopped start as a broken build, and restarts it in a loop, when the store needs the earlier release started over it once.

## What you can now do

Three migrations drop the old tables `request_receipt`, `request_part` and `app_write`. Before the first of them, the start checks that the log holds an imported event for each row of each table, matched by the row's primary key. An event of another row no longer stands in for a row. A row whose `written_at` does not parse was never imported and cannot be now: it is not counted, and it is copied with its whole row into `ledger_rows_unparsed` before its table drops. When any table is short, nothing is dropped, and the start stops with a message that names each short table with its row and event counts.

## Example

A store restored from a backup holds 12 rows in `request_receipt`, and the log holds events for 11 of them. The start stops and says `request_receipt: 12 rows, 11 events`, and no table is dropped.

## What to do

Start the release that imports these tables into the log over the store once, then start this build.
