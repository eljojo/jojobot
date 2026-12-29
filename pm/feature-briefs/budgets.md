# Budgets — what is live has a ceiling, and something has to give

> **jojobot** · kind: feature-brief · boot: on-demand

**A life has budgets and jojobot models them: what is live has a ceiling, and something has to give when it is reached.** The mind is a box filled with balloons — each thing takes up room, and the room runs out.

## What is budgeted

**Two grains, one idea.** **A single answer has to fit the reader that receives it**, so it is built against a declared ceiling, ranked, and says what it held back and which call returns it. **And a whole session accumulates**, because every answer can be individually reasonable while the session drowns — only a running total sees pressure build.

**Onboarding uses the shared answer ceiling.** A boot budgets for the charter, the core orientation and the rest of the required material first. It spends the space left on rule details and, on an anonymous boot, the rest of the orientation. Write guards measure what a charter or a rule will add to the boot that serves it.

**Live records and thoughts have their own write-side capacities.** A cap on live records still leaves earlier wordings and archived records available to read.

## The session is the honest unit

**A session reports a compaction with `start_here` and `compacted: true`.** The local hook prompts it to make that call. A managed runtime reporting on its behalf is a later step. After the report, the run keeps its name and chronology, jojobot forgets what it taught and showed, and the total since compaction starts again. The lifetime total remains available.

## The unit, and why it is honest about being rough

**Tokens, roughly — the budget is AI-native or it is measuring the wrong thing.**

**jojobot cannot count tokens.** It serves text, and tokenising belongs to whichever model is reading; two models disagree about the same string. **So it counts characters and shows its working** — a figure of the shape *≈12.4k tokens, from 49.6k characters at about four per token*. Anybody can re-derive it, and recalibrating later is one line with no lie standing in the meantime.

**A tokeniser borrowed from some other model would buy apparent precision about the wrong thing.** Of the two mistakes, a figure that reads as exact and is not is the dangerous one.

## Counting comes before any ceiling

**A ceiling is chosen after something can measure, never before** — picking a number first is choosing an answer before there is a question. **And it is anchored on the reader**: what a client will actually render, measured, rather than reasoned from how large one part happens to be.

**What the two grains DO differs, and that difference is the design.** **An answer's ceiling cuts** — by rank, so the thing the caller asked for survives and the least specific block is what goes. **A session's total is read** — nothing fires on it and nothing fires on a timer. What it makes possible is an offer, and the relief stays a deliberate act by somebody who can judge what to give up.

## Pressure and relief are one design

**The budget is the pressure; folding is the relief; neither works alone.** A ceiling with nothing to give back is a wall, and folding with nothing pressing on it is a chore nobody runs.

**The same pressure appears in what a bot carries between runs.** A thought capacity counts live thoughts. A thought body cap checks how long an individual thought can be. The answer ceiling, the session total, and these write-side checks each measure their own unit.

## Where the figures live

**In the store, where they are queryable.** Serving is counted once the run has a session record. Replaying a saved receipt does not add to the total. A later session can read what an earlier one cost once the counts have been saved.

## How limits apply

* **Not a limit that refuses.** A running total that starts refusing reads is a much larger decision and a different feature.
* **Not a bound per place.** One ceiling ranks a whole answer; a constant per field leaves the answer around it unwatched.
* **Counts are saved in background batches.** The batch can wait for its timer, its size limit or an explicit flush. A compaction report waits for earlier counts to be saved before it resets the current total.
* **Not dependent on an external metrics box.** Emitting figures outward is a convenience for a human looking at weeks; if it is unreachable, jojobot still works and still budgets.
* **The ceiling is shared.** A bot can set `setting_token_saving` to reduce the space its answers give to optional material. The ceiling stays the same.