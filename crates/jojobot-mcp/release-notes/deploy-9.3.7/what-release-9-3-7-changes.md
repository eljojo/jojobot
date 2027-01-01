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
- When the one that stays after a merge takes the name of the merged one, a search for a nickname still finds it.
- A `search` with no words and `include_mail` puts mail first, newest first.
- Search hits of equal score come in the same order each time: things by their handle, then claims by the handle of their thing and then by their number, then pages by their handle, then mail and lines of a run, the oldest first; long texts of near-equal length can change order, because this build counts length exactly where the release rounded it.
- A `search` with no `sid`, or one narrowed to claims, types or kinds, says that it searched no past run.
- A topic or a thread names what replaced an archived decision, also when the replacement is filed elsewhere.
- A `recall` by `needed_by` finds every thing that other work needs.
- A `recall` that filters on what a claim says counts in `archived_excluded` only the archived things that the filter keeps. It counted them before the filter.
- A number that a collection does not hold answers with the nearest five and the next free one.
- `list_runs` and the board show the runs of a bot that merged into yours. They are listed under the bot that stays, and no longer under the old handle.
- A `recall` with `built_on` lists the claims oldest first.
- The search page on the web says how many hits lie past the ones that it lists.
- The web page of a bot with no mail shows an empty mailbox section. It said that the bot owns no mailbox.
- Web pages over damaged data show what the thing holds. Some answered 502, or said that jojobot could not read a section.
- `list_runs` shows `calls: 1` and `refused: 0` for a run that started again and wrote nothing.
- A history of a claim, of a key or of a thing reads in parts, newest first. `not_shown` names how to read on.
- Which objects come back as `unchanged since served` is not the same as before.
- A `recall` with a `clock` under `near` that does not exist answers `blocked` and says what to send. It was a protocol error.
- A read that names one usage record says `withheld: 0`. It also counted the weeks of other bots, which the read did not ask for. A browse of usage still counts them.
- An answer no longer says `candidates_capped: false`.
- A read of a topic counts the decisions that it did not list under `not_shown`, with the `offset` that reads on. It used `decisions_not_shown`.
- A read of past runs with no `sid` says that they were left out because no `sid` was passed. It said that another identity owns them.
- An empty `search` also says under `searched` what it looked through.
- A lesson can arrive on an earlier or a later call of a run than before, as on `search`.
- The `narrows_nothing_note` of a view has other words. The refusal of a view input that names nothing has other words too.
- A bot listed under `connected` carries `charter_elided: false`.
- `narrowed.left_out_keys` no longer names the record of the release notes that a bot was told.
- A claim history that you ask for by a former handle names the claim at its address of now.
- The `related` suggestions of a read are the same each time. They can differ from those of release 9.3.6 when rare words tie.
- A `recall` with `history_record` set to the handle of a merged thing also answers its versions, under `entity_history`.

