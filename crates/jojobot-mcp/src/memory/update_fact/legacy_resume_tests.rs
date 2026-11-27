use super::*;
use crate::harness::*;
use crate::memory::testing::*;

/// The direct fact door must refuse the same unbound old receipt as the
/// entity door, and finish when the receipt keeps the original owner.
#[tokio::test]
async fn a_cut_fact_rewrite_with_a_legacy_receipt_requires_a_person() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    let captured = capture_ok(
        &jojobot,
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some([("runs_out".into(), "2099-12-01".into())].into()),
            ..capture_args("work:handcart", "the cart is due")
        },
    )
    .await;
    let address = captured["address"].as_str().expect("the claim address");
    let args = UpdateFactArgs {
        address: address.to_string(),
        sid: Some(sid),
        ..Default::default()
    };
    let caller = crate::caller::Caller {
        sid: crate::sid::Sid(TEST_RUN.into()),
        bot: EntityId("bot:otto".into()),
        card: None,
        zone: None,
        day: None,
    };
    let note = Some(super::super::due::CLEARS_DUE_ON.to_string());
    let refused = json_of(
        &jojobot
            .finish_the_edit(
                &args,
                &caller,
                jojobot_domain::request::Recorded {
                    landed: serde_json::json!({"address": address}).to_string(),
                    note: note.clone(),
                },
            )
            .await
            .unwrap(),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["fix_by"], "person", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");
    let way = refused["how_to_proceed"].as_str().unwrap();
    assert!(
        way.contains("operator") && way.contains("identity") && way.contains("request"),
        "{way}"
    );
    assert_eq!(
        fields_of(&jojobot, "work:handcart").await["due_on"],
        "2099-12-01"
    );

    let entity = jojobot
        .entity_now(&EntityId("work:handcart".into()))
        .await
        .unwrap();
    let finished = json_of(
        &jojobot
            .finish_the_edit(
                &args,
                &caller,
                jojobot_domain::request::Recorded {
                    landed: serde_json::json!({"address": address, "entity": entity.badge})
                        .to_string(),
                    note,
                },
            )
            .await
            .unwrap(),
    );
    assert_eq!(finished["address"], address, "{finished}");
    assert_eq!(finished["subject"], "work:handcart", "{finished}");
    assert!(
        fields_of(&jojobot, "work:handcart")
            .await
            .get("due_on")
            .is_none()
    );
    assert!(
        finished.get("entity").is_none(),
        "the private identity is never served"
    );
}

/// **An unreadable claim refuses a cut edit after its owner is resolved.**
/// The due moment stays until the same receipt finishes over healthy reads.
#[tokio::test]
async fn finishing_a_cut_edit_over_a_state_that_cannot_answer_is_refused() {
    let (healthy, store) = handler_staged();
    let sid = writing_as(&healthy);
    let captured = capture_ok(
        &healthy,
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some([("runs_out".into(), "2099-12-01".into())].into()),
            ..capture_args("work:handcart", "the cart is due")
        },
    )
    .await;
    let address = captured["address"].as_str().expect("the claim address");
    let entity = healthy
        .entity_now(&EntityId("work:handcart".into()))
        .await
        .expect("the thing reads");
    let faults = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = faults.clone();
    let reads = healthy
        .reads
        .clone()
        .with_subject_fault(move |read, subject| {
            if read == "recall" && subject == "work:handcart" {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                return Err(jojobot_domain::memory::MemoryError::Store(
                    "the claim cannot be read".into(),
                ));
            }
            Ok(())
        });
    let blind = handler_on(&store).with_reads(reads);
    assert_eq!(
        blind
            .entity_now(&EntityId("work:handcart".into()))
            .await
            .unwrap()
            .badge,
        entity.badge
    );
    let args = UpdateFactArgs {
        address: address.to_string(),
        sid: Some(sid),
        ..Default::default()
    };
    let caller = crate::caller::Caller {
        sid: crate::sid::Sid(TEST_RUN.into()),
        bot: EntityId("bot:otto".into()),
        card: None,
        zone: None,
        day: None,
    };
    let recorded = jojobot_domain::request::Recorded {
        landed: serde_json::json!({"address": address, "entity": entity.badge}).to_string(),
        note: Some(super::super::due::CLEARS_DUE_ON.to_string()),
    };
    let refused = json_of(
        &blind
            .finish_the_edit(&args, &caller, recorded.clone())
            .await
            .expect("an answer"),
    );
    assert_eq!(
        faults.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the owner lookup succeeded and the claim read failed"
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");
    assert_eq!(
        fields_of(&healthy, "work:handcart").await["due_on"],
        "2099-12-01"
    );
    let finished = json_of(
        &healthy
            .finish_the_edit(&args, &caller, recorded)
            .await
            .unwrap(),
    );
    assert_eq!(finished["address"], address, "{finished}");
    assert_eq!(finished["subject"], "work:handcart", "{finished}");
    assert!(
        fields_of(&healthy, "work:handcart")
            .await
            .get("due_on")
            .is_none()
    );
}
