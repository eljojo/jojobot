//! **What the claims State holds after a write, asserted against values the case states.** A key
//! the claims of a thing wrote holds the newest write's value, its moment and its backer, through
//! a rewrite, a merge, a clear and a retraction. The bot that wrote is the actor of every write of
//! a claim with no session to say so. A composite refused at a companion claim about another thing
//! leaves the State as it was. A bare name under a narrowed reference key is refused, and a
//! handle is stored and found from its target. A prose written under a handle follows its thing
//! through two renames.

use jojobot_domain::memory::types::{DeclaredType, Field};
use jojobot_domain::memory::{
    EntityId, EntityKind, EntityPatch, Fact, FactAddress, FactPatch, MemoryError, NewEntity,
    NewFact, Override, Provenance,
};

use crate::testing::log_harness::LogHarness;

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 9, 1)
}

async fn a_world() -> LogHarness {
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    LogHarness::boot(&Default::default(), &shipped).await
}

async fn add_thing(world: &LogHarness, who: &EntityId, name: &str) {
    world
        .writes
        .add_entity(NewEntity::new(who.clone(), name, "fixture"))
        .await
        .expect("add")
        .written()
        .expect("written");
}

/// A claim of `about` that says `what` and keeps `kept`, as a guess.
fn said(about: &EntityId, what: &str, kept: &[(&str, &str)]) -> NewFact {
    let mut fact = NewFact::about(about.clone(), what, day());
    fact.provenance = Provenance::Inference;
    fact.fields = kept
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    fact.sets = fact.fields.keys().cloned().collect();
    fact
}

async fn captured(world: &LogHarness, fact: NewFact) -> FactAddress {
    world
        .writes
        .capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("not blocked")
        .address()
}

