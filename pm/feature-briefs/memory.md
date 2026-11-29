# Memory — entities, facts and edges

> **jojobot** · kind: feature-brief · boot: on-demand

**jojobot stores three things: entities, claims and edges. It reads back a fourth: a thing's fields.**

## Claims and fields

**A claim is the atom.** A claim is a write: it hangs off one entity, carries a date, and holds keys and values. jojobot keeps every key as written, and the kind's declarations type the keys they name.

Claims accumulate. jojobot never overwrites one; a correction keeps the earlier wording readable.

**A thing's fields are what it holds now:** one value per key, folded from the claims on it.

The operator's own comparison: **claims are UDP, and fields are TCP over them.**

**The write decides what reaches the thing.** A key a claim sets on the thing folds into its fields. A key a claim holds as its own stays on that claim: it is said, and readable, and it does not change what the thing is now. No kind switches this, and no reader chooses it per query.

**What happened is its own object.** A visit to the mechanic is a thing of kind `event`, with its own handle. The reading it left on the bike is a claim on the bike that points back to that visit. So *what is the bike now* and *what happened to it* stay two questions with two homes.

Bart eats a donut. Each donut is a claim. Ask how many, and the number is the answer. Ask once in a hundred times, and the question is which donuts, when, and where. Both answers come from the same claims.

## The three parts

* **Entity.** Anything jojobot knows about. It carries one kind at a time. The kind is what it is. Entities form a tree, so an entity can have children. A handle is a path: a child is named inside its parent.
* **Claim.** A dated write on one entity. It carries keys. Each key declares what it holds.
* **Edge.** A relation to another entity. It has one of five shapes: location, membership, attendance, about, and connection. Connection says a link exists and that nobody recorded how it relates.

**There is no fourth part, and that is a decision.** A thing's fields are a projection you read, not a stored part. Every richer thing is one of these three or a query over them. This includes a portrait, a journal, an inbox and a bot's whole history. More primitives would make the agent choose between them, and the agent chooses wrong.

**An occurrence has several participants. A claim has one.** An edge draws one relation, which suits a claim about one subject. A mechanic visit has a bike, a mechanic, a shop and a part. Its kind declares a key for each, and each key holds a reference. **This is why a kind carries its own schema.**

## Who backs a claim, and how sure

**Every claim carries two independent answers: who backs it, and how settled it is.** An inference reads back as a hypothesis until the operator confirms it, and a value nobody asserted never reads as one somebody did. Full detail → *Provenance and standing — who backs a claim, and how sure*.

## Reading, and what you query

**A read gives you the fields.** Ask for a thing, and you get one dense row of folded keys. Ask for one key, or for one claim's own address, and you get everything behind it, oldest first — including the wordings a claim has been through, which is why correcting a claim loses nothing. The projection is the default. The history is on request. The upper layer exists to keep a reader out of the lower one.

**Filters, comparisons and walks all read the projection.** *Which friends have eaten three or more donuts* asks about the folded total. It does not ask about any single claim. A query that read raw claims would answer a different question, and the answer would look correct.

**A key's declared value type licenses the comparison.** Dates compare as before and after. Numbers compare as less and greater.

**A reference key makes a join into a walk.** You name the relation. You do not compose it. **A walk that names no relation reaches everything a thing points at**: its edges, the things its claims mention by handle, and the things its fields hold by handle, each labelled by how it was reached, because *what is this connected to* should not depend on how the writer happened to link it.

**A key declares how it folds.** Most keys keep the newest value, because the last thing said about a colour is the colour. **A counter adds its writes together**, because the last donut is not the total. A filter on a counter compares the total.

## Editing, correcting and taking back

**Editing is the surface. Appending is the substrate.** An agent edits a claim and sees it change. Underneath, jojobot appends, and the earlier wording stays readable. The agent reads back the fields.

**A correction takes one of two shapes, and who wrote the claim decides which** → *Provenance and standing*. **Nothing stores a sentence saying what a thing is not.**

**Retracting is a different move.** A correction says the world turned out otherwise. Retracting says nobody should have written this. It is one way. It is not a delete, and the claim stays readable. Taking something back is itself something that happened, and a system that hid it would lie about its own past.

**A claim carries two dates, and they answer different questions.** One says when the claim was made. The other says when the thing happened, and it is absent when nobody said — which is the honest account of *she came back over the summer*, rather than a day nobody chose. **A date meaning anything else gets its own key rather than its own column**, so a query still reaches it and no column carries two meanings. **So does any other per-claim marker that does not earn a column:** it rides the key-value bag a claim already carries.

**Something somebody intends is its own entity, not a date on a claim.** It accumulates its own claims, and two of them can stand about one subject.

## A kind carries the schema

**A thing's fields are every write on it, folded.** No single claim holds them. Everything recorded about Santa's Little Helper, taken together, is the object that dog presents.

**A kind is what a thing is and the keys it holds**, and it is the namespace in the handle. Declare `bike`, and a bike has a year, a brand, a colour and a model; nobody sets these up per bike or invents a spelling for them. **That is what makes a key mean the same thing everywhere.**

**A thing earns what jojobot can do with it as it accumulates what is known.** It does not fill in a form before it may write anything down.

Full detail, what a kind refuses included → *Kinds — what a thing is, and the keys it carries*.

## The tree

**A claim lives on the most specific entity it is about.** Reading is zooming, not loading. Fetch a parent for the map. Then descend into the part you need. jojobot loads no subtree you did not ask for.

**A thing with a life of its own gets its own entity.** A bike's servicing is a rhythm that hangs off the bike and holds its own cadence. Each visit is a check-in claimed on that rhythm. **The test is whether the thing accumulates claims of its own.**

This prevents one failure: a claim put on the parent because that was easier. A page that collects everything silts up. A source file of ten thousand lines has the same disease.

## Addresses and links

**A claim carries the address a caller edits it through.** Another claim links to that address when it says where a claim came from. A claim's local number is unique inside its home. The number says how many claims sit on one entity. It does not say how many jojobot holds.

**A reference points at the thing, not at its name.** A person and an agent read a handle. Underneath, a link holds an opaque id. So somebody can rename or move a thing, and nothing that points at it breaks. **A write a store holds by handle alone, with no id beside it, belongs to the thing that left that handle** — and when two things have left the same handle in turn, it shows in both their histories, because nothing recorded says which of them it was. **A field that holds several pointers holds their permanent ids, never a text list.** The readable form is composed on the way out and is never what is stored, so a read cannot rewrite what the writer typed.

**Every place a handle is written in text holds a link, not a spelling.** A surface that still shows the old handle after a rename is a defect to fix, never a limit to document.

**A caller chooses a link when jojobot captures the claim.** jojobot never infers one later. This makes a question across the graph a walk: you name the relation once, and every later question follows it.

## What it is not

**Not a document store.** An agent cannot see how jojobot writes a claim down or which service holds it. An agent that knew the store would reach around jojobot to it.

**Not a surface that asks the caller to choose.** No verb makes a caller pick a depth or a container. You write what happened, and say which keys reach the thing.

**Not the reader's question.** A reader asks for some of the keys or for all of them, and that decides what comes back. It never decides what a write may do. These are two questions, and collapsing them makes the design toothless.

**Not a place anything is created by accident.** Everything a write names must already exist. jojobot brings nothing into being as a side effect. **Before a write brings a new name in, the write guard checks it against the entities jojobot already knows, the way a phone's autocomplete checks the contacts book.** The one exception is the operator's mailbox, which opens inside the first post to them or the first code request made for them.