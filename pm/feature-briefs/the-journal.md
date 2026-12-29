# The journal — what a bot did, and which run did it

> **jojobot** · kind: feature-brief · boot: on-demand

**A bot's journal is what it did, written down as it happened. Each entry is tagged with the run that did it.**

**A journal entry is an event on the run.** It carries its recorded time and can carry the day the run stated. `recall` reads the chronology as the session's prose and can read the earlier wordings of amended entries. **Reading the entries as events of their own kind on the bot is a later step.** An entry belongs to the chronology and does not fold into the bot's current fields.

## What belongs in it

**Each entry is readable as soon as it lands.** A run that ended badly is still worth reading. Its entries are already there even when the run never wraps.

**Wrapping writes the closing story and makes it available as the handover.** The caller writes that summary. When a run goes quiet, reads show it as abandoned after the quiet period. **An entry marking abandonment is a later step.**

**Focus says what the run is working on now.** A `journal` call records a beat and can replace the run's focus at the same time. The focus is a field on the run. A closing entry can carry the focus the run ended on. **Changing focus on its own, so a changing plan need not add a beat, is a later step.**

**A run can amend the newest entry it wrote.** Earlier entries it wrote stand, and the previous wordings of the amended entry stay readable. An entry the server wrote does not move that window.

## Why it stays high-level

**A journal is a literal journal. It is not a trace.** It records what a run did, in the terms a person would use, at the grain a person would use.

**The server also keeps a tally for selected classes of calls.** It updates a single entry for each class. These entries are marked so the reader can tell who wrote them, and the server can update a tally after newer entries have landed.

## Three artifacts, three questions

**What a run DID** is the journal.

**What a sitting CHANGED** is the store's own boundary marks (*The store — where everything lives, and why an agent never hears about it*). **That grain is far too coarse to be a story.** jojobot never builds the journal out of it.

**What a stored value HAS BEEN** is the writes behind its key. Computed usage rows have no write history of their own.

**Each is cheap and honest alone. Merge any two and neither answers well.**

## What it is not

**Not an audit trail of the store.** See above: the boundary marks answer a different question.

**Not a place to reason.** What a run concluded, argued or nearly missed belongs where its correspondents can read it. The journal says what was done.