async fn rewritten(world: &LogHarness, at: &FactAddress, mood: &str, bot: &EntityId) {
    world
        .writes
        .update_fact(
            at,
            FactPatch {
                fields: [("mood".to_string(), mood.to_string())].into(),
                sets: ["mood".to_string()].into(),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            bot,
        )
        .await
        .expect("the claim is rewritten")
        .written()
        .expect("not blocked");
}

/// **A claim written twice holds what its last write set**: the value, the moment of the write
/// that holds each key, and the record that backs it. The rewrite changes one key and leaves the
/// other where the first write put it.
#[tokio::test]
async fn a_claim_written_twice_holds_what_its_last_write_set() {
    let world = a_world().await;
    let homer = EntityId("person:homer".into());
    add_thing(&world, &homer, "Homer").await;
    let made = captured(
        &world,
        said(
            &homer,
            "eats donuts",
            &[("mood", "happy"), ("hair", "none")],
        ),
    )
    .await;
    world
        .writes
        .update_fact(
            &made,
            FactPatch {
                content: Some("eats donuts daily".into()),
                fields: [("mood".to_string(), "grumpy".to_string())].into(),
                sets: ["mood".to_string()].into(),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("the claim is rewritten")
        .written()
        .expect("not blocked");

    let held = world.reads.fields(&homer).await.expect("the values");
    assert_eq!(held["mood"], "grumpy");
    assert_eq!(held["hair"], "none");
    let ages = world.reads.field_ages(&homer).await.expect("the ages").keys;
    assert!(
        ages["mood"] >= ages["hair"],
        "the rewritten key was taken in after the one it left alone: {ages:?}"
    );
    let backing = world.reads.backing(&homer).await.expect("the backing");
    assert_eq!(backing["mood"].fact, made.local, "{backing:?}");
    assert_eq!(backing["hair"].fact, made.local, "{backing:?}");
}

/// **A merge and the writes after it**: the folded thing's writes take their places among the
/// survivor's, the survivor's own writes move on, and a write after the merge to a claim of
/// either side lands where it is served.
#[tokio::test]
async fn a_merge_and_the_writes_after_it_hold_the_newest_write_of_each_key() {
    let world = a_world().await;
    let homer = EntityId("person:homer".into());
    let marge = EntityId("person:marge".into());
    let sigma = EntityId("bot:sigma".into());
    for (who, name) in [(&homer, "Homer"), (&marge, "Marge")] {
        add_thing(&world, who, name).await;
    }
    // Marge's write falls between Homer's two, so the merge places it between them and moves
    // Homer's later write on.
    let _happy = captured(&world, said(&homer, "eats donuts", &[("mood", "happy")])).await;
    let calm = captured(
        &world,
        said(
            &marge,
            "keeps the house",
            &[("mood", "calm"), ("hat", "red")],
        ),
    )
    .await;
    let grumpy = captured(&world, said(&homer, "is grumpy", &[("mood", "grumpy")])).await;
    world
        .writes
        .merge(
            &marge,
            &homer,
            Some("filed twice"),
            jiff::civil::date(2026, 9, 3),
            &sigma,
            Some("run-a"),
        )
        .await
        .expect("the fold lands");

    let held = world.reads.fields(&homer).await.expect("the values");
    assert_eq!(held["mood"], "grumpy");
    assert_eq!(
        held["hat"], "red",
        "the survivor holds a key only the fold held"
    );
    let backing = world.reads.backing(&homer).await.expect("the backing");
    assert_eq!(backing["mood"].fact, grumpy.local, "{backing:?}");

    // Both sides' claims are written again after the merge; the moved claim is named by the id
    // the merge gave it.
    let moved = world
        .reads
        .merge_events(None)
        .await
        .expect("the merge events")
        .into_iter()
        .flat_map(|event| event.claims)
        .find(|(was, _)| *was == calm.local)
        .map(|(_, now)| now)
        .expect("the merge mapped the claim");
    rewritten(&world, &grumpy, "restless", &sigma).await;
    assert_eq!(
        world.reads.fields(&homer).await.expect("the values")["mood"],
        "restless"
    );
    rewritten(
        &world,
        &FactAddress::new(homer.clone(), moved.clone()),
        "serene",
        &sigma,
    )
    .await;
    let held = world.reads.fields(&homer).await.expect("the values");
    assert_eq!(held["mood"], "serene", "the newest write holds the key");
    let backing = world.reads.backing(&homer).await.expect("the backing");
    assert_eq!(backing["mood"].fact, moved, "{backing:?}");
}

/// **A clear and a retraction**: a clear sent to a claim that does not hold the key leaves the
/// value, one sent to the holder takes the key off and nothing older returns, and a retracted
/// claim's writes stop counting.
#[tokio::test]
async fn a_clear_and_a_retraction_leave_the_key_the_newest_live_write_holds() {
    let world = a_world().await;
    let homer = EntityId("person:homer".into());
    let sigma = EntityId("bot:sigma".into());
    add_thing(&world, &homer, "Homer").await;
    let clear = |at: FactAddress| {
        let (world, sigma) = (&world, sigma.clone());
        async move {
            world
                .writes
                .update_fact(
                    &at,
                    FactPatch {
                        clear_fields: vec!["mood".to_string()],
                        provenance: Some(Provenance::Inference),
                        ..Default::default()
                    },
                    &sigma,
                )
                .await
                .expect("the clear lands")
                .written()
                .expect("not blocked");
        }
    };
    let held = || async { world.reads.fields(&homer).await.expect("the values") };
    let older = captured(&world, said(&homer, "felt content", &[("mood", "content")])).await;
    let newer = captured(&world, said(&homer, "felt queasy", &[("mood", "queasy")])).await;

    clear(older).await;
    assert_eq!(held().await["mood"], "queasy");
    clear(newer).await;
    assert!(!held().await.contains_key("mood"));

    // A retracted claim's writes stop counting.
    let retracted = captured(&world, said(&homer, "felt giddy", &[("mood", "giddy")])).await;
    assert_eq!(held().await["mood"], "giddy");
    assert_eq!(
        world.reads.backing(&homer).await.expect("backing")["mood"].fact,
        retracted.local
    );
    world
        .writes
        .retract(
            &retracted,
            Some("a mistake"),
            jiff::civil::date(2026, 9, 5),
            &sigma,
            None,
        )
        .await
        .expect("the claim is retracted");
    assert!(!held().await.contains_key("mood"));
    assert!(
        !world
            .reads
            .backing(&homer)
            .await
            .expect("backing")
            .contains_key("mood")
    );
}

/// The bot of every write of every claim of `home`, as the claim histories serve them.
async fn writers_of(world: &LogHarness, home: &EntityId) -> Vec<Vec<Option<EntityId>>> {
    let mut writers = Vec::new();
    for fact in world.reads.recall(home).await.expect("the claims") {
        let history = world
            .reads
            .claim_history(&fact.address())
            .await
            .expect("the history");
        writers.push(history.iter().map(|write| write.bot.clone()).collect());
    }
    writers
}

/// **The bot that wrote is the actor of every write of a claim**, with no session to say so: a
/// capture, an update and a retraction each name their bot, and so does the record of the
/// retraction.
#[tokio::test]
async fn the_bot_that_wrote_is_the_actor_of_every_claim_write() {
    let world = a_world().await;
    let homer = EntityId("person:homer".into());
    let sigma = EntityId("bot:sigma".into());
    add_thing(&world, &homer, "Homer").await;
    let mut fact = said(&homer, "felt giddy", &[]);
    fact.written_by_bot = Some(sigma.clone());
    let made = captured(&world, fact).await;
    world
        .writes
        .update_fact(
            &made,
            FactPatch {
                content: Some("felt giddy all day".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &sigma,
        )
        .await
        .expect("the claim is rewritten")
        .written()
        .expect("not blocked");
    world
        .writes
        .retract(
            &made,
            Some("a mistake"),
            jiff::civil::date(2026, 9, 5),
            &sigma,
            None,
        )
        .await
        .expect("the claim is retracted");

    let writers = writers_of(&world, &homer).await;
    assert_eq!(
        writers.len(),
        2,
        "the claim and the record of its retraction"
    );
    for history in writers {
        assert!(!history.is_empty());
        assert!(
            history.iter().all(|bot| *bot == Some(sigma.clone())),
            "every write names its bot: {history:?}"
        );
    }
}

/// **The bot that merged is the actor of the claim the merge writes**, with no session to say so:
/// the record of the fold names it, and so does every write of every record on the survivor.
#[tokio::test]
async fn the_bot_that_merged_is_the_actor_of_the_claim_the_merge_writes() {
    let world = a_world().await;
    let homer = EntityId("person:homer".into());
    let marge = EntityId("person:marge".into());
    let sigma = EntityId("bot:sigma".into());
    for (who, name) in [(&homer, "Homer"), (&marge, "Marge")] {
        add_thing(&world, who, name).await;
        let mut fact = said(who, "keeps the house", &[]);
        fact.written_by_bot = Some(sigma.clone());
        captured(&world, fact).await;
    }
    world
        .writes
        .merge(
            &marge,
            &homer,
            Some("filed twice"),
            jiff::civil::date(2026, 9, 3),
            &sigma,
            None,
        )
        .await
        .expect("the fold lands");

    let writers = writers_of(&world, &homer).await;
    assert_eq!(
        writers.len(),
        3,
        "Homer's claim, Marge's claim and the record of the fold"
    );
    for history in writers {
        assert!(!history.is_empty());
        assert!(
            history.iter().all(|bot| *bot == Some(sigma.clone())),
            "every write names its bot: {history:?}"
        );
    }
}

/// **A composite refused leaves the claims State as it was.** An edit or a retraction whose
/// companion claim is about another thing than the claim it goes with is refused, and the State
/// never holds a revision or a taking-back the log does not.
#[tokio::test]
async fn a_composite_with_a_companion_about_another_thing_leaves_the_claims_state_as_it_was() {
    let world = a_world().await;
    let homer = EntityId("person:homer".into());
    let lisa = EntityId("person:lisa".into());
    add_thing(&world, &homer, "Homer").await;
    let address = captured(&world, said(&homer, "likes donuts", &[("mood", "calm")])).await;
    add_thing(&world, &lisa, "Lisa").await;
    let before = world.read_claims(|state| state.clone());
    let malformed = || {
        NewFact::about(
            lisa.clone(),
            "plays the saxophone",
            jiff::civil::date(2026, 9, 2),
        )
    };

    let refused = world
        .writes
        .retract_with_claim(
            &address,
            Some("never true"),
            jiff::civil::date(2026, 9, 2),
            &homer,
            None,
            malformed(),
        )
        .await;
    assert!(
        refused.is_err(),
        "the companion about another thing refuses the retraction"
    );
    assert_eq!(
        world.read_claims(|state| state.clone()),
        before,
        "the refused retraction left its taking-back in the State"
    );

    let refused = world
        .writes
        .update_entity_with_claim(
            &homer,
            EntityPatch {
                name: Some("Homer J".into()),
                ..Default::default()
            },
            malformed(),
        )
        .await;
    assert!(
        refused.is_err(),
        "the companion about another thing refuses the edit"
    );
    assert_eq!(
        world.read_claims(|state| state.clone()),
        before,
        "the refused edit left its revision in the State"
    );
}

/// **A bare name under a key that points at one kind is refused with the handle it needs**, and
/// nothing is written; the full handle lands, is read back as written and is found from its
/// target.
#[tokio::test]
async fn a_bare_line_name_is_refused_over_the_log() {
    let world = a_world().await;
    world
        .writes
        .declare_type(
            DeclaredType::new(
                "dispatch",
                vec![Field::pointing_at("line", EntityKind::BOT)],
            ),
            None,
        )
        .await
        .expect("declare line");
    let work = EntityId("work:alpha-queue".into());
    let bot = EntityId("bot:gamma".into());
    for (id, name) in [(&work, "Alpha"), (&bot, "Gamma")] {
        add_thing(&world, id, name).await;
    }
    let line = |value: &str| {
        let mut fact = NewFact::about(work.clone(), "assigned a line", day());
        fact.fields.insert("line".into(), value.into());
        fact.sets.insert("line".into());
        fact
    };
    let refused = world
        .writes
        .capture(line("dev7"))
        .await
        .expect_err("a bare name needs a full handle");
    assert!(
        matches!(&refused, MemoryError::InvalidFact(_)),
        "{refused:?}"
    );
    assert!(
        refused
            .to_string()
            .contains(&format!("{}:dev7", EntityKind::BOT.as_token())),
        "{refused}"
    );
    assert!(refused.to_string().contains("line"), "{refused}");
    assert!(world.reads.recall(&work).await.expect("records").is_empty());
    assert!(
        !world
            .reads
            .fields(&work)
            .await
            .expect("fields")
            .contains_key("line")
    );
    let captured = world
        .writes
        .capture(line(bot.as_str()))
        .await
        .expect("capture")
        .written()
        .expect("the handle lands");
    assert_eq!(captured.fields["line"], bot.as_str());
    assert_eq!(
        world.reads.fields(&work).await.expect("fields")["line"],
        bot.as_str()
    );
    assert_eq!(
        world
            .reads
            .referring_to(&bot)
            .await
            .expect("links")
            .iter()
            .map(Fact::address)
            .collect::<Vec<_>>(),
        vec![captured.address()]
    );
}

/// **A page is the thing's, so a rename keeps it** under the new handle, and a write made after
/// finds it; a page written under the new handle moves with the next rename, and a write after
/// that still finds it.
#[tokio::test]
async fn a_page_survives_two_renames_and_the_writes_after_each() {
    let world = a_world().await;
    let homer = EntityId("person:homer".into());
    add_thing(&world, &homer, "Homer").await;
    let prose_of = |spelling: &'static str| {
        let world = &world;
        async move {
            world
                .reads
                .scan_entity(&EntityId(spelling.into()))
                .await
                .expect("the scan reads")
                .map(|scan| scan.prose)
        }
    };
    world
        .writes
        .set_prose(&homer, "A line of prose.", None)
        .await
        .expect("the prose lands");
    assert_eq!(
        prose_of("person:homer").await.as_deref(),
        Some("A line of prose.")
    );

    let marge = EntityId("person:marge".into());
    world
        .writes
        .rename_entity(
            &homer,
            &marge,
            None,
            jiff::civil::date(2026, 8, 2),
            Override::none(),
            None,
        )
        .await
        .expect("the rename lands");
    assert_eq!(
        prose_of("person:marge").await.as_deref(),
        Some("A line of prose."),
        "the rename dropped the prose"
    );
    world
        .writes
        .update_entity(
            &marge,
            EntityPatch {
                name: Some("Marge B".into()),
                ..EntityPatch::default()
            },
        )
        .await
        .expect("the edit after the rename lands");
    assert_eq!(
        prose_of("person:marge").await.as_deref(),
        Some("A line of prose."),
        "a write after the rename dropped the prose"
    );

    world
        .writes
        .set_prose(&marge, "Another line.", None)
        .await
        .expect("the prose lands under the new handle");
    let lisa = EntityId("person:lisa".into());
    world
        .writes
        .rename_entity(
            &marge,
            &lisa,
            None,
            jiff::civil::date(2026, 8, 3),
            Override::none(),
            None,
        )
        .await
        .expect("the second rename lands");
    assert_eq!(
        prose_of("person:lisa").await.as_deref(),
        Some("Another line."),
        "the second rename dropped the prose written after the first"
    );
    world
        .writes
        .update_entity(
            &lisa,
            EntityPatch {
                name: Some("Lisa S".into()),
                ..EntityPatch::default()
            },
        )
        .await
        .expect("the edit after the second rename lands");
    assert_eq!(
        prose_of("person:lisa").await.as_deref(),
        Some("Another line."),
        "a write after the second rename dropped the prose"
    );
}
