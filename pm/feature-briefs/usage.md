# Usage — what each bot's runs add up to

> **jojobot** · kind: feature-brief · boot: on-demand

**Usage is what each bot's runs add up to, week by week.** Read it with `recall` by handle, by kind, or through the usage view. It answers how often a bot compacted, how much it was served, which verbs it called, and which refused it.

## Computed when read, held nowhere

**A usage record is worked out when it is read.** Calls and served characters are saved in batches. A read includes the counts the last batch saved. A write to a usage handle is refused and names the read that answers it.

**One record answers one bot for one ISO week.** The week is the unit because it is the span a person compares — this week beside last — and a day is too noisy to compare and a month too slow to notice.

## Counted where it happened

**A count belongs on the day its own run was in.** Calls and served characters use the day the run stated or the server's clock in the run's zone. With neither, they use the instance's zone. A run acting out an earlier stretch of time can state its day, so a story that covers months in minutes reads back the months.

**A week carries** the runs begun in it, the compactions its runs reported and what they set back, the characters counted on each of its days, and the calls to each verb with the refusals among them by who fixes them. Daily serving and per-verb keys appear where there is something to count. A run starts accumulating served characters once it has a session record. A receipt replayed for the same request ID adds no call or served characters.

**A count starts on a day, and the record names it when known.** The first day serving was counted and the first day calls were counted are separate fields. Before its first counted day a measure is unknown. A measured zero means nothing happened during a period that was counted.

## Who may read it

**A bot reads its own weeks and those of every bot below it on the chart. The shipped assistant can read all weeks.** A list counts the weeks it withheld. A request for a withheld week by handle is refused.

## What it is not

**Not a log of calls.** It keeps counts, never the calls themselves: no arguments, no text, no times. A record of each occurrence is a separate stream of events.

**Not a limit.** Nothing here refuses, slows or warns a bot. A threshold that tells somebody is a tripwire over these numbers, built apart from them.

**Not pushed at anybody.** It answers when asked.
