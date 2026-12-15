//! **A kind declaration in the State keeps every key the stored rows keep**, through
//! the boot's startup reconcile, over a real store.

use jiff::{Timestamp, civil::date};
use jojobot_adapters::claims_import::begin_a_fresh_log;
use jojobot_adapters::claims_log::codec;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{open_seam, shared_database};
use jojobot_adapters::writer::Writer;
use jojobot_domain::log::Event;
use jojobot_domain::log::claims::{ClaimEvent, State};
use jojobot_domain::memory::owned::Provisions;

async fn seamed(pool: &sqlx::MySqlPool) -> Writer {
    let writer = Writer::default();
    open_seam(&writer, pool).await;
    writer
}

async fn store(label: &str) -> sqlx::MySqlPool {
    let pool = shared_database(label).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    pool
}

/// Every claims event the log holds, in order, as stored.
async fn logged(pool: &sqlx::MySqlPool) -> Vec<Event<ClaimEvent>> {
    // Read with plain SQL: opening a second writer on the pool for every read
    // would hold a connection each.
    let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
    )
    .fetch_all(pool)
    .await
    .expect("the log is readable");
    let mut events = Vec::new();
    for payload in payloads {
        for bytes in jojobot_adapters::testing::stored_members(&payload) {
            if let Some(event) = codec::decode_own(&bytes).expect("every stored event reads") {
                events.push(event);
            }
        }
    }
    events
}

fn the_day() -> jiff::civil::Date {
    date(2027, 1, 14)
}

fn at() -> Timestamp {
    Timestamp::from_second(1_800_000_000).expect("a moment")
}

/// Judge PORT: a_kind_declaration_in_the_state_keeps_every_key_the_rows_keep.
/// The old Some(empty oath declaration) assertion is obsolete: no keys means None.
/// Sabotage: reconcile the build's bare keys instead of the effective stored declaration.
#[tokio::test]
async fn a_kind_declaration_in_the_state_keeps_every_key_the_rows_keep() {
    use jojobot_adapters::dolt::memory_boot::type_field_rows_by_key;
    use jojobot_adapters::testing::legacy::seed_declaration_rows;
    use jojobot_domain::log::ObjectId;
    use jojobot_domain::memory::types::{DeclaredType, Field, Origin, ValueType};

    // Each refresh uses the independent SQL declaration as production boot does,
    // then reads the resulting State by replaying the committed log.
    async fn refresh(pool: &sqlx::MySqlPool) -> (DeclaredType, DeclaredType) {
        let held = type_field_rows_by_key(pool)
            .await
            .expect("the retained declarations read")
            .into_iter()
            .map(|stored| stored.declaration)
            .find(|declaration| declaration.name == "pledge")
            .expect("the rows hold pledge")
            .normalized();
        jojobot_adapters::claims_import::reconcile_supply_list_once(
            &seamed(pool).await,
            pool,
            &Provisions::default(),
            std::slice::from_ref(&held),
            &["pledge".to_string()],
            at(),
            the_day(),
        )
        .await
        .expect("the boot reconciles its effective declaration");
        let events = logged(pool).await;
        let state = State::replay(events.iter());
        let effective = state
            .declared(&ObjectId("pledge".into()))
            .expect("the State holds a declaration")
            .clone();
        (effective, held)
    }

    let pool = store("claims-kind-mixed-origin-refresh").await;
    let witness = Field::new("witness", ValueType::Text);
    seed_declaration_rows(
        &pool,
        "pledge",
        Origin::Shipped,
        std::slice::from_ref(&witness),
    )
    .await
    .expect("the retained shipped declaration");
    begin_a_fresh_log(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("the original shipped declaration imports");
    let (first, rows) = refresh(&pool).await;
    assert_eq!(first, rows, "the shipped declaration agrees with the rows");
    assert_eq!(first.fields, vec![witness.clone()]);

    // The older caller appended its key after the shipped key. The row helper
    // starts ordinals at one, so retain the actual second-key position too.
    seed_declaration_rows(
        &pool,
        "pledge",
        Origin::Declared,
        &[Field::new("date", ValueType::Text)],
    )
    .await
    .expect("the retained caller addition");
    sqlx::query(
        "UPDATE type_field SET ordinal = 2 WHERE type_name = 'pledge' AND key_name = 'date'",
    )
    .execute(&pool)
    .await
    .expect("the caller key follows the shipped key");
    let (added, rows) = refresh(&pool).await;
    let named = |declaration: &DeclaredType| {
        let mut keys: Vec<_> = declaration
            .fields
            .iter()
            .map(|field| field.key.clone())
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(
        named(&added),
        ["date", "witness"],
        "the State lost the shipped key the rows keep"
    );
    assert_eq!(
        added, rows,
        "the State and the rows disagree on the declaration"
    );

    seed_declaration_rows(&pool, "pledge", Origin::Shipped, &[])
        .await
        .expect("the later shipped refresh naming no keys lands");
    let (refreshed, rows) = refresh(&pool).await;
    assert_eq!(
        named(&refreshed),
        ["date", "witness"],
        "a call naming no keys took keys out of the State"
    );
    assert_eq!(
        refreshed, rows,
        "the refreshed declaration agrees with the rows"
    );
    assert_eq!(
        refreshed, added,
        "the empty shipped refresh leaves every field and its origin intact"
    );
}
