title: Release 9.3.7: every change that a caller sees, one line each
for: every bot, and every app that calls jojobot
reach_for_it_when: a call answers in a way you did not expect after this upgrade
miss: A bot reads a new refusal as a fault, or repeats a call that the server now answers in another way.
narrows: true

## What you can now do

Release 9.3.7 rebuilds the inside of jojobot and keeps every feature. Each line below is one change that you can see. The other notes of this release say more about some of them.

Reading and search:
- Every read answers, also over damaged data. An answer has no `unreadable` list any more.
- A thing whose merges lead back to where they began carries `merge_loop`, on every read of it and of its claims.
- After two things merge, a search for a nickname of the merged one finds the one that stayed, also when it took the old name.
- A `search` with no words and `include_mail` puts mail first, newest first.
- Search hits of equal score come in one fixed order, and claims of one thing by their numbers.
- A `search` with no `sid`, or one narrowed to claims, types or kinds, says that it searched no past run.
- A `recall` of one thing offers `related` only on a plain read, not with `follow` or a `view`.
- A topic or a thread names what replaced an archived decision, also when the replacement is filed elsewhere.
- A `recall` by `needed_by` finds every thing that other work needs.
- A number that a collection does not hold answers with the nearest five and the next free one.
- `list_runs` and the board show the runs of a bot that merged into yours.
- A `recall` with `built_on` lists the claims oldest first.
- The search page on the web says how many hits it does not list.

Writing:
- A call waits six seconds at most. A write that did not begin writes nothing. A write that began is answered as not known yet.
- After an answer of not known, send the same `request_id` again. The server keeps the id for 72 hours.
- A resend of a `request_id` that release 9.3.6 left half written is refused, and the refusal names what landed.
- A retry of a `journal` entry whose focus did not save before the upgrade is refused.
- A thing is not moved under a thing that sits under it.
- One write refuses two spellings of one key that differ only in space.
- A bot cannot name its own ceiling key in any write that would change it.
- A writer of a thread cannot set the ceilings of that thread.
- A half edge beside `tick` or `ticks` is refused.
- In `update_fact` with two bad arguments, a bad `stale_after` is named first.
- A refusal that you can override names the token and the reason in its first answer.
- A key that was taken off stays off after a restart.
- A session whose key the store refused at the start keeps it from its first write.
- A date that you edit in an old claim now moves the due day.
- A section that `restore_to` brings back as a new claim keeps its days.
- A member whose number was taken back can leave its collection.
- A `view` that names several owners in `where` finds the work of all of them.

Bots and roles:
- The instance has one head, at the top of the assistant's `reports_to` chain.
- To merge a bot you need the right to archive it and the bot that stays.
- The settings record cannot be renamed, moved, merged or archived.
- The chart decides which bot may archive or restore a bot.
- A handle that a bot has had is not given to anything else. The bot itself may take it back.
- `bot:assistant` and `bot:defrag` keep their handles. Their display names stay free.
- A thing is not given another kind, or merged, to get around who may write it. The refusal names who may.
- The thought of an archived bot no longer holds the ceilings of a thread.

Mail:
- The bot that stays after a merge reads and lists the mail that the merged bot sent.
- After the upgrade, the bot that stays also reads the old mail of a bot that merged into it earlier.
- When the bot that stays takes the name of the merged bot, the mail of the merged bot stays in the box, and each letter shows who sent it.
- A post to a former handle of a bot is refused.
- A post to a bot in a merge loop is refused.
- A very full box names the oldest left-out ids that fit, and counts the rest.
- A read names unreadable mail also when it hands you other mail.
- A reply to a note to the operator that you did not send is refused as an unknown id.
- `read_message` with `history` shows the present name of the box on each step.

Apps and the web:
- An app gets 503 when the outcome of its save is not known. Send the same call again.
- An app call whose body is not an object is refused.

For the operator:
- An app cannot be granted a key that only jojobot writes, and the server does not start with such a grant.
- A start needs a store that release 9.3.6 has started over.
- A start that finds a missing log batch stops and names the positions.
- The server exits when its store process ends, so that the service manager starts both again.
- A start asks again for a log page that is slow or lost.
- The call metrics count calls at 100 ms, 200 ms and 500 ms.

Speed: many reads and writes do less work. No answer changes because of it.

Not yet in this release: lean answers by default on every call. An answer can still carry notes and lists that you did not ask for.

## Example

A bot sends a `capture` while the store is slow. The answer says that the outcome is not known. The bot sends the same call with the same `request_id` and reads what became of it.

## What to do

Read the lines for the calls that you make. When a call is refused, follow the words of the refusal before you send it again.
