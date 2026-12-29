//! The log's table, its stored form, its lock and its appends, on a real store.
use super::*;
use crate::{
    dolt::Dolt,
    testing::{Scratch, free_port, migrated_database},
};
use jojobot_domain::log::projection::Keeper;
use jojobot_domain::log::testing::contract::batch;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn fixture() -> (Scratch, Dolt, MySqlPool, DoltLog) {
    let scratch = Scratch::new("log-fence");
    let server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    let log = DoltLog::open(pool.clone()).await.unwrap();
    (scratch, server, pool, log)
}

async fn appended(log: &DoltLog, head: Position, batch: &SealedBatch) {
    let landed = log.append(head, batch).await;
    assert_eq!(landed, Ok(Append::Committed(batch.range())));
}

/// A reopen preserves the log's identity; another store starts a different log.
/// Metadata is not a batch and cannot appear in its tail.
#[tokio::test]
async fn log_validity_survives_a_reopen_and_belongs_to_one_store() {
    let (_scratch, mut server, pool, log) = fixture().await;
    let before = log.validity().await.unwrap();
    drop(log);
    let reopened = DoltLog::open(pool).await.unwrap();
    assert_eq!(reopened.validity().await.unwrap(), before);
    let tail = reopened.read_from(Position(0), 10).await.unwrap();
    assert!(tail.is_empty());
    let other = migrated_database(&server, "beta").await.unwrap();
    let other = DoltLog::open(other).await.unwrap();
    assert_ne!(
        other.validity().await.unwrap().log_identity,
        before.log_identity
    );
    server.stop().await;
}

/// **One process writes the log.** A second opener is refused while the first is open, whatever
/// it wants to do, and opens once the first is gone.
#[tokio::test]
async fn a_second_opener_is_refused_until_the_first_is_gone() {
    let (_scratch, mut server, pool, log) = fixture().await;
    let refused = DoltLog::open(pool.clone()).await.err();
    assert_eq!(refused, Some(LogError::Store(LOCK_HELD.into())));
    drop(log);
    let log = DoltLog::open(pool).await.expect("the lock is free");
    appended(&log, Position(0), &batch("one", 0, &[b"a"])).await;
    server.stop().await;
}

/// **A batch at a position that is taken is a conflict**, and the log keeps what it held.
#[tokio::test]
async fn a_batch_at_a_position_that_is_taken_is_a_conflict() {
    let (_scratch, mut server, pool, log) = fixture().await;
    let theirs = batch("theirs", 0, &[b"theirs"]);
    let payload = StoredBatch::encode(&theirs).unwrap();
    let mut other = pool.acquire().await.unwrap();
    DoltLog::insert(&mut other, &theirs, &payload)
        .await
        .unwrap();
    let ours = batch("ours", 0, &[b"ours"]);
    assert_eq!(
        log.append(Position(0), &ours).await,
        Err(LogError::Conflict)
    );
    assert_eq!(log.read_from(Position(0), 10).await.unwrap(), [theirs]);
    server.stop().await;
}

/// **A connection that the database closed is opened again**, with the lock.
#[tokio::test]
async fn an_append_after_the_database_closed_the_connection_lands() {
    let (_scratch, mut server, pool, log) = fixture().await;
    appended(&log, Position(0), &batch("one", 0, &[b"a"])).await;
    let (mut open, end) = log.appends.lock().await.take().expect("a connection");
    let id: u64 = sqlx::query_scalar("SELECT CAST(CONNECTION_ID() AS UNSIGNED)")
        .fetch_one(&mut open)
        .await
        .unwrap();
    *log.appends.lock().await = Some((open, end));
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("KILL {id}")))
        .execute(&pool)
        .await
        .unwrap();
    appended(&log, Position(1), &batch("two", 1, &[b"b"])).await;
    let refused = DoltLog::open(pool).await.err();
    assert_eq!(refused, Some(LogError::Store(LOCK_HELD.into())));
    server.stop().await;
}

