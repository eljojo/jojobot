//! **A merge on a store with no writer is refused.** The decision of a merge is made
//! over the claims State the writer holds, so a store with no writer seam has nothing
//! to decide it over.

use super::*;
use jojobot_domain::memory::MemoryError;

/// **A merge on a store with no writer seam is a store refusal.** The merge is asked of a
/// store that no writer holds, through the path a served merge takes. The answer is a
/// store error, which is a refusal and neither a panic nor a merge.
#[tokio::test]
async fn a_merge_with_no_writer_seam_is_a_store_refusal() {
    let pool = shared_database("bare_merge_refusal")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let writer = crate::writer::Writer::default();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        writer.family_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.serial());
    let refused = writes
        .merge(
            &EntityId::person("person:apu"),
            &EntityId::person("person:homer"),
            None,
            date(2026, 9, 3),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::Store(_))),
        "a merge with no writer seam is refused as a store error: {refused:?}"
    );
}
