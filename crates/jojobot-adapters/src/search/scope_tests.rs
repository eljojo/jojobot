//! The mail scope of a search costs the readers it names, not the mail it holds.
//!
//! The query used to carry one clause per readable message, so a bot high on
//! the chart paid for every message ever sent on each search with mail.

use std::collections::{BTreeMap, BTreeSet};

use jojobot_domain::mailbox::{Message, MessageState, visibility::MailReader};
use jojobot_domain::memory::{EntityId, EntityKind, search::SearchQuery};

use super::tests::{index_of, message};
use super::*;

/// A search for mail as `mail_reader` asks it.
fn asked_by(mail_reader: MailReader, text: &str) -> SearchQuery {
    SearchQuery {
        include_mail: true,
        mail_reader,
        ..SearchQuery::text(text)
    }
}

/// The bot alpha, with the bots `lambda` and `kappa` below it on the chart. `beside` is on no
/// chart of alpha's.
fn alpha() -> MailReader {
    let caller = EntityId("bot:alpha".into());
    let chart = ["lambda", "kappa"]
        .map(|name| (EntityId::new(EntityKind::BOT, name), caller.to_string()))
        .into();
    MailReader::of(Some(&caller), &chart)
}

fn alpha_asking(text: &str) -> SearchQuery {
    asked_by(alpha(), text)
}

/// One message with `id`, for `owner`, from `sender`.
fn left(id: &str, owner: &str, sender: &str) -> Message {
    message(id, owner, sender, None, "scopeneedle", MessageState::New)
}

/// `per_owner` messages for each of these, numbered under the slug of the owner.
fn mail_in(owners: &[&str], per_owner: usize) -> Vec<Message> {
    owners
        .iter()
        .flat_map(|owner| {
            let slug = owner.split(':').next_back().unwrap_or(owner);
            (0..per_owner).map(move |n| left(&format!("{slug}-{n}"), owner, "bot:marge"))
        })
        .collect()
}

const THREE_BOTS: [&str; 3] = ["bot:lambda", "bot:kappa", "bot:beside"];

/// How many terms the query for this search holds.
fn terms_in_query(index: &FullTextIndex, query: &SearchQuery) -> usize {
    let whole = BooleanQuery::new(index.other_clauses(query));
    let mut terms = 0;
    whole.query_terms(&mut |_, _| terms += 1);
    terms
}

/// **The query holds as many terms for 2,000 messages as for 6.** The messages
/// are three bots' either way, so what the query names is the readers.
#[test]
fn the_query_for_mail_does_not_grow_with_the_messages() {
    let few = index_of(vec![]);
    few.mail(&mail_in(&THREE_BOTS, 2)).expect("ingest");
    let many = index_of(vec![]);
    many.mail(&mail_in(&THREE_BOTS, 667)).expect("ingest");
    let query = alpha_asking("scopeneedle");
    assert!(
        terms_in_query(&few, &query) > 0,
        "the query for mail names something: a mail clause that was always None would pass the equality below"
    );
    assert_eq!(
        terms_in_query(&many, &query),
        terms_in_query(&few, &query),
        "2,001 messages of three bots ask for the same terms as 6"
    );
}

/// **A bot finds the mail the rule admits, and only that**: the mail of the bots
/// below it, and what it sent to a bot beside them.
#[test]
fn the_readable_mail_is_found_and_the_unreadable_is_not_in_the_same_read() {
    let index = index_of(vec![]);
    let mut mail = mail_in(&THREE_BOTS, 1);
    mail.push(left("authored", "bot:beside", "bot:alpha"));
    index.mail(&mail).expect("ingest");
    assert_eq!(
        found_by(&index, &alpha_asking("scopeneedle")),
        BTreeSet::from(["lambda-0".into(), "kappa-0".into(), "authored".into()])
    );
}

/// The ids of the messages a query finds in an index.
fn found_by(index: &FullTextIndex, query: &SearchQuery) -> BTreeSet<String> {
    index
        .search(query)
        .expect("search ok")
        .iter()
        .filter_map(|hit| match hit {
            Hit::Message { message, .. } => Some(message.id.as_str().to_string()),
            _ => None,
        })
        .collect()
}

/// **A person's mail never enters the index**, so not even the grader's scope finds it. Paired
/// with the bot's message, which the same read finds.
#[test]
fn the_grader_scope_finds_a_bots_mail_and_leaves_out_a_persons() {
    let index = index_of(vec![]);
    index
        .mail(&mail_in(&["bot:lambda", "person:milhouse"], 1))
        .expect("ingest");
    let grader = asked_by(MailReader::EveryBot, "scopeneedle");
    assert_eq!(
        found_by(&index, &grader),
        BTreeSet::from(["lambda-0".into()])
    );
}

/// **A caller who may read nothing finds no mail, however much the index holds.** The
/// anonymous caller reads none. A bot with nobody below it and no mail of its own finds only
/// what it sent. Each is paired with the grader's read of the same index, which finds the mail.
#[test]
fn a_caller_who_may_read_nothing_finds_no_mail_where_the_grader_finds_it() {
    let index = index_of(vec![]);
    let mut mail = mail_in(&["bot:lambda"], 1);
    mail.push(left("alphas", "bot:lambda", "bot:alpha"));
    index.mail(&mail).expect("ingest");
    let grader = asked_by(MailReader::EveryBot, "scopeneedle");
    assert_eq!(
        found_by(&index, &grader),
        BTreeSet::from(["lambda-0".into(), "alphas".into()]),
        "the index holds the mail the callers below are asking for"
    );
    let anonymous = asked_by(MailReader::of(None, &BTreeMap::new()), "scopeneedle");
    assert!(found_by(&index, &anonymous).is_empty());
    let reads = |bot: &str| {
        let caller = EntityId(bot.into());
        let reader = MailReader::of(Some(&caller), &BTreeMap::new());
        found_by(&index, &asked_by(reader, "scopeneedle"))
    };
    assert_eq!(reads("bot:alpha"), BTreeSet::from(["alphas".into()]));
    assert!(reads("bot:gamma").is_empty());
}
