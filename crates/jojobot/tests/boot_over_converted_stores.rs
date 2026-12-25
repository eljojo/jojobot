//! **The stores this build starts over, and the ones it refuses.** A new store gets
//! its log at the first start. Every other store was converted by release 9.3.6, and
//! a store that release did not finish is refused by the name of what is missing.
//!
//! **A test binary of its own.** `boot_store` loads the process-wide kind set.

use jojobot::wiring::{Booted, boot_store};
use jojobot_adapters::dolt::{Dolt, migrate};
use jojobot_adapters::testing::{Scratch, free_port, legacy};
use jojobot_domain::clock::Clock;
use jojobot_domain::log::RunId;
use jojobot_domain::log::sessions::Begin;
use jojobot_domain::mailbox::{MailboxName, NewMessage};
use jojobot_domain::memory::{EntityId, NewEntity};

/// A store that has its schema and nothing else, as a start that died before its
/// first batch leaves it.
async fn migrated_only(label: &str) -> Scratch {
    let scratch = Scratch::new(label);
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store");
    migrate::run(store.pool()).await.expect("the schema");
    store.stop().await;
    scratch
}

async fn boot(scratch: &Scratch) -> Booted {
    boot_store(&scratch.0, free_port(), Clock::Real)
        .await
        .expect("the boot stands")
}

async fn stop(booted: Booted) {
    booted.writer.drain().await;
    let mut store = booted.store;
    store.stop().await;
}

/// Add a bot, post it a message and begin a run of its own.
async fn use_it(booted: &Booted) {
    let bot = EntityId("bot:marge".into());
    booted
        .writes
        .add_entity(NewEntity::new(bot.clone(), "Marge", "fixture"))
        .await
        .expect("the bot is added")
        .written()
        .expect("not blocked");
    let mailbox = MailboxName::named_for(&bot);
    booted
        .mailboxes
        .create_mailbox(&mailbox, &bot, None)
        .await
        .expect("the box opens")
        .written()
        .expect("not blocked");
    let at: jiff::Timestamp = "2026-06-01T10:00:00Z".parse().expect("a moment");
    booted
        .mailboxes
        .post_message(NewMessage {
            mailbox,
            body: "a word for marge".into(),
            subject: None,
            sender: "jojobot".into(),
            sent_at: at,
            in_reply_to: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
            supersedes: None,
        })
        .await
        .expect("the post lands")
        .written()
        .expect("not blocked");
    booted
        .mailboxes
        .sessions()
        .begin(
            Begin {
                run: RunId("mrg1".into()),
                bot,
                focus: "working".into(),
                started_at: at,
                timezone: None,
                started_on: None,
                charter_told: None,
            },
            at,
        )
        .await
        .expect("the run begins");
}

/// What a caller is told about the things, the mail and the runs of a store.
async fn answers(booted: &Booted) -> [Vec<String>; 3] {
    let mut things: Vec<_> = booted
        .reads
        .list_entities(None)
        .expect("the things read")
        .into_iter()
        .map(|thing| format!("{} {}", thing.id, thing.name))
        .collect();
    let mut mail: Vec<_> = booted
        .mailboxes
        .scan_messages()
        .await
        .expect("the mail reads")
        .into_iter()
        .map(|message| format!("{} {}", message.sender, message.body))
        .collect();
    let mut runs: Vec<_> = booted
        .mailboxes
        .sessions()
        .all()
        .expect("the runs read")
        .into_iter()
        // The bot's object id is drawn when the bot is made, so two stores that
        // answer alike still differ in it.
        .map(|run| format!("{run:?}").replace(&run.bot.0, "<bot>"))
        .collect();
    things.sort();
    mail.sort();
    runs.sort();
    [things, mail, runs]
}

fn assert_used(answers: &[Vec<String>; 3]) {
    let [things, mail, runs] = answers;
    assert!(things.iter().any(|t| t == "bot:marge Marge"), "{things:?}");
    assert!(
        mail.iter().any(|m| m.ends_with("a word for marge")),
        "{mail:?}"
    );
    assert_eq!(runs.len(), 1, "{runs:?}");
}

