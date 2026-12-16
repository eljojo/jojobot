//! **A restore and the history row that records it are one batch, in the real
//! store.**
//!
//! A restore rewrites the thing's row and then files the version a history read
//! returns. The shared contract case restores a healthy store and sees both.
//! This case fails the history write from inside the batch, after the thing's
//! row is already rewritten in it, and asserts the thing is still archived and
//! no version was filed.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::testing::{Scratch, free_port, migrated_database};
use jojobot_domain::log::claims::Reads;
use jojobot_domain::memory::{EntityId, NewEntity};

async fn versions(memory: &Reads, thing: &EntityId) -> i64 {
    memory
        .entity_history(thing)
        .await
        .expect("the versions count")
        .len() as i64
}

async fn is_archived(memory: &Reads, thing: &EntityId) -> bool {
    memory
        .list_entities(None)
        .await
        .expect("the roster reads")
        .iter()
        .find(|entity| &entity.id == thing)
        .expect("the thing is on the roster")
        .archived
        .is_some()
}

#[tokio::test]
async fn a_restore_and_its_history_claim_land_together() {
    let scratch = Scratch::new("restore-atomic");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&server, "restoreatomic")
        .await
        .expect("a database of its own");

    let writer = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        writer.writer().family_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.writer().serial());
    let memory = writer.reads();
    let kappa = EntityId("work:kappa".to_string());
    writes
        .add_entity(NewEntity::new(kappa.clone(), "Kappa", "contract-fixture"))
        .await
        .expect("the thing is made")
        .written()
        .expect("nothing collides with it");
    // An archive and a restore are decided over the claims State a writer holds.
    writes
        .archive_entity(&kappa, "filed twice", None)
        .await
        .expect("the thing is archived");
    let before = versions(&memory, &kappa).await;
    let history_before = memory
        .entity_history(&kappa)
        .await
        .expect("the history reads");
    assert!(is_archived(&memory, &kappa).await);

    // **The event log is out of reach while the restore runs**, so the
    // version is refused after the thing's row is rewritten in the batch.
    // Nothing the call is asked is wrong; the store fails it.
    sqlx::query("RENAME TABLE event_log TO event_log_away")
        .execute(&pool)
        .await
        .expect("the history table is moved aside");
    let failed = writes.restore_entity(&kappa, None, None).await;
    sqlx::query("RENAME TABLE event_log_away TO event_log")
        .execute(&pool)
        .await
        .expect("the history table is put back");
    assert!(
        failed.is_err(),
        "the store failed the history write, so the restore fails: {failed:?}"
    );
    assert!(
        is_archived(&memory, &kappa).await,
        "a restore whose history write failed still restored {kappa}"
    );
    assert_eq!(
        versions(&memory, &kappa).await,
        before,
        "a failed restore filed a version"
    );
    assert_eq!(
        memory
            .entity_history(&kappa)
            .await
            .expect("the history reads"),
        history_before,
        "a failed restore changed the version history"
    );

    // **The same restore, once the table is back, does both**, so the miss above
    // is the failure and not a thing this store cannot restore.
    writes
        .restore_entity(&kappa, None, None)
        .await
        .expect("the restore is allowed once the store is whole");
    assert!(
        !is_archived(&memory, &kappa).await,
        "the restore takes the archive off"
    );
    assert_eq!(
        versions(&memory, &kappa).await,
        before + 1,
        "the restore filed its version"
    );

    server.stop().await;
}
