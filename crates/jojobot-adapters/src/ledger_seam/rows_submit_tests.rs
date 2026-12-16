//! **A write commits through the seam over the rows, inside the job of the writer.** The seam
//! that production runs, over a real store: `submit` appends through the log's own writer, in
//! the job that is running, so a head the teaching family moved is read up to, a commit
//! whose answer is lost leaves the seam behind, and the next write settles it.

use std::sync::Arc;

use jiff::Timestamp;
use jojobot_domain::log::{BatchId, LogStore, ObjectId, RequestId, SealedBatch};
use jojobot_domain::request::events::{Commit, LedgerEvent, Request, RequestKey};
use jojobot_domain::teaching::events::{RunId as TeachingRun, TeachingEvent};
use sqlx::mysql::MySqlPoolOptions;

use crate::dolt::Dolt;
use crate::ledger_log::LedgerError;
use crate::ledger_seam::Seam;
use crate::testing::{Scratch, free_port, migrated_database};
use crate::writer::{Writer, sql};
use crate::writer_log::WriterLog;

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + second).expect("a moment")
}

fn commit(id: &str) -> Commit {
    Commit {
        request: Request {
            key: RequestKey {
                actor: ObjectId("bot:homer".into()),
                id: RequestId(id.into()),
                generation: 1,
            },
            verb: "capture".into(),
            digest: "digest".into(),
        },
        landed: "{}".into(),
        receipt: None,
        written_at: at(0),
        expires_at: at(100_000),
    }
}

fn held(seam: &Seam, ids: &[&str]) -> Vec<bool> {
    seam.read(|state| {
        ids.iter()
            .map(|id| {
                state
                    .lookup(
                        &ObjectId("bot:homer".into()),
                        &RequestId((*id).into()),
                        at(3),
                    )
                    .is_some()
            })
            .collect()
    })
}

/// **A write submitted in a job is one batch in the log, applied to the State, and the
/// transaction path goes on after it.** The write appends through the rows' own log: the head
/// the log holds moves, and the next write that stages in a transaction is admitted at it.
#[tokio::test]
async fn a_write_submitted_in_a_job_commits_through_the_rows_log() {
    let scratch = Scratch::new("ledger-seam-submit");
    let mut server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    let writer = Writer::default();
    let sql_pool = sql::Pool::from(pool.clone());
    let job_writer = writer.clone();
    let counted = pool.clone();
    writer
        .run(async move {
            let seam = Seam::open(&job_writer, &sql_pool).await.unwrap();
            let before: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM event_log WHERE first_position IS NOT NULL",
            )
            .fetch_one(&counted)
            .await
            .unwrap();
            seam.submit(
                vec![LedgerEvent::RequestCommitted(commit("one"))],
                Vec::new(),
                at(1),
            )
            .await
            .expect("the write commits through the rows log");
            assert_eq!(held(&seam, &["one"]), [true], "the State holds the write");
            let after: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM event_log WHERE first_position IS NOT NULL",
            )
            .fetch_one(&counted)
            .await
            .unwrap();
            assert_eq!(after, before + 1, "one append, one batch");
            seam.append_event_batch(
                &sql_pool,
                vec![LedgerEvent::RequestCommitted(commit("two"))],
                at(2),
            )
            .await
            .expect("the transaction path stages at the head the submit moved");
            assert_eq!(held(&seam, &["one", "two"]), [true, true]);
        })
        .await;
    drop(writer);
    server.stop().await;
}

