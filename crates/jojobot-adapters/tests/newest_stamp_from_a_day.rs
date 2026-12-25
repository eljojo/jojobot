//! **The newest stamp the store holds from a day on, read across every table
//! that keeps one.**
//!
//! A stated clock continues from this at boot, so the answer has to be the
//! newest of all of them and not of the first table looked at, and a stamp on a
//! later day is newer than any on the day. Each case writes the rows of the tables it
//! needs, then asks the store.

use jiff::Timestamp;
use jiff::civil::date;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::shared_database;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::RunId;
use jojobot_domain::log::sessions::{Begin, Sessions};
use jojobot_domain::mailbox::{MailboxName, NewMessage};
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::session::{EntryId, NewEntry};

async fn newest_stamp_from(
    pool: &sqlx::MySqlPool,
    writer: &jojobot_adapters::writer::Writer,
    day: jiff::civil::Date,
) -> Result<Option<Timestamp>, sqlx::Error> {
    let rows = jojobot_adapters::dolt::newest_row_stamp_from(pool, day)
        .await
        .unwrap();
    let mut newest = None;
    assert!(
        writer
            .family_port()
            .lend(&mut |view| newest = view.newest_stamp_from(day, rows))
    );
    Ok(newest)
}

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
    jojobot_adapters::claims_import::declare_the_kinds_once(&writer, Timestamp::UNIX_EPOCH)
        .await
        .expect("the shipped kinds");
    jojobot_adapters::mail_import::import_mail_once(&writer, pool, &[], &[], Timestamp::UNIX_EPOCH)
        .await
        .expect("the empty mail import");
    jojobot_adapters::session_import::import_sessions_once(
        &writer,
        pool,
        &[],
        &[],
        Timestamp::UNIX_EPOCH,
    )
    .await
    .expect("the empty sessions import");
    writer
}

/// The bot whose runs the cases write, added before any day a case reads.
async fn bot(writer: &jojobot_adapters::writer::Writer) {
    jojobot_domain::log::claims::Writes::over_log(
        writer.family_port(),
        Clock::stating(date(2026, 5, 1)),
    )
    .serialised_by(writer.serial())
    .add_entity(NewEntity::new(
        EntityId("bot:marge".into()),
        "Marge",
        "fixture",
    ))
    .await
    .expect("the bot is added")
    .written()
    .expect("not blocked");
}

fn sessions(writer: &jojobot_adapters::writer::Writer) -> Sessions {
    Sessions::over_log(writer.family_port()).serialised_by(writer.serial())
}

/// A run begun at `started_at`, taken in then.
async fn run(writer: &jojobot_adapters::writer::Writer, sid: &str, started_at: Timestamp) {
    sessions(writer)
        .begin(
            Begin {
                run: RunId(sid.into()),
                bot: EntityId("bot:marge".into()),
                focus: "working".into(),
                started_at,
                timezone: None,
                started_on: None,
                charter_told: None,
            },
            started_at,
        )
        .await
        .expect("the run begins");
}

/// An entry of the run `sid`, taken in at `at`.
async fn entry(
    writer: &jojobot_adapters::writer::Writer,
    sid: &str,
    id: &str,
    text: &str,
    at: Timestamp,
) {
    sessions(writer)
        .append(
            &RunId(sid.into()),
            EntryId(id.into()),
            NewEntry {
                text: text.into(),
                at,
                beat: None,
                on: None,
                closing_focus: None,
                closing: false,
            },
            at,
        )
        .await
        .expect("the entry lands");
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
    bot(&writer).await;
    // **The store is clocked on the day the case writes on**, as a server acting
    // out that day is: the moment it stamps a record with is part of the answer.
    run(&writer, "nss1", at("2026-06-01T10:00:00Z")).await;
    run(&writer, "nss2", at("2026-06-01T09:00:00Z")).await;
    // A fraction is the only thing that tells these two apart as text:
    // `…:00.5Z` sorts before `…:00Z`, and it is the later of the two.
    entry(
        &writer,
        "nss1",
        "e1",
        "found the door",
        at("2026-06-01T11:00:00.5Z"),
    )
    .await;
    entry(
        &writer,
        "nss1",
        "e2",
        "opened the box",
        at("2026-06-01T11:00:00Z"),
    )
    .await;
    run(&writer, "nss3", at("2026-05-31T23:30:00Z")).await;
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

    let newest = newest_stamp_from(&pool, &writer, date(2026, 6, 1))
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
    bot(&writer).await;
    run(&writer, "nss5", at("2026-06-01T10:00:00Z")).await;
    let only_the_day = newest_stamp_from(&pool, &writer, date(2026, 6, 1))
        .await
        .expect("the store answers");
    run(&writer, "nss6", at("2026-06-02T01:00:00Z")).await;

    let with_a_later_day = newest_stamp_from(&pool, &writer, date(2026, 6, 1))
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
    bot(&writer).await;
    run(&writer, "nss4", at("2026-05-31T23:00:00Z")).await;

    let newest = newest_stamp_from(&pool, &writer, date(2026, 6, 1))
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
    let writes = jojobot_domain::log::claims::Writes::over_log(writer.family_port(), clock)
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

    let newest = newest_stamp_from(&pool, &writer, date(2026, 6, 1))
        .await
        .expect("the store answers");

    assert_eq!(newest, Some(at("2026-06-01T10:00:00Z")));
}
