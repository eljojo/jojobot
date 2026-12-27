//! **Mailboxes' test fixtures** — the boxes a test needs standing, the mail it
//! needs sent, and the doubles that make a store fail on purpose.
//!
//! Named for the context they belong to. What builds a handler lives in
//! [`crate::harness`]; what is ABOUT mailboxes lives here.

use super::*;
use crate::harness::with_args;
use crate::harness::*;
use crate::memory::testing::SpySearch;
use jojobot_domain::testing::*;
use serde_json::json;

pub(crate) fn mailbox_handler() -> Jojobot {
    mailbox_world().0
}

pub(crate) fn mailbox_world() -> (Jojobot, Served) {
    let served = Served::bare();
    let handler = Jojobot::new(
        served.ports(),
        Arc::new(SpySearch::default()),
        served.teachings(),
        crate::harness::seeded_registry(),
    )
    .with_reads(served.reads.clone())
    .with_writes(served.writes.clone());
    (handler, served)
}

/// What is waiting in this bot's own box, without taking delivery of any of
/// it.
///
/// **A fixture that counted through the delivery path would poison every test
/// that used it**: each call would quietly move the box's mail out of `new`,
/// and an assertion about counts would be measuring the fixture rather than
/// the code. It goes through the same `counts_only` a caller does.
pub(crate) async fn counts(jojobot: &Jojobot, bot: &str) -> serde_json::Value {
    let sid = as_bot(jojobot, bot);
    json_of(
        &jojobot
            .call("read_mailbox", json!({"counts_only": true,"sid": sid}))
            .await
            .expect("counting ok"),
    )
}

/// A bot that can be written to. A bot's mail is the mail that names it, so there is
/// nothing to open beside the bot.
pub(crate) async fn make_box(jojobot: &Jojobot, name: &str) {
    make_bot(jojobot, name).await;
}

/// Post as a bot. `sender` is its bare slug now, not free text: the sender
/// recorded on the message is the identity behind the handle, so it lands
/// as `bot:<sender>`.
pub(crate) async fn send(
    jojobot: &Jojobot,
    mailbox: &str,
    sender: &str,
    body: &str,
) -> serde_json::Value {
    send_titled(jojobot, mailbox, sender, None, body).await
}

pub(crate) async fn send_titled(
    jojobot: &Jojobot,
    mailbox: &str,
    sender: &str,
    subject: Option<&str>,
    body: &str,
) -> serde_json::Value {
    ensure_bot(jojobot, sender).await;
    let result = jojobot
        .call("post_message", json!({"to": mailbox,"sid": as_bot(jojobot, sender),"subject": subject.map(str::to_string),"body": body}))
        .await
        .expect("post_message call ok");
    let body = json_of(&result);
    assert_ne!(body["status"], "blocked", "the guard blocked: {body}");
    body
}

/// A mail sender needs a claims object even when the case gives it no box or session card.
pub(crate) async fn ensure_bot(jojobot: &Jojobot, bot: &str) {
    let id = EntityId::new(EntityKind::BOT, bot);
    if jojobot
        .reads
        .list_entities(Some(EntityKind::BOT))
        .expect("fixture identities read")
        .iter()
        .any(|entity| entity.id == id)
    {
        return;
    }
    jojobot
        .writes
        .add_entity(jojobot_domain::memory::NewEntity::new(
            id,
            bot,
            "test-fixture",
        ))
        .await
        .expect("the fixture identity writes")
        .written()
        .expect("the fixture identity is admitted");
}

/// **A held-open message stops costing its full size on every poll — and is
/// never hidden.** The crash contract keeps a message unprocessed until the
/// work it asks for is done, which is correct; but every poll of that box
/// then re-delivered the whole multi-KB body flagged `seen_before`. Over a
/// long pickup loop that is the same message downloaded all night.
///
/// A bot that exists, owns the box named for it, and has a handle to call
/// with. **The box is not a second argument** — it never was a choice.
pub(crate) async fn owning(jojobot: &Jojobot, bot: &str) -> String {
    make_bot(jojobot, bot).await;
    as_bot(jojobot, bot)
}

/// **The operator's mail**: the person is named as the operator. Returns the
/// handle a post names. Returns that handle.
pub(crate) async fn a_persons_box(jojobot: &Jojobot, person: &str) -> String {
    name_the_operator(jojobot, person).await;
    EntityId::new(EntityKind::PERSON, person).0
}

/// **Name the operator and permit the fixture's bots to post.** A policy case
/// writes its own list instead of using this general mail world.
pub(crate) async fn name_the_operator(jojobot: &Jojobot, person: &str) {
    name_the_operator_as(jojobot, crate::harness::TEST_SID, person).await;
}

/// [`name_the_operator`], written by the session `sid`. **Naming a different
/// operator once one is named is the head of the chart's to do**, so a test that
/// changes the operator writes it as the bot that heads one.
pub(crate) async fn name_the_operator_as(jojobot: &Jojobot, sid: &str, person: &str) {
    let handle = format!("person:{person}");
    crate::memory::testing::ensure(jojobot, &handle).await;
    crate::memory::testing::ensure(jojobot, "topic:instance").await;
    if !jojobot
        .instance_fields()
        .await
        .expect("instance fields read")
        .contains_key("operator_posters")
    {
        let bots = jojobot
            .reads
            .list_entities(Some(EntityKind::BOT))
            .expect("bots read");
        let mut setting = build_new_fact(
            EntityId("topic:instance".into()),
            "fixture posting permission",
            jiff::civil::date(2026, 1, 1),
        );
        setting.fields.insert(
            "operator_posters".into(),
            bots.iter()
                .map(|bot| bot.id.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        );
        setting.sets.insert("operator_posters".into());
        // Other mail cases seed permission; policy cases exercise the guarded write.
        jojobot
            .writes
            .capture(setting)
            .await
            .expect("fixture permission is stored")
            .written()
            .expect("fixture permission is accepted");
    }
    crate::memory::testing::capture_ok(
        jojobot,
        with_args(
            crate::memory::testing::capture_args("topic:instance", "who the operator is"),
            json!({"sets": {"operator": handle},"provenance": "testimony","sid": sid.to_string()}),
        ),
    )
    .await;
}

/// The mail a handler holds, read past every verb.
pub(crate) fn mail_of(jojobot: &Jojobot) -> jojobot_domain::log::mail::testing::Mail {
    jojobot_domain::log::mail::testing::Mail {
        reads: jojobot.reads.clone(),
        writes: jojobot.writes.clone(),
    }
}
