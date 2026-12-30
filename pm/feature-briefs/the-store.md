# The store — where everything lives, and why an agent never hears about it

> **jojobot** · kind: feature-brief · boot: on-demand

**One versioned SQL store holds what jojobot holds:** the memory's three parts (entities, events and edges), plus kinds, mailboxes, messages and sessions. An entity's prose is a field on an object, not a page somewhere else.

**Nothing jojobot holds stays outside the store.** A page of markdown a person reads as a page is a document in jojobot: held by section, versioned, and edited surgically. The pages already in Outline move only when the operator decides.

## Invisible on purpose

**An agent may know how jojobot is arranged.** It may know that jojobot is a graph, that things nest, and that a claim draws typed edges.

**An agent must never receive anything that is true only of the storage product.** This includes its identifiers, its table names and its furniture.

**An agent that knows the store reaches around jojobot to it.** The discipline about where things get stored is the product. Nothing that reaches past it survives.

## One writer, and the fold in memory

**The store appends what jojobot knows. What is true now is a fold over those writes, and jojobot holds that fold in memory.** **A runtime count is appended in batches, so no call waits on the writer to be counted:** what a run was served and how often a verb was called collect on an in-process lane, the one writer appends them to the sessions log, and a batch that fails to write is logged and not retried. **A request-id check resolves its bot from the fold, and spends the id in the same batch as the write.** Ordinary memory reads answer from the fold instead of scanning, and the fold is rebuilt when the server starts: from the newest snapshot of this build's shape and the writes after it, or, when the shape has changed, by replaying the log at that build's own first boot and saving a snapshot at once. Nothing runs at deploy for it, and a boot that cannot use a snapshot says which reason it had. **A start refuses when the log ends before the position that its snapshot covers, and keeps the snapshot**, because that log lost writes.

**jojobot is one server with one application worker, so every write passes through a single process.** That is what makes an in-memory fold authoritative rather than a cache: nothing reaches the store without the same process folding it in.

⚠️ **THIS ASSUMPTION IS LOAD-BEARING, and it is written here because a later reader will not infer it from the code.** A second writer of any kind — another worker, a restored backup, a migration tool, or a person running SQL against the store directly — leaves the memory copy silently wrong, and nothing running would notice. **Anything that introduces a second writer rebuilds the fold or stops the server. There is no third option.**

**"Current" is not one rule, so the fold is not one map.** The newest write wins for an ordinary field. A counter's value is the sum of its writes. A mark that hides a record changes what counts at all, and what a search should surface is a different answer from what a field read returns, over the same rows. **Each rule is named for what it folds, so a new one joins the set instead of rewriting it.**

## Every read answers

**A read of the memory cannot fail.** The memory is there for as long as the server runs, so a read returns its answer and never an error. **Damage in the log is reported, never a failed read.** A row nobody can read says that a person must repair it. A merge that leads back to where it began leaves each thing of the loop standing for itself: it reads, says so, and takes no write.

## A store that says nothing

**A store that stops answering must not hold a session.** A call waits six seconds at most, except a wrap whose save has begun, and what it is told depends on how far it got:

* **Its write had not begun**, because writes before it were still waiting. It is refused and writes nothing, then or later, so sending it again writes once.
* **Its write had begun.** It is told that nobody knows yet how it ends. The writer goes on, and the same request id says later what became of it.
* **The exception is a wrap whose save has begun.** `wrap_session` is awaited to its end, because the answer to the first wrap of a run holds the only copy of its wrap code. A second wrap of that run closes the window and hands out no code.

**The log gets five seconds to answer.** A store that is quiet before it took the write took nothing, so the write is refused and can be sent again. A store that goes quiet after it is asked again on another connection. **A write whose end nobody can learn ends the server**, and the next start reads what the log holds. Until then reads answer from the memory, so no session reads a write that may not be there.

## Versioning, and the bound on it

**jojobot uses the store's own history at a session's two boundaries.** It marks one when a session opens and one when it closes, so a sitting can be diffed and an operator can roll one back by hand in an emergency. **A boundary with nothing to mark leaves no mark** — a run that only read has nothing to roll back, and marking it anyway would fill the history with sittings that changed nothing.

**No commit per write. No diff standing in for an audit trail. No branches standing in for migrations.**

**The purpose is human forensics and break-glass recovery. It is never the data model.** A session is far coarser than a write. **jojobot derives nothing it serves from the store's history.** What jojobot keeps, it keeps in its own ordinary rows, where it answers per key rather than per sitting.

**A rollback is an operator's tool, not an agent's.** It reaches across everything written since the commit it returns to, including another session's work, and it reports no error to anybody. A person may pull that handle deliberately. A verb within an agent's reach must not offer it.

## Schema

**Migrations are ordered and versioned. The server applies them. The database records what has run.** Nobody applies one by hand. The start reads what has run from the ledger and never guesses it from the tables it finds, because a table nobody marked is never assumed to be its own. It records the baseline unapplied on a store already at the cut the baseline covers, refuses an earlier or partial ledger and names the release to run first, applies the baseline to an empty store, and refuses unmarked tables under an empty ledger. A begun marker says a start died inside a migration: inside the baseline, the next start drops every table and applies it again; inside a later one, it looks for the change, records it if it is there and applies it if it is not.

**A migration that somebody has pushed has run somewhere, and it is frozen.** Editing one creates a new migration. *Pushed* is the test because it is the question anybody can answer. The repository does not know which instances are live.

**The deploying machine supplies the engine as a parameter.** The nix module takes the Dolt package from the host and pins no version. This repository pins one only for its own build and tests.

## Moving

**Replacing a store is a one-time migration. It is never a sync.** Two live stores are two sources of truth, and the second one starts to lie immediately.

**A migration that replaces a store reads every record and writes it through the new path.** It derives explicitly what it cannot carry across. Anything a page's position implied must become a column, or it is lost and nobody sees it go.

⚠️ **Reshaping data already in this store is a different act, and it carries no such duty.** It may give the new shape its own tables. It may leave the old rows unread. It leaves every table it does not own alone.

## What it is not

**Not a version-control system for what jojobot knows.** The store keeps history. That is not where a thing's history comes from.

**Not durable by courier.** jojobot records a durable fact in the store. Local scratch carries something between two points, and it is never a home.

**Not deletable through the surface.** True deletion is a rare, deliberate act by a person, outside jojobot.