async fn packet(reader: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Vec<u8>> {
    let mut header = [0; 4];
    reader.read_exact(&mut header).await?;
    let length = u32::from_le_bytes([header[0], header[1], header[2], 0]) as usize;
    let mut bytes = vec![0; 4 + length];
    bytes[..4].copy_from_slice(&header);
    reader.read_exact(&mut bytes[4..]).await?;
    Ok(bytes)
}

/// **A proxy that loses the connection at the first append after `armed` is set.** The database
/// runs that append when `lands`, and never sees it otherwise; the caller learns neither. Returns
/// the port of the proxy.
async fn losing_proxy(upstream: u16, armed: Arc<AtomicBool>, lands: bool) -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let armed = armed.clone();
            tokio::spawn(async move {
                let upstream = TcpStream::connect(("127.0.0.1", upstream)).await?;
                let (mut from_client, mut to_client) = client.into_split();
                let (mut from_server, mut to_server) = upstream.into_split();
                // The statement of an append is prepared once, and run by the number it got.
                let (preparing, losing) = (AtomicBool::new(false), AtomicBool::new(false));
                let append = AtomicU32::new(u32::MAX);
                let number = |bytes: &[u8]| u32::from_le_bytes(bytes[5..9].try_into().unwrap());
                let requests = async {
                    loop {
                        let bytes = packet(&mut from_client).await?;
                        let text = String::from_utf8_lossy(&bytes[5..]);
                        if bytes[4] == 0x16 && text.contains("INSERT INTO event_log") {
                            preparing.store(true, Ordering::SeqCst);
                        }
                        if bytes[4] == 0x17
                            && number(&bytes) == append.load(Ordering::SeqCst)
                            && armed.swap(false, Ordering::SeqCst)
                        {
                            losing.store(true, Ordering::SeqCst);
                            if !lands {
                                return Err::<(), _>(std::io::Error::other("lose the append"));
                            }
                        }
                        to_server.write_all(&bytes).await?;
                    }
                };
                let replies = async {
                    loop {
                        let bytes = packet(&mut from_server).await?;
                        if preparing.swap(false, Ordering::SeqCst) {
                            append.store(number(&bytes), Ordering::SeqCst);
                        }
                        if losing.load(Ordering::SeqCst) {
                            assert_eq!(bytes[4], 0, "the database ran the append");
                            return Err::<(), _>(std::io::Error::other("lose the answer"));
                        }
                        to_client.write_all(&bytes).await?;
                    }
                };
                tokio::try_join!(requests, replies).map(|_| ())
            });
        }
    });
    port
}

/// The database of `pool`, whose first append after `armed` is set loses its connection.
pub(crate) async fn losing(pool: &MySqlPool, armed: &Arc<AtomicBool>, lands: bool) -> MySqlPool {
    let options = pool.connect_options();
    let port = losing_proxy(options.get_port(), armed.clone(), lands).await;
    MySqlPool::connect_lazy_with((*options).clone().port(port))
}

/// **An append whose answer was lost is asked for, and answers what the log holds**: committed
/// when the database ran it, and not committed when the database never saw it. Either way the next
/// append lands behind it, once.
#[tokio::test]
async fn an_append_whose_answer_was_lost_answers_what_the_log_holds() {
    for lands in [true, false] {
        let (_scratch, mut server, pool, log) = fixture().await;
        drop(log);
        let armed = Arc::new(AtomicBool::new(false));
        let log = DoltLog::open(losing(&pool, &armed, lands).await);
        let log = log.await.expect("the log opens");
        let (one, two) = (batch("one", 0, &[b"a"]), batch("two", 1, &[b"b"]));
        appended(&log, Position(0), &one).await;
        armed.store(true, Ordering::SeqCst);
        let answer = log.append(Position(1), &two).await;
        assert!(!armed.load(Ordering::SeqCst), "the connection was lost");
        match lands {
            true => assert_eq!(answer, Ok(Append::Committed(two.range()))),
            false => {
                assert_eq!(answer, Ok(Append::DefinitelyNotCommitted));
                appended(&log, Position(1), &two).await;
            }
        }
        let three = batch("three", 2, &[b"c"]);
        appended(&log, Position(2), &three).await;
        assert_eq!(
            log.read_from(Position(0), 10).await.unwrap(),
            [one, two, three]
        );
        server.stop().await;
    }
}

/// A snapshot stored for the shape `projection`, covering the one batch.
fn snapshot_for(
    projection: u32,
    validity: &Validity,
    covered: Position,
    checksum: [u8; 32],
) -> ValidatedSnapshot {
    use sha2::{Digest, Sha256};
    let blob = projection.to_le_bytes().to_vec();
    ValidatedSnapshot {
        snapshot_format_version: 1,
        projection_version: projection,
        log_identity: validity.log_identity.clone(),
        representation_epoch: validity.representation_epoch,
        erasure_epoch: validity.erasure_epoch,
        covered_position: covered,
        batch_checksum: checksum,
        created_at: jiff::Timestamp::UNIX_EPOCH,
        checksum: Sha256::digest(&blob).into(),
        serialized_length: blob.len() as u64,
        blob,
    }
}

