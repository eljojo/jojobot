title: A post is refused when its citations cannot be checked
for: roles that send mail with post_message or another posting verb that cites an address
reach_for_it_when: a post names an address in its text and the kinds may be unreadable
narrows: true
miss: A bot reads a receipt that says the message landed and assumes every address in it was checked, when none was.

## What you can now do

A posting verb checks the addresses a message cites against the kinds. When the kinds cannot be read, the check cannot be made, and the post is now refused with a `Store` error and nothing is sent. An earlier build sent the message unchecked and the receipt reported that it landed. `post_message` and the other posting verbs behave the same.

## Example

Marge's bot posts a note that cites `work:sigma` while the kinds cannot be read. The call answers a `Store` error and the note is not in the box. Sent again once the kinds can be read, the post lands and its citation is checked.

## What to do

Send the same post again after the refusal. Do not read a refused post as one that was sent.
