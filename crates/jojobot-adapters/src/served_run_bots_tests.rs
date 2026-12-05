//! **The served handle names a run's bot from the sessions State.** A record a non-bot
//! actor wrote inside a run is judged as written by the bot the run belongs to, and the
//! sessions State is where runs live: nothing writes Dolt's session table.

use jojobot_domain::actor::Actor;
use jojobot_domain::log::claims::job;
use jojobot_domain::log::command::{Log, Prepared};
use jojobot_domain::log::projection::Member;
use jojobot_domain::log::sessions::{SessionEvent, Started};
use jojobot_domain::log::{RunId, SessionCardId};
use jojobot_domain::memory::{EntityId, FactAddress, FactPatch, MemoryError, NewEntity, NewFact};
use jojobot_domain::session::SessionError;

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 12, 5)
}

async fn as_operator(writes: &jojobot_domain::log::claims::Writes, fact: NewFact) -> String {
    job::within(job::test_job(&Actor::Operator), writes.capture(fact))
        .await
        .expect("the capture lands")
        .written()
        .expect("not blocked")
        .address()
        .to_string()
}

/// **A fill an operator wrote inside a bot's run makes that bot a writer of the thread**,
/// so the bot may not raise the thread's ceiling and its manager may. The run is only in the
/// sessions State, as every run begun since sessions moved to the log is.
#[tokio::test]
async fn a_fill_written_inside_a_run_is_the_runs_bots_by_the_sessions_state() {
    let pool = crate::testing::shared_database("served-run-bots")
        .await
        .expect("a database of its own");
    crate::testing::booted(&pool).await;
    let store = crate::testing::TestStore::open(&pool).await;
    let writes = &store.writes;
    for handle in ["bot:marge", "bot:otto", "thread:milhouse-moves"] {
        writes
            .add_entity(NewEntity::new(EntityId(handle.into()), handle, "fixture"))
            .await
            .expect("the entity is created")
            .written()
            .expect("not blocked");
    }
    let mut reports = NewFact::about(EntityId("bot:marge".into()), "marge reports up", day());
    reports.fields = [("reports_to".to_string(), "bot:otto".to_string())].into();
    reports.sets = ["reports_to".to_string()].into();
    as_operator(writes, reports).await;
    let mut ceiling = NewFact::about(
        EntityId("thread:milhouse-moves".into()),
        "how many notes",
        day(),
    );
    ceiling.fields = [("record_capacity".to_string(), "3".to_string())].into();
    ceiling.sets = ["record_capacity".to_string()].into();
    let ceiling = as_operator(writes, ceiling).await;

    let writer = store.writer();
    let sessions = Log::new(writer.family_port(), "sessions").serialised_by(writer.serial());
    let marge = sessions
        .read(|view| view.claims.resolve("bot:marge").cloned())
        .expect("the State is lent")
        .expect("the bot resolves");
    let started = SessionEvent::SessionStarted(Started {
        run: RunId("run-marge".into()),
        card: SessionCardId("card-marge".into()),
        bot: marge,
        focus: "notes".into(),
        started_at: jiff::Timestamp::now(),
        timezone: None,
        started_on: None,
    });
    sessions
        .execute(None, jiff::Timestamp::now(), Member::Sessions, move |_| {
            Ok::<_, SessionError>(Prepared {
                events: vec![started],
                answer: ((), String::new()),
            })
        })
        .await
        .expect("the run starts");
    let mut fill = NewFact::about(EntityId("thread:milhouse-moves".into()), "a note", day());
    fill.session = Some("run-marge".into());
    as_operator(writes, fill).await;

    let address = FactAddress::parse(&ceiling).expect("an address");
    let raise = || FactPatch {
        fields: [("record_capacity".to_string(), "50".to_string())].into(),
        sets: ["record_capacity".to_string()].into(),
        ..FactPatch::default()
    };
    let refused = writes
        .update_fact(&address, raise(), &EntityId("bot:marge".into()))
        .await;
    assert!(
        matches!(&refused, Err(MemoryError::KeyNotYours { key, allowed, .. })
            if key == "record_capacity" && allowed.iter().any(|bot| bot == "bot:otto")),
        "{refused:?}"
    );
    let admitted = writes
        .update_fact(&address, raise(), &EntityId("bot:otto".into()))
        .await;
    assert!(admitted.is_ok(), "{admitted:?}");
}
