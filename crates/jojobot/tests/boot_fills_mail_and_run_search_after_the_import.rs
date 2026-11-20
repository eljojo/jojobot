//! **A boot whose import is owed fills the mail and run search indexes after it.** A
//! mention in a message or in a run's focus is rendered from the claims State, and until
//! the import has run the State cannot answer. A fill before the import fails on any
//! store that holds one, and the boot says part of itself is degraded.
//!
//! **A test binary of its own.** `boot_store` seeds the process-wide kind set on
//! success, and a case running beside this one would see it already loaded.

use std::sync::{Arc, Mutex};

use jiff::Timestamp;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::mailboxes::DoltMailboxes;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::dolt::sessions::DoltSessions;
use jojobot_adapters::testing::{AnyOwner, Scratch, free_port, seed_entity_rows};
use jojobot_domain::clock::Clock;
use jojobot_domain::mailbox::{MailboxName, Mailboxes, NewMessage};
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::session::{NewSession, Sessions, Sid};

#[derive(Clone, Default)]
struct Kept(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Kept {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log buffer").extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Kept {
    type Writer = Kept;
    fn make_writer(&'a self) -> Kept {
        self.clone()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_over_a_store_with_mail_and_runs_that_mention_a_thing_fills_both_indexes_cleanly() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-boot-fills-mail-search");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let port = free_port();

    // A store as an earlier build left it: the claims import not run, a thing, a message
    // and a run that each mention it.
    let mut seeding = Dolt::start(&path, port).await.expect("the store comes up");
    migrate::run(seeding.pool()).await.expect("the schema");
    migrate::seed_kinds(seeding.pool())
        .await
        .expect("the kinds are seeded");
    let homer = EntityId("person:homer".into());
    seed_entity_rows(
        seeding.pool(),
        NewEntity::new(homer.clone(), "Homer", "fixture"),
    )
    .await
    .expect("the legacy entity row is seeded");
    let mail = DoltMailboxes::open(seeding.pool().clone(), Arc::new(AnyOwner));
    let owner = EntityId("bot:gamma".into());
    mail.create_mailbox(&MailboxName::named_for(&owner), &owner, None)
        .await
        .expect("the box opens")
        .written()
        .expect("not blocked");
    mail.post_message(NewMessage {
        mailbox: MailboxName::named_for(&owner),
        body: "ask @person:homer about it".into(),
        subject: None,
        sender: "bot:delta".into(),
        sent_at: Timestamp::from_second(1_700_000_000).expect("a moment"),
        in_reply_to: None,
        sender_mail_waiting_at_send: None,
        posted_by_session: None,
        supersedes: None,
    })
    .await
    .expect("the post lands")
    .written()
    .expect("not blocked");
    DoltSessions::open(seeding.pool().clone())
        .begin(NewSession {
            bot: owner.clone(),
            sid: Sid("hmr1".into()),
            focus: "waiting on @person:homer".into(),
            started_at: Timestamp::from_second(1_700_000_001).expect("a moment"),
            timezone: None,
            started_on: None,
            id: None,
            key_hash: None,
        })
        .await
        .expect("the run lands");
    seeding.stop().await;
    drop(mail);

    let kept = Kept::default();
    let guard = tracing::subscriber::set_default(jojobot::logging::logging(
        kept.clone(),
        false,
        jojobot::logging::filter_for(None),
    ));
    let booted = jojobot::wiring::boot_store(&path, port, Clock::Real)
        .await
        .expect("the boot stands");
    drop(guard);
    let text = String::from_utf8(kept.0.lock().expect("log buffer").clone()).expect("utf8");

    assert!(
        !text.contains("SEARCH DEGRADED"),
        "a search fill ran before the State could answer:\n{text}"
    );
    let at = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("the boot log has no `{needle}`:\n{text}"))
    };
    let imported = at("imported today's claims into the event log");
    assert!(
        imported < at("search: mail indexed from a full board read"),
        "mail search filled before the import:\n{text}"
    );
    assert!(
        imported < at("search: sessions indexed from a full read"),
        "run search filled before the import:\n{text}"
    );

    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
    jojobot_domain::memory::kinds::load_shipped();
}
