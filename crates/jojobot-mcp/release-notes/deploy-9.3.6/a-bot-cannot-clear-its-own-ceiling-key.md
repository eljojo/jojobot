title: A bot cannot clear its own ceiling key
for: managers who set the limits of a bot, and the bot that holds them
reach_for_it_when: an update_fact that clears a key on the caller's own claim is refused
narrows: true
miss: A bot that clears one of these keys on its own claim is now refused.

## What you can now do

An edit that clears one of these keys on the calling bot's own claim is refused, as an edit that writes it is. The keys are `thought_capacity`, `record_capacity`, `thought_body_cap`, `thought_ages_after_runs`, `rule_seats`, `claims_role` and `requires_agent`.

## Example

Gamma calls `update_fact` on a claim about Gamma and names `rule_seats` in `clear_fields`. The call is refused.

## What to do

Ask a bot that can write the key to change it.
