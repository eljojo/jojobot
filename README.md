# jojobot

A server that holds one person's context — the people, the projects, the
commitments, the things that come round again — and hands it to an AI assistant
over a single [Model Context Protocol](https://modelcontextprotocol.io)
endpoint.

**jojobot does not think.** It stores things and answers questions about them.
The assistant does the thinking.

**This repo is an experiment**: one person's assistant, built in the open to
find out whether the idea holds up. Some of it is not built, and some of what is
built will turn out to be wrong.

## The problem

An assistant is only as useful as what it knows, and today that knowledge lives
in prose that drifts and that nothing tests. Given too little, a model invents.
Given too much, it skims. Either way the person is the one who notices. The bet
is that an assistant's method belongs in software instead: versioned, tested,
enforced.

## What it is

**One graph.** Entities are nouns — a person, a project, a place, a loop. A fact
is one dated claim about one of them, and it can draw a typed edge at another.
Questions that cross several things are answerable because the edges are there.

**The method ships with the software.** Skills and charters arrive with the
verbs, versioned and tested beside them.

**Three ideas it rests on:** a claim records who backs it and, separately, how
sure anyone is · what a bot carries between runs has a hard ceiling it cannot
raise · a refusal says what to do next.

## Where it is

Measured against `main`; a running instance may be behind it. Each feature has a
design page in [`pm/feature-briefs/`](./pm/feature-briefs).

● works ·
[Memory](./pm/feature-briefs/memory.md) ·
[Provenance and standing](./pm/feature-briefs/provenance-and-standing.md) ·
[Mailboxes](./pm/feature-briefs/mailboxes.md) ·
[Bots and identity](./pm/feature-briefs/bots-and-identity.md) ·
[Sessions](./pm/feature-briefs/sessions.md) ·
[The journal](./pm/feature-briefs/the-journal.md) ·
[Skills](./pm/feature-briefs/skills.md) ·
[Usage](./pm/feature-briefs/usage.md) ·
[The status bar](./pm/feature-briefs/the-status-bar.md) ·
[The store](./pm/feature-briefs/the-store.md) ·
[Rhythms](./pm/feature-briefs/rhythms.md) ·
[What is owed and late](./pm/feature-briefs/what-is-owed-and-late.md) ·
[Entitlements](./pm/feature-briefs/entitlements.md) ·
[Budgets](./pm/feature-briefs/budgets.md) ·
[Carried state](./pm/feature-briefs/carried-state.md) ·
[Finding your way](./pm/feature-briefs/finding-your-way.md) ·
[How jojobot is proven](./pm/feature-briefs/how-jojobot-is-proven.md)

◐ partly, with what is missing:

- [Finding things](./pm/feature-briefs/finding-things.md): a sum across several things, and a comparison of two results.
- [Kinds](./pm/feature-briefs/kinds.md): an instance cannot declare a kind of its own or extend a shipped one, and no kind declares an interface.
- [The web UI](./pm/feature-briefs/the-web-ui.md): a page of what every bot is doing now, a view drawn by the shape of its answer, and a view bound to a kind of page.
- [The app API](./pm/feature-briefs/app-api.md): an app cannot declare what it brings, hold a change feed, answer a live field or own the keys it writes, and few operations are served.
- [Role claims](./pm/feature-briefs/role-claims.md): a claim asks for no voucher, and the activity a runtime reports renews no lease.
- [What you have already been shown](./pm/feature-briefs/what-you-have-already-been-shown.md): documents, mail and runs ship whole again.
- [Synthesis](./pm/feature-briefs/synthesis.md): no shipped skill says when to make a shape.
- [Containers](./pm/feature-briefs/containers.md): nothing stops a decision from being reworded in place.
- [Rules](./pm/feature-briefs/rules.md): a hedge records no condition, and a session other than the operator can settle it with a check.
- [The chain of trust](./pm/feature-briefs/chain-of-trust.md): no act is refused for want of a voucher, a bot cannot issue one to a bot below it, and nothing is held in escrow.
- [Documents](./pm/feature-briefs/documents.md): an edit need not name the version it expects.
- [Lists](./pm/feature-briefs/lists.md): a plan reads nothing from a calendar.
- [Defrag](./pm/feature-briefs/defrag.md): the method as a shipped skill, its rhythm and its four moves.
- [Lines](./pm/feature-briefs/lines.md): the service that starts and stops agents, a change feed, the recovery policy, the enhanced stamp, attested identity and wake on mail. The request and its observed status are built.

○ not built ·
[Fronting a layer](./pm/feature-briefs/fronting-a-layer.md) ·
[Inbound mail](./pm/feature-briefs/inbound-mail.md)

## Reading further

[`pm/feature-briefs/`](./pm/feature-briefs) carries the reasoning.
[CLAUDE.md](./CLAUDE.md) is for AI sessions working in this repo.
[CONTRIBUTING.md](./CONTRIBUTING.md) is how the work gets done.

## License

[AGPL-3.0-or-later](./LICENSE).
