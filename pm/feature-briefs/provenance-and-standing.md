# Provenance and standing — who backs a claim, and how sure

> **jojobot** · kind: feature-brief · boot: on-demand

**Every claim answers two questions, and they are independent.** Who backs this, and how sure is it. One field each, because collapsing them makes a confident guess indistinguishable from a settled fact.

## The two axes

* **Provenance** — **testimony**, the operator said or confirmed it · **observation**, an agent read it in a system of record and named which one · or **inference**, an agent derived it.
* **Standing** — **settled** or **open**.

**Any provenance can pair with either standing.** Something the operator said while thinking aloud is testimony and open. The words are theirs and the question is still open.

## Inference is the default

**An inference defaults to open.** A caller can declare a standing when it captures a new claim. Moving a claim that already stands open to settled requires a receipt.

This is the whole defence against the failure the project is named after. **An unmarked guess loads on the next boot carrying the authority of something that was said** — and nothing downstream can tell the difference, because the marking is the only difference there ever was.

**Promotion carries a receipt.** The caller supplies a description of the check it ran, in enough detail to run again, or the day and place of the operator's explicit confirmation. jojobot checks that the required parts are present. ⭐ **Promotion moves standing and never provenance** — a promoted inference still reads as an inference, because that label is what makes the next reader careful.

## When the caller leaves standing out

**When a caller leaves standing out, the store writes the default for that provenance.** Testimony and observation default to settled. Inference defaults to open. **Keeping whether the caller declared standing is a later step.** The absence matters because it tells a reader whether that standing came from somebody's judgement or the default.

## Fixing a claim

**Which shape a correction takes depends on who wrote the claim.** A claim the current session wrote is rewritten in place. A claim an earlier session wrote is archived, and the corrected claim stands beside it, so the correction stays visible — somebody may already have read the old one. **The session boundary is the axis because it is the one signal an agent actually has.**

**jojobot enforces that boundary for the operator's own words.** Only the session that first wrote a testimony claim can rewrite its words or change the values it asserts. The six record labels and server bookkeeping, such as a due date it derives or the position of a list entry, can change under their own rules. A refused rewrite names the route. Archive the claim, then capture the correction with `derived_from`. A claim written before sessions were recorded counts as written by none. An agent keeps the session boundary for an inference or an observation it records. A claim recorded by an app is corrected by archiving and capturing a replacement.

**Either shape, new words need a new answer to the first question.** ⭐ **Replacing what a claim says while leaving its provenance alone lets a record go on naming the operator as the source of words they never said** — so a session that did not write the claim must state the provenance of the words it changes it to, and a rewrite that states none is refused, saying what to supply. **An inference keeps its provenance when the rewrite states none**, because an agent's new words are an inference whoever writes them, so the label still tells the truth, and an inference whose words change goes back to open unless the rewrite brings its own receipt. **An observation whose words change holds no receipt it carried unless the rewrite brings one, even when its own session wrote it.** **The session that wrote the claim keeps its provenance when it states none.** ⛔️ **Never a silent demotion.** Somebody fixing a typo in their own testimony should not find it quietly downgraded, and the caller is the one who knows how they know.

**Nothing stores a sentence saying what a thing is not.** A negative about the world is an ordinary claim — *Milhouse did not attend* — and a negative is never the shape a correction takes.

**An archived claim keeps its provenance and every wording it has been through stays readable.** A reader can tell *never recorded* from *recorded and wrong*. That is what makes an agent willing to correct a record rather than write a second one beside it: correcting costs nothing, because what it used to say is reachable rather than gone. There is no deletion, because a delete is a write.

## What it is not

**Not a confidence score.** jojobot performs no inference, so a number would be a model's self-report wearing the authority of a measurement.

**Not a denylist of things that turned out wrong.** A bad claim is fixed at the question that produced it; a list of wrong answers re-embeds every name it forbids.

**These fields record how a claim is known and how it stands.** The guards ask for the source of an observation, the provenance of rewritten words where it must be restated, and a receipt for settling an open claim. The caller decides what needs checking.

**And what a derived answer carries.** A claim answers both questions, and so do two of the things built on it. **A folded value names the claim whose write won it, with that claim's own provenance and standing.** **The block naming who is admitted to something carries them too.** ⭐ **So the shape a value assembled from three claims arrives in is no longer indistinguishable from something the operator said this morning.**

⚠️ **A COUNT AND A TYPE MATCH STILL ANSWER NEITHER, and that is the residue.** **A total is arithmetic over writes rather than one winning claim, so there is no single provenance to carry** — and what a reader should be told instead is not settled here.

**Folded values carry their backing on request.** `recall` with `backing: true` returns it. An ordinary read teaches that route once per session. A read that names its keys can point to it in its narrowing notice. The admissions block carries its own provenance and standing whenever it is shown.