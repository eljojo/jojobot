use super::*;
use jojobot_domain::log::{LogStore, Position};
use jojobot_domain::memory::{EntityId, NewEntity, NewFact};
use jojobot_domain::request::{Request, RequestId, Scope, armed, armed_part, within};

fn clock(days: i8) -> Clock {
    Clock::stating(
        jiff::civil::date(2026, 11, 5)
            .checked_add(jiff::Span::new().days(days))
            .unwrap(),
    )
}

async fn world() -> LogHarness {
    let world = LogHarness::boot_at(clock(0), &Provisions::default(), &[]).await;
    for (handle, name) in [
        ("bot:alpha", "Alpha"),
        ("person:lisa", "Lisa"),
        ("person:nelson", "Nelson"),
    ] {
        world
            .writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    world
}

fn request(bot: &str) -> Request {
    Request {
        bot: EntityId(bot.into()),
        id: RequestId::parse("alpha").unwrap(),
        verb: "capture".into(),
        digest: "first-digest".into(),
    }
}

async fn capture(world: &LogHarness, request: Request, days: i8) -> Arc<Scope> {
    let scope = Scope::new(request);
    within(
        scope.clone(),
        armed(
            world
                .writes_over(world.port(), clock(days))
                .capture(NewFact::about(
                    EntityId("person:lisa".into()),
                    "the attempt wrote this",
                    jiff::civil::date(2026, 11, 5),
                )),
        ),
    )
    .await
    .unwrap()
    .written()
    .unwrap();
    assert!(scope.was_spent());
    scope
}

#[tokio::test]
async fn the_ledger_handle_keeps_a_late_fill_and_finish_off_a_reused_id() {
    let world = world().await;
    let ledger = world.requests();
    let first = capture(&world, request("bot:alpha"), 0).await;
    ledger
        .fill(&first.receipt(), "first-receipt")
        .await
        .unwrap();
    assert_eq!(
        ledger
            .lookup(&first.request().bot, &first.request().id)
            .await
            .unwrap()
            .unwrap()
            .receipt
            .as_deref(),
        Some("first-receipt")
    );
    let mut replacement = request("bot:alpha");
    replacement.digest = "replacement-digest".into();
    let newer = capture(&world, replacement, 4).await;
    assert_ne!(first.receipt().key, newer.receipt().key);
    let late = (*ledger).clone().on_clock(clock(4));
    let before = late
        .lookup(&newer.request().bot, &newer.request().id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(before.digest, "replacement-digest");
    assert_eq!(before.receipt, None);
    ledger
        .fill(&first.receipt(), "late-old-receipt")
        .await
        .unwrap();
    ledger
        .finish(&first.receipt(), "late-old-completion")
        .await
        .unwrap();
    assert_eq!(
        late.lookup(&newer.request().bot, &newer.request().id)
            .await
            .unwrap(),
        Some(before)
    );
}

#[tokio::test]
async fn the_ledger_handle_appends_nothing_when_a_resumed_part_expired() {
    let world = world().await;
    let ledger = world.requests();
    let request = request("bot:alpha");
    let scope = Scope::new(request.clone());
    within(
        scope.clone(),
        armed_part(
            "one",
            None,
            world.writes.capture(NewFact::about(
                EntityId("person:lisa".into()),
                "one part",
                jiff::civil::date(2026, 11, 5),
            )),
        ),
    )
    .await
    .unwrap()
    .written()
    .unwrap();
    let parts = ledger.parts(&request.bot, &request.id).await.unwrap();
    assert_eq!(parts.len(), 1);
    let resumed = Scope::resuming(
        request.clone(),
        parts[0].key.clone(),
        parts
            .into_iter()
            .map(|part| (part.part, part.recorded))
            .collect(),
    );
    let late = (*ledger).clone().on_clock(clock(4));
    assert!(
        late.parts(&request.bot, &request.id)
            .await
            .unwrap()
            .is_empty()
    );
    let log = world.log.as_ref().unwrap();
    let before = log.read_from(Position(0), 1024).await.unwrap();
    late.finish(&resumed.receipt(), "late-receipt")
        .await
        .unwrap();
    assert!(
        late.lookup(&request.bot, &request.id)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(log.read_from(Position(0), 1024).await.unwrap(), before);
}

#[tokio::test]
async fn the_ledger_handle_reads_the_original_spenders_identity_after_a_merge() {
    let world = world().await;
    let ledger = world.requests();
    let folded = EntityId("person:lisa".into());
    let survivor = EntityId("person:nelson".into());
    let scope = capture(&world, request(&folded.0), 0).await;
    let original = scope.receipt().key.unwrap().actor;
    let survivor_key = world
        .read_claims(|state| state.resolve(&survivor.0).cloned())
        .unwrap();
    assert_ne!(original, survivor_key);
    world
        .writes
        .merge(
            &folded,
            &survivor,
            None,
            jiff::civil::date(2026, 11, 5),
            &EntityId("bot:alpha".into()),
            None,
        )
        .await
        .unwrap();
    assert!(world.read_claims(|state| state.resolve(&folded.0) == state.resolve(&survivor.0)));
    assert_eq!(
        world.read_claims(|state| state.wearer_of(&folded.0).cloned()),
        Some(original)
    );
    assert_eq!(
        world.read_claims(|state| state.wearer_of(&survivor.0).cloned()),
        Some(survivor_key)
    );
    assert!(
        ledger
            .lookup(&folded, &scope.request().id)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        ledger
            .lookup(&survivor, &scope.request().id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        ledger
            .lookup(&EntityId("bot:lisa".into()), &scope.request().id)
            .await
            .unwrap()
            .is_none()
    );
}