/// **A new store starts, takes mail and a session, stops and starts again.** It is
/// also the store a start that died before its first batch leaves.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_store_takes_mail_and_a_run_and_starts_again() {
    let scratch = migrated_only("jojobot-converted-new").await;
    let first = boot(&scratch).await;
    use_it(&first).await;
    let before = answers(&first).await;
    assert_used(&before);
    stop(first).await;

    let second = boot(&scratch).await;
    assert_eq!(answers(&second).await, before);
    stop(second).await;
}

/// **A start that dies right after its first batch starts again**, and the store
/// takes mail and a run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_that_died_after_its_first_batch_starts_again() {
    let scratch = migrated_only("jojobot-converted-begun").await;
    {
        let mut store = Dolt::start(&scratch.0, free_port())
            .await
            .expect("the store");
        jojobot_adapters::testing::begin_fresh_log(store.pool()).await;
        store.stop().await;
    }
    let booted = boot(&scratch).await;
    use_it(&booted).await;
    assert_used(&answers(&booted).await);
    stop(booted).await;
}

/// **A finished store answers the same from its snapshot and from a full replay.**
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_store_answers_the_same_from_a_snapshot_and_from_a_replay() {
    let scratch = migrated_only("jojobot-converted-replay").await;
    let first = boot(&scratch).await;
    use_it(&first).await;
    let before = answers(&first).await;
    assert_used(&before);
    first.snapshots.shutdown().await;
    stop(first).await;

    let restored = boot(&scratch).await;
    assert_eq!(answers(&restored).await, before, "from the snapshot");
    sqlx::query("DELETE FROM log_snapshot")
        .execute(restored.store.pool())
        .await
        .expect("the snapshot is removed");
    stop(restored).await;

    let replayed = boot(&scratch).await;
    assert_eq!(answers(&replayed).await, before, "from the whole log");
    stop(replayed).await;
}

/// **A store an earlier release upgraded answers as a new one does.** It still holds
/// the old tables, which nothing reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upgraded_store_and_a_new_store_give_the_same_answers() {
    let new = migrated_only("jojobot-converted-like-new").await;
    let upgraded = migrated_only("jojobot-converted-like-upgraded").await;
    {
        let mut store = Dolt::start(&upgraded.0, free_port())
            .await
            .expect("the store");
        jojobot_adapters::testing::begin_fresh_log(store.pool()).await;
        // Two of the tables the earlier release kept, under their own names.
        for table in ["mailbox", "session"] {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "CREATE TABLE {table} (id INT PRIMARY KEY)"
            )))
            .execute(store.pool())
            .await
            .expect("a table of the earlier release");
        }
        store.stop().await;
    }
    let mut told = Vec::new();
    for scratch in [&new, &upgraded] {
        let booted = boot(scratch).await;
        use_it(&booted).await;
        told.push(answers(&booted).await);
        stop(booted).await;
    }
    assert_used(&told[0]);
    assert_eq!(told[0], told[1]);
}

/// A store release 9.3.6 stopped on: refused, naming `missing`, with the log as it was.
async fn refused_naming(label: &str, mail_finished: bool, missing: &str) {
    let scratch = migrated_only(label).await;
    let count = "SELECT COUNT(*) FROM event_log";
    let before: i64 = {
        let mut store = Dolt::start(&scratch.0, free_port())
            .await
            .expect("the store");
        legacy::begin_an_unfinished_log(store.pool(), mail_finished).await;
        let before = sqlx::query_scalar(count)
            .fetch_one(store.pool())
            .await
            .expect("the log counts");
        store.stop().await;
        before
    };
    let refused = match boot_store(&scratch.0, free_port(), Clock::Real).await {
        Ok(_) => panic!("a store with an unfinished import must be refused"),
        Err(refused) => refused.to_string(),
    };
    assert!(
        refused.contains(&format!("import of {missing}. ")),
        "the refusal names what is missing: {refused}"
    );
    assert!(refused.contains("9.3.6"), "{refused}");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store");
    let after: i64 = sqlx::query_scalar(count)
        .fetch_one(store.pool())
        .await
        .expect("the log counts");
    assert_eq!(after, before, "the refused start appended nothing");
    store.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_store_stopped_before_mail_finished_is_refused_by_name() {
    refused_naming("jojobot-converted-no-mail", false, "mail, sessions").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_store_stopped_before_sessions_finished_is_refused_by_name() {
    refused_naming("jojobot-converted-no-sessions", true, "sessions").await;
}
