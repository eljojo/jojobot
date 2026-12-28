//! **A bot that wrote a live record of a thread is one of its writers, in the
//! lineage a merge is judged by**, in the real store (rule 598).
//!
//! The runs are in the served store's sessions log, which the shared contract
//! cannot make, so this case stands beside the contract and the in-memory
//! store's case (`jojobot-domain`, `thread_writers.rs`).

use jiff::civil::date;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{booted, shared_database, start_run};
use jojobot_domain::memory::{Edge, EdgeShape, EntityId, NewEntity};
use jojobot_domain::testing::SaysNo;
use jojobot_domain::testing::*;

/// **lisa wrote a note on one duplicate and not on the other**: the merge refusal
/// names the archive route for the second and not for the first, and a
/// bot that set a ceiling and took it off again is not made a writer by it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dolt_counts_the_bots_that_wrote_a_record_among_the_writers_a_merge_is_judged_by() {
    let pool = shared_database("recordwriters")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    // The served handle: it asks the sessions State which bot a run belongs to, as the served
    // process does, so a note written under a run counts its bot among the writers.
    let world = jojobot_adapters::testing::TestStore::open(&pool).await;
    let memory = world.writes.clone();
    for (handle, name) in [
        ("bot:milhouse", "Milhouse"),
        ("bot:lisa", "Lisa"),
        ("thread:milhouse-moves", "Milhouse moves"),
        ("thread:simpson-kitchen", "Simpson kitchen"),
        ("thread:krusty-telethon", "Krusty telethon"),
        ("thread:alpha", "Alpha"),
        ("thread:beta", "Beta"),
    ] {
        memory
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "case"))
            .await
            .expect("added")
            .written()
            .expect("not blocked");
    }
    let milhouse = EntityId("bot:milhouse".into());
    let lisa = EntityId("bot:lisa".into());
    let survivor = EntityId("thread:milhouse-moves".into());
    start_run(&world.writer(), "sa01", "bot:milhouse").await;
    start_run(&world.writer(), "sb01", "bot:lisa").await;
    // milhouse keeps a thought in the survivor, so milhouse is its writer and
    // lisa, who is not above milhouse, may not carry a ceiling onto it.
    memory
        .capture(
            build_new_fact(milhouse.clone(), "milhouse follows it", date(2026, 10, 1))
                .with_edge(Some(Edge::new(EdgeShape::Connection, survivor.clone())))
                .with_session(Some("sa01".into())),
        )
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    for duplicate in ["thread:simpson-kitchen", "thread:krusty-telethon"] {
        memory
            .capture(
                build_new_fact(
                    EntityId(duplicate.into()),
                    "how many notes it holds",
                    date(2026, 10, 1),
                )
                .with_sets(["record_capacity".to_string()].into_iter().collect())
                .with_fields(
                    [("record_capacity".to_string(), "5".to_string())]
                        .into_iter()
                        .collect(),
                ),
            )
            .await
            .expect("captured")
            .written()
            .expect("not blocked");
    }
    // lisa writes a plain note on the first duplicate only.
    memory
        .capture(
            build_new_fact(
                EntityId("thread:simpson-kitchen".into()),
                "a note from lisa",
                date(2026, 10, 1),
            )
            .with_session(Some("sb01".into())),
        )
        .await
        .expect("captured")
        .written()
        .expect("not blocked");

    let clear_opens = |duplicate: &'static str| {
        let (memory, lisa, survivor) = (&memory, lisa.clone(), survivor.clone());
        async move {
            {
                let refused = memory
                    .merge(
                        &EntityId(duplicate.into()),
                        &survivor,
                        None,
                        date(2026, 10, 2),
                        &lisa,
                        None,
                    )
                    .await;
                assert!(
                    refused.says_no("MergeCarriesGuardedKeys", &[]),
                    "{refused:?}"
                );
                refused.says_no("MergeCarriesGuardedKeys", &["Or archive the claim"])
            }
        }
    };
    assert!(
        !clear_opens("thread:simpson-kitchen").await,
        "lisa wrote a note there, so the clear is refused to lisa and is not named"
    );
    assert!(
        clear_opens("thread:krusty-telethon").await,
        "lisa wrote nothing there, so the way of taking the key off opens"
    );

    // ── lisa set a ceiling on another thread through a record and took it off ──
    // That record is the setting of the ceiling, once or now, and not a fill, so
    // lisa is no writer there and may carry a ceiling onto it.
    let alpha = EntityId("thread:alpha".into());
    let setting = memory
        .capture(
            build_new_fact(
                alpha.clone(),
                "how many thoughts it holds",
                date(2026, 10, 3),
            )
            .with_sets(["thought_capacity".to_string()].into_iter().collect())
            .with_fields(
                [("thought_capacity".to_string(), "3".to_string())]
                    .into_iter()
                    .collect(),
            )
            .with_session(Some("sb01".into())),
        )
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    let beta = EntityId("thread:beta".into());
    memory
        .capture(
            build_new_fact(beta.clone(), "how many notes it holds", date(2026, 10, 3))
                .with_sets(["record_capacity".to_string()].into_iter().collect())
                .with_fields(
                    [("record_capacity".to_string(), "5".to_string())]
                        .into_iter()
                        .collect(),
                ),
        )
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
    // An edit is decided over the State a writer holds, so the edit and the merge after it run through one.
    let writer = &memory;
    writer
        .update_fact(
            &setting.address(),
            build_fact_patch().with_clear_fields(vec!["thought_capacity".to_string()]),
            &lisa,
        )
        .await
        .expect("the ceiling is taken off")
        .written()
        .expect("not blocked");
    writer
        .merge(&beta, &alpha, None, date(2026, 10, 4), &lisa, None)
        .await
        .expect("lisa wrote no record of her own on alpha, so she may carry a ceiling onto it");
}