Writing:
- A call waits six seconds at most. A write that did not begin writes nothing. A write that began is answered as not known yet. `wrap_session` is the exception: once its save has begun, it waits for the save to end and then answers. The first wrap of a run answers with its `wrap_code`. A second wrap of that run closes the window and hands out no code.
- A resend of a `request_id` that release 9.3.6 left half written is refused, and the refusal names what landed. jojobot keeps a `request_id` for 72 hours, so a later resend can write the whole call again.
- A retry of a `journal` entry whose focus did not save before the upgrade is refused.
- A thing is not moved under a thing that sits under it.
- An `update_fact` that adds a need to `depends_on` and would close a loop is refused, as a `capture` always was. The refusal shows the loop. Take one of its needs off with `sets_remove`, then send the edit again. A loop that stands already can be taken apart one need at a time.
- One write refuses two spellings of one key that differ only in space.
- `declare_type` refuses a counter on a key of jojobot, such as `reports_to` or `record_capacity`, and no token lifts it. A counter that such a type already declares no longer counts: the key takes its newest write.
- A bot that made a thread cannot set its ceilings, also when the thread has no claim of that bot.
- In `update_fact` with two bad arguments, a bad `stale_after` is named first.
- A refusal of a name that another kind holds names the token and the reason in its first answer.
- A session whose key the store refused at the start keeps it from its first write.
- A date that you edit in an old claim now moves the due day.
- A `restore_to` sent again with the same `request_id` returns the first receipt and restores nothing. It restored a second time. To restore again, send a new `request_id`.
- A section that `restore_to` brings back as a new claim keeps its days.
- A section that `restore_to` brings back no longer carries two notes of jojobot on the old claim: the reason it was archived for (`archive_reason`) and its worked-out due day (`due_on`).
- A `restore_to` is written whole or not at all. One that a ceiling stops, such as `record_capacity`, writes nothing, so its refusal no longer carries `rewritten`, `recreated`, `archived`, `not_written` and `to_finish`. In 9.3.6 the writes before the stop stayed.
- A member whose number was taken back can leave its collection. The number stays retired.
- A `view` that names several owners in `where` finds the work of all of them.
- `update_entity` on a missing setting target says that the thing is unknown. It wrongly called this a name collision.
- A receipt of a batch or of a tick gives what jojobot stored for you under `derived`.
- An `update_fact` receipt lists only what that call changed.
- A setting that you send again with the same value rewrites its claim in place, and the answer says that nothing changed.
- `update_entity` no longer sends the lesson about `subject` and `purpose`. `capture` still sends it.
- The writes of one call share one time, so bulk marks and run times number differently.
- The room numbers in a size refusal moved a little.
- Some refusals of `capture`, `recall`, `add_entity`, `update_fact`, `journal`, `search`, `update_entity`, `merge_entities`, `rename_entity`, `set_charter`, `post_message`, `declare_type`, `archive_entity`, `mark_processed`, `read_message`, `amend_journal`, `put_document` and `list_entities` have other words. The way forward is the same.
- A refusal can carry `candidates`, also as an empty list, `who_may`, or every handle that was tried.
- Two answers carry one key more: a `Closed` refusal about a run has its `state`, for example `wrapped` or `abandoned`, and a `rename_entity` that makes a document a bot has its `mailbox`.
- A `journal` call saves its entry and its `working_on` in one save, so a save that fails writes neither. A `working_on` that a rule refuses still leaves the entry.
- A `mark_processed` that changes nothing writes no line in the chronology of the run.
- A `capture` warning about a full room or a full record has other words.
- A `capture` refused for a full room no longer sends `ageing`, the setting and its default. A read of the bot says `ages_after_runs` in its `room` when a thought has aged out or the room is over its capacity.
- An `update_fact` that clears a key which another claim still holds says so in `warnings`.
- The `left_out` of a `capture` is a list of `{call, layer}`.
- A starred `capture` on a former handle of a renamed bot can be refused for the boot budget of that bot.
- `put_document` accepts `@<collection>/<N>/<M>` in one section when another section of the same call has `@<collection>/<N>` alone. It refused the call.

Bots and roles:
- The instance has one head, at the top of the assistant's `reports_to` chain, also when no bot that is not archived reports to it. An assistant that reports to nobody is the head, also when no bot reports to it. With no report that is not archived, the head can archive, restore and merge a role of another bot. It was refused.
- A merge is refused when the thoughts it brings do not fit the `thought_capacity` or `thought_body_cap` that the merged thing would hold, also when that number comes with the one that is merged away.
- To merge a bot you need the right to archive it and the bot that stays.
- When a bot is merged into another bot, a session that it has open acts as the other bot at once, with the rights and the box of that bot. Before, this began at the next restart.
- The settings record cannot be renamed, moved, merged or archived.
- The person who is the operator cannot be archived, or merged into another person. To put that person away, the head of the instance first names another person as `operator` on `topic:instance`.
- The chart decides which bot may archive or restore a bot.
- Only the head of the instance changes who the operator is. Another bot with reports and nobody above it is now refused. An assistant that reports to nobody, and that no bot reports to, not even an archived one, may now change or clear `operator`. It was refused.
- While the bot at the top of the chain is archived, its own open session cannot rename, retype or move a role of another bot. It could.
- A handle that a bot has had is not given to anything else. The bot itself may take it back.
- `bot:assistant` and `bot:defrag` keep their handles. Their display names stay free.
- A thing keeps its protection when it gets another kind, is moved or is merged. The refusal names who may do it.
- The thought of an archived bot no longer holds the ceilings of a thread.
- A `start_here` that collides with another write is refused whole. Send it again. A role claim no longer answers `conflict`, so a caller that branches on that word gets this refusal.
- After a restart, a run is not given the lesson about the run name again. A compaction report still asks for the lessons again.
- A `start_here` of a bot with no mailbox no longer says `healed`, or that jojobot opened the box. The answer still names the box.
- The orientation says that each bot has a box. It spoke of named boxes.
- A run that lost its role to a run with the operator's code is over for every write: a `capture` of it is refused, as its `journal` was. Start again with `start_here`, then send the words again.
- A `start_here` that sends a code when nobody is named as the operator is refused with the reason. Start without `challenge` and `code`.
- A `wrap_session` that cannot release a role of the run writes nothing. The run goes on and holds the role. Send the call again.
- A run that stated its day at the start takes writes by that day alone, however many days the clock of the server runs on. Its `journal` and its `wrap_session` land, as its `capture` did. They were refused.
- A `start_here` with `compacted: true` that is refused for its agent writes nothing. In 9.3.6 the run had already forgotten its lessons, and its journal named the compaction.
- A wrap code in `resume` beside `compacted: true` and a `sid` changes nothing: the agent is asked for and the role is claimed as without it. In 9.3.6 the code left out both.
- A run name in `resume` beside `compacted: true` changes nothing, as the text says. In 9.3.6, without a `sid`, the agent was compared with the agent of the run named there. Now it is the agent of the live run.
- A `start_here` with `compacted: true` and the `sid` of a run that was quiet for more than a day is refused with `Closed`, and names the call that goes on. In 9.3.6 it told the caller to send the same call again, and that call was refused too.
- A `start_here` with `compacted: true` and no `sid`, for a `bot` that does not exist, answers as every other `start_here` does: `refusal_code` is `BootingUnknown`, with the candidates. It was `InvalidArguments`.
- A session key that no longer opens its run gets the reason, also when more than 1,024 keys ended after it.

