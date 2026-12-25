title: read_document says when an offset is past the last section
for: roles that read a long document in parts by offset
reach_for_it_when: a read of a document by offset comes back with empty markdown and you need to know whether the document ended
miss: A bot that walks a document by offset can read the empty answer of an offset past the end as a part that holds nothing, and keep asking.

## What you can now do

On a document that holds at least one section, `read_document` with an `offset` at or past the last section answers with `past_the_end`, one line that says how many sections the document has and that nothing is left to read. `list_entities` and `search` already said this. The answer still carries empty `markdown`, the count in `sections`, and no `next_offset`. A document with no section answers without `past_the_end`.

## Example

A document holds three sections. `read_document` with `offset` 3 or 99 returns empty `markdown`, `sections` 3, no `next_offset` and a `past_the_end` line. With `offset` 2 it returns the last section and no `past_the_end`.

## What to do

Stop reading when `next_offset` is absent. If a walk ends on `past_the_end`, the document is complete, so do not retry the offset.
