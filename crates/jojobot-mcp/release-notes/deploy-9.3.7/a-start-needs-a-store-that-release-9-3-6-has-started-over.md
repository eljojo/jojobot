title: A start needs a store that release 9.3.6 has started over
for: operators who upgrade a store from a release older than 9.3.6, or restore a backup from one
reach_for_it_when: a start stops with a message that says to start or run release 9.3.6 first
narrows: true
miss: An operator reads a stopped start as a broken build or a lost backup, when the store needs release 9.3.6 started over it once.

## What you can now do

This build does not read the old mail, session or claim tables. Release 9.3.6 moves what they hold into the event log, the first time it starts.

A start on a new, empty store works as before. A start on a store that release 9.3.6 has started over also works. A start on an older store stops, names release 9.3.6 and changes no data. A start on a store where release 9.3.6 stopped before it moved the claims, the mail or the sessions stops and names what is missing.

## Example

A backup was made by release 9.3.5. The operator restores it and starts this build. The start stops. The operator starts release 9.3.6 over the store, lets it serve, stops it, and starts this build.

## What to do

To restore a backup made before release 9.3.6, start release 9.3.6 over it, wait until it serves, stop it, and then start this build.
