//! **The newest stamp the store holds from a day on, read across every table
//! that keeps one.**
//!
//! A stated clock continues from this at boot, so the answer has to be the
//! newest of all of them and not of the first table looked at, and a stamp on a
//! later day is newer than any on the day. Each case writes through the port
//! that owns a table, then asks the store.

use jiff::Timestamp;
use jiff::civil::date;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::dolt::sessions::DoltSessions;
use jojobot_adapters::testing::shared_database;
use jojobot_domain::clock::Clock;
use jojobot_domain::mailbox::{MailboxName, NewMessage};
use jojobot_domain::memory::EntityId;
use jojobot_domain::session::{NewEntry, NewSession, Sessions, Sid};

fn at(raw: &str) -> Timestamp {
    raw.parse().expect("a moment")
}

async fn clock_writer(pool: &sqlx::MySqlPool) -> jojobot_adapters::writer::Writer {
    let writer = jojobot_adapters::writer::Writer::default();
    jojobot_adapters::claims_import::begin_a_fresh_log(
        &writer,
        pool,
        &Default::default(),
        Timestamp::UNIX_EPOCH,
    )
    .await
    .expect("the claims log begins");
    writer.open_ledgers(pool).await.expect("the State replays");
    jojobot_adapters::claims_import::declare_the_kinds_once(
        &writer,
        pool,
        Some(&[]),
        Timestamp::UNIX_EPOCH,
    )
    .await
    .expect("the shipped kinds");
    jojobot_adapters::mail_import::import_mail_once(&writer, pool, &[], &[], Timestamp::UNIX_EPOCH)
        .await
        .expect("the empty mail import");
    writer
}

fn run(sid: &str, started_at: Timestamp) -> NewSession {
    NewSession {
        bot: EntityId("bot:marge".into()),
        sid: Sid(sid.into()),
        focus: "working".into(),
        started_at,
        timezone: None,
        started_on: None,
        id: None,
        key_hash: None,
    }
}

/// **The newest stamp on the day is found, wherever it sits.** The run began at
/// ten, the entry on it was taken in at eleven, and a second run began at nine:
/// the answer is the entry's stamp, which is in a different table from the
/// other two. A stamp the day before, and a row the migration ledger wrote on
/// the day, are not the answer.
#[tokio::test]
async fn the_newest_stamp_from_a_day_is_read_across_tables_and_leaves_out_the_day_before_the_ledger_and_the_pass_record()
 {
    let pool = shared_database("newest_stamp")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let writer = clock_writer(&pool).await;
    // **The store is clocked on the day the case writes on**, as a server acting
    // out that day is: the moment it stamps a record with is part of the answer.
    let sessions = DoltSessions::open(pool.clone())
        .with_writer(writer.clone())
        .on_clock(Clock::stating(date(2026, 6, 1)));

    let first = sessions
        .begin(run("nss1", at("2026-06-01T10:00:00Z")))
        .await
        .expect("begin ok");
    sessions
        .begin(run("nss2", at("2026-06-01T09:00:00Z")))
        .await
        .expect("begin ok");
    // A fraction is the only thing that tells these two apart as text:
    // `…:00.5Z` sorts before `…:00Z`, and it is the later of the two.
    sessions
        .append(
            &first.id,
            NewEntry {
                text: "found the door".into(),
                at: at("2026-06-01T11:00:00.5Z"),
                beat: None,
                on: None,
                closing_focus: None,
                closing: false,
            },
        )
        .await
        .expect("append ok");
    sessions
        .append(
            &first.id,
            NewEntry {
                text: "opened the box".into(),
                at: at("2026-06-01T11:00:00Z"),
                beat: None,
                on: None,
                closing_focus: None,
                closing: false,
            },
        )
        .await
        .expect("append ok");
    sessions
        .begin(run("nss3", at("2026-05-31T23:30:00Z")))
        .await
        .expect("begin ok");
    sqlx::query(
        "INSERT INTO schema_migration (version, applied_at) VALUES ('0000_ledger', '2026-06-01T23:59:59Z')",
    )
    .execute(&pool)
    .await
    .expect("a ledger row");
    sqlx::query(
        "INSERT INTO store_pass (name, finished_at) VALUES ('probe_pass', '2026-06-01T23:59:58Z')",
    )
    .execute(&pool)
    .await
    .expect("a pass record row");

    let newest = jojobot_adapters::dolt::newest_stamp_from(&pool, &writer, date(2026, 6, 1))
        .await
        .expect("the store answers");

    assert_eq!(newest, Some(at("2026-06-01T11:00:00.5Z")));
}

