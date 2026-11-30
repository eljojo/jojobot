//! Write results carry the same marked links as the persisted claim.

use super::*;

async fn world() -> jojobot_domain::memory::testing::LogMemory {
    let world = claims_log::World::new().await;
    jojobot_domain::memory::testing::LogMemory::over(world.writes, world.reads)
}

#[tokio::test]
async fn link_rule_write_results_fake_capture_has_the_stored_metadata() {
    contract::write_results::capture_has_the_persisted_links(&world().await).await;
    contract::write_results::edit_replaces_and_clears_the_persisted_links(&world().await).await;
    contract::write_results::capture_naming_a_renamed_target_has_the_current_handle(&world().await)
        .await;
    contract::write_results::capture_listing_a_handle_twice_has_one_link(&world().await).await;
}