/// **A head the teaching family moved is read up to over the real writer, and the write
/// commits after it.** The teaching ledger appends through the same log: the seam's first
/// append meets a conflict, reads the batch, and seals its own at the new head.
#[tokio::test]
async fn a_head_the_teaching_family_moved_is_read_up_to_and_the_write_commits() {
    let scratch = Scratch::new("ledger-seam-submit-teaching");
    let mut server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    let writer = Writer::default();
    let sql_pool = sql::Pool::from(pool.clone());
    let job_writer = writer.clone();
    writer
        .run(async move {
            let seam = Seam::open(&job_writer, &sql_pool).await.unwrap();
            let log = WriterLog::over(
                job_writer.clone(),
                sql_pool.clone(),
                job_writer.shared_log(&sql_pool),
            );
            let head = log
                .head()
                .expect("the log holds a head after the seam opened");
            let teaching = SealedBatch::seal(
                BatchId("teaching:one".into()),
                head,
                at(0),
                1,
                vec![crate::teaching_log::codec::encode(
                    &TeachingEvent::Cleared {
                        run: TeachingRun("marge".into()),
                    },
                )],
            )
            .unwrap();
            log.append(head, &teaching)
                .await
                .expect("the teaching family appends through the log");
            seam.submit(
                vec![LedgerEvent::RequestCommitted(commit("one"))],
                Vec::new(),
                at(1),
            )
            .await
            .expect("the write reads up to the moved head and commits");
            assert_eq!(held(&seam, &["one"]), [true]);
            // The batches after the head the teaching batch was appended at.
            let batches = seam.store.read_from(head, 10).await.unwrap();
            let ids: Vec<&str> = batches
                .iter()
                .map(|batch| batch.header().batch_id.0.as_str())
                .collect();
            assert_eq!(ids.len(), 2, "the teaching batch and the write: {ids:?}");
            assert_eq!(ids[0], "teaching:one", "{ids:?}");
            assert!(ids[1].starts_with("ledger:"), "{ids:?}");
        })
        .await;
    drop(writer);
    server.stop().await;
}

/// **A submitted commit whose answer is lost leaves the seam behind, and the next write
/// settles it.** The store commits the batch and the answer never reaches the caller: the
/// write is told it does not know, the State does not hold it, and the next write reads the
/// tail first, so the lost one and the next are both held, in order.
#[tokio::test]
async fn a_submitted_commit_whose_answer_is_lost_is_settled_by_the_next_write() {
    let scratch = Scratch::new("ledger-seam-submit-lost");
    let mut server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    let (port, dropped, proxy) =
        crate::dolt_log::tests::lost_commit_reply_proxy(pool.connect_options().get_port()).await;
    let source =
        MySqlPoolOptions::new().connect_lazy_with((*pool.connect_options()).clone().port(port));
    let writer = Writer::default();
    let sql_pool = sql::Pool::from(source);
    let job_writer = writer.clone();
    writer
        .run(async move {
            let seam = Seam::open(&job_writer, &sql_pool).await.unwrap();
            let lost = seam
                .submit(
                    vec![LedgerEvent::RequestCommitted(commit("one"))],
                    Vec::new(),
                    at(1),
                )
                .await;
            assert!(
                matches!(lost, Err(LedgerError::Indeterminate)),
                "the caller is not told the commit landed: {lost:?}"
            );
            assert!(
                !seam.behind(),
                "the seam recovered the lost acknowledgement before it answered"
            );
            assert_eq!(
                held(&seam, &["one"]),
                [true],
                "the State holds the write the log took, read again in the same job"
            );
            seam.submit(
                vec![LedgerEvent::RequestCommitted(commit("two"))],
                Vec::new(),
                at(2),
            )
            .await
            .expect("the next write settles from the log and commits behind the first");
            assert!(!seam.behind());
            assert_eq!(held(&seam, &["one", "two"]), [true, true]);
        })
        .await;
    tokio::time::timeout(std::time::Duration::from_secs(5), dropped.notified())
        .await
        .unwrap();
    drop(writer);
    proxy.abort();
    server.stop().await;
}

/// **`set_prose` through `Writes` over the production seam**, on a real store with no
/// `Memory` behind the handle. The page commits as one append of the rows' own log, in
/// the job of the writer, and the State the fold reads serves it.
#[tokio::test]
async fn set_prose_through_the_writes_handle_commits_through_the_rows_log() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;
    use jojobot_domain::memory::{EntityId, NewEntity};

    let scratch = Scratch::new("writes-port-set-prose");
    let mut server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    let store = crate::testing::TestStore::open(&pool).await;
    let homer = EntityId("person:homer".into());
    let writer = store.folded.writer();
    let adding = Writes::over_log(writer.family_port(), Clock::Real).serialised_by(writer.serial());
    adding
        .add_entity(NewEntity::new(homer.clone(), "Homer", "fixture"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let seam = writer.seam().expect("the ledgers are open");
    let writes = Writes::over_log(Arc::new(crate::ledger_seam::SeamPort(seam)), Clock::Real);

    let stored = {
        let (writes, homer) = (writes.clone(), homer.clone());
        writer
            .run(async move { writes.set_prose(&homer, "Homer keeps bees.", None).await })
            .await
            .expect("the page commits")
    };

    assert_eq!(stored, "Homer keeps bees.");
    assert!(
        store
            .reads
            .has_prose(&homer)
            .await
            .expect("the State reads"),
        "the page the write committed is the one the State serves"
    );
    server.stop().await;
}
