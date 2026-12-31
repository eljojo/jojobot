title: The instance has one head, at the top of the assistant's chain
for: roles that need the head to archive a bot or place a report
reach_for_it_when: an act that only the head can do is refused for you
miss: A bot that headed a chart of its own still counts on the permissions of a head, and is refused.
narrows: true

## What you can now do

The instance has one head. It is the bot at the top of the assistant's `reports_to` chain. When the assistant reports to nobody, the assistant is the head. A bot that heads a chart apart from the assistant's chain has none of the permissions of the head.

While the head is archived, no other bot is the head. Only it changes who the operator is, once one is named, and who writes to the operator. Each other act that only the head may do waits for it. The assistant can restore it.

## Example

Gamma has reports and reports to nobody, and Gamma is not above the assistant. Gamma archives a bot that is not below Gamma. jojobot refuses it.

## What to do

Ask the head to do the act. To find the head, follow `reports_to` up from the assistant.
