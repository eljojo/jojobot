title: A required agent applies to every boot
for: bots marked requires_agent and their managers
reach_for_it_when: booting a bot that requires a runtime agent
miss: A plain boot without a claim is also refused when it names no required agent.

## What you can now do

A bot marked `requires_agent: true` needs `agent` on every boot that starts a new run, with or without a role claim. A call that carries the `sid` of a run that already recorded an agent can leave it out. Send your runtime's own agent ID. In Paseo, for example, use the value of `$PASEO_AGENT_ID`. The refusal gives the generic route before that runtime example. The operator's code can still take a role without an agent.

## Example

Gamma's manager writes `requires_agent: true` on Gamma. Gamma calls `start_here` without `agent` or `claim`, and the boot is refused before it creates a run. Gamma sends `agent` with its runtime's own ID, and the boot can proceed.

## What to do

Supply your runtime's own agent ID when you boot a new run of a bot marked `requires_agent: true`, even when you send no claim.
