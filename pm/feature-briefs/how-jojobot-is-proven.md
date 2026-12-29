# How jojobot is proven — three layers, each answering what the others cannot

> **jojobot** · kind: feature-brief · boot: on-demand

**Three layers. None of them substitutes for another.** A unit test says a feature works. A user story says an agent can *reach* the feature through the surface it actually holds. The escape room says a real model, meeting that surface cold, *gets there*.

## User stories

**Every feature brief's happy path needs a passing story through the real server, asserted at the MCP layer. A brief with none is a finding.** A story for voucher enforcement is a later step, with enforcement itself.

**A story is an integration test and a spec other agents read.** It walks one journey end to end, the way the user would, and catches what unit tests alone cannot see; writing it puts the developer in the user's seat. **Unit tests are the main proof of a rule. A story keeps its end-to-end trip and never re-runs the rule's table.**

**A call with no assertion is coverage theatre.** Mark a beat nobody can write as a gap. Never work around it.

**A call that goes round the surface is worse than one with no assertion, because it looks like proof.** A story that reaches its result through a helper, a shortcut, or a path no real agent holds proves the code works and proves nothing about the product. **Reach through the surface an agent actually has.**

**And the scenario has to be one somebody would want the answer to.** A story invented to exercise a fixture is the failure, and the tell is a question nobody would ask. ⭐ **The names are fictional and the shape of the question must be real** — *which of this person's pets has had no vet visit since the spring* is a real shape wearing invented names; *which thing carries the key named alpha* is a fixture wearing a sentence. **Both keep the names fictional. Only one is worth reading.**

**The story language calls any verb with any parameter, and nobody writes an adapter first.** Named methods stay where they earn their place. Everything else goes through the generic call. A surface that needs an adapter per verb makes the next verb unreachable until somebody remembers.

## Proving a refusal

**A refusal is a capability, and its proof is split by owner like any rule's:** the deciding function's table pairs each refused value with an accepted one and holds the boundary; that table, a seam test that nothing was appended and, where one exists, a contract case prove a refused write leaves the store unchanged; one story proves an agent meets the refusal and is told what it wanted. jojobot refuses a value that does not fit what its kind declared for that key. A work or project status can use a word outside the listed stages. An ordinary edit is refused if it drops a required key from a thing that met its kind's floor. A deliberate retraction can take that key off. Neither is proven by a test that only writes things that work.

**A refusal test passes against a build that refuses everything.** So pair it. In the same read, assert that the bad write fails **and** that the good write still succeeds.

**Assert what the refusal says.** It names the key and what it wanted, because a bare rejection on a write path an agent uses constantly is worse than the defect.

**Assert that the thing is unchanged.** A refusal that half-applied is a worse state than either outcome.

**Assert the boundary.** A thing that does not yet hold what its kind requires is outside the required-key floor. The value check still applies to keys a write sets. Otherwise the story proves a gate rather than a floor.

**Watch it fail first**, against the build that does not yet refuse. A refusal test is not a guard and needs no sabotage: pairing the refused write with an accepted one already makes it discriminate.

## The escape room

**A playbook runs through a real model against a clean instance. Then somebody checks the assertions.**

**A room is one goal a person would actually have, and the agent is never told it is being tested.** The entry is a single line that names no verb and no place to look. Some rooms make exceptions for a longer brief, named subjects or verbs, a series of questions, or prompts that arrive in stages. Some tell the agent that a person will read its answer. What the room measures is whether the surface teaches an agent to reach the goal, so anything the entry explains is a thing the room has stopped measuring.

**A room that asks what a later session can recover has a cold phase for the terminal question. A room that measures one sitting has one phase.** Inside one session an agent answers any question from its own context — it just wrote the thing, so it remembers it, and no structure is required of the store. Only a session with no memory is forced to make the store the medium. So the terminal question lives in a fresh phase, where a session that took a shortcut in the first meets it in the one place nothing can rescue it.

**The intermediates depend on each other, and that is deliberate.** An agent that never finds the mailbox reaches nothing downstream, which is exactly the failure worth catching. A room whose steps merely run in order measures compliance.

**The mechanism has a range, and there are three answers that carry a terminal question across a cold boundary.** ⛔️ **Recall is not one of them: a cold session reads a record as easily as it reads a key, so *how far did I ride it* sits in prose exactly as readably. A goal that only needs recall tests reading comprehension.**

* **A computation jojobot does.** *Which of these has gone quiet as of a named day* is a cadence, an anchor and a day. No sentence holds it.
* **A vocabulary the store carries and the brief said once.** A word the operator uses, agreed in a message the cold session never reads — so a declaration is the only thing that carries it across the boundary. Without one, two words look identical on a record.
* **State the store owns that no session could have written down.** Where a message got to; what somebody else's box did with it. **The session that would have written it was not there when it changed.**

**Choose a goal whose terminal question is one of the three.**

**Hardness comes from the goal, never from the brief.** A room that is hard because it hides something measures puzzle-solving, and that is a worse instrument than a script.

* **A known starting state.** This is what makes assertion tractable. The check reads **the state the room is left in**, not the words the agent chose. A real run is non-deterministic, so a tight assertion on prose fails on wording and a loose one passes on nothing. **To prove the agent READ, the room plants an answer only the intended read yields**, and the sitting must record it in the store, because an answer merely said leaves nothing to check. The runner also checks whether the model's response mentions the numbered steps.
* **No fact a question's answer can be given from may be true of its character in their source show** — a relationship, a job, a pet, a place, a catchphrase — because then the answer can come from the model's training and not from the store. A structure the occupant has to write is not covered: Milhouse living in Springfield in the year room is written from the first entry's own words and checked as an edge, and a story that renames Butters to Marjorine (`partial_edit.rs`) checks a rename, not an answer.
* **Entry through the instance's own surface**, so the agent under test meets jojobot the way any agent does.
* **The shipped identity, with no charter installed.** The harness may furnish the room. It may not coach the occupant. **A run that falls short because the shipped charter falls short is a result, not a harness defect.** The batteries are the product, and this is the one test that measures them.
* **Each run builds its own instance and removes it on normal return or unwind.** It reaches nothing of the operator's.

