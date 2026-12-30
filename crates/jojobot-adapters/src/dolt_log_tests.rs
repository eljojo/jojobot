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
use tokio::sync::Notify;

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

/// **A proxy that says nothing**: it takes every statement and passes none on that holds the words
/// of `hushes`, while it has some. Returns the port of the proxy.
pub(crate) async fn quiet_proxy(
    upstream: u16,
    hushes: Arc<std::sync::Mutex<Option<&'static str>>>,
) -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let hushes = hushes.clone();
            tokio::spawn(async move {
                let upstream = TcpStream::connect(("127.0.0.1", upstream)).await?;
                let (mut from_client, mut to_client) = client.into_split();
                let (mut from_server, mut to_server) = upstream.into_split();
                let requests = async {
                    loop {
                        let bytes = packet(&mut from_client).await?;
                        let words = *hushes.lock().unwrap();
                        let text = String::from_utf8_lossy(&bytes);
                        if !words.is_some_and(|words| text.contains(words)) {
                            to_server.write_all(&bytes).await?;
                        }
                    }
                };
                let replies = tokio::io::copy(&mut from_server, &mut to_client);
                tokio::select! { ended = requests => ended, ended = replies => ended.map(|_| ()) }
            });
        }
    });
    port
}

/// **An append does not wait without end for a store that says nothing.** One that is quiet before
/// the statement is sent, from the start or once it gave the lock, took nothing, and the write is
/// refused. One that is quiet after it is asked again on another connection, as when the answer was
/// lost. The next append lands.
#[tokio::test]
async fn an_append_to_a_store_that_says_nothing_ends() {
    let (_scratch, mut server, pool, log) = fixture().await;
    drop(log);
    let hushes = Arc::new(std::sync::Mutex::new(None));
    let options = pool.connect_options();
    let port = quiet_proxy(options.get_port(), hushes.clone()).await;
    let quieted = MySqlPool::connect_lazy_with((*options).clone().port(port));
    let log = DoltLog::open(quieted).await.expect("the log opens");
    let (one, two) = (batch("one", 0, &[b"a"]), batch("two", 1, &[b"b"]));
    appended(&log, Position(0), &one).await;

    let ends = Duration::from_secs(20);
    for words in ["", "MAX(last_position)"] {
        *hushes.lock().unwrap() = Some(words);
        let refused = tokio::time::timeout(ends, log.append(Position(1), &two)).await;
        assert_eq!(refused, Ok(Err(LogError::Store(NO_ANSWER.into()))));
    }

    *hushes.lock().unwrap() = Some("hush");
    let hushed = batch("hushed", 1, &[b"hush"]);
    let lost = tokio::time::timeout(ends, log.append(Position(1), &hushed)).await;
    assert_eq!(lost, Ok(Ok(Append::DefinitelyNotCommitted)));

    appended(&log, Position(1), &two).await;
    assert_eq!(log.read_from(Position(0), 10).await.unwrap(), [one, two]);
    server.stop().await;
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

/// **A store whose log was put back to an earlier end refuses the start**, and the snapshot of
/// the longer log stays in the store.
#[tokio::test]
async fn a_store_with_a_shortened_log_refuses_the_start_and_keeps_its_snapshot() {
    a_shortened_log_refuses(None).await;
}

/// **A snapshot row that cannot be decoded still says how far its log went**, so a shortened log
/// refuses the start and does not replace it.
#[tokio::test]
async fn a_shortened_log_keeps_a_snapshot_whose_row_does_not_decode() {
    a_shortened_log_refuses(Some("UPDATE log_snapshot SET created_at = 'yesterday'")).await;
}

/// A log of two batches under a snapshot of both, put back to one batch and damaged by `damage`.
async fn a_shortened_log_refuses(damage: Option<&'static str>) {
    let (_scratch, mut server, pool, log) = fixture().await;
    for head in [0, 1] {
        let lesson = jojobot_domain::log::projection::Member::Teaching(
            jojobot_domain::teaching::events::TeachingEvent::Recorded {
                run: jojobot_domain::log::RunId("homer".into()),
                domain: format!("claims-{head}"),
                taught_at: jiff::Timestamp::UNIX_EPOCH,
            },
        );
        let next = batch(
            &format!("lesson-{head}"),
            head,
            &[&crate::codec::encode(&lesson)],
        );
        appended(&log, Position(head), &next).await;
    }
    crate::log_snapshot::take_snapshot(&log, jiff::Timestamp::UNIX_EPOCH)
        .await
        .unwrap();
    let held = log.load_snapshot().await.unwrap();
    drop(log);
    sqlx::query("DELETE FROM event_log WHERE last_position = 2 AND first_position IS NOT NULL")
        .execute(&pool)
        .await
        .unwrap();
    if let Some(damage) = damage {
        sqlx::query(damage).execute(&pool).await.unwrap();
    }

    let started = crate::writer::Writer::over(&pool).await;
    let Err(LogError::Store(why)) = started else {
        panic!("a shortened log started");
    };
    assert!(
        why.contains("position 1") && why.contains("position 2") && why.contains("restore"),
        "{why}"
    );
    let kept: (i64, String) =
        sqlx::query_as("SELECT CAST(covered_position AS SIGNED), created_at FROM log_snapshot")
            .fetch_one(&pool)
            .await
            .unwrap();
    let held = held.expect("a snapshot was taken");
    let stamp = damage.map_or(held.created_at.to_string(), |_| "yesterday".to_string());
    assert_eq!(kept, (2, stamp));
    server.stop().await;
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

/// **Appends made at once land whole, and each one once.** A task that loses the race for the
/// head asks again at the new head.
#[tokio::test]
async fn appends_made_at_once_land_whole_and_in_one_row_each() {
    let (_scratch, mut server, _pool, log) = fixture().await;
    let log = Arc::new(log);
    let mut tasks = tokio::task::JoinSet::new();
    for n in 0..12 {
        let log = log.clone();
        tasks.spawn(async move {
            let id = format!("alpha-{n}");
            loop {
                let held = log.read_from(Position(0), 100).await.unwrap();
                let head = held.last().map_or(0, |b| b.range().last.0);
                let sent = batch(&id, head, &[id.as_bytes(), b"beta"]);
                match log.append(Position(head), &sent).await {
                    Ok(Append::Committed(_)) => return sent,
                    Err(LogError::Conflict) => {}
                    other => panic!("unexpected {other:?}"),
                }
            }
        });
    }
    let mut sent = Vec::new();
    while let Some(done) = tasks.join_next().await {
        sent.push(done.unwrap());
    }
    let read = log.read_from(Position(0), 100).await.unwrap();
    assert_eq!(read.len(), sent.len());
    let mut next = 1;
    for stored in &read {
        assert_eq!(stored.range().first.0, next, "positions are contiguous");
        assert!(sent.contains(stored), "a batch reads back whole");
        next = stored.range().last.0 + 1;
    }
    server.stop().await;
}

/// **The database of `pool` behind a door that closes the next connection** once `closing` is
/// set, and only that one.
async fn closing_one(pool: &MySqlPool, closing: &Arc<AtomicBool>) -> MySqlPool {
    let options = pool.connect_options();
    let upstream = options.get_port();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let closing = closing.clone();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            if closing.swap(false, Ordering::SeqCst) {
                continue;
            }
            tokio::spawn(async move {
                let mut onward = TcpStream::connect(("127.0.0.1", upstream)).await?;
                tokio::io::copy_bidirectional(&mut client, &mut onward).await
            });
        }
    });
    MySqlPool::connect_lazy_with((*options).clone().port(port))
}

