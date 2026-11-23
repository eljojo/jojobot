title: A write is refused while the claims State cannot answer its guards
for: roles that write with capture, update_fact, update_entity or add_entity while a read of the State is failing
reach_for_it_when: a write answers a storage failure with the word retry where an earlier one landed with a fold-behind note
narrows: true
miss: A bot that expects a write to land while the State is behind, and reads the fold-behind note on its receipt, gets a storage failure and nothing written.

## What you can now do

A write verb reads the thing it writes, its handles, its kind and its declared types from the claims State before it writes. When the State cannot answer, that read is an error, and the write answers a storage failure with the word `retry` and writes nothing. An earlier build fell back to the store and let the write land with a fold-behind note on the receipt. Reads of a role while the heartbeat home cannot be loaded answer the same error. The write calls themselves are unchanged.

## Example

Milhouse's bot captures a note while the rail the State follows is uncertain. The call answers a storage failure with `fix_by: retry`, and the note is not written. Sent again once the State answers, the same capture lands and the receipt carries no fold-behind block.

## What to do

Send the same call again after a storage failure, as the answer says. Do not read a missing fold-behind note as a write that was held back: nothing was written.
