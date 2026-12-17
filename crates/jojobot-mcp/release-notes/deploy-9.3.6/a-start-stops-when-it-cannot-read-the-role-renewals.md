title: A start stops when it cannot read the role renewals
for: operators who start the server and read its journal
reach_for_it_when: a start stops with a line that begins ROLE RENEWALS UNAVAILABLE
narrows: true
miss: An operator looks for a fault in the roles, when one table of the store could not be read at the start.

## What you can now do

Read in the journal why the server did not start. A start reads the renewals of every role from the table `role_lease_heartbeat`. When it cannot read them, or a row of the table holds a stamp that does not parse, it stops, and the line names the table and the error. A pass that comes before the read can already have written: a migration that was pending, the begin of a fresh log, or the first snapshot of a log that had none.

Before, the server started and logged a warning. Each read of a role then failed until a later read of the table succeeded.

## Example

The store cannot read the table `role_lease_heartbeat`. The start stops with the line `ROLE RENEWALS UNAVAILABLE`, the name of the table and the error. The operator repairs the store and starts the server again.

## What to do

When a start stops with this line, repair the cause that the line names, then start the server again. The start does not repair the table.