/// **An append whose answer was lost is asked for again when the asking fails too.** The
/// database ran the append, and the first connection that asks is closed.
#[tokio::test]
async fn an_append_whose_first_question_fails_is_asked_again() {
    let (_scratch, mut server, pool, log) = fixture().await;
    drop(log);
    let armed = Arc::new(AtomicBool::new(false));
    let closing = Arc::new(AtomicBool::new(false));
    let lossy = losing(&pool, &armed, true).await;
    let log = DoltLog::open(closing_one(&lossy, &closing).await)
        .await
        .expect("the log opens");
    let (one, two) = (batch("one", 0, &[b"a"]), batch("two", 1, &[b"b"]));
    appended(&log, Position(0), &one).await;
    armed.store(true, Ordering::SeqCst);
    closing.store(true, Ordering::SeqCst);
    appended(&log, Position(1), &two).await;
    assert!(!armed.load(Ordering::SeqCst), "the answer was lost");
    assert!(!closing.load(Ordering::SeqCst), "a question was closed");
    assert_eq!(log.read_from(Position(0), 10).await.unwrap(), [one, two]);
    server.stop().await;
}

/// **A statement that the store refuses is a store error**, for a read and for an append, never
/// an unknown outcome. The next append after it lands. The table is moved away, so the store
/// answers each statement with its own error.
#[tokio::test]
async fn a_statement_that_the_store_refuses_is_a_store_error_and_the_next_one_lands() {
    let (_scratch, mut server, pool, log) = fixture().await;
    let (one, two) = (batch("one", 0, &[b"a"]), batch("two", 1, &[b"b"]));
    appended(&log, Position(0), &one).await;
    sqlx::query("RENAME TABLE event_log TO event_log_away")
        .execute(&pool)
        .await
        .unwrap();
    let validity = log.validity().await.err();
    let read = log.read_from(Position(0), 10).await.err();
    let write = log.append(Position(1), &two).await;
    sqlx::query("RENAME TABLE event_log_away TO event_log")
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(validity, Some(LogError::Store(_))), "{validity:?}");
    assert!(matches!(read, Some(LogError::Store(_))), "{read:?}");
    assert!(matches!(write, Err(LogError::Store(_))), "{write:?}");
    appended(&log, Position(1), &two).await;
    // A new pool reads: a connection that had a statement refused reads the store as it was then.
    drop(log);
    let fresh = MySqlPool::connect_lazy_with((*pool.connect_options()).clone());
    let log = DoltLog::open(fresh).await.expect("the lock is free");
    assert_eq!(log.read_from(Position(0), 10).await.unwrap(), [one, two]);
    server.stop().await;
}

