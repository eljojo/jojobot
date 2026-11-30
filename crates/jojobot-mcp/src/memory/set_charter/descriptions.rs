//! Named clauses in this verb.

macro_rules! description {
    () => {
        concat!(
            "Write a bot's charter: the orienting text start_here hands a session that boots as this bot — what this identity is, its hard lines, where its work lives. A CHARTER THAT WOULD TAKE THE BOOT OVER ITS CEILING IS REFUSED, with floor_parts naming what the boot is made of; the way forward is a shorter charter. IT REPLACES RATHER THAN ADDS, so send the whole charter rather than an addition. SEND WHAT YOU ARE WRITING, never a charter you just read back: some of what a read hands you may be text the software already supplies, and a charter repeating it comes back status: blocked with nothing written and says so. IT ANSWERS WITH A RECEIPT, NOT THE CHARTER: the bot it landed on, how many bytes were stored — compare it with what you sent and you learn the store trimmed it — and a digest of about 120 characters of it, so you can tell which it was. The receipt's `changed` lists what moved. A bot that does not exist comes back status: blocked with the nearest handles — add_entity first; nothing is created here. Rules are not written here either: a rule is a claim about the bot: capture it. Neither is a short self-description for the colleagues view: capture sets.one_liner on this bot instead — that is the key view:colleagues reads, and a bot nobody has written one for shows up there with nothing to say. Who the bot reports to goes the same way: capture sets.reports_to on this bot, holding its manager's handle, and the colleagues view shows whom each bot reports to. The bot itself does not write it, except a bot that heads a chart, which has reports and no manager above it, and ",
            $crate::memory::set_charter::descriptions::reporting_authority!(),
            ": otherwise a bot above it on the chart does; only the operator's assistant adopts an existing bot with no manager. The refusal names who may. Who reports to a bot is the other direction, a second call: recall that bot with follow, relation reports_to, direction in.",
        )
    };
}
pub(crate) use description;

macro_rules! reporting_authority {
    () => {
        "places itself"
    };
}
pub(crate) use reporting_authority;

#[cfg(test)]
pub(crate) const REPORTING_AUTHORITY: &str = reporting_authority!();
