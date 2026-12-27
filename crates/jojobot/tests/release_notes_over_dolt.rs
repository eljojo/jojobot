//! **The release notes are sent once over the real mailbox store.** What a bot
//! was told is kept on the bot, in a record of its own that holds the notes'
//! ids. The cases run over a Dolt store: a first start sends and writes the
//! record, a second start sends nothing, and a bot whose box holds no message
//! but whose record lists the notes is sent nothing.

use jojobot_domain::testing::*;

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{begin_fresh_log, free_port, migrated_database, start_unhurried};
use jojobot_domain::clock::Clock;
use jojobot_domain::mailbox::Message;
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_mcp::release_notes::{SYSTEM_SENDER, send_unsent_notes};

/// A real store of this case's own, migrated and seeded with the kinds.
async fn a_real_store() -> (Dolt, sqlx::MySqlPool, std::path::PathBuf) {
    let dir = jojobot_adapters::testing::scratch_path("jojobot-release-notes");
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let store = start_unhurried(&dir, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "notes")
        .await
        .expect("a database of this case's own");
    begin_fresh_log(&pool).await;
    migrate::run(&pool).await.expect("the schema");
    jojobot_adapters::testing::declare_shipped_kinds_in_the_log(&pool).await;
    (store, pool, dir)
}

/// What a start wires over the store: the memory and the mailboxes, opened anew.
async fn a_start(
    pool: &sqlx::MySqlPool,
) -> (
    jojobot_domain::log::claims::Writes,
    jojobot_domain::log::claims::Reads,
    jojobot_domain::log::mail::testing::Mail,
) {
    let world = jojobot_adapters::testing::TestStore::open(pool).await;
    let (writes, reads) = (world.writes.clone(), world.reads.clone());
    let mail = jojobot_domain::log::mail::testing::Mail {
        reads: reads.clone(),
        writes: writes.clone(),
    };
    (writes, reads, mail)
}

/// The messages the system sender left in one box, oldest first.
async fn from_the_system(
    mailboxes: &jojobot_domain::log::mail::testing::Mail,
    box_name: &str,
) -> Vec<Message> {
    let mut held = mailboxes.of(&format!("bot:{box_name}"));
    held.sort_by_key(|message| message.sent_at);
    held.into_iter()
        .filter(|message| message.sender == SYSTEM_SENDER)
        .collect()
}

