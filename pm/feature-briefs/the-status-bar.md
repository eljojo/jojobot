# The status bar — telling a caller what it did not ask about

> **jojobot** · kind: feature-brief · boot: on-demand

**An answer to a known session carries a small `status_bar` when there is something to tell it.** The pattern is to front knowledge to the agent and spend fewer calls doing it.

## Three entrants

**Waiting mail, and only when there is some.** The block is silent at zero.

**A pile of mail read and not closed.** At twenty or more read messages in a bot's own box the block says how many, that one `mark_processed` call with `message_ids` closes the ones acted on, and that a pile which is real work is for the manager to hear. It is told once per session and again after a compaction, never on every answer: a line that rode every call would be learned and skipped. It earned its place on the evidence of a box that held 158 read messages while closing cost one call each.

**A charter another identity rewrote since the session last received it.** The entrant names who rewrote it, when, and the call that reads it. It stays on fresh answers until the session receives its charter or its bot's prose. A session that has never received the charter can be told about a rewrite from before it booted. A rewrite by the bot itself is silent.

**Each entrant earned its place on evidence, and the next one has to as well.** The charter entrant came from a session that worked to a charter rewritten four times under it. "Information when relevant" is an open slot, and a growing list of things to report is the tell that a principle got built as an enumeration.

## Uniform across every verb

**The block has the same key across verbs.** A fresh tool response can carry it when the server knows the caller's session and has news for it. Protocol errors and anonymous answers have no status bar. A retried request that returns a saved receipt returns the status that came with that receipt.

## Why it exists

**The failure it is aimed at is not an agent that goes quiet.** It is two agents corresponding — each one sending, each one holding a reply it has not seen, neither blocked, both proceeding on a picture the other has already corrected.

**An instruction to check your mailbox does not fix that**, because the moment an agent most needs to check is the moment it is least likely to think of it. Fronting the count removes the need to think of it at all. This class of failure gets a mechanism, never more prose.

## What it never carries

**Never how jojobot established anything.** A caller learns what is true for it — that mail is waiting, that a write landed. The checks the server ran on itself are not a caller's business, and an agent told about a guard starts reasoning about the guard instead of the answer.

⚠️ **Silence in the status bar gives no assurance that the box is empty.** The status bar can still tell a session about its charter when mail counts are unavailable. A mail read reports unreadable messages when the caller asks about the box.

**Never a word that means two things.** "Verified" carries only that bytes persisted, and it reads as though a claim were true — one word doing duty for two checks, in a system whose named failure is fabrication.

## What it is not

**Not a notification system.** Nothing is pushed, nothing interrupts, and nothing arrives outside an answer the caller already asked for.

**Not a nag.** It states a count. What to do about it is the reader's.