Mail:
- A bot stays a bot. In 9.3.6 a rename or a merge could give a bot another kind, for example make it a thing. Now it is refused, with mail or without. To put something else in the place of a bot, archive the bot, then add the thing.
- A thing whose `status` is `done` does not become a `work` or a `project` while something in its `depends_on` is unfinished. Finish that first, or set another `status`, then rename.
- A person with mail is not merged into a thing of another kind, as a rename always refused. A person's mail is private. Keep the person, or merge into another person.
- The bot that stays after a merge can replace an unread message of the merged bot with `supersedes`. It was refused.
- A letter that you sent to a bot that has since become a thing opens for you with `read_message`. It was refused. No other bot can read it.
- A session key whose bot already became something else is refused by every call that needs one.
- A post to a bot that has no mailbox yet is accepted and waits for that bot. It was refused.
- The bot that stays after a merge lists the mail that the merged bot sent, when `list_sent` names the merged bot as `sender`. The list without `sender` does not show that mail while the merged bot keeps its handle.
- After the upgrade, the bot that stays also reads the old mail of a bot that merged into it earlier.
- The bot that stays after a merge can now take the name of the merged bot. The mail of that bot stays in the box, and each letter shows who sent it.
- A very full box names the oldest left-out ids that fit, and counts the rest.
- A full box says that the mail left out was taken and is owed, and how to read it.
- A read names unreadable mail also when it hands you other mail.
- A reply to a note to the operator that you did not send is refused as an unknown id.
- `read_message` with `history` shows the present name of the box on each step.
- When a bot that you managed answers to somebody else, you are no longer told what became of its mail.
- A reply to a message that is not yours, and that you did not write, no longer says that it was set aside. The bot above its reader is not told either. `read_message` still tells it.
- `list_sent` says `private` where it said `private or withheld`.
- A request for a code no longer takes delivery of the waiting mail of the bot that it names. Before, that mail moved to `read` and no session received it.

Apps and the web:
- A deploy event gets 503, not 422, when the outcome of its save is not known. Send the same call again.
- An app call whose body is a list is refused.
- A deploy event too large for one answer to carry gets 422 and writes nothing. Send fewer or shorter values. The same `attempt_id` can be sent again.
- Tool descriptions have other words.

For the operator:
- An app cannot be granted `archive_reason`, `defragged_at`, `engine_record`, `review_mark`, `settings_record` or the record of the release notes that a bot was told, which only jojobot writes. The server does not start with such a grant.
- A start needs a store that release 9.3.6 has started over.
- A start that finds a missing log batch stops and names the positions.
- The server exits when its store process ends, so that the service manager starts both again.
- A start asks again for a log page that is slow or lost.
- The call metrics also count calls at 200 ms and 500 ms.
- The call metrics also count and time each app call, as `app_<operation>`.

Speed: many reads and writes do less work.

Not yet in this release: lean answers by default on every call. An answer can still carry notes and lists that you did not ask for.

## Example

A bot sends a `capture` while the store is slow. The answer says that the outcome is not known. The bot sends the same call with the same `request_id` and reads what became of it.

## What to do

Read the lines for the calls that you make. When a call is refused, follow the words of the refusal before you send it again.
