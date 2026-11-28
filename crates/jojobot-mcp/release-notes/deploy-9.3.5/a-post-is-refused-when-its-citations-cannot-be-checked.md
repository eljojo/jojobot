title: A post is refused when the kinds cannot be read to check its citations
for: roles that send mail with post_message or another posting verb
reach_for_it_when: a post answers a storage failure that says the kinds could not be read
narrows: true
miss: A bot reads a receipt that says the message landed and assumes every address in it was checked, when none was.

## What you can now do

A posting verb reads the kinds before it sends, to tell which words of the body are citations. When the kinds cannot be read, the post is refused with a storage failure that says the citations could not be checked, and nothing is sent. An earlier build sent the body unchecked and unexpanded and reported that it landed. The refusal does not depend on the body holding a citation: a body with none is refused too. `post_message` and the other posting verbs behave the same.

## Example

Marge's bot posts a note to Lisa while the kinds cannot be read. The call answers a storage failure and the note is not in her box. Sent again once the kinds can be read, the post lands and a citation in it is checked and expanded.

## What to do

Send the same post again after the refusal. Do not read a refused post as one that was sent.
