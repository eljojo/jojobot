title: A star is refused when the seats of the bot cannot be read
for: roles that put a star on a rule of a bot
reach_for_it_when: a write that stars a rule of a bot comes back refused with a read error where an earlier one landed
narrows: true
miss: A bot that stars a rule while the seat count cannot be read gets a refusal where the star used to land unchecked, and may take it for a rule that is full.

## What you can now do

`capture` with `starred` set to true on a bot, and `update_fact` that stars a rule of a bot, are refused when the held rules or the seat count of that bot cannot be read. Nothing is written. The refusal is the error of the read, so it says which read failed and not that the seats are full. A star that was let through unchecked can go past the seat cap.

## Example

Milhouse's bot stars a new rule on the bot Gamma while the claims cannot be read. The call is refused with the read error, and the rule is not written. The same call lands when the read works and a seat is free.

## What to do

Send the same call again. A read error here is not a full set of seats. If the refusal comes back again, read the bot with `recall` to see whether the claims can be read at all.
