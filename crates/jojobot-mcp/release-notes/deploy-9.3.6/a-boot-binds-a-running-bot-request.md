title: start_here binds a running bot request
for: managers who write bot requests, and the bot each request is for
reach_for_it_when: a boot is refused because the agent does not match the runtime_ref, or an answer carries bound_request
narrows: true
miss: A bot with a valid agent ID can be refused because a running request for it names another runtime.

## What you can now do

A request for a bot is running when its `desired` is `running` and it holds a `runtime_ref`. When the agent of a boot equals that `runtime_ref`, the `start_here` answer carries `session.bound_request`. When a bot has running requests and none matches the agent, the boot is refused before it creates a run or takes a claim. A boot with the operator's code is not refused for this.

## Example

Marge's manager writes a running request with a `runtime_ref` for one runtime. Marge boots with another agent ID, and the boot is refused.

## What to do

Boot with the agent ID that the request names. If the request is wrong, ask the bot that writes it.
