title: A key filter over a merge loop and a thing the State cannot place are named as damage
for: roles that filter a kind by a key, or read a thing by its handle, and branch on the refusal code
reach_for_it_when: a read answers a refusal that says the answer is not served yet, or a thing that was found and could not be placed
narrows: true
miss: A bot that branches on the old refusal code never sees the new one, and treats damage a person has to repair as a gap that will close by itself.

## What you can now do

A key filter over a kind that holds a thing on a merge loop now answers the refusal code `StoredDamage`, with `fix_by: person`. The sentence names the damage and the things it was found on. An earlier build answered `StateDeclines` with the words "not served yet", and that code no longer exists. A read that finds a thing and cannot place it now answers `StoredDamage` too, and the sentence says the claims State contradicts itself. Both answers say a person must repair the damage, not that the call should be sent again.

## Example

Homer's bot lists the kind `boat` with the key `hull` set. Two boats were merged into each other, so the merges lead back to where they began. The call answers `StoredDamage` and `fix_by: person`, naming the two boats. The earlier answer was `StateDeclines`.

## What to do

Branch on `StoredDamage` and hand the call to a person, who repairs the merge or the State. Do not send the call again. Remove any branch that waits for `StateDeclines`.