/// **A proxy that keeps the first append after `armed` is set away from the database**, loses
/// the caller's connection, and keeps the database's one open. The database gets the append when
/// `release` is told, and the connection ends then.
async fn holding_back(
    pool: &MySqlPool,
    armed: &Arc<AtomicBool>,
    release: &Arc<Notify>,
) -> MySqlPool {
    let options = pool.connect_options();
    let upstream = options.get_port();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (armed, release) = (armed.clone(), release.clone());
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let (armed, release) = (armed.clone(), release.clone());
            tokio::spawn(async move {
                let upstream = TcpStream::connect(("127.0.0.1", upstream)).await?;
                let (mut from_client, mut to_client) = client.into_split();
                let (mut from_server, mut to_server) = upstream.into_split();
                let preparing = AtomicBool::new(false);
                let append = AtomicU32::new(u32::MAX);
                let number = |bytes: &[u8]| u32::from_le_bytes(bytes[5..9].try_into().unwrap());
                let held = {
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
                                return Ok::<_, std::io::Error>(bytes);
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
                            to_client.write_all(&bytes).await?;
                        }
                        #[allow(unreachable_code)]
                        Ok::<Vec<u8>, std::io::Error>(Vec::new())
                    };
                    tokio::select! {
                        held = requests => held?,
                        ended = replies => ended?,
                    }
                };
                drop((from_client, to_client));
                release.notified().await;
                to_server.write_all(&held).await?;
                packet(&mut from_server).await?;
                Ok::<_, std::io::Error>(())
            });
        }
    });
    MySqlPool::connect_lazy_with((*options).clone().port(port))
}

