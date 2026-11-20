//! Cases of the fake store.

use super::*;

#[tokio::test]
async fn rules_index_counts_only_rules_in_the_fake() {
    contract::rules_index_counts_only_rules(&InMemoryMemory::booted()).await;
}

#[tokio::test]
async fn rules_index_preserves_authored_settings_in_the_fake() {
    contract::rules_index_preserves_authored_settings(&InMemoryMemory::booted()).await;
}

#[tokio::test]
async fn fake_holds_a_number_to_one_numbered_member_and_refuses_a_bad_value() {
    contract::a_number_is_held_by_one_member_and_a_bad_value_is_refused(&InMemoryMemory::booted())
        .await;
}

/// **The overlay's keys are written by the edit that sets a name, and by nothing
/// else.** A capture or a group of captures that names one is refused, because a
/// write that set it directly would skip the screen; the record keeps the build's
/// name.
#[tokio::test]
async fn a_caller_cannot_write_the_overlay_keys_around_the_screen_against_the_fake() {
    let fake = fake_knowing_a_supplied_view();
    let id = EntityId(contract::SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into());
    let sneaking = || {
        let mut fact = NewFact::about(id.clone(), "a name", jiff::civil::date(2026, 10, 12));
        fact.fields
            .insert(owned::OVERLAY_NAME.to_string(), "Sneaked".to_string());
        fact.sets.insert(owned::OVERLAY_NAME.to_string());
        fact
    };
    assert!(
        matches!(
            fake.capture(sneaking()).await,
            Err(MemoryError::InvalidFact(_))
        ),
        "a capture setting the overlay's key is refused"
    );
    assert!(
        matches!(
            fake.capture_many(vec![sneaking()], Default::default())
                .await,
            Err(MemoryError::InvalidFact(_))
        ),
        "a group with one such capture is refused whole"
    );
    let listed = fake.list_entities(None).await.expect("lists");
    assert_eq!(
        listed.iter().find(|e| e.id == id).map(|e| e.name.as_str()),
        Some("Contract Shipped View")
    );
}

#[tokio::test]
async fn a_claim_on_a_supplied_record_reads_back_against_the_fake() {
    contract::a_claim_on_a_supplied_record_reads_back(&fake_knowing_a_supplied_view()).await;
}
