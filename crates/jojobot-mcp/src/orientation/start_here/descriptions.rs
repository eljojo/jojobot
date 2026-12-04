//! Named lessons in the served description.

macro_rules! description {
    () => {
        concat!(
            "New here? Call this first — it is the ONE door, whether or not you have an identity. With no bot it is a read-only orientation: what jojobot is, a live snapshot (entities by kind, UP TO TWENTY BOTS NAMED so you can see which identities you could boot as, the rest counted) and the skills index (a name and what each is FOR, never the procedures: call again with skill: its name to get one). NAME A BOT and the answer also carries that identity: its charter, its starred rules as dated claims each with provenance (testimony and observation default to settled, inference to open), and the counts of the mailbox it owns. THIS DOOR CREATES NO IDENTITY: a name that is no bot comes back blocked, listing up to twenty bots. Booting starts or resumes that bot's session — there is no separate start verb — and THIS DOOR IS WHERE A SESSION ID COMES FROM: that `sid` rides every verb after it, ",
            $crate::orientation::start_here::descriptions::sid_reads!(),
            ", and passing `sid` here tells you whether it still addresses your session. A bot with a run to pick up gets a resume-or-new choice and no sid until it answers with `resume`: the name of the run (its `run`), `new`, or the wrap_code a wrap handed back. CALLED THIS BEFORE? Pass brief: true to skip the essay; calling without brief reads the essay. ",
            $crate::orientation::start_here::descriptions::central_role_gate!(),
            " A boot writes the sweep, a missing box's repair, a key note and, when asked, a claim, a pick-up, a code's spend or wrong try or a wrap window.",
        )
    };
}
pub(crate) use description;

macro_rules! central_role_gate {
    () => {
        "`claim` holds a named role for {{lease}} so two sessions never work one role at once; a run that holds it keeps it until it wraps or its lease runs out, or the operator's code takes it, abandoning an active holder and leaving a wrapped one wrapped (taken, refused, conflict or unavailable; a claim is refused while its role object is archived, and archive_entity restores it); every write, and read_mailbox and read_message, renews the lease unless the last renewal is less than {{renewal}} old, and wrapping releases it."
    };
}
pub(crate) use central_role_gate;

#[cfg(test)]
pub(crate) const ROLE_GATE: &str = central_role_gate!();

macro_rules! claim_lifecycle {
    () => {
        "**A role to claim, by a name you choose.** Boot names this when you\nwant jojobot to refuse a second claimant while your claim is fresh —\n**`taken` means your claim succeeded and YOU hold the role; it never\nmeans somebody else has it, which is `refused`.** **A fresh lease held\nby another run, of your own bot or any other, refuses you, naming the run, when its\nlease was last renewed and when it runs out: the role changes hands when that run\nwraps, when the lease runs out, or at the operator's word. A claim that\npresents the operator's code (`ask_for_code`, then `challenge` and `code`)\ntakes it, and the answer says `took_over_from` that run and\n`abandoned_by` the operator's word, and `holder_still_active` when\nthat run lost the role but could not be closed.** The answer is one of\n`taken`, `refused` naming who holds it and until\nwhen — or, when the role belongs to another bot, naming that `owner`, or,\nwhen its role object is archived, saying who may restore it, and writing\nnothing — `conflict` when the claim collided with another write\nlanding the same instant, or `unavailable` when the store could not\ndecide it. **A conflict is the store working correctly** —\nretry the same call. **An unavailable\nclaim holds nothing**, and its answer says what to do next.\n**A boot that names no claim claims the role the bot carries in\n`claims_role`, if it carries one**, and is otherwise unchanged.\n`claims_role` is written about a bot by\na different identity, never by the bot itself.\n**A bot that carries `requires_agent: true`, written the same way, needs\nan agent on every boot, with or without a claim**: send `agent` as your\nruntime's own agent ID (for example, `$PASEO_AGENT_ID` in Paseo).\nThe operator's code takes a role without one.\n\n**Every write you make while holding it renews the lease**, not\nonly a journal beat — capture, add_entity, post_message and the\nrest all count, declare_type and amend_journal too, and so does a\nread_mailbox of your own box — and the lease is {{lease}}. A write less than {{renewal}}\nafter the last renewal renews nothing, so a lapse can come up to that\nmuch sooner than {{lease}} after your last write. **Wrapping releases\nwhatever you held**, so a fresh session may claim the same role at\nonce."
    };
}
pub(crate) use claim_lifecycle;

#[cfg(test)]
pub(crate) const CLAIM_LIFECYCLE: &str = claim_lifecycle!();

macro_rules! timezone_lesson {
    () => {
        "**Omit this on a boot.** The instance holds the operator's zone and\nanswers every run that sends none in it; the boot says which zone it\nused and where it came from. Send an IANA name only when this run really\nworks in another zone, and send it again when you resume from somewhere\nelse. A zone you invent moves the day for everything this run writes.\n\nIt is what *today* means for everything day-grained: the date a `capture`\ngets when you name none, and whether a rhythm has fallen due.\nA zone you send wins over the instance's, and the boot tells you when the\none you sent differs from it.\n\n⚠️ **Two sessions in different zones will disagree about what today is\nfor the same stored claim, and that is correct.** A claim captured at\nnine in the evening is already the next day in a zone further east; both\nruns are reading the same claim and answering in their own frame. It is\nnot a fault and there is nothing to work around.\n\nSend none and the instance's zone answers, or UTC when its operator set\nnone. On a resume, sending none keeps the zone the run already had\nrather than moving it."
    };
}
pub(crate) use timezone_lesson;

#[cfg(test)]
pub(crate) const TIMEZONE_LESSON: &str = timezone_lesson!();

macro_rules! sid_reads {
    () => {
        "reads included"
    };
}
pub(crate) use sid_reads;

#[cfg(test)]
pub(crate) const SID_READS: &str = sid_reads!();
