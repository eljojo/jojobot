//! A claim whose merge recorded no mapping is served from its retained log history.

use std::sync::Arc;

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{free_port, migrated_database};
use jojobot_domain::memory::{EntityId, FactAddress, NewEntity, NewFact, Provenance};

use jojobot_adapters::testing::Scratch;

async fn answered(pool: &sqlx::MySqlPool) -> i64 {
    let (_, count): (String, String) = sqlx::query_as("SHOW GLOBAL STATUS LIKE 'Questions'")
        .fetch_one(pool)
        .await
        .expect("the server counts its statements");
    count.parse().expect("a count")
}

/// **The writes of a claim a survivor cannot serve are read from the image over
/// the real store.** A claim lands under the folded key after the merge, so the
/// event lists no id for it. The fold reads it again at a start, names it as
/// unmapped, and holds its chain: asking for the address then makes no call to
/// the store, and the answer preserves the injected claim. Paired with the claim
/// the event does map, which reads through the fold as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_writes_of_an_unmapped_claim_are_read_from_the_image_over_the_real_store() {
    let dir = jojobot_adapters::testing::scratch_path("jojobot-unmapped-image");
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let _scratch = Scratch(dir.clone());
    let mut server = Dolt::start(&dir, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&server, "unmapped_image")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let fixture = jojobot_adapters::testing::TestStore::open(&pool).await;
    let survivor = EntityId("person:krusty".into());
    let gone = EntityId("person:skinner".into());
    for (id, name) in [(&survivor, "Krusty"), (&gone, "Skinner")] {
        fixture
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let mapped = fixture
        .writes
        .capture(NewFact::about(
            gone.clone(),
            "plays the saxophone",
            date(2026, 9, 1),
        ))
        .await
        .unwrap()
        .written()
        .unwrap()
        .address();
    let mut stray_event = jojobot_adapters::testing::claims_events(&pool)
        .await
        .into_iter()
        .find(|event| {
            matches!(&event.payload,
            jojobot_domain::log::claims::ClaimEvent::RecordCreated { claim, .. }
            if claim.content == "plays the saxophone")
        })
        .unwrap();
    if let jojobot_domain::log::claims::ClaimEvent::RecordCreated { record, claim } =
        &mut stray_event.payload
    {
        record.0 = "stray-claim".into();
        claim.label = "f9".into();
        claim.content = "a stray claim".into();
        claim.inserted_at = None;
    }
    fixture
        .writes
        .merge(
            &gone,
            &survivor,
            Some("filed twice"),
            date(2026, 9, 2),
            &survivor,
            None,
        )
        .await
        .unwrap();
    stray_event.actor = None;
    stray_event.run = None;
    assert!(stray_event.written_at.is_some());
    let expected = jojobot_domain::memory::ClaimWrite {
        ordinal: 1,
        written_at: stray_event.written_at,
        session: None,
        bot: None,
        content: "a stray claim".into(),
        details: None,
        provenance: Provenance::Inference,
        standing: jojobot_domain::memory::Standing::Open,
        status: jojobot_domain::memory::FactStatus::Active,
        recorded_at: date(2026, 9, 1),
        happened_at: None,
        happened_through: None,
        edge: None,
        derived_from: None,
        stale_after: None,
        receipt: None,
        app_stamp: None,
        refs: Some(Vec::new()),
        stands_for: Some(Vec::new()),
    };
    jojobot_adapters::testing::plant_claim_event(&pool, "stray-claim", &stray_event).await;
    drop(fixture);
    let stray = FactAddress::new(gone.clone(), jojobot_domain::memory::FactId("f9".into()));
    let store = Arc::new(DoltMemory::open(pool.clone()).journaled());
    let folded = jojobot_adapters::testing::TestStore::over_begun_log(&pool, store.clone())
        .await
        .into_folded();
    folded.rebuild().await.expect("the fold loads");
    // The account on the survivor keeps the handle it folded, under the key
    // every stored account spells.
    let account = folded
        .reads()
        .recall(&survivor)
        .await
        .expect("the survivor reads")
        .into_iter()
        .find(|fact| fact.content == "filed twice")
        .expect("the merge account is on the survivor");
    assert_eq!(
        account.fields.get("merged_from").map(String::as_str),
        Some("person:skinner")
    );
    assert_eq!(
        folded
            .reads()
            .unmapped_claims(&survivor)
            .await
            .expect("reads")
            .iter()
            .map(|claim| claim.address.clone())
            .collect::<Vec<_>>(),
        vec![stray.clone()],
        "the survivor names the stray claim, so the case reaches the branch"
    );

    let before = answered(&pool).await;
    let from_image = folded
        .reads()
        .claim_history(&stray)
        .await
        .expect("the address reads");
    let statements = answered(&pool).await - before - 1;
    assert_eq!(
        statements, 0,
        "the writes of an unmapped claim reached the store: {statements} statements"
    );
    assert_eq!(
        from_image,
        vec![expected],
        "the whole stored write survives"
    );

    // The positive half: the claim the event maps still reads through the fold.
    assert!(
        folded.reads().claim_history(&mapped).await.is_ok(),
        "a claim the event maps is unaffected"
    );
    server.stop().await;
}