/// **A stamp on a later day is the newest.** The store holds a run on the
/// stated day and one begun the day after it, and the clock that continues from
/// the answer must stamp after both. The run on the day alone is the control: it
/// is the answer when nothing is later.
#[tokio::test]
async fn a_stamp_on_a_later_day_is_the_newest_and_a_store_with_only_the_day_answers_with_the_day() {
    let pool = shared_database("newest_stamp_later")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let writer = clock_writer(&pool).await;
    let sessions = DoltSessions::open(pool.clone())
        .with_writer(writer.clone())
        .on_clock(Clock::stating(date(2026, 6, 1)));
    sessions
        .begin(run("nss5", at("2026-06-01T10:00:00Z")))
        .await
        .expect("begin ok");
    let only_the_day = jojobot_adapters::dolt::newest_stamp_from(&pool, &writer, date(2026, 6, 1))
        .await
        .expect("the store answers");
    sessions
        .begin(run("nss6", at("2026-06-02T01:00:00Z")))
        .await
        .expect("begin ok");

    let with_a_later_day =
        jojobot_adapters::dolt::newest_stamp_from(&pool, &writer, date(2026, 6, 1))
            .await
            .expect("the store answers");

    assert_eq!(only_the_day, Some(at("2026-06-01T10:00:00Z")));
    assert_eq!(with_a_later_day, Some(at("2026-06-02T01:00:00Z")));
}

/// **A store stamped only before the day has no newest.** The control for the
/// cases above: the store holds stamps, and none is on or after this day.
#[tokio::test]
async fn a_store_stamped_only_before_the_day_has_no_newest_stamp() {
    let pool = shared_database("newest_stamp_none")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let writer = clock_writer(&pool).await;
    DoltSessions::open(pool.clone())
        .with_writer(writer.clone())
        .on_clock(Clock::stating(date(2026, 5, 31)))
        .begin(run("nss4", at("2026-05-31T23:00:00Z")))
        .await
        .expect("begin ok");

    let newest = jojobot_adapters::dolt::newest_stamp_from(&pool, &writer, date(2026, 6, 1))
        .await
        .expect("the store answers");

    assert_eq!(newest, None);
}

/// **A push is chased on the wall clock, so the rows that chase it are not
/// stamps of the day being acted out.** The outbox is written on the real clock
/// because its window and its retries are real time. On a store a server acting
/// out an earlier day restarts over, those stamps are later than the day, and a
/// scan that counted them would carry the stated clock out of its day. The
/// message posted on the stated day is the control: it is the answer, so the
/// scan still reads the table it sits in.
#[tokio::test]
async fn a_push_row_stamped_on_the_wall_clock_is_not_a_stamp_of_the_stated_day() {
    let pool = shared_database("newest_stamp_push")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let writer = clock_writer(&pool).await;
    // The rest of a boot: without it this process cannot read a handle.
    let clock = Clock::stating(date(2026, 6, 1));
    let writes = jojobot_domain::log::claims::Writes::over_log(writer.write_port(), clock)
        .serialised_by(writer.serial());
    let mail = jojobot_domain::log::mail::Mail::over_log(writer.family_port(), clock)
        .serialised_by(writer.serial())
        .pushing();
    let person = EntityId("person:ned-flanders".into());
    writes
        .add_entity(jojobot_domain::memory::NewEntity::new(
            person.clone(),
            "Ned Flanders",
            "fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    mail.create_mailbox(&MailboxName::named_for(&person), &person, None)
        .await
        .expect("create ok")
        .written()
        .expect("not blocked");
    let posted = mail
        .post_message(NewMessage {
            mailbox: MailboxName("person-ned-flanders".into()),
            body: "a word for the person".into(),
            subject: None,
            sender: "jojobot".into(),
            sent_at: at("2026-06-01T10:00:00Z"),
            in_reply_to: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
            supersedes: None,
        })
        .await
        .expect("post ok")
        .written()
        .expect("not blocked")
        .id;
    // One failed try and then the landing, as the drain records them: each
    // writes a row of the outbox and a row of the attempt record.
    let wall = Timestamp::now();
    let retry = wall
        .checked_add(std::time::Duration::from_secs(60))
        .unwrap();
    let policy = jojobot_domain::push::Policy::default();
    mail.push_result(&posted, false, wall, &policy)
        .await
        .expect("a failure is kept");
    mail.push_result(&posted, true, retry, &policy)
        .await
        .expect("the landing is kept");
    let port = writer.family_port();
    assert!(port.lend(&mut |view| {
        let push = view.mail.push_of(&posted).expect("the push intent is held");
        assert_eq!(push.attempts, 2);
        assert_eq!(
            push.ended,
            Some((jojobot_domain::log::mail::PushEnd::Sent, retry))
        );
    }));

    let newest = jojobot_adapters::dolt::newest_stamp_from(&pool, &writer, date(2026, 6, 1))
        .await
        .expect("the store answers");

    assert_eq!(newest, Some(at("2026-06-01T10:00:00Z")));
}
