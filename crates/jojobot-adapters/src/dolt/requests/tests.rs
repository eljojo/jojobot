use super::*;
use crate::dolt::memory::DoltMemory;
use crate::testing::{Scratch, free_port, migrated_database, start_unhurried};
use jojobot_domain::memory::{NewEntity, NewFact};
use jojobot_domain::request::{Request, Scope, armed, within};

/// A fill belongs to the commit of its call, even after the State has accepted
/// a newer attempt under the same id.
#[tokio::test]
async fn a_calls_fill_does_not_fill_a_newer_attempt() {
    let scratch = Scratch::new("receipt-attempt");
    let mut store = start_unhurried(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&store, "receipt_attempt").await.unwrap();
    let dolt = std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = crate::testing::TestStore::over(&pool, dolt.clone())
        .await
        .into_folded();
    let bot = EntityId("bot:alpha".into());
    jojobot_domain::log::claims::Writes::over_log(
        memory.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial())
    .add_entity(NewEntity::new(bot.clone(), "Alpha", "fixture"))
    .await
    .unwrap()
    .written()
    .unwrap();
    let ledger = DoltRequests::new(pool.clone()).with_writer(memory.writer());
    let seam = ledger.seam().await.unwrap();
    let scope = Scope::new(Request {
        bot,
        id: RequestId::parse("alpha").unwrap(),
        verb: "capture".into(),
        digest: "first-digest".into(),
    });
    within(
        scope.clone(),
        armed(
            jojobot_domain::log::claims::Writes::over_log(
                memory.writer().write_port(),
                jojobot_domain::clock::Clock::Real,
            )
            .serialised_by(memory.writer().serial())
            .capture(NewFact::about(
                scope.request().bot.clone(),
                "the first attempt wrote this",
                jiff::civil::date(2026, 11, 5),
            )),
        ),
    )
    .await
    .unwrap()
    .written()
    .unwrap();
    assert!(scope.was_spent());
    ledger
        .fill(&scope.receipt(), "first-receipt")
        .await
        .unwrap();
    let old = crate::testing::ledger_events(&pool)
        .await
        .into_iter()
        .find_map(|event| match event {
            LedgerEvent::RequestCommitted(commit) => Some(commit),
            _ => None,
        })
        .expect("the call's actual commit key is in the log");
    assert_eq!(
        seam.read(|state| state
            .request(&old.request.key)
            .and_then(|held| held.committed.as_ref())
            .and_then(|commit| commit.receipt.clone())),
        Some("first-receipt".into())
    );

    let later = old.expires_at + jiff::SignedDuration::from_secs(1);
    let mut replacement = old.clone();
    replacement.request.key.generation =
        seam.read(|state| state.generation_for(&old.request.key.actor, &old.request.key.id, later));
    replacement.request.digest = "replacement-digest".into();
    replacement.landed = "replacement-result".into();
    replacement.receipt = None;
    replacement.written_at = later;
    replacement.expires_at = later + KEPT_FOR;
    ledger
        .append(vec![LedgerEvent::RequestCommitted(replacement.clone())])
        .await
        .unwrap();
    assert_eq!(
        seam.read(|state| state
            .request(&replacement.request.key)
            .and_then(|held| held.committed.clone())),
        Some(replacement.clone())
    );

    ledger
        .fill(&scope.receipt(), "late-old-receipt")
        .await
        .unwrap();
    assert_eq!(
        seam.read(|state| state
            .request(&replacement.request.key)
            .and_then(|held| held.committed.clone())),
        Some(replacement.clone()),
        "the old call must leave the newer attempt unchanged"
    );
    ledger
        .finish(&scope.receipt(), "late-old-completion")
        .await
        .unwrap();
    assert_eq!(
        seam.read(|state| state
            .request(&replacement.request.key)
            .and_then(|held| held.committed.clone())),
        Some(replacement),
        "the old call's completion must leave the newer attempt unchanged"
    );
    store.stop().await;
}

