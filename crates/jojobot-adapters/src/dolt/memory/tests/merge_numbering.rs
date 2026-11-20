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
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(pool.clone()))
        .await
        .expect("the kinds are seeded");
    crate::testing::import_claims_now(&pool).await;
    let memory = std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled());
    let folded = crate::fold::Folded::new(memory.clone());
    folded.rebuild().await.expect("the image fills");
    let (request, one, two, manager) =
        contract::a_request_and_two_notes_that_each_change_its_spec(&folded).await;

    let pause = std::sync::Arc::new(MergePause::default());
    memory.pausing_merges(pause.clone());
    let day = jiff::civil::date(2026, 10, 4);
    let first = folded.merge(&one, &request, None, day, &manager, None);
    let second = folded.merge(&two, &request, None, day, &manager, None);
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

    let written: Vec<String> = memory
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
        memory
            .fields(&request)
            .await
            .expect("readable")
            .get(GENERATION)
            .map(String::as_str),
        Some("3"),
        "{written:?}"
    );
}
