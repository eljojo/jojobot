title: A start needs a store that release 9.3.5 has run
for: operators who upgrade a store from a release older than 9.3.5
reach_for_it_when: a start stops with a message that says to run or boot release 9.3.5 first
narrows: true
miss: An operator reads a stopped start as a broken build, when the store needs release 9.3.5 started over it once.

## What you can now do

The migrations up to release 9.3.5 are now one baseline. A start on an empty store applies it. A start on a store that release 9.3.5 has run records it and applies nothing from it. A start on an older store stops and says that the ledger holds only part of the ladder, and to run release 9.3.5 first.

A migration then drops the `kind` table. When a kind that you declared is in that table and not in the log, the start stops, names the kind and says to boot release 9.3.5 first.

A start also stops when the store holds a key that a caller declared under the name of a shipped kind or type, and the build does not ship that key. The error names each such `kind.key`. Release 9.3.5 kept such a key.

## Example

A store was last started by release 9.3.3. The new build starts over it, stops, and says to run release 9.3.5 first. The operator starts release 9.3.5 over the store, stops it, and starts this build.

## What to do

Upgrade to release 9.3.5 and let it start once before you start this build.
