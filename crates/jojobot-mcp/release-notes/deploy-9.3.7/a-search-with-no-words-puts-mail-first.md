title: A search with no words puts mail first
for: roles that search with include_mail and no words
reach_for_it_when: you want the newest mail from a search that has no words
narrows: false
miss: A bot reads the first page as pages and claims, and it holds mail.

## What you can now do

A `search` with no words and `include_mail` puts mail first, newest first. Pages come next, then claims, then things.

## Example

A `search` with the query `*` and `include_mail: true` answers the newest message first.

## What to do

For claims and pages only, leave `include_mail` off. With it on, read on with `offset` to pass the mail.
