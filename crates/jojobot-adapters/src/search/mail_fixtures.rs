//! Who asks for the mail of the mail-index fixtures.

use jojobot_domain::mailbox::visibility::MailReader;
use jojobot_domain::memory::{EntityId, EntityKind, search::SearchQuery};

pub(super) fn asking_for_mail(text: &str) -> SearchQuery {
    let caller = EntityId("bot:alpha".into());
    let chart = ["pm", "inbox"]
        .map(|name| (EntityId::new(EntityKind::BOT, name), caller.to_string()))
        .into();
    SearchQuery {
        include_mail: true,
        mail_reader: MailReader::of(Some(&caller), &chart),
        ..SearchQuery::text(text)
    }
}

/// **A query that hides none of the bots' mail.** `asking_for_mail` reads only
/// the mail a caller may, so it cannot say whether the INDEX holds a message the
/// scope hides. A case that claims something is not in the index asks with this.
pub(super) fn asking_everywhere(text: &str) -> SearchQuery {
    SearchQuery {
        include_mail: true,
        mail_reader: MailReader::EveryBot,
        ..SearchQuery::text(text)
    }
}
