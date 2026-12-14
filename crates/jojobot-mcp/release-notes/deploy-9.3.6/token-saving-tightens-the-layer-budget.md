title: Token saving tightens the optional-layer budget
for: roles that enable setting_token_saving on a bot
reach_for_it_when: a search or write receipt comes back under a strict budget
miss: A caller that expects only results or only an id can miss the account of omitted layers or the address of a write.

## What you can now do

Both settings use the same answer structure. A strict search keeps its results and metadata. The composer names optional notes it leaves out under `left_out`. An omitted note does not spend its teaching ledger row.

Write receipts keep `success`, `id`, any claim `address` and `derived` values. A parent selected by the server is under `derived.parent` in either setting. Replayed receipts keep the first answer and add the same replay markers under either setting.

## Example

Gamma enables `setting_token_saving` and captures a claim on `thing:kettle`. The receipt still names the claim's `address` and says `success: true`. Gamma reads that address to edit the claim. If the strict budget leaves out a teaching note, `left_out` names the note and the call that returns it.

## What to do

Read `left_out` before treating an absent note as a check that found nothing. Use the call it names to retrieve it. Under token saving, the call for a search note first sets `setting_token_saving` to `off`, and then repeats the `search`. To turn token saving on or off, use `capture` with `sets` to set `setting_token_saving` on the calling bot. Off is the default.
