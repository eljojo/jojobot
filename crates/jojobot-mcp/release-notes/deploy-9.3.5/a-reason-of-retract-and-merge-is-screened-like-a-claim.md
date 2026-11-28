title: The reason of retract and merge_entities is screened like a claim's words
for: roles that give a reason when they take back a claim or merge two things
reach_for_it_when: a reason names a thing by its name or handle
narrows: true
miss: A bot writes a name in a reason and finds it stored as plain text with no link, or finds the call refused with nothing written.

## What you can now do

The `reason` of `retract` and of `merge_entities` is screened the way the words of a claim are. A mention in it is stored as a mark of what it names and is rendered back as the name. A mention that names nothing is refused before anything is written: the call answers `status: blocked` with `candidates` and `wrote: false`.

## Example

Lisa's bot retracts a claim with the reason "it is the kettle @thing:kettle". The reason is stored as a mark of that thing and reads back with its name. A reason that mentions a handle no thing holds makes the call answer blocked, with candidates, and the claim stays.

## What to do

Name only things that exist in a reason. When a call answers blocked, use a candidate or drop the mention, and send it again.
