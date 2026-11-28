title: A role claim is judged against the newest heartbeat, a renewal the State has not read yet included
for: roles that claim a role with capture, update_fact or update_entity while another session may hold it
reach_for_it_when: a claim of a role is refused or lands just after the holder renewed its heartbeat
narrows: true
miss: A bot reads a role claim that landed as proof the holder had gone quiet, when its renewal had not reached the State.

## What you can now do

Before a claim of a role is admitted, jojobot reads the newest heartbeat of the role from where the renewals are kept, and judges the claim against it. This includes a renewal that the claims State has not read yet. A holder whose renewal is fresh keeps the role, and the claim is refused with `RoleTaken`, which names the holder and the moment its hold runs until. A holder whose renewal has run out is displaced as before. The same check runs for a claim made by a capture, a group of claims and an edit. A role claim is still the only write it judges: the other writes to a role object land as before.

## Example

Ned's session renews the heartbeat of its role, and Maude's session claims the same role a moment later, before the State has read the renewal. The claim answers `RoleTaken` with Ned as holder. With the renewal expired, the same claim lands.

## What to do

Read the holder and `until` in the refusal and claim the role again after that moment. Do not take a landed claim as a sign that the holder stopped.