/// **A snapshot is kept as bytes in a table of its own that no commit holds.** The blob is the
/// column's bytes, not a JSON array of numbers; the header is columns; no row of the event log
/// is a snapshot; the table is named in `dolt_ignore`; and after a mark that commits other rows
/// no commit of the store holds the table. A snapshot is derived from the log, which is its
/// history, so a copy of it in a commit would be a copy kept for nothing.
#[tokio::test]
async fn a_snapshot_is_kept_as_bytes_in_an_ignored_table_no_commit_holds() {
    let (_scratch, mut server, pool, log) = fixture().await;
    let own = crate::log_snapshot::PROJECTION_FINGERPRINT;
    let first = batch("alpha", 0, &[b"a"]);
    appended(&log, Position(0), &first).await;
    let validity = log.validity().await.unwrap();
    let mine = snapshot_for(own, &validity, first.range().last, first.header().checksum);
    put(&pool, &mine).await;

    let (body, identity, projection): (Vec<u8>, String, u32) = sqlx::query_as(
        "SELECT body, log_identity, projection_version FROM log_snapshot WHERE slot = ?",
    )
    .bind("snapshot")
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(body, mine.blob, "the blob is the column's bytes");
    assert_eq!((identity, projection), (mine.log_identity.clone(), own));
    let in_the_log: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM event_log WHERE slot LIKE 'snapshot:%'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(in_the_log, 0, "a snapshot is a row of the event log");
    let named: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM dolt_ignore WHERE pattern = 'log_snapshot'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(named, 1, "the table is not named in dolt_ignore");

    crate::dolt::snapshot(&pool, "snapshot-table-1f7b").await;
    let commits: Vec<String> = sqlx::query_scalar("SELECT commit_hash FROM dolt_log")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert!(commits.len() > 1, "the mark committed nothing");
    for commit in &commits {
        let read = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM log_snapshot AS OF '{commit}'"
        )))
        .fetch_one(&pool)
        .await;
        assert!(
            read.is_err(),
            "the commit {commit} holds the snapshot table"
        );
    }
    server.stop().await;
}

async fn put(pool: &MySqlPool, snapshot: &ValidatedSnapshot) {
    let mut tx = pool.begin().await.unwrap();
    DoltLog::put_snapshot(&mut tx, snapshot).await.unwrap();
    tx.commit().await.unwrap();
}

/// A store that accepts a connection and never answers it, so a connection
/// that is opened waits for the whole of its time.
async fn a_store_that_never_answers() -> (MySqlPool, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let holding = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((client, _)) = listener.accept().await {
            held.push(client);
        }
    });
    let pool = MySqlPool::connect_lazy_with(
        sqlx::mysql::MySqlConnectOptions::new()
            .host("127.0.0.1")
            .port(port),
    );
    (pool, holding)
}

/// **A connection that times out answers a store error, never the outcome of a write**: no
/// statement was sent, so nothing is unknown about what the caller wrote.
#[tokio::test(start_paused = true)]
async fn a_connection_that_times_out_answers_a_store_error() {
    let (pool, _holding) = a_store_that_never_answers().await;
    let opened = DoltLog::open(pool.clone()).await.err();
    assert!(matches!(opened, Some(LogError::Store(_))), "{opened:?}");
    let log = DoltLog {
        pool,
        appends: Mutex::new(None),
    };
    let read = log.read_from(Position(0), 10).await;
    assert!(matches!(read, Err(LogError::Store(_))), "{read:?}");
    let next = batch("one", 0, &[b"a"]);
    let write = log.append(Position(0), &next).await;
    assert!(matches!(write, Err(LogError::Store(_))), "{write:?}");
}