/// **An append that the database may still run is never answered as absent.** The caller's
/// connection is lost while the database has not run the append, and its own connection still
/// holds the lock. The log waits for that connection to end. When the database then runs the
/// append, the answer is committed. When it does not end in time, the answer is that nobody
/// knows.
#[tokio::test]
async fn an_append_the_database_may_still_run_is_never_answered_as_absent() {
    for ends in [true, false] {
        let (_scratch, mut server, pool, log) = fixture().await;
        drop(log);
        let armed = Arc::new(AtomicBool::new(false));
        let release = Arc::new(Notify::new());
        let log = DoltLog::open(holding_back(&pool, &armed, &release).await).await;
        let log = Arc::new(log.expect("the log opens"));
        let (one, two) = (batch("one", 0, &[b"a"]), batch("two", 1, &[b"b"]));
        appended(&log, Position(0), &one).await;
        armed.store(true, Ordering::SeqCst);
        let asking = tokio::spawn({
            let (log, two) = (log.clone(), two.clone());
            async move { log.append(Position(1), &two).await }
        });
        if ends {
            tokio::time::sleep(Duration::from_secs(2)).await;
            assert!(!asking.is_finished(), "answered while the append could run");
            release.notify_one();
            let answer = asking.await.unwrap();
            assert_eq!(answer, Ok(Append::Committed(two.range())));
        } else {
            assert_eq!(asking.await.unwrap(), Ok(Append::Indeterminate));
            release.notify_one();
        }
        assert!(!armed.load(Ordering::SeqCst), "the append was held back");
        // The next append takes the lock again and lands behind both.
        tokio::time::timeout(Duration::from_secs(30), async {
            while log.read_from(Position(0), 10).await.unwrap().len() < 2 {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("the database ran the held append");
        appended(&log, Position(2), &batch("three", 2, &[b"c"])).await;
        server.stop().await;
    }
}

/// **A read of the log whose connection does not come in time waits again**, so one slow answer
/// does not end a start.
#[tokio::test]
async fn a_read_whose_connection_is_slow_once_is_asked_again() {
    let (_scratch, mut server, pool, log) = fixture().await;
    let one = batch("one", 0, &[b"a"]);
    appended(&log, Position(0), &one).await;
    let options = pool.connect_options();
    let upstream = options.get_port();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let connections = Arc::new(AtomicU32::new(0));
    let counted = connections.clone();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            let first = counted.fetch_add(1, Ordering::SeqCst) == 0;
            tokio::spawn(async move {
                if first {
                    tokio::time::sleep(ANSWERS_WITHIN + Duration::from_secs(2)).await;
                }
                let mut onward = TcpStream::connect(("127.0.0.1", upstream)).await?;
                tokio::io::copy_bidirectional(&mut client, &mut onward).await
            });
        }
    });
    let slow = DoltLog {
        pool: MySqlPool::connect_lazy_with((*options).clone().port(port)),
        appends: Mutex::new(None),
    };
    assert_eq!(slow.read_from(Position(0), 10).await.unwrap(), [one]);
    assert!(
        connections.load(Ordering::SeqCst) > 1,
        "the read did not ask again"
    );
    server.stop().await;
}

/// **A snapshot that is being stored holds back no append.** Its statement is held at the
/// database's door, so its transaction is open while the append lands.
#[tokio::test]
async fn an_append_lands_while_a_snapshot_is_being_stored() {
    let (_scratch, mut server, pool, log) = fixture().await;
    drop(log);
    let held = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let gated = gating(&pool, "REPLACE INTO log_snapshot", &held, &release).await;
    let log = Arc::new(DoltLog::open(gated).await.expect("the log opens"));
    let (one, two) = (batch("one", 0, &[b"a"]), batch("two", 1, &[b"b"]));
    appended(&log, Position(0), &one).await;
    let snapshot = snapshot_for(
        1,
        &log.validity().await.unwrap(),
        one.range().last,
        one.header().checksum,
    );
    let storing = tokio::spawn({
        let (log, snapshot) = (log.clone(), snapshot.clone());
        async move { log.store_snapshot(&snapshot).await }
    });
    tokio::time::timeout(Duration::from_secs(10), held.notified())
        .await
        .expect("the snapshot reached the database");
    let landed = tokio::time::timeout(Duration::from_secs(10), log.append(Position(1), &two)).await;
    release.notify_one();
    assert_eq!(
        landed.expect("the append waited for the snapshot"),
        Ok(Append::Committed(two.range()))
    );
    storing.await.unwrap().unwrap();
    assert_eq!(log.load_snapshot().await.unwrap(), Some(snapshot));
    server.stop().await;
}