/// **The ids of the notes on disk**, from the folders the build ships them from.
fn shipped_note_ids_on_disk() -> Vec<String> {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../jojobot-mcp/release-notes");
    let mut ids = Vec::new();
    for folder in std::fs::read_dir(&root).expect("the release-notes folder reads") {
        let folder = folder.expect("a folder entry").path();
        for file in std::fs::read_dir(&folder).expect("a deploy folder reads") {
            let file = file.expect("a file entry").path();
            ids.push(
                file.file_stem()
                    .expect("a file name")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    ids.sort();
    ids
}

/// The last line of a message, which names the notes it carries.
fn ledger_line(body: &str) -> &str {
    body.trim_end()
        .lines()
        .last()
        .expect("a body has a last line")
}

#[tokio::test]
async fn over_the_real_store_a_start_sends_the_notes_and_the_next_start_sends_nothing() {
    let (mut store, pool, dir) = a_real_store().await;
    let (memory, reads, mailboxes) = a_start(&pool).await;
    for slug in ["homer", "marge", "lisa"] {
        let id = EntityId(format!("bot:{slug}"));
        memory
            .add_entity(NewEntity::new(id.clone(), slug, "user-named"))
            .await
            .expect("add ok")
            .written()
            .expect("an empty board blocks nothing");
    }

    // ── the first start sends every note to each box ────────────────────────
    // The notes together are more than one message holds, so a start sends as
    // many messages as it takes; each names its notes on its last line and the
    // ledger is every one of those lines together.
    send_unsent_notes(&memory, &reads, &Clock::default()).await;
    let first = from_the_system(&mailboxes, "homer").await;
    assert!(
        first.len() > 1,
        "the shipped notes are more than one message holds, so a start sends several: {first:?}"
    );
    // **No note is cut between two messages**: in each, the notes the last line
    // names are the notes standing in it, and together the messages name every
    // note on disk once.
    let mut named: Vec<String> = Vec::new();
    for message in &first {
        let ids: Vec<&str> = ledger_line(&message.body)
            .strip_prefix("Notes: ")
            .expect("a message names its notes")
            .split(", ")
            .collect();
        let lines = |prefix: &str| {
            message
                .body
                .lines()
                .filter(|line| line.starts_with(prefix))
                .count()
        };
        assert_eq!(lines("# "), ids.len(), "a title for each named note");
        assert_eq!(lines("For: "), ids.len(), "a For line for each named note");
        assert_eq!(lines("## "), 3 * ids.len(), "three sections for each note");
        named.extend(ids.iter().map(|id| id.to_string()));
    }
    named.sort();
    assert_eq!(named, shipped_note_ids_on_disk(), "every note on disk once");
    for message in &first {
        let line = ledger_line(&message.body);
        assert!(
            line.starts_with("Notes: ") && line.len() > "Notes: ".len(),
            "the message names its notes on its last line: {}",
            message.body
        );
    }
    let ledger = format!(
        "Notes: {}",
        first
            .iter()
            .filter_map(|message| ledger_line(&message.body).strip_prefix("Notes: "))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let messages_each = first.len();
    for slug in ["marge", "lisa"] {
        assert_eq!(
            from_the_system(&mailboxes, slug).await.len(),
            messages_each,
            "{slug}"
        );
    }
    // **The record on the bot, read back from the real store**: the key a start
    // wrote with `sets` is held by the thing, and lists the notes the message
    // lists. A store that lost the key would send every note again at the next
    // start, over a box that no longer held the message.
    let told_on_the_bot = reads
        .fields(&EntityId("bot:marge".into()))
        .expect("the bot's fields read");
    let ids = |list: &str| {
        let mut ids: Vec<String> = list.split(", ").map(str::to_string).collect();
        ids.sort();
        ids
    };
    assert_eq!(
        ids(told_on_the_bot
            .get("release_notes_told")
            .map(String::as_str)
            .unwrap_or_default()),
        ids(ledger.strip_prefix("Notes: ").unwrap_or_default()),
        "the bot holds the notes it was told: {told_on_the_bot:?}"
    );

    // ── a second start, over stores opened anew, sends nothing ──────────────
    // A restart ends the old writer before opening its successor.
    drop((memory, reads, mailboxes));
    let (memory, reads, mailboxes) = a_start(&pool).await;
    send_unsent_notes(&memory, &reads, &Clock::default()).await;
    for slug in ["homer", "marge", "lisa"] {
        assert_eq!(
            from_the_system(&mailboxes, slug).await.len(),
            messages_each,
            "{slug} was sent nothing again"
        );
    }

    // ── a bot with the record and no message is sent nothing ────────────────
    // The record alone is the ledger, read back from the real store.
    let milhouse = EntityId("bot:milhouse".into());
    memory
        .add_entity(NewEntity::new(milhouse.clone(), "milhouse", "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("an empty board blocks nothing");
    // A record an older build wrote, spelled out rather than read from the
    // constants the code reads it with.
    memory
        .capture(
            build_new_fact(
                milhouse,
                "kept for this case",
                "2026-10-01".parse().expect("a day"),
            )
            .with_fields(
                [
                    ("engine_record".to_string(), "release_notes".to_string()),
                    (
                        "release_notes_told".to_string(),
                        ledger
                            .strip_prefix("Notes: ")
                            .unwrap_or_default()
                            .to_string(),
                    ),
                ]
                .into(),
            )
            .with_sets(["release_notes_told".to_string()].into()),
        )
        .await
        .expect("the record is written");
    drop((memory, reads, mailboxes));
    let (memory, reads, mailboxes) = a_start(&pool).await;
    send_unsent_notes(&memory, &reads, &Clock::default()).await;
    assert_eq!(
        from_the_system(&mailboxes, "milhouse").await.len(),
        0,
        "the record keeps the notes from being sent again, whatever the box holds"
    );

    store.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}