/// A resumed call cannot spend an expired generation after its last part has
/// left the keep window.
#[tokio::test]
async fn a_late_finish_does_not_complete_an_expired_part() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::request::armed_part;

    let scratch = Scratch::new("expired-part-finish");
    let mut store = start_unhurried(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&store, "expired_part_finish")
        .await
        .unwrap();
    let written_on = jiff::civil::date(2026, 11, 5);
    let clock = |days| {
        Clock::stating(
            written_on
                .checked_add(jiff::Span::new().days(days))
                .unwrap(),
        )
    };
    let dolt = Arc::new(
        DoltMemory::open(pool.clone())
            .on_clock(clock(0))
            .journaled(),
    );
    let memory = crate::testing::TestStore::over(&pool, dolt)
        .await
        .into_folded();
    let bot = EntityId("bot:alpha".into());
    let subject = EntityId("thing:beta".into());
    for (id, name) in [(&bot, "Alpha"), (&subject, "Beta")] {
        jojobot_domain::log::claims::Writes::over_log(memory.writer().write_port(), clock(0))
            .serialised_by(memory.writer().serial())
            .add_entity(NewEntity::new(id.clone(), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let ledger = DoltRequests::new(pool.clone())
        .with_writer(memory.writer())
        .on_clock(clock(0));
    let request = Request {
        bot,
        id: RequestId::parse("expired-part").unwrap(),
        verb: "capture".into(),
        digest: "one-part".into(),
    };
    let first = Scope::new(request.clone());
    within(
        first,
        armed_part(
            "one",
            None,
            jojobot_domain::log::claims::Writes::over_log(memory.writer().write_port(), clock(0))
                .serialised_by(memory.writer().serial())
                .capture(NewFact::about(subject, "one part", written_on)),
        ),
    )
    .await
    .unwrap()
    .written()
    .unwrap();
    let parts = ledger.parts(&request.bot, &request.id).await.unwrap();
    assert_eq!(parts.len(), 1, "the real write produced one part");
    let resumed = Scope::resuming(
        request.clone(),
        parts[0].key.clone(),
        parts
            .into_iter()
            .map(|part| (part.part, part.recorded))
            .collect(),
    );
    let late = DoltRequests::new(pool.clone())
        .with_writer(memory.writer())
        .on_clock(clock(4));
    assert!(
        late.parts(&request.bot, &request.id)
            .await
            .unwrap()
            .is_empty()
    );
    late.finish(&resumed.receipt(), "late-receipt")
        .await
        .unwrap();
    assert!(
        late.lookup(&request.bot, &request.id)
            .await
            .unwrap()
            .is_none(),
        "an expired part cannot become a fresh whole receipt"
    );
    assert!(
        !crate::testing::ledger_events(&pool)
            .await
            .iter()
            .any(|event| matches!(event, LedgerEvent::RequestCompleted { .. })),
        "finish must not write a completion for an expired part"
    );
    store.stop().await;
}

/// **The key the entity rows file a handle's thing under**, the badge when it wears one:
/// what the State's answer is compared with, now that no request path reads the rows.
async fn stored_key(
    conn: &mut sqlx::MySqlConnection,
    handle: &EntityId,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT COALESCE(badge, id) FROM entity WHERE id = ?")
        .bind(handle.as_str())
        .fetch_optional(&mut *conn)
        .await
}

/// The identity a handle answers to is served from the State: with the entity
/// tables out of reach, a bot the State holds still answers its object id, and a
/// handle nothing ever wore answers `None`.
#[tokio::test]
async fn a_bots_identity_is_served_from_the_state_with_the_entity_tables_unreachable() {
    let scratch = Scratch::new("actor-state");
    let mut store = start_unhurried(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&store, "actor_state").await.unwrap();
    let dolt = std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = crate::testing::TestStore::over(&pool, dolt.clone())
        .await
        .into_folded();
    let bot = EntityId("bot:alpha".into());
    jojobot_domain::log::claims::Writes::over_log(
        memory.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial())
    .add_entity(NewEntity::new(bot.clone(), "Alpha", "fixture"))
    .await
    .unwrap()
    .written()
    .unwrap();
    let ledger = DoltRequests::new(pool.clone()).with_writer(memory.writer());
    // **The identity the bot wears is what the State resolves it to**: a write through the log
    // writes no entity row, so the table holds no key to compare with.
    let key = ledger
        .seam()
        .await
        .unwrap()
        .read_claims(|state| state.resolve(bot.as_str()).cloned())
        .expect("the State holds the bot");
    sqlx::query(
        "RENAME TABLE entity TO entity_out_of_reach, entity_former_handle TO former_out_of_reach",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(ledger.actor(&bot).await.unwrap(), Some(key));
    assert_eq!(
        ledger.actor(&EntityId("bot:lisa".into())).await.unwrap(),
        None
    );
    store.stop().await;
}

/// A thing folded into another keeps the identity it had: ledger rows stay filed
/// under the object that spent the id, and the write path reads that same
/// identity from the entity rows. The State must answer the same one.
#[tokio::test]
async fn a_folded_thing_keeps_its_own_identity_in_the_ledger() {
    let scratch = Scratch::new("actor-folded");
    let mut store = start_unhurried(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&store, "actor_folded").await.unwrap();
    let dolt = std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = crate::testing::TestStore::over(&pool, dolt.clone())
        .await
        .into_folded();
    let handles = ["person:lisa", "person:nelson", "bot:sigma"];
    for (handle, name) in handles.into_iter().zip(["Lisa", "Nelson", "Sigma"]) {
        jojobot_domain::log::claims::Writes::over_log(
            memory.writer().write_port(),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(memory.writer().serial())
        .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
        .await
        .unwrap()
        .written()
        .unwrap();
    }
    let (folded, survivor, caller) = (
        EntityId(handles[0].into()),
        EntityId(handles[1].into()),
        EntityId(handles[2].into()),
    );
    let ledger = DoltRequests::new(pool.clone()).with_writer(memory.writer());
    // **The identities the two things wore before the merge**, as the State resolves them: a
    // write through the log writes no entity row, so the table holds no key to compare with.
    let (folded_key, survivor_key) = ledger.seam().await.unwrap().read_claims(|state| {
        (
            state
                .resolve(folded.as_str())
                .cloned()
                .expect("the State holds the folded thing"),
            state
                .resolve(survivor.as_str())
                .cloned()
                .expect("the State holds the survivor"),
        )
    });
    jojobot_domain::log::claims::Writes::over_log(
        memory.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory.writer().serial())
    .merge(
        &folded,
        &survivor,
        None,
        jiff::civil::date(2026, 11, 5),
        &caller,
        None,
    )
    .await
    .unwrap();
    let seam = ledger.seam().await.unwrap();
    assert!(
        seam.read_claims(|state| state.resolve(folded.as_str()) == state.resolve(survivor.as_str())),
        "the State follows the merge, so a read that followed it would answer the survivor"
    );
    assert_ne!(folded_key, survivor_key);
    assert_eq!(ledger.actor(&folded).await.unwrap(), Some(folded_key));
    assert_eq!(ledger.actor(&survivor).await.unwrap(), Some(survivor_key));
    store.stop().await;
}
