title: A run that never wrote is picked up by its key after a restart
for: roles that boot with start_here and hold a handle
reach_for_it_when: a restart comes between a boot and the first write of its run
miss: A caller that read the handle as gone after a restart sends a second boot and leaves the first run unused.

## What you can now do

A boot keeps the key it hands out on the sessions log. After a restart, the key you hold still opens the run, and your next write lands in it. Before this, a restart between a boot and the first write left the handle unknown until the key was seen again.

A name still cannot take a run that has not written anything. Nothing says it went quiet, so `start_here` with `resume` set to the name is refused, and the refusal says the run is continued only with its own key. A name nothing minted is refused as unknown, as before.

## Example

Milhouse's bot boots and holds the key. The server restarts before the first write. The bot writes with the same key: the write lands in the run the boot began. If the bot sends `resume` with the run's name instead, the answer says the run has not written anything and is continued only with its own key.

## What to do

After a restart, keep writing with the key you hold. Boot again only when a write says the key opens nothing.
