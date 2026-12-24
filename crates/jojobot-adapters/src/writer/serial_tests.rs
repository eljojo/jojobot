//! The writer runs one job at a time, found without a race.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use tokio::sync::Notify;

use super::Writer;

/// **A second job does not start while the first holds the queue.** The first
/// job signals that it is inside and waits to be released; the second is
/// submitted behind it and must not have started after the runtime has been given
/// many turns to start it. Once the first is released the second runs, so the
/// wait was the queue's and not a job that never ran. Two jobs inside the queue
/// at once are counted, whatever the order they finish in.
#[tokio::test]
async fn a_second_job_waits_while_the_first_holds_the_queue() {
    let writer = Writer::default();
    let inside = Arc::new(AtomicUsize::new(0));
    let most_inside = Arc::new(AtomicUsize::new(0));
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let second_started = Arc::new(AtomicBool::new(false));

    let first = tokio::spawn({
        let (writer, inside, most_inside) = (writer.clone(), inside.clone(), most_inside.clone());
        let (entered, release) = (entered.clone(), release.clone());
        async move {
            writer
                .run(async move {
                    let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                    most_inside.fetch_max(now, Ordering::SeqCst);
                    entered.notify_one();
                    release.notified().await;
                    inside.fetch_sub(1, Ordering::SeqCst);
                })
                .await;
        }
    });
    entered.notified().await;

    let second = tokio::spawn({
        let (writer, inside, most_inside) = (writer.clone(), inside.clone(), most_inside.clone());
        let started = second_started.clone();
        async move {
            writer
                .run(async move {
                    started.store(true, Ordering::SeqCst);
                    let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                    most_inside.fetch_max(now, Ordering::SeqCst);
                    inside.fetch_sub(1, Ordering::SeqCst);
                })
                .await;
        }
    });
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
    assert!(
        !second_started.load(Ordering::SeqCst),
        "the second job started while the first held the queue"
    );

    release.notify_one();
    first.await.expect("the first job finished");
    second.await.expect("the second job finished");
    assert!(
        second_started.load(Ordering::SeqCst),
        "the second job runs once the first is released"
    );
    assert_eq!(
        most_inside.load(Ordering::SeqCst),
        1,
        "two jobs were inside the writer at once"
    );
}

/// Waiting ends when execution starts; nested work and execution add no queue samples.
#[tokio::test]
async fn latency_writer_queue_samples_admission_not_execution_or_nested_work() {
    use prometheus_client::metrics::histogram::Histogram;
    use std::time::Duration;
    fn samples(histogram: &Histogram) -> (u64, f64) {
        let mut registry = prometheus_client::registry::Registry::default();
        registry.register("wait", "", histogram.clone());
        let mut text = String::new();
        prometheus_client::encoding::text::encode(&mut text, &registry).unwrap();
        let value = |prefix: &str| {
            text.lines()
                .find_map(|line| line.strip_prefix(prefix))
                .unwrap()
        };
        (
            value("wait_count ").parse().unwrap(),
            value("wait_sum ").parse().unwrap(),
        )
    }
    let histogram = Histogram::new([0.001, 0.1]);
    let mut writer = Writer::default();
    Arc::get_mut(&mut writer.0).unwrap().queue_wait = histogram.clone();
    let first_in = Arc::new(Notify::new());
    let release_first = Arc::new(Notify::new());
    let first = tokio::spawn({
        let (writer, first_in, release_first) =
            (writer.clone(), first_in.clone(), release_first.clone());
        async move {
            writer
                .run(async move {
                    first_in.notify_one();
                    release_first.notified().await;
                })
                .await
        }
    });
    first_in.notified().await;
    assert_eq!(
        samples(&histogram).0,
        1,
        "the first admission is sampled at entry"
    );
    let second_in = Arc::new(Notify::new());
    let release_second = Arc::new(Notify::new());
    let second = tokio::spawn({
        let (writer, second_in, release_second) =
            (writer.clone(), second_in.clone(), release_second.clone());
        async move {
            let nested = writer.clone();
            writer
                .run(async move {
                    second_in.notify_one();
                    release_second.notified().await;
                    nested.run(async {}).await;
                })
                .await
        }
    });
    while writer.submitted_jobs() < 2 {
        tokio::task::yield_now().await;
    }
    tokio::time::sleep(Duration::from_millis(25)).await;
    assert_eq!(samples(&histogram).0, 1, "queued work has not started");
    release_first.notify_one();
    second_in.notified().await;
    assert_eq!(samples(&histogram).0, 2);
    let waiting = samples(&histogram).1;
    assert!(waiting >= 0.025, "the second job waited: {waiting}");
    tokio::time::sleep(Duration::from_millis(25)).await;
    assert_eq!(
        samples(&histogram).1,
        waiting,
        "executing work adds no wait time"
    );
    release_second.notify_one();
    first.await.unwrap();
    second.await.unwrap();
    assert_eq!(samples(&histogram).0, 2, "nested work was never queued");
}
