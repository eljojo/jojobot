# Bots and identity — colleagues in an organisation

> **jojobot** · kind: feature-brief · boot: on-demand

**A bot is an entity, and bots are colleagues in an organisation.** A public directory, mail visible down the org chart and to its sender, and work status carried on a board. Enforcing who may act as a bot is a later step.

The metaphor does real work: it says which things about a colleague you may look up and which you may not, without anybody having to enumerate them. It also says where a bot's own work sits. A parentless creation normally sits under its maker, and the receipt says so. `root: true` puts it at the top on purpose. The assistant creates at the root by default. A rhythm or promise has no default parent.

## What ships and what is data

**Two bots ship with the software** — the assistant, because that is the one role a fresh instance cannot be without, and defrag, because tidying what the other sessions wrote is work every instance needs and no instance should have to staff. Defrag arrives with its charter, a one-line description and the assistant as the bot it reports to. **Every other bot is one instance's data**, the coordinator and the implementer included. A bot for a house or a machine belongs in that instance's graph, not in the product.

**A shipped bot arrives knowing what it is for.** Instantiating rather than designing is the whole promise: a fresh instance whose bots boot to an empty charter has shipped a shell.

## The charter is the public part

**A charter says what a role is for, what it must not do, and what is expected of it.** It is standing behaviour — what a bot is, always, before anything is fetched.

**A colleague can read another bot's charter whole**, without booting as it and without a session being created. It is the one thing a directory exists to be looked up.

**The directory opens the charter.** Direct reads of sessions and journals belong to the bot that owns them. A bot can read the boxes below it, and a sender can read its own messages to other bots. A manager answers for its reports' work (*Mailboxes — how one bot reaches another*).

**The operator can give a session a code for its bot.** Redeeming it on boot issues a voucher. A code redeemed for the assistant gives the root voucher. The full boot and handover belong to that identity. Enforcing that boundary is part of the later trust gate.

## One surface, aligned rather than policed — except identity

**The surface does not vary by bot.** A charter shapes what a bot considers *appropriate*; it never decides what a bot is *allowed* to call.

**Enforcing the voucher gate is a later step.** Starting a bot, claiming a role and writing another bot's charter will require a voucher. All three checks will switch on together when the operator first redeems a code for the assistant. Before that redemption, every boot is ungated by design. The server can issue vouchers and report that a root voucher exists today. **A new bot can be created without a manager.** If the creation names one, that chart position determines who may give it that manager (rules 139, 417). Requiring a voucher for creation is also a later step.

## Two layers, and nothing above knows

**A charter has a half the build supplies and a half the instance writes, and neither is a copy of the other.** The build's comes first; what an instance writes sits under it and narrows it rather than repealing it. A bot nobody has written for still answers with what the build supplies.

**No verb composes them.** The build supplies its text at an address and the store resolves it underneath every read, so the verbs above hold no word for it. A read returns one charter: the build's text, then a line that says where this instance's own part begins, then that part. A write that sends the build's own words back is refused. **That is the point rather than an implementation detail:** shipping data with the software must not fork the feature that data belongs to, or every later capability pays the same bill again.

**Boot reconciles the build's half into the store as a supplied default.** When a build changes the charter it supplies, boot brings that default up to date. The instance's own prose remains in its own layer.

**An instance's adjustment is the bot's own prose**, the human half of its page, which the charter write replaces. There is no second mechanism for customisation, and nothing is edited in place in the shipped text.

**Writing back the composed text is refused rather than trimmed.** A caller that reads a charter and sends it back whole would store the build's own words as the instance's, where they stop moving when the software does — a shipped default quietly turned into a frozen customisation. Trimming it down to the half we wanted would be worse: it keeps something the caller did not write, and they never learn which half was kept.

## What it is not

**Not where permissions are decided.** The directory is about what is somebody's to know. Who may do a gated act is the chain of trust's to decide.

**Not a place identities can be switched.** A session belongs to one bot for its whole life, and the surface never suggests otherwise.