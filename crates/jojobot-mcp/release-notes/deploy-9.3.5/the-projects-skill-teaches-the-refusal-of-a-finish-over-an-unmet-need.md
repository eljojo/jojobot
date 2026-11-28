title: The projects skill teaches the refusal of a finish over an unmet need
for: roles that file work and finish it
reach_for_it_when: you are about to set `status` to `done` on work that waits on other work
miss: A role that has not met the refusal learns of it only after its finish is refused, and has no word for the override.

## What you can now do

The projects skill says that setting `status` to `done` on work whose `depends_on` names work that is not finished is refused, and that the refusal names each unmet need. It names the way through: send the same write again with the `override_token` the refusal carries and an `override_reason`.

## Example

Marge sets work:handcart to done while work:phi, which it depends on, is not finished. The write is refused and names work:phi. Marge finishes work:phi first, or sends the write again with the override_token and an override_reason.

## What to do

Finish what a piece of work depends on before you finish the piece. Use the override only for a finish you mean to make over an unmet need, and say why in `override_reason`.
