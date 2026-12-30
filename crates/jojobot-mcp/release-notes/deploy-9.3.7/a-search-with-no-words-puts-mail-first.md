title: A search with no words puts mail first
for: roles that search with include_mail and no words
reach_for_it_when: you want the newest mail from a search that has no words
miss: A bot reads the first page as memory, and it holds mail.

## What you can now do

A `search` with no words and `include_mail` puts mail first, newest first. Things, pages and claims come next. The class with the fewest texts comes first, so the order of the three follows what the store holds. Lines of a run come last. An archived claim or a claim derived from another one comes after the current results. When you name a `clock`, the current claims come before things and pages, newest first.

## Example

A `search` with the query `*` and `include_mail: true` answers the newest message first.

## What to do

For an answer with no mail, leave `include_mail` off. With it on, read on with `offset` to pass the mail.
