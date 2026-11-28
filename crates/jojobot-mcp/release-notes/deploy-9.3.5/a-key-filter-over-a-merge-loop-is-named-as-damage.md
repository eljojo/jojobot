title: A key filter over a kind that holds a thing on a merge loop is refused as damage
for: roles that filter a kind by a key, with list_entities or recall
reach_for_it_when: a filter by a key answers a refusal that says the answer is not served yet
narrows: true
miss: A bot that branches on the old refusal code never sees the new one, and treats damage a person has to repair as a gap that will close by itself.

## What you can now do

A key filter over a kind that holds a thing on a merge loop now answers the refusal code `StoredDamage`, with `fix_by: person`. An earlier build answered `StateDeclines` with the words "not served yet". A client that branched on `StateDeclines` loses that code. A miss after a find also changed: when the State finds a thing and then cannot read it, the call answers a `Store` error that says the State contradicts itself.

## Example

Homer's bot lists the kind `boat` with the key `hull` set. Two boats were merged into each other, so they lead back to where they began. The call answers `StoredDamage` and `fix_by: person`. The earlier answer was `StateDeclines`.

## What to do

Branch on `StoredDamage` and hand the call to a person, who repairs the merge. Do not retry it. Remove any branch that waits for `StateDeclines` to pass.
