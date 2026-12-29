title: A surviving bot can find inherited runs and sent mail
for: roles that continue the work of a bot merged into theirs
reach_for_it_when: you need to continue the work of a bot that merged into yours
miss: A surviving bot may overlook a run it can pick up or a message it can read.

## What you can now do

`list_runs` and the surviving bot's board page include runs from the merged bot. The surviving bot can also find mail the merged bot sent with `search` and read it with `read_message`.

## Example

Lisa merges into Marge. Marge finds one of Lisa's runs in `list_runs` and passes its name to `start_here` to pick it up.

## What to do

To continue a run, find its name in `list_runs` and pass it as `resume` to `start_here`. To find a sent message, use `search` with `include_mail: true`.
