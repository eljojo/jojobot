//! **The listener is open before the first release note is sent.** Mailing the
//! notes writes to every bot's box one at a time, and a start that waits for it
//! keeps the operator and every bot out until it ends. The order of two log
//! lines is only visible in the real binary, against a real store that holds a
//! bot with a box and no record of any note told to it.

use std::process::Stdio;
use std::sync::Arc;

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::mailboxes::DoltMailboxes;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::free_port;
use jojobot_domain::mailbox::{MailboxError, MailboxName, Mailboxes, OwnerIndex, OwnerLookup};
use jojobot_domain::memory::{EntityId, NewEntity, kinds};

use jojobot_adapters::testing::Scratch;

/// **The owner of the seeded box.** The seeding process holds the bot as a legacy row and
/// no claims State yet, so the one handle it opens a box for is the one it answers for.
struct SeededOwner(EntityId);

#[async_trait::async_trait]
impl OwnerIndex for SeededOwner {
    async fn look_up(&self, owner: &EntityId) -> Result<OwnerLookup, MailboxError> {
        match owner == &self.0 {
            true => Ok(OwnerLookup::Known),
            false => Ok(OwnerLookup::Unknown(Vec::new())),
        }
    }
}

/// The event the sender logs for a bot it has mailed.
const SENT: &str = "release notes sent";

/// **Whether a log line says a note was mailed to `bot`.** The sender logs the
/// success at INFO with the bot and the count of notes (`notes=`). Its warnings
/// carry the same words after a "no" (the bot has no box yet, could not be read,
/// or its first note is too long), and none of them mailed anything, so a line
/// counts only when it is the INFO one.
fn is_a_note_mailed_to(line: &str, bot: &str) -> bool {
    line.contains(" INFO ")
        && line.contains(SENT)
        && line.contains(&format!("bot={bot} "))
        && line.contains("notes=")
}

#[tokio::test]
async fn the_real_server_binary_logs_serving_before_it_mails_the_first_release_note() {
    let state_dir = jojobot_adapters::testing::scratch_path("jojobot-serve-first");
    std::fs::create_dir_all(&state_dir).expect("a scratch directory");
    let scratch = Scratch(state_dir.clone());
    let db_dir = state_dir.join("db");
    let store_port = free_port();

    // **A bot with a box and nothing told to it**, written by an earlier process:
    // the state of every bot on the first start of a build that ships a note.
    let mut seeding_server = Dolt::start(&db_dir, store_port)
        .await
        .expect("the store comes up");
    migrate::run(seeding_server.pool())
        .await
        .expect("the schema applies");
    kinds::seed(&DoltMemory::open(seeding_server.pool().clone()))
        .await
        .expect("the kinds are declared");
    let bot = EntityId("bot:milhouse".into());
    let owners = Arc::new(SeededOwner(bot.clone()));
    let mailboxes = DoltMailboxes::open(seeding_server.pool().clone(), owners);
    jojobot_adapters::testing::legacy::seed_entity_rows(
        seeding_server.pool(),
        NewEntity::new(bot.clone(), "Milhouse", "test"),
    )
    .await
    .expect("the legacy entity row is seeded");
    mailboxes
        .create_mailbox(&MailboxName("milhouse".into()), &bot, None)
        .await
        .expect("the box opens");
    // The binary refuses a store that holds rows and no claims import: the earlier build's
    // import is done here, as that build did on its first boot.
    jojobot_adapters::testing::legacy::import_claims_now(seeding_server.pool()).await;
    seeding_server.stop().await;

    let binary = jojobot_exercise::room::server_binary().expect("a jojobot binary to run");
    let mut child = tokio::process::Command::new(&binary)
        .env("STATE_DIRECTORY", &state_dir)
        .env("JOJOBOT_STORE_PORT", store_port.to_string())
        .env("JOJOBOT_BIND", "127.0.0.1:0")
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .env_remove("JOJOBOT_ISSUER")
        .env("RUST_LOG", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("the binary runs");

    let serving = jojobot_adapters::testing::wait_for_serving_line(
        &mut child,
        jojobot_exercise::room::READY_TIMEOUT,
        "serving http://",
    )
    .await
    .unwrap_or_else(|failure| panic!("the real server {failure}"));
    let before: Vec<&String> = serving
        .seen
        .iter()
        .filter(|line| is_a_note_mailed_to(line, "bot:milhouse"))
        .collect();
    assert!(
        before.is_empty(),
        "a note was mailed before the serving line: {before:?}"
    );

    // **The pairing that makes the absence mean something**: the same start does
    // mail the note, after the listener, to the bot that was owed it.
    let mut lines = serving.stdout;
    let after = tokio::time::timeout(jojobot_exercise::room::READY_TIMEOUT, async {
        while let Ok(Some(line)) = lines.next_line().await {
            if is_a_note_mailed_to(&line, "bot:milhouse") {
                return Some(line);
            }
        }
        None
    })
    .await
    .unwrap_or(None);
    let _ = child.start_kill();
    let _ = child.wait().await;
    assert!(
        after.is_some(),
        "the bot owed the note is sent it once the listener is open"
    );

    drop(scratch);
}

#[test]
fn only_the_info_line_with_a_count_says_a_note_was_mailed() {
    let mailed = "2026-10-22T07:11:00.337459Z  INFO jojobot_mcp::release_notes: release notes sent bot=bot:milhouse notes=6";
    assert!(is_a_note_mailed_to(mailed, "bot:milhouse"));
    assert!(
        !is_a_note_mailed_to(mailed, "bot:marge"),
        "a note mailed to another bot is not this bot's"
    );
    for skipped in [
        "2026-10-22T07:11:00.337459Z  WARN jojobot_mcp::release_notes: no release notes sent — the bot has no box yet bot=bot:milhouse",
        "2026-10-22T07:11:00.337459Z  WARN jojobot_mcp::release_notes: no release notes sent — the bot could not be read bot=bot:milhouse error=gone",
        "2026-10-22T07:11:00.337459Z  WARN jojobot_mcp::release_notes: no release notes sent — the first note is longer than a message can be bot=bot:milhouse note=tick",
    ] {
        assert!(
            !is_a_note_mailed_to(skipped, "bot:milhouse"),
            "a warning that nothing was sent does not say a note was mailed: {skipped}"
        );
    }
}
