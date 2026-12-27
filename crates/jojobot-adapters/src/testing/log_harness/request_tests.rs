use super::*;
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::request::{Request, RequestId, Scope, within};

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
        world
            .writes_over(world.port(), clock(days))
            .capture(build_new_fact(
                EntityId("person:lisa".into()),
                "the attempt wrote this",
                jiff::civil::date(2026, 11, 5),
            )),
    )
    .await
    .unwrap()
    .written()
    .unwrap();
    assert!(scope.spent().is_some());
    scope
}

#[tokio::test]
async fn a_late_answer_does_not_reach_a_reused_id() {
    let world = world().await;
    let first = capture(&world, request("bot:alpha"), 0).await;
    let first_key = first.spent().cloned().expect("spent");
    world
        .writes
        .keep_answer(first_key.clone(), "first-receipt".into())
        .await
        .unwrap();
    let spent = world
        .writes
        .spent(&first.request().bot, &first.request().id)
        .await
        .unwrap()
        .expect("the id is kept");
    assert_eq!(spent.receipt.as_deref(), Some("first-receipt"));

    let mut replacement = request("bot:alpha");
    replacement.digest = "replacement-digest".into();
    let newer = capture(&world, replacement, 4).await;
    assert_ne!(Some(&first_key), newer.spent());
    let late = world.writes_over(world.port(), clock(4));
    let asked = newer.request();
    let before = late.spent(&asked.bot, &asked.id).await.unwrap().unwrap();
    assert_eq!(before.request.digest, "replacement-digest");
    assert_eq!(before.receipt, None);
    late.keep_answer(first_key, "late-old-receipt".into())
        .await
        .unwrap();
    assert_eq!(
        late.spent(&asked.bot, &asked.id).await.unwrap(),
        Some(before)
    );
}

#[tokio::test]
async fn a_spent_id_stays_with_the_bot_that_spent_it_after_a_merge() {
    let world = world().await;
    let folded = EntityId("person:lisa".into());
    let survivor = EntityId("person:nelson".into());
    let scope = capture(&world, request(&folded.0), 0).await;
    let original = scope.spent().cloned().expect("spent").actor;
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
    let id = &scope.request().id;
    let found = async |bot: &str| {
        let bot = EntityId(bot.into());
        world.writes.spent(&bot, id).await.unwrap()
    };
    assert!(found(&folded.0).await.is_some());
    assert!(found(&survivor.0).await.is_none());
    assert!(found("bot:lisa").await.is_none());
}
