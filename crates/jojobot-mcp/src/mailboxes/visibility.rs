//! **Who asks for mail, by the chart as it stands**, for the domain's one rule on who may read it.

use std::collections::BTreeMap;

use jojobot_domain::log::claims::{Moment, State};
use jojobot_domain::log::mail::Post;
use jojobot_domain::mailbox::MessageId;
use jojobot_domain::mailbox::visibility::{MailReader, MessageVisibility};
use jojobot_domain::memory::REPORTS_TO;

use super::*;
use crate::seen::Held;

impl Jojobot {
    /// The reader one caller is, by the chart of the moment the mail itself is read from. A chart
    /// of another moment could show a caller a letter to a bot that no longer answers to them.
    pub(crate) fn mail_reader(&self, claims: &State, caller: Option<&EntityId>) -> MailReader {
        // A grading handler is built only by the room harness and has no caller.
        #[cfg(any(test, feature = "testing"))]
        if self.grading {
            return MailReader::EveryBot;
        }
        let bots = claims.listed(Some(EntityKind::BOT)).into_iter();
        let managers = bots.filter_map(|bot| {
            let mut held = claims.fields_of(&bot.id).ok()?;
            Some((bot.id, held.remove(REPORTS_TO)?))
        });
        MailReader::of(caller, &managers.collect::<BTreeMap<_, _>>())
    }

    /// **Whether a bot may be told what became of a thing it was served.** The chart can move after
    /// it read a message.
    pub(crate) fn may_be_told(&self, now: &Moment, bot: &EntityId, what: &Held) -> bool {
        let Held::Message(id) = what else { return true };
        let post = Post::from(now.view());
        let letter = post.mail.letter(&MessageId(id.clone()));
        let reader = self.mail_reader(post.claims, Some(bot));
        letter.is_some_and(|it| post.seen_by(&reader, it) != MessageVisibility::Withheld)
    }
}
