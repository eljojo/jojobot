//! **The retraction and the creation guard, on a record the build supplies and on
//! a stored thing**, through the writer.

use crate::testing::log_harness::LogHarness;
use crate::testing::overlay_contract::shipped_record;
use jiff::civil::date;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::*;

/// A world supplying `view:loops`, with one stored thing in it.
async fn world() -> (LogHarness, EntityId) {
    let supplied = Provisions::new(vec![shipped_record("loops")]);
    let declared = jojobot_domain::memory::kinds::shipped_declarations();
    let first = LogHarness::boot(&supplied, &declared).await;
    let over = LogHarness::boot_over(first.log().clone(), &supplied, &declared).await;
    let stored = EntityId("thing:alpha".into());
    over.writes
        .add_entity(NewEntity::new(stored.clone(), "Alpha", "crm-card"))
        .await
        .expect("the thing is added")
        .written()
        .expect("nothing blocks it");
    (over, stored)
}

/// **A claim is taken back on a supplied record exactly as on a stored thing**,
/// and the ordinary read shows it. Sabotage: a retraction leaves the claim's
/// status as it was.
#[tokio::test]
async fn a_retraction_lands_on_a_supplied_record_and_a_stored_thing() {
    let (over, stored) = world().await;
    for record in [EntityId("view:loops".into()), stored] {
        let written = over
            .writes
            .capture(NewFact::about(
                record.clone(),
                "before the retraction",
                date(2026, 5, 22),
            ))
            .await
            .expect("a claim is a write the gate allows")
            .written()
            .expect("nothing blocks it");
        let taken_back = over
            .writes
            .retract(
                &written.address(),
                Some("no longer true"),
                date(2026, 5, 23),
                &EntityId("bot:sigma".into()),
                None,
            )
            .await
            .expect("a retraction is a write the gate allows");
        assert_eq!(
            taken_back.retracted.status,
            FactStatus::Archived,
            "{record}"
        );
        let recalled = over.reads.recall(&record).await.expect("recall answers");
        assert!(
            recalled
                .iter()
                .any(|fact| fact.id == written.id && fact.status == FactStatus::Archived),
            "the retraction is not visible on {record}: {recalled:?}"
        );
    }
}

/// **A new thing is screened against a supplied record exactly as against a
/// stored thing.** The exact handle is refused and no token lifts it. A handle
/// one edit off is refused, writes nothing, and its own token lifts it. A token
/// nobody minted lifts nothing. Sabotage: the screen does not look at the
/// supplied records.
#[tokio::test]
async fn the_creation_guard_screens_a_supplied_record_and_a_stored_thing_alike() {
    let (over, stored) = world().await;
    for (existing, source) in [
        (EntityId("view:loops".into()), "jojobot"),
        (stored, "crm-card"),
    ] {
        let kind = existing.kind().expect("a handle names a kind");
        let Guarded::Blocked {
            attempted,
            candidates,
        } = over
            .writes
            .add_entity(NewEntity::new(
                existing.clone(),
                "Somebody Else's Name",
                "user-named",
            ))
            .await
            .expect("the guard answers in the result")
        else {
            panic!("an exact handle collision must be refused: {existing}");
        };
        assert_eq!(
            candidates[0].reason,
            guard::MatchReason::ExactHandle,
            "{candidates:?}"
        );
        assert_eq!(candidates[0].source, source, "{candidates:?}");
        let forced = over
            .writes
            .add_entity(NewEntity {
                override_token: Some(guard::override_token(&attempted, &candidates)),
                ..NewEntity::new(existing.clone(), "Somebody Else's Name", "user-named")
            })
            .await
            .expect("the guard answers in the result");
        assert!(
            matches!(forced, Guarded::Blocked { .. }),
            "an exact handle collision is never overridable: {forced:?}"
        );
        assert!(
            over.reads.fields(&existing).await.is_ok(),
            "{existing} still resolves after a refused write"
        );

        let slug = existing.slug();
        let near = EntityId::new(kind, &slug[..slug.len() - 1]);
        let Guarded::Blocked {
            attempted,
            candidates,
        } = over
            .writes
            .add_entity(NewEntity::new(near.clone(), "Near Miss", "user-named"))
            .await
            .expect("the guard answers in the result")
        else {
            panic!("a one-edit-off handle must be reported: {near}");
        };
        assert!(
            candidates.iter().any(|m| m.handle == existing),
            "{candidates:?}"
        );
        assert!(
            over.reads
                .list_entities(Some(kind))
                .await
                .expect("a listing")
                .iter()
                .all(|entity| entity.id != near),
            "a blocked add writes nothing"
        );
        let wrong = over
            .writes
            .add_entity(NewEntity {
                override_token: Some("0000000000000000".into()),
                ..NewEntity::new(near.clone(), "Near Miss", "user-named")
            })
            .await
            .expect("the guard answers in the result");
        assert!(
            matches!(wrong, Guarded::Blocked { .. }),
            "a token nobody minted lifts nothing: {wrong:?}"
        );
        let lifted = over
            .writes
            .add_entity(NewEntity {
                override_token: Some(guard::override_token(&attempted, &candidates)),
                override_reason: candidates
                    .iter()
                    .any(|m| m.reason.needs_a_reason())
                    .then(|| "a genuinely different thing".to_string()),
                ..NewEntity::new(near.clone(), "Near Miss", "user-named")
            })
            .await
            .expect("the guard answers in the result")
            .written()
            .expect("the refusal's own token lets a different thing through");
        assert_eq!(lifted.id, near);
    }
}