/// **A proxy that holds the first statement holding `words`** until `release` is told, and says
/// when it holds it.
async fn gating(
    pool: &MySqlPool,
    words: &'static str,
    held: &Arc<Notify>,
    release: &Arc<Notify>,
) -> MySqlPool {
    let release = release.clone();
    let held = held.clone();
    let once = Arc::new(AtomicBool::new(true));
    rewriting(pool, move |bytes| {
        let (held, release, once) = (held.clone(), release.clone(), once.clone());
        async move {
            if String::from_utf8_lossy(&bytes[5..]).contains(words)
                && once.swap(false, Ordering::SeqCst)
            {
                held.notify_one();
                release.notified().await;
            }
            bytes
        }
    })
    .await
}

/// **The database of `pool` behind a proxy that passes each packet of a caller through
/// `change`.**
async fn rewriting<F, Fut>(pool: &MySqlPool, change: F) -> MySqlPool
where
    F: Fn(Vec<u8>) -> Fut + Clone + Send + Sync + 'static,
    Fut: std::future::Future<Output = Vec<u8>> + Send,
{
    let options = pool.connect_options();
    let upstream = options.get_port();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let change = change.clone();
            tokio::spawn(async move {
                let upstream = TcpStream::connect(("127.0.0.1", upstream)).await?;
                let (mut from_client, mut to_client) = client.into_split();
                let (mut from_server, mut to_server) = upstream.into_split();
                let requests = async {
                    loop {
                        let bytes = packet(&mut from_client).await?;
                        let bytes = change(bytes).await;
                        to_server.write_all(&bytes).await?;
                    }
                    #[allow(unreachable_code)]
                    Ok::<_, std::io::Error>(())
                };
                // A database that closes the connection closes it for the caller too.
                let replies = async {
                    tokio::io::copy(&mut from_server, &mut to_client).await?;
                    to_client.shutdown().await
                };
                tokio::try_join!(requests, replies).map(|_| ())
            });
        }
    });
    MySqlPool::connect_lazy_with((*options).clone().port(port))
}

/// **A lock that the store cannot give is not another writer.** The database answers NULL for a
/// call that failed, and the opener is refused without the words for a lock that is held.
#[tokio::test]
async fn a_lock_that_answers_null_is_refused_and_names_no_other_writer() {
    let (_scratch, mut server, pool, log) = fixture().await;
    drop(log);
    let asked = Arc::new(AtomicBool::new(false));
    let seen = asked.clone();
    let null = rewriting(&pool, move |bytes| {
        let seen = seen.clone();
        async move {
            let text = String::from_utf8_lossy(&bytes[5..]);
            if bytes[4] != 0x16 || !text.contains("GET_LOCK") {
                return bytes;
            }
            seen.store(true, Ordering::SeqCst);
            let mut payload = vec![0x16];
            payload.extend(b"SELECT IF(LENGTH(?) > ?, NULL, NULL)");
            let mut changed = (payload.len() as u32).to_le_bytes()[..3].to_vec();
            changed.push(bytes[3]);
            changed.extend(payload);
            changed
        }
    })
    .await;
    let refused = DoltLog::open(null).await.err();
    assert!(asked.load(Ordering::SeqCst), "no lock was asked for");
    assert!(matches!(refused, Some(LogError::Store(_))), "{refused:?}");
    assert_ne!(refused, Some(LogError::Store(LOCK_HELD.into())));
    server.stop().await;
}

/// **The name of the lock is short whatever the database is called**, because the server refuses
/// a longer one. Two builds that serve one database have to ask for the same name, so the
/// spelling is held here.
#[test]
fn the_name_of_the_lock_is_short_and_is_one_for_each_database() {
    let of = |database: &str| lock_name(&MySqlConnectOptions::new().database(database));
    let long = "alpha".repeat(40);
    assert!(of(&long).len() <= 64, "{}", of(&long));
    assert_ne!(of(&long), of("alpha"));
    assert_eq!(
        lock_name(&MySqlConnectOptions::new()),
        jojobot_domain::request::digest_of("jojobot-owned-writer:")
    );
}

