# How jojobot is proven — three layers, each answering what the others cannot

> **jojobot** · kind: feature-brief · boot: on-demand

**Three layers. None of them substitutes for another.** A unit test says a feature works. A user story says an agent can *reach* the feature through the surface it actually holds. The escape room says a real model, meeting that surface cold, *gets there*.

## User stories

**Each feature brief needs a story for its happy path through the real server, asserted at the MCP layer.** A brief with none is a finding. A story for voucher enforcement is a later step, with the enforcement itself. The current trust stories cover issuance and what the boot reports about the gate.

**A story is an integration test and a spec other agents read.** It walks one journey end to end, the way the user would, and catches what unit tests alone cannot see; writing it puts the developer in the user's seat. **Unit tests are the main proof of a rule. A story keeps its end-to-end trip and never re-runs the rule's table.**

**A call with no assertion is coverage theatre.** Mark a beat nobody can write as a gap. Never work around it.

**The action a story proves goes through the surface an agent has.** A fixture can put the store in the state that action needs. For example, a story can stage an issued voucher before asking over MCP whether a bot may edit it. The story then proves the edit refusal. Issuance needs its own journey through boot.

**And the scenario has to be one somebody would want the answer to.** A story invented to exercise a fixture is the failure, and the tell is a question nobody would ask. ⭐ **The names are fictional and the shape of the question must be real** — *which of this person's pets has had no vet visit since the spring* is a real shape wearing invented names; *which thing carries the key named alpha* is a fixture wearing a sentence. **Both keep the names fictional. Only one is worth reading.**

**The story language calls any verb with any parameter, and nobody writes an adapter first.** Named methods stay where they earn their place. Everything else goes through the generic call. A surface that needs an adapter per verb makes the next verb unreachable until somebody remembers.

## Proving a refusal

**A refusal is a capability.** The deciding function's table pairs each refused value with an accepted one. A seam test checks that nothing was appended. A shared contract tests the store when it applies the rule on its own write path. A story proves that an agent meets the refusal and learns what was wanted. For example, the kind's declaration governs writes to its keys. An ordinary edit that would remove a required key from a thing that already fits its kind is refused. A deliberate retraction can take that key off. A work or project status may carry a word outside the listed stages.

**A refusal test passes against a build that refuses everything.** So pair it. In the same read, assert that the bad write fails **and** that the good write still succeeds.

**Assert what the refusal says.** It names the key and what it wanted, because a bare rejection on a write path an agent uses constantly is worse than the defect.

**Assert that the thing is unchanged.** A refusal that half-applied is a worse state than either outcome.

**Assert the boundary the case is about.** The required-key floor protects a thing that already meets it. The value check also applies when a thing is still missing required keys.

**Watch it fail first**, against the build that does not yet refuse. A refusal test is not a guard and needs no sabotage: pairing the refused write with an accepted one already makes it discriminate.

## The escape room

**A playbook runs through a real model against a clean instance. Then somebody checks the assertions.**

**A room gives the model a goal a person would actually have.** A discovery prompt leaves the choice of verb and where to look to the model. Some rooms give a longer brief, ask a series of questions, or tell the model that somebody will read its answer. A phase can send its prompt in several messages when the model must answer before it sees what happens next. When the brief gives away part of the route, that part is outside what the room measures.

**A room that asks what a later session can recover has a cold phase for the terminal question. A room that measures one sitting has one phase.** Inside one session an agent answers any question from its own context — it just wrote the thing, so it remembers it, and no structure is required of the store. Only a session with no memory is forced to make the store the medium. So the terminal question lives in a fresh phase, where a session that took a shortcut in the first meets it in the one place nothing can rescue it.

**The intermediates depend on each other, and that is deliberate.** An agent that never finds the mailbox reaches nothing downstream, which is exactly the failure worth catching. A room whose steps merely run in order measures compliance.

**The mechanism has a range, and there are three answers that carry a terminal question across a cold boundary.** ⛔️ **Recall is not one of them: a cold session reads a record as easily as it reads a key, so *how far did I ride it* sits in prose exactly as readably. A goal that only needs recall tests reading comprehension.**

* **A computation jojobot does.** *Which of these has gone quiet as of a named day* is a cadence, an anchor and a day. No sentence holds it.
* **A vocabulary the store carries and the brief said once.** A word the operator uses, agreed in a message the cold session never reads — so a declaration is the only thing that carries it across the boundary. Without one, two words look identical on a record.
* **State the store owns that no session could have written down.** Where a message got to; what somebody else's box did with it. **The session that would have written it was not there when it changed.**

**Choose a goal whose terminal question is one of the three.**

**Hardness comes from the goal, never from the brief.** A room that is hard because it hides something measures puzzle-solving, and that is a worse instrument than a script.

* **A known starting state.** The locks read the state the room is left in. To prove the model made a particular read, plant an answer it can only get there and require it to leave that answer in the store. The run also checks that the response addresses the numbered steps it was given. That check counts which steps appear in the response. The locks still judge what the room holds.
* **No fact a question's answer can be given from may be true of its character in their source show** — a relationship, a job, a pet, a place, a catchphrase — because then the answer can come from the model's training and not from the store. A structure the occupant has to write is not covered: Milhouse living in Springfield in the year room is written from the first entry's own words and checked as an edge, and a story that renames Butters to Marjorine (`partial_edit.rs`) checks a rename, not an answer.
* **Entry through the instance's own surface**, so the agent under test meets jojobot the way any agent does.
* **The shipped identity, with no charter installed.** The harness may furnish the room. It may not coach the occupant. **A run that falls short because the shipped charter falls short is a result, not a harness defect.** The batteries are the product, and this is the one test that measures them.
* **Each run gets its own temporary instance.** Cleanup removes it when the runner exits normally or unwinds. It reaches nothing of the operator's.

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
* **A room can discriminate and still be impossible.** The cases that make a check fail and the cases that prove the room can be solved answer different questions. A solvability case asks the terminal question through the surface after the preceding work is done properly, and checks the exact answer the room requires. The registry names the locks still waiting for a negative control. Completing that coverage is a later step.

## Doubles

**A double must be hostile where reality is.** A fake that stores bytes verbatim, in front of a real store that normalises them, keeps a whole suite green over a defect that reaches production.

**The lying goes both ways.** A faithful fake in front of a lossy adapter is invisible to every test that runs against the fake. **So a claim about storage, and only storage, belongs in the shared contract, which the fake and the real store both answer for.** A specification only one of them runs catches only one direction of the lie.

**Read-back proves an adapter is self-consistent. It does not prove the adapter stored what somebody gave it.**

## What it is not

**The cheap layers are not a gate somebody performs at a boundary.** Unit tests and stories run freely and often, and a cheap check that goes unrun is the failure they exist to prevent.

**The third layer costs money.** A fresh model run is started explicitly with `make paid`. A deploy review can use `make replay` to send the recorded calls from a paid run through the candidate build without asking a model to run them again. The reading review asks whether the code matches what was asked for. The paid run asks whether a model meeting the shipped surface can find its way through it.

⭐ **It is also how the software is developed, and not only the last gate before a deploy.** A run finds gaps in BOTH directions — in the product, and in the suite that was supposed to catch them — so a round improves both. **The bar it is read against is real delivered value to a person, never a check that passed.**

**Not a verdict.** They produce evidence. Reading it is a person's job.