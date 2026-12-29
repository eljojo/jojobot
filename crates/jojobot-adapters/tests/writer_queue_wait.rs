mod writer_queue_wait {
    // The wait of a job in the writer's queue. The histogram is one for the process, so this
    // case has a binary of its own.
    use std::sync::Arc;
    use std::time::Duration;

    use jojobot_adapters::writer::{QUEUE_WAIT_SECONDS, Writer};
    use jojobot_domain::log::projection::Keeper;
    use jojobot_domain::log::testing::InMemoryLog;
    use prometheus_client::metrics::histogram::Histogram;
    use tokio::sync::Notify;

    /// How many waits were counted, and their sum.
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

    /// **A wait is counted once for each job, and ends when the job starts**: the time a job
    /// runs adds nothing.
    #[tokio::test]
    async fn the_queue_wait_is_counted_at_the_start_of_a_job_and_not_while_it_runs() {
        let writer = Writer::open(Arc::new(InMemoryLog::default()), None)
            .await
            .expect("an empty log opens");
        let job = |entered: &Arc<Notify>, release: &Arc<Notify>| {
            let (entered, release) = (entered.clone(), release.clone());
            writer.queued(Box::pin(async move {
                entered.notify_one();
                release.notified().await;
            }))
        };
        let (first_in, release_first) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let (second_in, release_second) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let first = job(&first_in, &release_first);
        first_in.notified().await;
        assert_eq!(samples(&QUEUE_WAIT_SECONDS).0, 1);

        let second = job(&second_in, &release_second);
        tokio::time::sleep(Duration::from_millis(25)).await;
        assert_eq!(samples(&QUEUE_WAIT_SECONDS).0, 1, "it has not started");
        release_first.notify_one();
        second_in.notified().await;
        let (count, waited) = samples(&QUEUE_WAIT_SECONDS);
        assert_eq!(count, 2);
        assert!(waited >= 0.025, "the second job waited: {waited}");
        tokio::time::sleep(Duration::from_millis(25)).await;
        assert_eq!(samples(&QUEUE_WAIT_SECONDS), (2, waited));
        release_second.notify_one();
        first.await;
        second.await;
    }
}
