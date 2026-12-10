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
use jojobot_domain::log::claims::Writes;
use jojobot_domain::memory::bot_request::GENERATION;
use jojobot_domain::memory::testing::MergePause;
use jojobot_domain::memory::{Entity, Guarded, guard};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_merge_does_not_read_the_state_while_the_first_is_between_its_read_and_its_write()
{
    let pool = shared_database("mergenumbering")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let opened = crate::testing::TestStore::open(&pool).await;

    let folded = opened.into_folded();
    let setup = Writes::over_log(
        folded.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(folded.writer().serial());
    let (request, one, two, manager) =
        a_request_and_two_notes_that_each_change_its_spec(&setup).await;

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
        jojobot_domain::log::claims::ClaimsLender::lend(self.port.as_ref(), read)
    }
}

impl jojobot_domain::log::projection::FamilyLender for PausedMerge {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(self.port.as_ref(), read)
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

async fn a_request_and_two_notes_that_each_change_its_spec(
    store: &Writes,
) -> (EntityId, EntityId, EntityId, EntityId) {
    use jojobot_domain::memory::bot_request::{DESIRED, GENERATION, MODEL, TARGET_BOT};
    let request = EntityId("bot-request:contract-race-ask".into());
    let one = EntityId("topic:contract-race-one".into());
    let two = EntityId("topic:contract-race-two".into());
    let manager = EntityId("bot:contract-race-manager".into());
    let target = EntityId("bot:contract-race-target".into());
    for (id, name) in [
        (&request, "Race Ask"),
        (&one, "Race One"),
        (&two, "Race Two"),
        (&manager, "Race Manager"),
        (&target, "Race Target"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let fields = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    capture(
        store,
        state(NewFact {
            fields: fields(&[(jojobot_domain::memory::REPORTS_TO, manager.as_str())]),
            ..NewFact::about(
                target.clone(),
                "target reports to manager",
                date(2026, 10, 1),
            )
        }),
    )
    .await;
    let spec = |subject: &EntityId, pairs: &[(&str, &str)], day: i8| {
        let mut fact = state(NewFact {
            fields: fields(pairs),
            ..NewFact::about(subject.clone(), "a spec", date(2026, 10, day))
        });
        if subject == &request {
            fact.derived.insert(GENERATION.to_string());
        }
        fact
    };
    capture(
        store,
        spec(
            &request,
            &[
                (TARGET_BOT, target.as_str()),
                (DESIRED, "running"),
                (GENERATION, "1"),
            ],
            2,
        ),
    )
    .await;
    capture(store, spec(&one, &[(MODEL, "model-b")], 3)).await;
    capture(store, spec(&two, &[(MODEL, "model-c")], 3)).await;
    (request, one, two, manager)
}

async fn add(store: &Writes, new: NewEntity) -> Entity {
    let id = new.id.clone();
    let first = store
        .add_entity(new.clone())
        .await
        .expect("add_entity should succeed");
    let written = match first {
        Guarded::Blocked {
            attempted,
            candidates,
        } if candidates
            .iter()
            .all(|m| m.reason == guard::MatchReason::SharedWord) =>
        {
            store
                .add_entity(NewEntity {
                    override_token: Some(guard::override_token(&attempted, &candidates)),
                    override_reason: Some("a fixture of the same family".into()),
                    ..new
                })
                .await
                .expect("add_entity should succeed")
                .written()
        }
        other => other.written(),
    };
    written.unwrap_or_else(|| panic!("the guard must not block {id}"))
}

fn state(mut fact: NewFact) -> NewFact {
    fact.sets = fact.fields.keys().cloned().collect();
    fact
}

async fn capture(store: &Writes, fact: NewFact) {
    store
        .capture(fact)
        .await
        .expect("capture should succeed")
        .written()
        .expect("the guard must not block the fixture");
}
