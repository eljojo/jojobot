//! **A write that is refused leaves the store as it was, over the log.** A creation refused at
//! its first claim or its companion record appends nothing. A creation or a merge sent under a
//! request id that is already spent is a conflict that appends nothing. A composite claim of
//! the engine is written without the public capture check, and a public capture still faces it.

use jojobot_domain::log::{LogStore, Position};
use jojobot_domain::memory::{EntityId, EntityPatch, MemoryError, NewEntity, NewFact};
use jojobot_domain::request::{Request, RequestId, Scope, armed, digest_of, within};

use crate::testing::log_harness::LogHarness;

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 6, 2)
}

async fn a_world() -> LogHarness {
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    LogHarness::boot(&Default::default(), &shipped).await
}

async fn thing(world: &LogHarness, handle: &str, name: &str) -> EntityId {
    let id = EntityId(handle.to_string());
    world
        .writes
        .add_entity(NewEntity::new(id.clone(), name, "fixture"))
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    id
}

/// What a store shows of what was written: the batches the log holds and the entities listed.
async fn shown(world: &LogHarness) -> (usize, Vec<jojobot_domain::memory::Entity>) {
    let batches = world
        .log()
        .read_from(Position(0), 10_000)
        .await
        .expect("the log reads")
        .len();
    (batches, world.reads.list_entities(None).await.unwrap())
}

fn first_claim_about(subject: &EntityId, what: &str) -> NewFact {
    NewFact::about(subject.clone(), what, day())
}

/// **A composite claim is written without the public capture check, and a public capture still
/// faces it.** An edit with a claim that carries the engine's marker lands when the engine
/// sends it, inside the engine's job or with no job at all; sent as the operator, through the
/// composite or through `capture`, it is refused for the marker, and an ordinary capture beside
/// it still lands.
#[tokio::test]
async fn a_composite_claim_bypasses_the_public_capture_checks_over_the_log() {
    use jojobot_domain::log::claims::job::{test_job, within as in_job};

    for with_job in [true, false] {
        let engine = jojobot_domain::actor::Actor::System("review".into());
        let world = a_world().await;
        let subject = thing(&world, "person:milhouse", "Milhouse").await;
        let claim = NewFact {
            fields: jojobot_domain::memory::review::settings_fields(
                [("colour".into(), "red".into())].into(),
            ),
            sets: ["colour".into()].into(),
            ..first_claim_about(&subject, "Set colour on the thing.")
        };
        let write = world.writes.update_entity_with_claim(
            &subject,
            EntityPatch {
                name: Some("Milhouse".into()),
                ..Default::default()
            },
            claim.clone(),
        );
        let written = if with_job {
            in_job(test_job(&engine), write).await
        } else {
            write.await
        }
        .expect("the composite writes its engine-labelled claim")
        .written()
        .expect("the edit is not blocked")
        .1;
        assert_eq!(written.fields["settings_record"], "true");
        assert_eq!(world.reads.recall(&subject).await.unwrap(), vec![written]);
        assert_eq!(world.reads.fields(&subject).await.unwrap()["colour"], "red");

        let as_operator = in_job(
            test_job(&jojobot_domain::actor::Actor::Operator),
            world
                .writes
                .update_entity_with_claim(&subject, EntityPatch::default(), claim.clone()),
        )
        .await;
        assert!(
            matches!(as_operator, Err(MemoryError::InvalidFact(ref words)) if words.contains("settings_record")),
            "the marker is the engine's, also through the composite: {as_operator:?}"
        );
        let public = in_job(
            test_job(&jojobot_domain::actor::Actor::Operator),
            world.writes.capture(claim),
        )
        .await;
        assert!(
            matches!(public, Err(MemoryError::InvalidFact(ref words)) if words.contains("settings_record")),
            "a public capture must still face the check: {public:?}"
        );
        world
            .writes
            .capture(first_claim_about(
                &subject,
                "A public claim after the composite.",
            ))
            .await
            .expect("an ordinary capture lands")
            .written()
            .expect("not blocked");
    }
}