/// Old fingerprint slots are disposable. A publication leaves one row.
#[tokio::test]
async fn one_slot_publication_replaces_old_slots() {
    let (_scratch, mut server, pool, log) = fixture().await;
    let validity = log.validity().await.unwrap();
    put(&pool, &snapshot_for(0, &validity, Position(0), [0; 32])).await;
    for version in [1, 2, 3] {
        sqlx::query(
            "INSERT INTO log_snapshot SELECT ?, covered_position, snapshot_format_version, ?, \
             log_identity, representation_epoch, erasure_epoch, batch_checksum, created_at, \
             checksum, serialized_length, body FROM log_snapshot WHERE slot = 'snapshot'",
        )
        .bind(format!("snapshot:{version}"))
        .bind(version)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query("DELETE FROM log_snapshot WHERE slot = 'snapshot'")
        .execute(&pool)
        .await
        .unwrap();
    let legacy: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM log_snapshot")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(legacy, 3, "all legacy slots exist before publication");
    put(&pool, &snapshot_for(4, &validity, Position(0), [0; 32])).await;
    let slots: Vec<String> = sqlx::query_scalar("SELECT slot FROM log_snapshot")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(slots, ["snapshot"], "only the single snapshot slot remains");
    server.stop().await;
}

/// **A snapshot of another build is read past with one quiet line, and the start replaces it**, so
/// the start after that one replays nothing.
#[tokio::test]
async fn a_snapshot_of_another_build_is_read_past_quietly_and_replaced() {
    let _counting = crate::log_snapshot::FINGERPRINT_SKIPS.lock().await;
    let (_scratch, mut server, pool, log) = fixture().await;
    drop(log);
    let lesson = jojobot_domain::log::projection::Member::Teaching(
        jojobot_domain::teaching::events::TeachingEvent::Recorded {
            run: RunId("homer".into()),
            domain: "claims".into(),
            taught_at: jiff::Timestamp::UNIX_EPOCH,
        },
    );
    let opened = async || {
        use tracing::instrument::WithSubscriber;
        let captured = crate::log_capture::Captured::default();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(captured.clone())
            .with_max_level(tracing::Level::INFO)
            .finish();
        let writer = crate::writer::Writer::over(&pool).with_subscriber(subscriber);
        (writer.await.expect("the log opens"), captured.text())
    };
    let (writer, _) = opened().await;
    let teaching = writer.clone();
    let taught = async move {
        let taught = teaching.submit(vec![lesson], jiff::Timestamp::UNIX_EPOCH);
        taught.await.unwrap();
    };
    writer.queued(Box::pin(taught)).await;
    writer.drain().await; // the log takes a lesson after its job has answered
    writer.keep_snapshot(1, "").await;
    drop(writer);
    sqlx::query("UPDATE log_snapshot SET slot = 'snapshot:1', projection_version = 1")
        .execute(&pool)
        .await
        .unwrap();
    let (writer, said) = opened().await;
    let quiet = |line: &str| line.contains("INFO") && line.contains("fingerprint");
    assert!(said.lines().any(quiet), "{said}");
    assert!(!said.contains("WARN"), "{said}");
    drop(writer);
    let (writer, said) = opened().await;
    let now = writer.now();
    assert_eq!(now.position, Position(1));
    assert!(now.teaching.told(&RunId("homer".into()), "claims"));
    assert!(said.contains("from_snapshot=true"), "{said}");
    server.stop().await;
}

/// A page uses the tail index without sorting the remaining log.
#[tokio::test]
async fn replay_page_uses_the_tail_index_without_topn() {
    let (_scratch, mut server, pool, log) = fixture().await;
    let mut head = Position(0);
    let mut expected = Vec::new();
    for (id, size) in [("alpha", 1), ("beta", 4), ("gamma", 2)] {
        let batch = SealedBatch::seal(
            BatchId(id.into()),
            head,
            jiff::Timestamp::UNIX_EPOCH,
            1,
            vec![b"{}".to_vec(); size],
        )
        .unwrap();
        appended(&log, head, &batch).await;
        head = batch.range().last;
        expected.push(batch);
    }
    let mut cursor = Position(0);
    for batch in &expected {
        assert_eq!(
            log.read_from(cursor, 1).await.unwrap(),
            std::slice::from_ref(batch)
        );
        cursor = batch.range().last;
    }
    assert!(log.read_from(cursor, 1).await.unwrap().is_empty());
    // PAGE_READ is the fixed statement the adapter sends; it carries no input.
    let statement = PAGE_READ.replacen('?', "0", 1).replacen('?', "1", 1);
    let rows = sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "EXPLAIN FORMAT=TREE {statement}"
    )))
    .fetch_all(&pool)
    .await
    .unwrap();
    let plan = rows
        .iter()
        .map(|row| row.get::<String, _>(0))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!plan.contains("TopN") && !plan.contains("Sort"), "{plan}");
    server.stop().await;
}
