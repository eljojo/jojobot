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

/// **A creation whose companion record is refused at admission, after its first claim was
/// admitted, takes the first claim back too.** The companion names the new work as its own
/// need, which closes a loop, and the decider refuses it only once the creation and the first
/// claim are staged. Nothing of the act is left: no batch in the log, no listed thing, no claim
/// to recall and no key to read. **Paired**: the same creation with a companion that names no
/// loop lands, and both claims and the key are read back.
#[tokio::test]
async fn a_creation_refused_at_admission_of_its_companion_takes_the_first_claim_back_too() {
    let world = a_world().await;
    thing(&world, "work:sigma", "Sigma").await;
    let before = shown(&world).await;
    let phi = EntityId("work:phi".to_string());
    let companion_needing = |need: &str| {
        let mut companion = first_claim_about(&phi, "waits on its own need");
        companion.sets.insert("depends_on".to_string());
        companion
            .fields
            .insert("depends_on".to_string(), need.to_string());
        companion
    };
    let with_companion = |need: &str| NewFact {
        also_written: vec![companion_needing(need)],
        ..first_claim_about(&phi, "a piece of work")
    };
    let refused = world
        .writes
        .add_entity_with_first_claim(
            NewEntity::new(phi.clone(), "Phi", "fixture"),
            with_companion("work:phi"),
        )
        .await
        .expect_err("a companion that needs its own thing is refused");
    assert!(
        refused.to_string().contains("work:phi"),
        "the refusal names the thing: {refused:?}"
    );
    assert_eq!(shown(&world).await, before, "no batch of the act stays");
    assert!(
        world.reads.recall(&phi).await.is_err(),
        "no claim of the refused creation can be recalled"
    );
    assert!(
        world.reads.fields(&phi).await.is_err(),
        "no key of the refused creation can be read"
    );

    world
        .writes
        .add_entity_with_first_claim(
            NewEntity::new(phi.clone(), "Phi", "fixture"),
            with_companion("work:sigma"),
        )
        .await
        .expect("a companion that names no loop is admitted")
        .written()
        .expect("not blocked");
    let claims = world.reads.recall(&phi).await.expect("recall reads");
    assert_eq!(
        claims.len(),
        2,
        "the first claim and its companion: {claims:?}"
    );
    assert_eq!(
        world.reads.fields(&phi).await.expect("fields read")["depends_on"],
        "work:sigma"
    );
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

/// A claim that carries a field, so a rollback has a retained field and a version to put back.
async fn say_with_a_field(
    world: &LogHarness,
    about: &EntityId,
    what: &str,
) -> jojobot_domain::memory::FactAddress {
    world
        .writes
        .capture(NewFact {
            fields: [("colour".into(), "red".into())].into(),
            sets: ["colour".into()].into(),
            ..first_claim_about(about, what)
        })
        .await
        .expect("capture")
        .written()
        .expect("not blocked")
        .address()
}

/// **An edit with a claim whose request id was spent leaves no claim, and no drop of a
/// thought.** The first edit lands under the id; the second, under the same id, is a conflict
/// that leaves the roster, the claims, the fields and every history as they were; a fresh
/// edit then lands. With `drop_thought` the claim replaces a thought of a bot whose room holds
/// one, so the refused edit must leave the old thought standing.
async fn refused_claimed_edit(drop_thought: bool) {
    use jojobot_domain::memory::{Edge, EdgeShape, THOUGHT_CAPACITY};
    let world = a_world().await;
    let bot = thing(&world, "bot:sigma", "Sigma").await;
    let (handle, name) = if drop_thought {
        ("bot:gamma", "Gamma")
    } else {
        ("person:lisa", "Lisa")
    };
    let subject = thing(&world, handle, name).await;
    let target = thing(&world, "person:ralph", "Ralph").await;
    if drop_thought {
        world
            .writes
            .capture(NewFact {
                fields: [(THOUGHT_CAPACITY.into(), "1".into())].into(),
                sets: [THOUGHT_CAPACITY.into()].into(),
                ..first_claim_about(&subject, "one thought at a time")
            })
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let claim = |colour: &str| NewFact {
        fields: [("colour".into(), colour.into())].into(),
        sets: ["colour".into()].into(),
        edge: drop_thought.then(|| Edge::new(EdgeShape::Connection, target.clone())),
        ..first_claim_about(&subject, "set with the edit")
    };
    let patch = |name: &str| EntityPatch {
        name: Some(name.into()),
        ..Default::default()
    };
    let under_the_id = |patch: EntityPatch, claim: NewFact| {
        let (world, subject, bot) = (&world, &subject, &bot);
        async move {
            under(
                bot,
                "claimed-edit-1",
                "update_entity",
                world.writes.update_entity_with_claim(subject, patch, claim),
            )
            .await
        }
    };
    let (edited, first) = under_the_id(patch("First edit"), claim("red"))
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(edited.name, "First edit");
    assert_eq!(world.reads.fields(&subject).await.unwrap()["colour"], "red");
    let entities = world.reads.list_entities(None).await.unwrap();
    let facts = world.reads.recall(&subject).await.unwrap();
    let fields = world.reads.fields(&subject).await.unwrap();
    let history = world.reads.history(&subject, "colour").await.unwrap();
    let entity_history = world.reads.entity_history(&subject).await.unwrap();
    let claim_history = world.reads.claim_history(&first.address()).await.unwrap();
    let mut second = claim("blue");
    if drop_thought {
        second.drop = Some(first.address());
        second.drop_because = Some("replace the old thought".into());
    }
    let refused = under_the_id(patch("Refused edit"), second)
        .await
        .unwrap_err();
    assert!(matches!(refused, MemoryError::Conflict), "{refused:?}");
    assert_eq!(
        world.reads.recall(&subject).await.unwrap(),
        facts,
        "no claim or drop survives"
    );
    assert_eq!(world.reads.fields(&subject).await.unwrap(), fields);
    assert_eq!(
        world.reads.history(&subject, "colour").await.unwrap(),
        history
    );
    assert_eq!(world.reads.list_entities(None).await.unwrap(), entities);
    assert_eq!(
        world.reads.entity_history(&subject).await.unwrap(),
        entity_history
    );
    assert_eq!(
        world.reads.claim_history(&first.address()).await.unwrap(),
        claim_history
    );
    let mut fresh = claim("green");
    if drop_thought {
        fresh.drop = Some(first.address());
        fresh.drop_because = Some("replace the old thought".into());
    }
    let (edited, _) = world
        .writes
        .update_entity_with_claim(&subject, patch("Final edit"), fresh)
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(edited.name, "Final edit");
    assert_eq!(
        world.reads.fields(&subject).await.unwrap()["colour"],
        "green"
    );
}

#[tokio::test]
async fn an_edit_refused_at_a_spent_request_leaves_no_claim_over_the_log() {
    refused_claimed_edit(false).await;
}

#[tokio::test]
async fn an_edit_refused_at_a_spent_request_restores_a_dropped_thought_over_the_log() {
    refused_claimed_edit(true).await;
}

/// What a refused composite has to leave as it was: the log's batches, the entities listed and
/// the claims State the writes were applied to.
async fn leaves_to_keep(
    world: &LogHarness,
) -> (
    (usize, Vec<jojobot_domain::memory::Entity>),
    jojobot_domain::log::claims::State,
) {
    (shown(world).await, world.read_claims(|state| state.clone()))
}

/// **A composite refused at its companion claim leaves the claims State as it was**, in each
/// act the log offers with a companion: a creation with its first claim, an entity edit and a
/// retraction. The companion is refused for a line break. **Paired**: the same act with a clean
/// companion lands and moves the State, so the equality is a refusal and not an act that never
/// ran. The log has no edit of a claim with a companion claim, so that act of the fake has no
/// form here.
#[tokio::test]
async fn every_refused_composite_leaves_the_whole_log_and_the_claims_state_as_it_was() {
    let bot = EntityId("bot:sigma".to_string());
    let bad = |subject: &EntityId| first_claim_about(subject, "noted\nover two lines");
    let good = |subject: &EntityId| first_claim_about(subject, "noted in one line");

    let world = a_world().await;
    let milhouse = EntityId("person:milhouse".to_string());
    let before = leaves_to_keep(&world).await;
    world
        .writes
        .add_entity_with_first_claim(
            NewEntity::new(milhouse.clone(), "Milhouse", "fixture"),
            bad(&milhouse),
        )
        .await
        .unwrap_err();
    assert_eq!(leaves_to_keep(&world).await, before, "a refused creation");
    world
        .writes
        .add_entity_with_first_claim(
            NewEntity::new(milhouse.clone(), "Milhouse", "fixture"),
            good(&milhouse),
        )
        .await
        .unwrap();
    assert_ne!(leaves_to_keep(&world).await.1, before.1, "the control");

    let world = a_world().await;
    let subject = thing(&world, "person:lisa", "Lisa").await;
    let rename = || EntityPatch {
        name: Some("Lisa Simpson".into()),
        ..Default::default()
    };
    let before = leaves_to_keep(&world).await;
    world
        .writes
        .update_entity_with_claim(&subject, rename(), bad(&subject))
        .await
        .unwrap_err();
    assert_eq!(
        leaves_to_keep(&world).await,
        before,
        "a refused entity edit"
    );
    world
        .writes
        .update_entity_with_claim(&subject, rename(), good(&subject))
        .await
        .unwrap();
    assert_ne!(leaves_to_keep(&world).await.1, before.1, "the control");

    let world = a_world().await;
    let subject = thing(&world, "person:nelson", "Nelson").await;
    let held = say_with_a_field(&world, &subject, "laughs at it").await;
    let before = leaves_to_keep(&world).await;
    world
        .writes
        .retract_with_claim(&held, None, day(), &bot, None, bad(&subject))
        .await
        .unwrap_err();
    assert_eq!(leaves_to_keep(&world).await, before, "a refused retraction");
    world
        .writes
        .retract_with_claim(&held, None, day(), &bot, None, good(&subject))
        .await
        .unwrap();
    assert_ne!(leaves_to_keep(&world).await.1, before.1, "the control");
}

/// A document of one section: the entity and a record that holds the section under an order,
/// as a put writes it.
async fn document_of_one_section(
    world: &LogHarness,
    handle: &str,
    name: &str,
    text: &str,
) -> EntityId {
    use jojobot_domain::memory::{document, order};
    let id = thing(world, handle, name).await;
    let sections = document::split(text).expect("the text splits");
    let orders = order::spread(None, None, sections.len()).expect("room");
    for (section, order) in sections.iter().zip(orders) {
        world
            .writes
            .capture(NewFact {
                details: (!section.body.is_empty()).then(|| section.body.clone()),
                fields: document::record_fields(section, &order),
                ..NewFact::about(id.clone(), section.first_line.clone(), day())
            })
            .await
            .expect("capture")
            .written()
            .expect("not blocked");
    }
    id
}

/// The order the section with this first line holds, as the thing serves it.
async fn order_of(world: &LogHarness, doc: &EntityId, first_line: &str) -> String {
    world
        .reads
        .recall(doc)
        .await
        .expect("recall")
        .into_iter()
        .find(|fact| fact.content == first_line)
        .and_then(|fact| {
            fact.fields
                .get(jojobot_domain::memory::document::ORDER)
                .cloned()
        })
        .unwrap_or_else(|| panic!("{doc} serves no section {first_line}"))
}

/// **A document merge that finds its request id spent writes nothing**, not even the new order
/// of the sections it was to move. **Paired**: the same merge with no id lands and does move the
/// section behind the survivor's, so the order that stayed put under the spent id is the id's
/// doing.
#[tokio::test]
async fn a_document_merge_under_a_spent_request_id_moves_no_section_over_the_log() {
    let world = a_world().await;
    let bot = thing(&world, "bot:sigma", "Sigma").await;
    let survivor = document_of_one_section(
        &world,
        "document:alpha",
        "Fryer Manual",
        "# Alpha head\n\nbody\n",
    )
    .await;
    let folded = document_of_one_section(
        &world,
        "document:beta",
        "Oven Guide",
        "# Beta head\n\nbody\n",
    )
    .await;
    let other_survivor = document_of_one_section(
        &world,
        "document:homer",
        "Cellar Log",
        "# Homer head\n\nbody\n",
    )
    .await;
    let other_folded = document_of_one_section(
        &world,
        "document:lisa",
        "Attic Notes",
        "# Lisa head\n\nbody\n",
    )
    .await;
    let under_the_id = |folded: EntityId, survivor: EntityId| {
        let (world, bot) = (&world, &bot);
        async move {
            under(
                bot,
                "merge-1",
                "merge_entities",
                world
                    .writes
                    .merge(&folded, &survivor, None, day(), bot, None),
            )
            .await
        }
    };

    under_the_id(folded.clone(), survivor.clone())
        .await
        .expect("the first merge lands");
    let before = order_of(&world, &other_folded, "# Lisa head").await;
    let refused = under_the_id(other_folded.clone(), other_survivor.clone())
        .await
        .expect_err("the id is spent, so the second merge is refused");
    assert!(matches!(refused, MemoryError::Conflict), "{refused:?}");
    assert_eq!(
        order_of(&world, &other_folded, "# Lisa head").await,
        before,
        "the refused merge moved a section"
    );

    world
        .writes
        .merge(&other_folded, &other_survivor, None, day(), &bot, None)
        .await
        .expect("a merge with no id lands");
    assert_ne!(
        order_of(&world, &other_survivor, "# Lisa head").await,
        before,
        "a landed merge places the folded section behind the survivor's"
    );
}

/// **A page follows its thing through a rename, and a newcomer at the vacated handle starts
/// with none.** The page written before the rename is served at the new handle; a different
/// thing made at the vacated handle holds no page of the thing that left it, and keeps the page
/// it writes itself.
#[tokio::test]
async fn a_page_follows_a_renamed_thing_and_the_vacated_handle_starts_empty_over_the_log() {
    let world = a_world().await;
    let doomed = thing(&world, "person:nelson", "Nelson").await;
    world
        .writes
        .set_prose(&doomed, "the first page", None)
        .await
        .expect("prose lands");
    let renamed = EntityId("person:delta".into());
    world
        .writes
        .rename_entity(
            &doomed,
            &renamed,
            None,
            jiff::civil::date(2026, 6, 4),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename is answered")
        .written()
        .expect("nothing collides with the new handle");
    let page_of = |scans: &[jojobot_domain::memory::search::DocScan], handle: &EntityId| {
        scans
            .iter()
            .find(|doc| {
                doc.entity
                    .as_ref()
                    .is_some_and(|entity| &entity.id == handle)
            })
            .map(|doc| doc.prose.clone())
    };
    assert_eq!(
        page_of(&world.reads.scan().await.expect("the scan reads"), &renamed).as_deref(),
        Some("the first page"),
        "the page follows the thing to its new handle"
    );
    // The vacated handle is screened against the former one, so the creation is refused once
    // and made again with the override its refusal offers.
    let mut second = NewEntity::new(EntityId("person:nelson".into()), "Gamma Prime", "fixture");
    let later = match world.writes.add_entity(second.clone()).await.expect("add") {
        jojobot_domain::memory::Guarded::Written(entity) => entity.id,
        jojobot_domain::memory::Guarded::Blocked {
            attempted,
            candidates,
        } => {
            second.override_token = Some(jojobot_domain::memory::guard::override_token(
                &attempted,
                &candidates,
            ));
            second.override_reason = Some("a different person at the vacated handle".into());
            world
                .writes
                .add_entity(second)
                .await
                .expect("add")
                .written()
                .expect("the override lifts the refusal")
                .id
        }
    };
    assert_eq!(
        page_of(&world.reads.scan().await.expect("the scan reads"), &later).as_deref(),
        Some(""),
        "the vacated handle holds no page of the thing that left it"
    );
    world
        .writes
        .set_prose(&later, "the second page", None)
        .await
        .expect("prose lands");
    let scans = world.reads.scan().await.expect("the scan reads");
    assert_eq!(
        page_of(&scans, &later).as_deref(),
        Some("the second page"),
        "the thing at the reused handle keeps its page"
    );
    assert_eq!(
        page_of(&scans, &renamed).as_deref(),
        Some("the first page"),
        "and the renamed thing keeps its own"
    );
}

/// A refused companion leaves the claim active; an admitted companion archives it.
#[tokio::test]
async fn an_archive_refused_at_its_companion_leaves_the_claim_active() {
    let world = a_world().await;
    let subject = thing(&world, "work:phi", "Phi").await;
    thing(&world, "work:sigma", "Sigma").await;
    let bot = EntityId("bot:sigma".into());
    let held = say_with_a_field(&world, &subject, "a piece of work").await;
    let companion = |need: &str| NewFact {
        fields: [("depends_on".into(), need.into())].into(),
        sets: ["depends_on".into()].into(),
        ..first_claim_about(&subject, "waits on its need")
    };
    let before = shown(&world).await;
    let refused = world
        .writes
        .retract_with_claim(&held, None, day(), &bot, None, companion("work:phi"))
        .await
        .expect_err("the companion closes a loop");
    assert!(refused.to_string().contains("depends_on"), "{refused:?}");
    assert!(refused.to_string().contains("work:phi"), "{refused:?}");
    assert_eq!(shown(&world).await, before, "the refusal appends nothing");
    let claims = world.reads.recall(&subject).await.unwrap();
    assert_eq!(claims.len(), 1, "{claims:?}");
    assert_eq!(claims[0].content, "a piece of work");
    assert_eq!(claims[0].status, jojobot_domain::memory::FactStatus::Active);
    assert_eq!(world.reads.fields(&subject).await.unwrap()["colour"], "red");
    world
        .writes
        .retract_with_claim(&held, None, day(), &bot, None, companion("work:sigma"))
        .await
        .unwrap()
        .written()
        .unwrap();
    let claims = world.reads.recall(&subject).await.unwrap();
    assert_eq!(claims.len(), 3, "{claims:?}");
    assert_eq!(
        claims
            .iter()
            .map(|claim| (claim.id.as_str(), claim.status))
            .collect::<Vec<_>>(),
        [
            ("f1", jojobot_domain::memory::FactStatus::Archived),
            ("f2", jojobot_domain::memory::FactStatus::Active),
            ("f3", jojobot_domain::memory::FactStatus::Active),
        ],
        "{claims:?}"
    );
    assert_eq!(claims[0].address(), held);
    assert_eq!(claims[0].content, "a piece of work");
    assert_eq!(claims[2].content, "waits on its need");
    assert_eq!(claims[1].fields["retracts"], "work:phi#f1");
    assert_eq!(
        world.reads.fields(&subject).await.unwrap()["depends_on"],
        "work:sigma"
    );
}

/// **A creation's first claim is judged by the licence as a creation.** A bot may make a
/// thing that reports to itself, and a bot neither the named manager nor above it may not.
/// Each is decided by the store over the log, under the bot's own job.
#[tokio::test]
async fn a_first_claim_is_licensed_as_a_creation_under_the_named_manager() {
    use jojobot_domain::actor::Actor;
    use jojobot_domain::log::claims::job::{test_job, within as in_job};

    let world = a_world().await;
    thing(&world, "bot:omega", "Omega").await;
    thing(&world, "bot:bart", "Bart").await;
    let create = |by: &str| {
        let sigma = EntityId("bot:sigma".into());
        let first = NewFact {
            fields: [("reports_to".into(), "bot:omega".into())].into(),
            sets: ["reports_to".into()].into(),
            ..first_claim_about(&sigma, "Placed under omega.")
        };
        in_job(
            test_job(&Actor::Bot(EntityId(by.into()))),
            world
                .writes
                .add_entity_with_first_claim(NewEntity::new(sigma, "Sigma", "fixture"), first),
        )
    };
    let beside = create("bot:bart").await;
    assert!(
        matches!(beside, Err(MemoryError::KeyNotYours { .. })),
        "a bot beside the named manager places nothing under it: {beside:?}"
    );
    let own = create("bot:omega").await;
    assert!(
        matches!(own, Ok(jojobot_domain::memory::Guarded::Written(_))),
        "the named manager makes the thing under itself: {own:?}"
    );
    assert_eq!(
        world
            .reads
            .fields(&EntityId("bot:sigma".into()))
            .await
            .unwrap()["reports_to"],
        "bot:omega"
    );
}
