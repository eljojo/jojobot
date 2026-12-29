# Bots and identity — colleagues in an organisation

> **jojobot** · kind: feature-brief · boot: on-demand

**A bot is an entity, and bots are colleagues in an organisation.** A public directory, mail readable down the org chart and by its sender, work status carried on a board, and no impersonation ever.

The metaphor does real work: it says which things about a colleague you may look up and which you may not, without anybody having to enumerate them. It also says where a bot's own work sits: a thing a bot makes without naming a parent normally sits under that bot, and the receipt says so. `root: true` puts it at the top on purpose. A rhythm or promise has no default parent. The assistant creates at the root by default.

## What ships and what is data

**Two bots ship with the software** — the assistant, because that is the one role a fresh instance cannot be without, and defrag, because tidying what the other sessions wrote is work every instance needs and no instance should have to staff. Defrag arrives with its charter, a one-line description and the assistant as the bot it reports to. **Every other bot is one instance's data**, the coordinator and the implementer included. A bot for a house or a machine belongs in that instance's graph, not in the product.

**A shipped bot arrives knowing what it is for.** Instantiating rather than designing is the whole promise: a fresh instance whose bots boot to an empty charter has shipped a shell.

## The charter is the public part

**A charter says what a role is for, what it must not do, and what is expected of it.** It is standing behaviour — what a bot is, always, before anything is fetched.

**A colleague can read another bot's charter whole**, without booting as it and without a session being created. It is the one thing a directory exists to be looked up.

**Private state stays private**: sessions and journal are not what that opens, and mail opens only down the chart, because a manager answers for its reports' work (*Mailboxes — how one bot reaches another*). A sender can also read its own messages to another bot.

**Booting as another bot is forbidden outright.** Engine enforcement is a later step. The operator's code already issues a voucher on boot. A code for the assistant issues the root voucher. A session that needs something it cannot reach says so and stops.

## One surface, aligned rather than policed — except identity

**The surface does not vary by bot.** A charter shapes what a bot considers *appropriate*; it never decides what a bot is *allowed* to call.

**jojobot aligns, it does not police, everywhere but identity.** A per-bot surface would put the judgement in the wrong place and make the software responsible for something only a mind can weigh. **The acts that decide who a session is and what another bot becomes are the exception:** starting a bot, claiming a role, and writing another bot's charter will need a voucher, because a rule against impersonation holds only as well as each session's attention. All three checks will switch on together when the operator first redeems a code for the assistant. Until that redemption, every boot is ungated by design. **When creation names a manager, chart position decides who may give the new bot that manager (rules 139, 417). Requiring a voucher for creation is a later step.**

## Two layers, and nothing above knows

**A charter has a half the build supplies and a half the instance writes, and neither is a copy of the other.** The build's comes first; what an instance writes sits under it and narrows it rather than repealing it. A bot nobody has written for still answers with what the build supplies.

**No verb composes them.** The build supplies its text at an address and the store resolves it underneath every read, so the verbs above hold no word for it. A read returns one charter: the build's text, then a line that says where this instance's own part begins, then that part. A write that sends the build's own words back is refused. **That is the point rather than an implementation detail:** shipping data with the software must not fork the feature that data belongs to, or every later capability pays the same bill again.

**The build's half is stored as a supplied default.** Boot reconciles it with the new build, so shipping a build updates the default while the instance's prose stays in its own layer. A default written into the store once, at creation, would pass every other test and fail that one.

**An instance's adjustment is the bot's own prose**, the human half of its page, which the charter write replaces. There is no second mechanism for customisation, and nothing is edited in place in the shipped text.

**Writing back the composed text is refused rather than trimmed.** A caller that reads a charter and sends it back whole would store the build's own words as the instance's, where they stop moving when the software does — a shipped default quietly turned into a frozen customisation. Trimming it down to the half we wanted would be worse: it keeps something the caller did not write, and they never learn which half was kept.

## What it is not

**Not where permissions are decided.** The directory is about what is somebody's to know. Who may do a gated act is the chain of trust's to decide.

**Not a place identities can be switched.** A session belongs to one bot for its whole life, and the surface never suggests otherwise.