/// **The end of the log is read once, when the log opens**, and not before each append.
#[tokio::test]
async fn the_end_of_the_log_is_read_at_open_and_not_before_an_append() {
    use tracing::instrument::WithSubscriber;
    let (_scratch, mut server, pool, first) = fixture().await;
    drop(first);
    let captured = crate::log_capture::Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(captured.clone())
        .with_max_level(tracing::Level::DEBUG)
        .finish();
    let count = |needle: &str| {
        let said = captured.text();
        said.lines().filter(|line| line.contains(needle)).count()
    };
    async {
        let log = DoltLog::open(pool.clone()).await.expect("the log opens");
        assert_eq!(count("summary=\"SELECT MAX(last_position)"), 1, "the open");
        for (id, head) in [("one", 0), ("two", 1), ("three", 2)] {
            appended(&log, Position(head), &batch(id, head, &[b"a"])).await;
        }
        assert_eq!(
            count("summary=\"INSERT INTO event_log"),
            3,
            "the appends are seen"
        );
        assert_eq!(
            count("summary=\"SELECT MAX(last_position)"),
            1,
            "no more reads"
        );
    }
    .with_subscriber(subscriber)
    .await;
    server.stop().await;
}

/// **A page of the log that the store does not answer is asked again**, so one slow page does not
/// end a start. The first statement that reads a page is held and never passed on.
#[tokio::test]
async fn a_page_that_is_slow_once_is_read_again() {
    let (_scratch, mut server, pool, log) = fixture().await;
    let one = batch("one", 0, &[b"a"]);
    appended(&log, Position(0), &one).await;
    let held = Arc::new(Notify::new());
    let never = Arc::new(Notify::new());
    let slow = DoltLog {
        pool: gating(&pool, "last_position > ", &held, &never).await,
        appends: Mutex::new(None),
    };
    let read = tokio::time::timeout(ANSWERS_WITHIN * 4, slow.read_from(Position(0), 10)).await;
    assert_eq!(read, Ok(Ok(vec![one])));
    server.stop().await;
}

/// **A page that no try reads ends the read and names the page.** Each statement that reads a page
/// is replaced by a quit, so the store closes the connection.
#[tokio::test]
async fn a_page_that_is_never_read_ends_the_read_and_names_it() {
    let (_scratch, mut server, pool, log) = fixture().await;
    appended(&log, Position(0), &batch("one", 0, &[b"a"])).await;
    let asked = Arc::new(AtomicU32::new(0));
    let counted = asked.clone();
    let closing = rewriting(&pool, move |bytes| {
        let counted = counted.clone();
        async move {
            if String::from_utf8_lossy(&bytes[5..]).contains("last_position > ") {
                counted.fetch_add(1, Ordering::SeqCst);
                return vec![1, 0, 0, 0, 1];
            }
            bytes
        }
    })
    .await;
    let lost = DoltLog {
        pool: closing,
        appends: Mutex::new(None),
    };
    let read = lost.read_from(Position(0), 10).await;
    let Err(LogError::Store(why)) = read else {
        panic!("the page was read: {read:?}");
    };
    assert!(why.contains("after position 0"), "{why}");
    assert_eq!(asked.load(Ordering::SeqCst), PAGE_TRIES);
    server.stop().await;
}

/// **A page that no connection is free to read ends the read and names the page.** The one
/// connection of the pool is held, so the wait for it runs out.
#[tokio::test]
async fn a_page_with_no_connection_ends_the_read_and_names_it() {
    let (_scratch, mut server, pool, _log) = fixture().await;
    let narrow = sqlx::mysql::MySqlPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_millis(50))
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let _held = narrow.acquire().await.unwrap();
    let waiting = DoltLog {
        pool: narrow.clone(),
        appends: Mutex::new(None),
    };
    let read = waiting.read_from(Position(0), 10).await;
    let Err(LogError::Store(why)) = read else {
        panic!("the page was read: {read:?}");
    };
    assert!(why.contains("after position 0"), "{why}");
    server.stop().await;
}
