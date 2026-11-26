//! **Two merges into one request never name one generation, and the number is a row.**
//! The merge verb holds no lock of a request's. A merge is one transaction on the
//! writer's one connection, which holds the log's lock, so a second merge waits to
//! begin until the first has committed: the State is read for the number and the claim
//! that carries it is written inside that transaction.
//!
//! The case holds the first merge at the point between those two steps and gives a
//! second merge time to run. If the second reached the State in that time, it would
//! read the first merge's effect without its number. **The case does not tell the
//! writer's queue from the connection that excludes the second merge**: either holds it
//! back, and the case says only that nothing lets it through.
//!
//! **The numbers are read from the rows of the bare store, never through the fold.** The
//! seam numbers a batch at commit whether or not the store wrote the claim, so the State
//! alone cannot show that the store wrote it.

use super::*;
use jojobot_domain::memory::bot_request::GENERATION;
use jojobot_domain::memory::testing::{MergePause, contract};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_merge_does_not_read_the_state_while_the_first_is_between_its_read_and_its_write()
{
    let pool = shared_database("mergenumbering")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let opened = crate::testing::TestStore::open(&pool).await;

    let folded = opened.into_folded();
    let (request, one, two, manager) =
        contract::a_request_and_two_notes_that_each_change_its_spec(&folded).await;

    let pause = std::sync::Arc::new(MergePause::default());
    let port = std::sync::Arc::new(PausedMerge {
        port: folded.writer().write_port(),
        pause: pause.clone(),
    });
    let writes =
        jojobot_domain::log::claims::Writes::over_log(port, jojobot_domain::clock::Clock::Real)
            .serialised_by(folded.writer().serial());
    let reads = folded.reads();
    let day = jiff::civil::date(2026, 10, 4);
    let first = writes.merge(&one, &request, None, day, &manager, None);
    let second = writes.merge(&two, &request, None, day, &manager, None);
    let watching = async {
        pause.entered.notified().await;
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        assert_eq!(
            pause.entries.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "a second merge read the State while the first was between its read and its write"
        );
        pause.release.notify_one();
    };
    let (first, second, ()) = tokio::join!(first, second, watching);
    first.expect("the first merge lands");
    second.expect("the second merge lands");

    let written: Vec<String> = reads
        .history(&request, GENERATION)
        .await
        .expect("the history reads")
        .into_iter()
        .filter_map(|write| write.value)
        .collect();
    let mut sorted = written.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        written.len(),
        "a generation was written twice: {written:?}"
    );
    assert_eq!(
        reads
            .fields(&request)
            .await
            .expect("readable")
            .get(GENERATION)
            .map(String::as_str),
        Some("3"),
        "{written:?}"
    );
}

// Pause after the decision reaches submit, while the writer still owns the job.
struct PausedMerge {
    port: std::sync::Arc<dyn jojobot_domain::log::claims::WritePort>,
    pause: std::sync::Arc<MergePause>,
}

impl jojobot_domain::log::claims::ClaimsLender for PausedMerge {
    fn lend(&self, read: &mut dyn FnMut(&jojobot_domain::log::claims::State)) -> bool {
        self.port.lend(read)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::claims::WritePort for PausedMerge {
    fn needs_the_writer(&self) -> bool {
        self.port.needs_the_writer()
    }

    async fn settle(&self) -> Result<(), jojobot_domain::memory::MemoryError> {
        self.pause
            .entries
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.port.settle().await
    }

    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        ledger: Vec<jojobot_domain::request::events::LedgerEvent>,
        claims: Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>>,
        at: jiff::Timestamp,
    ) -> Result<(), jojobot_domain::memory::MemoryError> {
        if self.pause.entries.load(std::sync::atomic::Ordering::SeqCst) == 1 {
            self.pause.entered.notify_one();
            self.pause.release.notified().await;
        }
        self.port.submit(receipt, ledger, claims, at).await
    }

    fn app_attempt(
        &self,
        key: &jojobot_domain::request::events::AppKey,
    ) -> Result<
        Option<(String, jojobot_domain::app::AppReceipt)>,
        jojobot_domain::memory::MemoryError,
    > {
        self.port.app_attempt(key)
    }
}