/// **A creation refused at its first claim leaves nothing.** The first claim is refused for a
/// line break in its text; the log holds the batches it held, the entity is absent.
/// **Paired**: the same creation with a clean first claim lands and its claim is readable.
#[tokio::test]
async fn a_creation_refused_at_its_first_claim_leaves_the_log_as_it_was() {
    let world = a_world().await;
    let before = shown(&world).await;
    let milhouse = EntityId("person:milhouse".to_string());
    let refused = world
        .writes
        .add_entity_with_first_claim(
            NewEntity::new(milhouse.clone(), "Milhouse", "fixture"),
            first_claim_about(&milhouse, "wears glasses\nand a scarf"),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(refused, MemoryError::InvalidFact(_)),
        "{refused:?}"
    );
    assert_eq!(shown(&world).await, before, "nothing of the creation stays");
    let (entity, fact) = world
        .writes
        .add_entity_with_first_claim(
            NewEntity::new(milhouse.clone(), "Milhouse", "fixture"),
            first_claim_about(&milhouse, "wears glasses"),
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(entity.id, milhouse);
    assert_eq!(world.reads.recall(&milhouse).await.unwrap(), vec![fact]);
}

/// **A creation whose companion record is refused after the first claim was decided leaves
/// nothing**: not the entity, and not the first claim. The companion is refused for a line
/// break. **Paired**: with a clean companion both records are readable.
#[tokio::test]
async fn a_creation_refused_at_a_companion_record_leaves_the_log_as_it_was() {
    let world = a_world().await;
    let before = shown(&world).await;
    let milhouse = EntityId("person:milhouse".to_string());
    let with_companion = |companion: &str| NewFact {
        also_written: vec![first_claim_about(&milhouse, companion)],
        ..first_claim_about(&milhouse, "wears glasses")
    };
    let refused = world
        .writes
        .add_entity_with_first_claim(
            NewEntity::new(milhouse.clone(), "Milhouse", "fixture"),
            with_companion("noted\nover two lines"),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(refused, MemoryError::InvalidFact(_)),
        "{refused:?}"
    );
    assert_eq!(shown(&world).await, before, "no write of the act stays");
    world
        .writes
        .add_entity_with_first_claim(
            NewEntity::new(milhouse.clone(), "Milhouse", "fixture"),
            with_companion("noted in one line"),
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(world.reads.recall(&milhouse).await.unwrap().len(), 2);
}

/// `act` under a request of `bot` with the id `id`, as a call of a served verb is.
async fn under<T>(
    bot: &EntityId,
    id: &str,
    verb: &str,
    act: impl std::future::Future<Output = T>,
) -> T {
    let scope = Scope::new(Request {
        bot: bot.clone(),
        id: RequestId::parse(id).expect("a good id"),
        verb: verb.into(),
        digest: digest_of("{}"),
    });
    within(scope, armed(act)).await
}

/// **A creation whose request id was spent by another call leaves nothing.** The id is spent
/// by a first creation; the second, under the same id, is a conflict, and the log shows what it
/// showed after the first.
#[tokio::test]
async fn a_creation_refused_at_the_spend_of_its_request_leaves_the_log_as_it_was() {
    let world = a_world().await;
    let bot = thing(&world, "bot:sigma", "Sigma").await;
    let creation = |slug: &'static str| {
        let world = &world;
        let bot = bot.clone();
        let id = EntityId(format!("person:{slug}"));
        async move {
            under(
                &bot,
                "creation-1",
                "add_entity",
                world.writes.add_entity_with_first_claim(
                    NewEntity::new(id.clone(), slug, "fixture"),
                    first_claim_about(&id, "was here"),
                ),
            )
            .await
        }
    };
    creation("milhouse").await.unwrap().written().unwrap();
    let after_the_first = shown(&world).await;
    let refused = creation("nelson").await.unwrap_err();
    assert!(matches!(refused, MemoryError::Conflict), "{refused:?}");
    assert_eq!(shown(&world).await, after_the_first);
}

/// **Two merges under one request id leave one event.** The first spends the id and lands; the
/// second finds it spent and is refused, and the log holds nothing of it. **Paired**: without
/// an id a merge into the same survivor lands, so the refusal is about the id.
#[tokio::test]
async fn two_merges_under_one_request_id_leave_one_event_over_the_log() {
    let world = a_world().await;
    let bot = thing(&world, "bot:sigma", "Sigma").await;
    let survivor = thing(&world, "person:lisa", "Lisa").await;
    let first = thing(&world, "person:nelson", "Nelson").await;
    let second = thing(&world, "person:milhouse", "Milhouse").await;
    let third = thing(&world, "person:ralph", "Ralph").await;
    let under_the_id = |folded: EntityId| {
        let world = &world;
        let survivor = survivor.clone();
        let bot = bot.clone();
        async move {
            under(
                &bot.clone(),
                "merge-1",
                "merge_entities",
                world
                    .writes
                    .merge(&folded, &survivor, None, day(), &bot, None),
            )
            .await
        }
    };

    under_the_id(first.clone())
        .await
        .expect("the first merge lands");
    let refused = under_the_id(second.clone())
        .await
        .expect_err("the id is spent, so the second merge is refused");
    assert!(matches!(refused, MemoryError::Conflict), "{refused:?}");

    let events = world
        .reads
        .merge_events(Some(&survivor))
        .await
        .expect("the events read");
    assert_eq!(events.len(), 1, "one event: {events:?}");
    assert_eq!(events[0].folded, first);
    let rows = world.reads.list_entities(None).await.expect("lists");
    assert!(
        rows.iter()
            .any(|e| e.id == second && e.merged_into.is_none()),
        "the refused merge folded nothing"
    );
    world
        .writes
        .merge(&third, &survivor, None, day(), &bot, None)
        .await
        .expect("a merge with no id lands");
    assert_eq!(
        world
            .reads
            .merge_events(Some(&survivor))
            .await
            .expect("the events read")
            .len(),
        2
    );
}