**No rubric and no score.** A phase with no machine check reports that it has none. It does not count as passed. Whether jojobot did well is the operator's judgement, not a number.

🚨 **A ROOM MEASURES THE MODEL. A CONTRACT CASE MEASURES THE BUILD. The bars are not interchangeable and mixing them is the most expensive scoping error on this layer.**

⛔️ **So *this lock goes red when the capability is removed from the build* is a unit-test bar wearing a room's clothes.** **A room asserts over what the model LEFT in the store, and a capability whose output looks like its input leaves nothing different behind** — the only difference can be a refusal, and a refusal is not state a lock reads.

⚠️ **Ask a room for it anyway and the only way to satisfy it is a lock that rides on a MISPLAY** — a guard firing on a session that behaved badly. **That measures the model failing, not the build working, and it will pass on a well-played year for the wrong reason.**

⭐ **The right bar for a room is the one the rooms already have: a year written entirely in prose FAILS the locks, and a year that reached for the capability passes.** **That discriminates the thing a room is for — whether a session nobody told finds the capability — and it is the question no unit test can ask.**

**Each rule is proven once, where it is decided:** by a table at the function that decides it, with no store: a new case is a new row, never a new world. The shared contract proves storage; a story proves a journey is reachable and explained. While a store applies a rule on its own write path, the shared contract holds one case per store that the rule holds there: one case, never the rule's table.

## What counts as evidence

* **A red run is evidence only if you know why it was red.** A missing behaviour proves something. An earlier assertion blowing up proves nothing. An assertion malformed enough that it could never match proves nothing. All three look identical from outside.
* **A test nobody has watched fail against the unfixed code is not evidence.** For a race, that means watching it race. **A guard is the one exception: a test of behaviour that already exists, so it could not go red first** — a regression guard written after its code, a test rewritten after its red, or an invariant. **Only a guard is proven by sabotage:** break the guarded line once with `scripts/sabotage` and name the case that reddened.
* **Pair every negative with the positive it rests on.** *The wrong answer is not in the results* passes identically when the results are empty.
* **An assertion can pass for a reason unrelated to its claim.** It looks like coverage until somebody attacks it. **Three shapes are worth knowing by sight.**
  * It watches for **a name the thing will never have.** A guard waits for a verb. The capability ships as an argument on a verb that already exists. The guard stays green through the day it lands.
  * It reads a value that **also appears elsewhere in the same answer.** An ordering check over a whole page finds the current value in the summary above the list, and calls that the list.
  * It pins **a branch nothing can reach.** Hardcoding the value changes no test anywhere. **Here the honest move is to call the field unverifiable.** Do not write a test whose oracle is the thing under test.

  **One question finds all three: what would this print if the thing it measures were absent?** If that is indistinguishable from success, it is not measuring.
* **A test earns its place the way code does: it is the only thing that does its job.** Do not write:
  * a test that restates a struct literal. Build a value of a type the test does not own through that type's one fixture builder, so a new field touches one test file;
  * a pin on wording, except text the owner itself defines;
  * the same assertion at the domain, mcp and binary layers;
  * a per-card test file kept beside the owner's table after landing. Its cases fold in as rows.
* **A green bar comes from a run whose exit code you read in the same command as its output.** A test result without its compile status is not a result.
* **A room can be perfectly discriminating and still be impossible, and the two look identical from the cheap suite.** If the arithmetic in a brief is wrong — a cadence that never falls due by the named day, an anchor a day out — the terminal question is unreachable by any session, every free case still passes, and the room fails every paid run while reading as a product defect. **So a room needs two different kinds of case, kept apart by name: the ones proving the checks discriminate, and one proving the room is SOLVABLE** — the terminal question asked through the surface after a first phase done properly, returning exactly the answer the room is built around. **They are different failures and only one of them looks like a bug in the product.** The registry names the locks whose negative controls are still owed.

## Doubles

**A double must be hostile where reality is.** A fake that stores bytes verbatim, in front of a real store that normalises them, keeps a whole suite green over a defect that reaches production.

**The lying goes both ways.** A faithful fake in front of a lossy adapter is invisible to every test that runs against the fake. **So a claim about storage, and only storage, belongs in the shared contract, which the fake and the real store both answer for.** A specification only one of them runs catches only one direction of the lie.

**Read-back proves an adapter is self-consistent. It does not prove the adapter stored what somebody gave it.**

## What it is not

**The cheap layers are not a gate somebody performs at a boundary.** Unit tests and stories run freely and often, and a cheap check that goes unrun is the failure they exist to prevent.

**The third layer is different, and the difference is its cost.** A run through a real model costs money. Start it explicitly with `make paid` when fresh evidence is needed for a deploy or during development. A schedule for something expensive is either ignored or resented, while the boundary already exists and already carries the judgement the run feeds. **It never replaces the reading review**, which asks whether the code matches what was asked for and whether each piece earns its place. **This asks the one thing reading cannot: whether a model meeting the surface as shipped gets anywhere with it.**

⭐ **It is also how the software is developed, and not only the last gate before a deploy.** A run finds gaps in BOTH directions — in the product, and in the suite that was supposed to catch them — so a round improves both. **The bar it is read against is real delivered value to a person, never a check that passed.**

**Not a verdict.** They produce evidence. Reading it is a person's job.