title: The things that missed a key are now a list
for: roles that set keys on one thing while the write names another
reach_for_it_when: a write receipt says a named thing did not receive the keys
miss: A caller that reads a_named_thing_did_not_receive_them as a sentence gets a list of handles instead.

## What you can now do

On the receipt of `capture` or `update_fact`, `a_named_thing_did_not_receive_them` is a list of the handles that did not get the keys. It was a sentence. The sentence is under the new key `keys_missed_note`, and a session is sent it once.

## Example

Ralph's bot captures on `org:mr-plow` with `sets` and a ref to `thing:the-furnace`. The receipt lists `thing:the-furnace`. The first such receipt of the session also carries `keys_missed_note`.

## What to do

Read the handles from the list on every receipt. Do not wait for the sentence. To set a key on a listed thing, write to that thing.
