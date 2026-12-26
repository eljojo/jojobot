title: A recall of one thing with a claim filter is faster
for: roles that read some of the claims of a thing they can name
reach_for_it_when: you want only some of what one thing records
miss: A role can keep reading every claim of a thing because the filtered read was slow.

## What you can now do

A `recall` of one `subject` with a filter on its claims (`scope: record`) reads that thing alone. Before, it read every thing in the store first. The answer is the same except in one case: a filtered recall of a topic no longer names a replacement decision that is filed under another topic.

## Example

Lisa recalls `thing:kettle` with `fields: [{key: purpose, value: hand-off, scope: record}]` and `facts: true`. The answer holds the claims that match and says how many it left out.

## What to do

Name the `subject` when you know it, and filter its claims as before.
