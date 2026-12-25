title: The first start moves mail and runs into the log and is slower once
for: operators who upgrade a store from release 9.3.5
reach_for_it_when: the first start after the upgrade takes longer than usual to answer, or you think about a return to release 9.3.5
miss: An operator can read the slow first start as a hang, or return to release 9.3.5 and not find the mail written after the upgrade.

## What you can now do

The first start imports the stored mail and runs into the log. A later start does not import them again. The first start is slower than a later start. In one measurement on a full-size store, the first answer took 44.6 seconds on the upgrade and 10.5 seconds on the second start.

A start that cannot import the mail stops with a line that begins `MAIL IMPORT UNAVAILABLE`. A start that cannot import the runs stops with a line that begins `SESSIONS IMPORT UNAVAILABLE`.

Release 9.3.5 reads mail and runs from the mail tables and the session tables. This release writes new mail and new runs to the log. It does not write them to those tables.

## Example

The operator upgrades Marge's server from release 9.3.5. The first start imports the stored mail and runs, and then it answers. The next start imports nothing and answers sooner.

## What to do

Wait for the first start to answer. Before you return to release 9.3.5, remember which tables it reads.
