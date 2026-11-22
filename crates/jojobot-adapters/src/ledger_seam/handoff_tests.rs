//! **One boot serves every family.** The seam boots from the snapshot and its tail, and the
//! teaching ledger takes its half of that boot instead of booting again. These cases hold the
//! handoff to what it promises: no second boot, the State handed over at the position it was
//! restored at, and a cursor that starts at the boot's head and not at zero.

use std::sync::Arc;

use jojobot_domain::log::{BatchId, LogStore, SealedBatch};
use jojobot_domain::session::Sid;
use jojobot_domain::teaching::Teachings;
use jojobot_domain::teaching::events::{RunId, TeachingEvent};

use crate::dolt::Dolt;
use crate::teaching_log::LoggedTeachings;
use crate::testing::{Scratch, free_port, migrated_database};
use crate::writer::Writer;
use crate::writer_log::WriterLog;

/// **A teaching event that lands between the boot and the handoff is not lost.** The seam's own
/// cursor moves with every later commit and recovery; the State the boot restored does not. A
/// State paired with the cursor after the event would start beyond an event it never applied,
/// and a mark would be missing until the next restart.
#[tokio::test]
async fn a_teaching_event_between_the_boot_and_the_handoff_is_not_lost() {
    let scratch = Scratch::new("seam-handoff-between");
    let mut server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let store = migrated_database(&server, "alpha").await.unwrap();
    crate::testing::begin_fresh_log(&store).await;
    let writer = Writer::default();
    let log = Arc::new(
        WriterLog::open(store.clone(), writer.clone())
            .await
            .unwrap(),
    );
    let seam = writer.seam().expect("opening the log opened the seam");

    // A mark lands after the boot, and the seam's cursor passes it.
    let head = log.head().expect("the log is settled");
    let now = jiff::Timestamp::now();
    let landed = SealedBatch::seal(
        BatchId("teaching:between".into()),
        head,
        now,
        1,
        vec![crate::teaching_log::codec::encode(
            &TeachingEvent::Recorded {
                run: RunId("homer".into()),
                domain: "mail".into(),
                taught_at: now,
            },
        )],
    )
    .unwrap();
    log.append(head, &landed).await.unwrap();
    seam.catch_up().await.unwrap();

    let ledger = LoggedTeachings::open_from(log.clone(), &[], seam.take_teaching())
        .await
        .unwrap();
    assert!(
        ledger
            .has_contact(&Sid("homer".into()), "mail")
            .await
            .unwrap(),
        "the mark that landed after the boot is missing from the ledger the handoff opened"
    );
    drop(ledger);
    drop(log);
    writer.drain().await;
    server.stop().await;
}

/// **The process boots once.** A ledger handed the boot's State makes no boot of its own; one
/// opened with nothing handed over makes exactly one, so the count is not a number that stays at
/// zero whatever happens.
#[tokio::test]
async fn the_serving_boot_makes_one_boot_and_the_teaching_ledger_none() {
    let scratch = Scratch::new("seam-handoff-once");
    let mut server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let store = migrated_database(&server, "alpha").await.unwrap();
    crate::testing::begin_fresh_log(&store).await;
    let writer = Writer::default();
    let served = crate::teaching_log::serving(&store, writer.clone())
        .await
        .unwrap();
    assert_eq!(
        served.boots_made(),
        0,
        "the serving boot booted the teaching ledger a second time"
    );

    let log = Arc::new(
        WriterLog::open(store.clone(), writer.clone())
            .await
            .unwrap(),
    );
    let alone = LoggedTeachings::open(log.clone(), &[]).await.unwrap();
    assert_eq!(
        alone.boots_made(),
        1,
        "a ledger with nothing handed over did not boot on its own"
    );
    drop((served, alone, log));
    writer.drain().await;
    server.stop().await;
}
