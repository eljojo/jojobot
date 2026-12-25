title: The first start closes a session that has no key and does not stop
for: operators who upgrade a store from release 9.3.5
reach_for_it_when: after the upgrade, a session that was active reads abandoned
miss: An operator can think that the upgrade lost a session, when the import closed it because it had no key.

## What you can now do

Release 9.3.5 could store an active session that has no key. The first start of this release imports such a session as abandoned and keeps its history. A wrapped session that has no key keeps its state, and its wrap window closes. The start does not stop.

The log of that start names each session that it closed, in a line that says `the import closed a session that holds no key`.

## Example

The operator upgrades Marge's server from release 9.3.5. One active session of a bot holds no key. The server starts, the session reads abandoned, and the log names it.

## What to do

Nothing. To find the sessions that the import closed, read the log of the first start.
