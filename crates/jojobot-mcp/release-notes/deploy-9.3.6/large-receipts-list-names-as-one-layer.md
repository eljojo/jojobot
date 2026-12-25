title: Large receipts no longer count the names they leave out
for: roles that read add_entity, update_entity, rename_entity or archive_entity receipts
reach_for_it_when: a receipt for a thing with many names has no alternateName
narrows: true
miss: A caller that reads alternateName_count finds no count and can take the thing to have no names.

## What you can now do

A receipt that cannot hold the names leaves out `alternateName` and `foldedNames`, and names the omitted `aliases` layer under `left_out`. It no longer carries `alternateName_count`, `foldedNames_count`, `alternateName_elided` or `foldedNames_elided`.

## Example

Otto renames a thing that has three hundred names. The receipt names the `aliases` layer under `left_out`.

## What to do

Read `left_out`, then `recall` the thing to read its names.
