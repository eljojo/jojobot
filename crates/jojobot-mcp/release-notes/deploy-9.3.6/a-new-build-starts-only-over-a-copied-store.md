title: The NixOS service copies the store before a new build starts
for: operators who run the server with the NixOS module
reach_for_it_when: a start stops with a line that begins `store copy: REFUSED`, or you must return to an older build
narrows: true
miss: An operator returns to an older build over an upgraded store, and does not use the copy that was kept for it.

## What you can now do

Return to the build that you ran before, with its data. Before a new build starts over the store, the service copies the store and runs one query on the copy. It keeps the last two copies in `/var/lib/jojobot/store-copies`. The name of each copy is the time it was made and the build that last ran on it. The first copy that this release makes ends in `unnamed`.

The new build does not start when the copy fails its query or when there is no room for it. No copy is deleted to make room. An old build does not start over a store that a newer build used, when a kept copy was taken from the old build. After a failed start the service waits longer each time, up to five minutes, and it stops after ten starts in one hour.

A build from before this release makes no check. Two failed releases in a row push out the older copy. What was written after a copy was made is not in the copy.

## Example

The operator upgrades Marge's server and the new build is bad. The operator stops the service, moves `db` aside, copies the newest directory in `store-copies` to `db`, and only then switches the host to the old build.

## What to do

To go back: stop the service, move `/var/lib/jojobot/db` aside, copy the copy to that path, then switch to the old build. When the start limit was reached, run `systemctl reset-failed jojobot`.
