//! **A key's history names who made each write and in which run**, proven
//! against any [`Memory`] adapter.
//!
//! The run is kept per write of a claim, so the run of a key write is the run of
//! the claim write that set that value, not of the claim's first write.

use super::support::{capture, ensure};
use super::*;
use crate::actor::Actor;
use crate::app::{AppId, AppStamp};
use crate::testing::*;
use std::collections::BTreeMap;

fn stamp() -> AppStamp {
    AppStamp {
        app: "springfield-ci".to_string(),
        grant: "record_deploy_event".to_string(),
        received_at: "2026-10-18T12:00:00Z".to_string(),
    }
}

fn staged(value: &str) -> BTreeMap<String, String> {
    BTreeMap::from([("stage".to_string(), value.to_string())])
}

/// **Each write of a key names the writer and the run of THE WRITE that set the
/// value.** A bot sets the key in run alpha, the same claim is edited in run
/// beta to set a new value, then an app sets it on a claim of its own. The
/// middle write is the one a join on the claim alone gets wrong: it would name
/// alpha, the run of the claim's first write.
pub async fn a_keys_history_names_the_writer_and_run_of_each_write(store: &LogMemory) {
    key_history(store).await;
}

async fn key_history(store: &LogMemory) {
    let thing = EntityId("thing:contract-stage-edict".into());
    let bot = EntityId("bot:contract-key-writer".into());
    ensure(store, &thing).await;
    ensure(store, &bot).await;
    let claim = capture(
        store,
        build_new_fact(thing.clone(), "the stage of the edict", date(2026, 10, 1))
            .with_fields(staged("draft"))
            .with_sets(["stage".to_string()].into())
            .with_session(Some("kwyj".to_string()))
            .with_written_by_bot(Some(bot.clone())),
    )
    .await;
    // **The edit is made by the bot the run belongs to**, as every edit is, and a
    // write names the bot that made it whether or not a session row says so.
    store
        .update_fact(
            &claim.address(),
            build_fact_patch()
                .with_fields(staged("final"))
                .with_sets(["stage".to_string()].into())
                .with_session(Some("cnf1".to_string())),
            &bot,
        )
        .await
        .expect("the edit lands")
        .written()
        .expect("the guard must not block the edit");
    capture(
        store,
        build_new_fact(thing.clone(), "the edict was deployed", date(2026, 10, 2))
            .with_fields(BTreeMap::from([
                ("stage".to_string(), "deployed".to_string()),
                ("read_from".to_string(), "springfield-ci".to_string()),
            ]))
            .with_sets(["stage".to_string()].into())
            .with_app_stamp(Some(stamp()))
            .with_provenance(Provenance::Observation),
    )
    .await;

    let history = store.history(&thing, "stage").await.expect("history reads");
    let seen: Vec<(Option<&str>, Option<Actor>, Option<&str>)> = history
        .iter()
        .map(|w| (w.value.as_deref(), w.writer.clone(), w.run.as_deref()))
        .collect();
    let app = Actor::App(AppId::parse("springfield-ci").expect("a name"));
    assert_eq!(
        seen,
        vec![
            (Some("draft"), Some(Actor::Bot(bot.clone())), Some("kwyj")),
            (Some("final"), Some(Actor::Bot(bot.clone())), Some("cnf1")),
            (Some("deployed"), Some(app), None),
        ],
        "each write names the run that set its value"
    );
    assert_eq!(
        history[0].recorded_by, None,
        "a bot write has no app receipt"
    );
    assert_eq!(
        history[2].recorded_by,
        Some(stamp()),
        "the app write keeps its receipt beside the writer"
    );
}
