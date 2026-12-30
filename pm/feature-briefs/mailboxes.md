# Mailboxes — how one bot reaches another

> **jojobot** · kind: feature-brief · boot: on-demand

**A place to leave a message for somebody who is not in this conversation.** Bots are colleagues (*Bots and identity — colleagues in an organisation*), and a box is how one reaches another.

## You address the bot, not the box

**A message's recipient is a bot handle.** A box exists underneath it, and it is not a noun a caller holds a model of.

**A bot has exactly one box, always** — the unit of correspondence is the bot, and you scale by adding bots rather than by splitting a box. So a box name carries no addressing power the handle does not already carry, and asking a caller for one teaches them a second vocabulary for the same thing.

**Identity does the addressing on both sides.** The session handle says whose box a read takes from; the recipient handle says whose box a write lands in. Neither takes a box name.

**An unknown handle comes back blocked with candidates, and nothing is written.** The candidates are names a caller already knows from the directory.

## The operator's box

**The operator is a person, and theirs is the one box a person owns.** So that the box stays readable, only a bot named in `operator_posters` on the instance record, or with no list a chart head, writes to it, by the person handle the instance names as its operator; another bot's post writes nothing and is refused, naming its manager, and an app posts under its own grant. The box opens inside the first such post, or the first code request made for the operator, which makes it the one box that does not open with its owner. **No bot reads it, in any state:** no bot takes delivery of it, retires or quarantines its mail, or finds it by search, and a search over mail says it never reaches that box. A writer sees where its mail got to by id, time and subject only. **A post to any other person is refused**, saying that only the operator has a box. The operator reads and finishes their mail on a surface of their own.

**A bot quotes the operator by address, never from memory.** Writing `@kind:slug#fN` in a post to the operator cites a record of their words. When the post is accepted, the address must exist, be readable to the writer and be testimony, or the post is refused, naming the address and the valid form. The words are expanded once and stored with the citation, so a later correction of the source never changes what an old message says was sent, and the body is measured against the ceiling after expansion. **Plain quotation marks are left alone**, because punctuation is not attribution: it wraps titles and other people's speech too. The convention is taught once, on a session's first post into the operator's box. **The guarantee is narrow:** an inference cannot be handed back as the operator's testimony. A record's content is a claim, not a transcript, so a quote by address does not prove verbatim speech.

## Three states, and the middle one is not the last one

`new` → `read` → `processed`.

* **Reading your own box is taking delivery.** A read moves messages out of `new` and they become yours to finish, so no owner sees a body in its own box without owing it. **Counting is the separate, free question:** a caller may ask what is waiting and take delivery of none of it, which is what makes checking a box cheaper than deciding whether to check.
* `**read**` **is not** `**processed**`**.** Reading takes delivery; processing means you acted. ⚠️ A message left out of an answer for size is `read` too, and a later reply from its sender on the same thread closes it, so it can close unread.
* `**processed**` **is terminal — an archive, never a deletion.** Nothing on the surface deletes.

**A delivery that was interrupted is still owed.** A later read counts the messages that an earlier read handed over and names the oldest five ids. `read_mailbox` with `new_only: false` returns them flagged, with their bodies, and `read_message` returns one by id. That serves a consumer that crashed, for as long as no reply on the thread has closed the message.

**A message jojobot cannot read is reported apart, never dropped.** A box that quietly omits what it cannot parse hands back a count that is a lie, and being countable is the one property a mailbox cannot do without.

⚠️ **The asymmetry worth knowing:** the contract pulls hard against marking something processed too early and not at all against marking it too late. So `read` is the state that looks handled while owing everything. The surface does not let that stand: the stance that processing means you acted is kept, and what stops is making late closing free and closing at the right moment costly.

## Who reads which box

**A bot reads its own box and every box below it on the org chart, the whole chain down,** because a manager answers for its reports' work. **A read down the chart takes nothing:** by search or by id it moves no message and owes nothing, and the box stays the report's to work. **No bot reads a box above or beside it**, except the messages it sent there itself; of those it sees the state and not the notes the recipient wrote when it processed them, and the answer says the notes were withheld. A listing that reaches boxes the caller may not read counts what it left out, so it never passes for the whole. **One function over the chart decides all of it**, so a change of who reports to whom applies at the next read, and the line can be redrawn in one place.

## Closing mail costs what reading it does

**Reading is free, so closing is made as cheap, and the act that already settles a message closes it.** None of this closes mail by age: a message nobody acted on stays open, which is the point of the state.

* **Many at once.** `mark_processed` takes `message_ids` for up to 200 messages in one call. The call is one decision and one append: one id that names nothing, is in another box, is unreadable or is in a person's box refuses it and is named, and a refusal or a failed commit leaves every message as it was. A message already processed is counted and left alone, so a resend is safe.
* **A reply closes what it answers.** A message that names `in_reply_to` a message in the poster's own box processes that message, with a note naming the reply. A reply to a message in another box changes nothing there. A close a post could not make is named in its receipt under `closed.not_closed`, never passed over as nothing to close.
* **A sender's newer word closes its older ones the reader has read.** A message answering into a thread processes the same sender's earlier messages on that thread in the box it lands in that are in state `read`. A message still `new` is left open: it was never handed over, and `supersedes` replaces an unread message by name.
* **Leftovers are a count and the oldest five ids**, with how many ids were left out, because naming every id charged the whole pile on every poll.
* **A pile is said once.** At twenty messages read and not closed the status bar says so, once per session and again after a compaction: close what you acted on with one batch call, and if the pile is real work, tell your manager.

One function does the processed transition for all of them, so a closed message reads the same whichever act closed it. A person's box is moved by that person alone: no post closes anything there.

## Posting takes delivery

**When a bot posts, it receives whatever is waiting for it, in the same call.** A post into its own box is the exception: it delivers nothing, and the note waits for a later read.

It is aimed at two bots corresponding, each holding a reply it has not seen (*The status bar — telling a caller what it did not ask about* carries why). **The moment a bot posts is precisely when a reply is most likely to be waiting**, because posting is what it does at the end of a piece of work.

⚠️ **A sender's view has to stay honest about this.** A message that left `new` because its recipient posted something unrelated is not a message somebody picked up, and the two are reported apart.

## Mail wakes a managed bot — a later step

**A post wakes nobody until this is built**: a bot learns of its mail when it reads its box, posts, or meets the count on an answer. A post to a bot whose session is managed will then wake it. The hypervisor service will see the post on the mailbox's change feed and its plugin will wake the agent at its next idle moment (*Lines — a bot asked to run, and the software that keeps it running*). **The feed and the wake carry no body and close nothing**: the bot still reads its own box and decides what each message asks of it. A plain session will not be woken, and a sender will see which kind its recipient runs, so it will know whether a nudge by hand is still owed.

## One reader per box

**Two live sessions of one bot share its box; the server applies no newest-run fence to delivery or closing.** Why two workers are two bots is *Sessions — one mortal run of a bot*.

## What it is not

**Not a chat.** A message is left for somebody who is not here; nobody waits on it. A bot reaches the operator only through the operator's own box, which no bot reads.

**Not a store of record for decisions.** A ruling that stays in a mailbox is a ruling that gets lost — it belongs in the decision log.

**Not deletable.** A message sent in error stays in the archive, which is the cost of an archive that can be trusted.