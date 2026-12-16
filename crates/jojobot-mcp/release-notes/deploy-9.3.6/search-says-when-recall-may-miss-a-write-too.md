title: Search says when recall may miss a write too
for: roles that search before they say that something was never written
reach_for_it_when: a search answer carries memory.behind
miss: A bot that reads recall as complete after an unknown write can report that something was never written.

## What you can now do

The `memory.behind` value of a `search` answer can be `unsettled`. It says that jojobot does not know yet whether an earlier write landed. The answer may lack what that write wrote, and so may `recall`. Before, this case answered `stale`, and its note called `recall` complete.

## Example

`"memory": {"searched": true, "behind": "unsettled", "note": "..."}`

## What to do

Do not take an empty answer as proof that nothing was written. The next write settles the state. Search again after it.
