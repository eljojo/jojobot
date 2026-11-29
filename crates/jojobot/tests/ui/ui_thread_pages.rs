use crate::html_assertions::{element, place};
use crate::support;
use crate::support::ui_board::*;
use crate::support::{browser, log_in, spawn_idp};
use crate::ui_views::{memory_with_a_kitchen_thread, put_entity};
use jiff::civil::Date;
use jojobot_domain::memory::{EntityId, NewEntity, NewFact};

#[tokio::test]
async fn a_threads_page_puts_its_standing_decisions_first_and_then_its_own_claims() {
    let board = memory_with_a_kitchen_thread().await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let thread = read_text(&client, addr, "/thread:simpson-kitchen/", &cookie).await;

    // The standing decisions, each with what it says; the replaced one is not.
    let decisions = element(&thread, "decisions", "section");
    for (handle, said) in [
        ("decision:cabinets-oak", "The cabinets are oak, not pine"),
        ("decision:floor-tile", "The floor is slate tile, not vinyl"),
    ] {
        assert!(
            decisions.contains(&format!("href=\"/thread:simpson-kitchen/{handle}/\""))
                && decisions.contains(said),
            "{handle} stands: {decisions}"
        );
    }
    assert!(!decisions.contains("paint-cream"), "{decisions}");
    // They come before the thread's own claims.
    assert!(
        place(&thread, "id=\"decisions\"") < place(&thread, "<h2>Facts</h2>"),
        "{thread}"
    );
    // Its own claims follow, all of them: a thread is bounded by its own ceiling.
    let facts = &thread[thread.find("<h2>Facts</h2>").expect("the claims")..];
    for finding in 1..=3 {
        assert!(facts.contains(&format!("finding {finding}:")), "{facts}");
    }
    ct.cancel();
}

/// A thread with two claims on different days and a third that was taken back.
async fn board_with_a_dated_thread() -> LogBoard {
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    put_entity(
        memory,
        EntityId("thread:simpson-kitchen".into()),
        "The kitchen",
        "the fixture roster",
    )
    .await;
    for (said, day) in [
        ("The supplier quoted six weeks", Date::constant(2026, 3, 8)),
        (
            "The supplier moved to four weeks",
            Date::constant(2026, 3, 12),
        ),
    ] {
        memory
            .capture(NewFact::about(
                EntityId("thread:simpson-kitchen".into()),
                said,
                day,
            ))
            .await
            .expect("the claim is written");
    }
    let withdrawn = memory
        .capture(NewFact::about(
            EntityId("thread:simpson-kitchen".into()),
            "The supplier never answered",
            Date::constant(2026, 3, 15),
        ))
        .await
        .expect("the claim is written")
        .written()
        .expect("nothing on this board collides with it");
    memory
        .update_fact(
            &withdrawn.address(),
            jojobot_domain::memory::FactPatch {
                status: Some(jojobot_domain::memory::FactStatus::Archived),
                ..Default::default()
            },
            &EntityId("person:alpha".into()),
        )
        .await
        .expect("the claim is archived");
    // Something under the thread that is not a decision, and a decision whose
    // newest wording was taken back: the older wording is what stands.
    let mut other = NewEntity::new(
        EntityId("topic:stunt-schedule".into()),
        "Stunt schedule",
        "the fixture roster",
    );
    other.parent = Some(EntityId("thread:simpson-kitchen".into()));
    memory
        .add_entity(other)
        .await
        .expect("the topic is written")
        .written()
        .expect("nothing on this board collides with it");
    let mut decision = NewEntity::new(
        EntityId("decision:cabinets-oak".into()),
        "Cabinets are oak",
        "the fixture roster",
    );
    decision.parent = Some(EntityId("thread:simpson-kitchen".into()));
    memory
        .add_entity(decision)
        .await
        .expect("the decision is written")
        .written()
        .expect("nothing on this board collides with it");
    for said in ["Oak, not maple", "Oak, for now"] {
        let wording = memory
            .capture(NewFact::about(
                EntityId("decision:cabinets-oak".into()),
                said,
                Date::constant(2026, 3, 1),
            ))
            .await
            .expect("the wording is written")
            .written()
            .expect("nothing on this board collides with it");
        if said == "Oak, for now" {
            memory
                .update_fact(
                    &wording.address(),
                    jojobot_domain::memory::FactPatch {
                        status: Some(jojobot_domain::memory::FactStatus::Archived),
                        ..Default::default()
                    },
                    &EntityId("person:alpha".into()),
                )
                .await
                .expect("the wording is archived");
        }
    }
    board
}

/// **A thread lists its own claims newest first** in a section of their own, and a
/// claim that was taken back is not among them. Paired in the same read.
#[tokio::test]
async fn a_threads_page_lists_the_claims_that_stand_newest_first() {
    let body = page_over_the_log(
        &board_with_a_dated_thread().await,
        "/thread:simpson-kitchen/",
    )
    .await;
    let decisions = element(&body, "decisions", "section");
    assert!(
        decisions.contains("Oak, not maple"),
        "the decision stands: {decisions}"
    );
    assert!(
        !decisions.contains("for now"),
        "a withdrawn wording does not: {decisions}"
    );
    assert!(
        !decisions.contains("stunt-schedule"),
        "a topic is not a decision: {decisions}"
    );
    let claims = element(&body, "claims", "section");
    let newer = claims.find("four weeks").expect("the newer claim");
    let older = claims.find("six weeks").expect("the older claim");
    assert!(newer < older, "newest first: {claims}");
    assert!(
        !claims.contains("never answered"),
        "a withdrawn claim does not stand: {claims}"
    );
    assert!(
        body.split_once("<details><summary>Everything held</summary>")
            .is_some_and(|(typed, _)| typed.contains("id=\"claims\"")),
        "the claims are on the page itself, not in the fold: {body}"
    );
}

/// **A thread's page lists its decisions from the one answer it asks for, in
/// the order that answer puts them.** The decisions are numbered, so the order is
/// the numbers' and not the handles'.
#[tokio::test]
async fn a_threads_decisions_come_with_the_pages_one_answer() {
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    let day = jiff::civil::Date::constant(2026, 3, 10);
    let thread = EntityId("thread:simpson-kitchen".into());
    memory
        .add_entity(NewEntity::new(
            thread.clone(),
            "The kitchen renovation",
            "the fixture roster",
        ))
        .await
        .unwrap();
    let mut numbered = NewFact::about(thread.clone(), "its decisions are numbered", day);
    numbered.fields = [("numbers_by".to_string(), "number".to_string())].into();
    numbered.sets = ["numbers_by".to_string()].into();
    memory.capture(numbered).await.unwrap();
    for (handle, number, said) in [
        ("decision:cabinets-oak", "10", "The bridge is oak"),
        ("decision:floor-tile", "2", "The roof is slate"),
    ] {
        let mut new = NewEntity::new(EntityId(handle.into()), handle, "the fixture roster");
        new.parent = Some(thread.clone());
        memory.add_entity(new).await.unwrap();
        let mut fact = NewFact::about(EntityId(handle.into()), said, day);
        fact.fields = [("number".to_string(), number.to_string())].into();
        fact.sets = ["number".to_string()].into();
        memory.capture(fact).await.unwrap();
    }
    let mut replaced = NewEntity::new(
        EntityId("decision:paint-cream".into()),
        "decision:paint-cream",
        "the fixture roster",
    );
    replaced.parent = Some(thread.clone());
    memory.add_entity(replaced).await.unwrap();
    memory
        .capture(NewFact::about(
            EntityId("decision:paint-cream".into()),
            "The walls are cream",
            day,
        ))
        .await
        .unwrap();
    memory
        .archive_entity(
            &EntityId("decision:paint-cream".into()),
            "replaced by a later choice",
            None,
        )
        .await
        .unwrap();
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_log_jojobot_clocked(
        endpoints,
        &[READER],
        &idp,
        &board,
        "http",
        None,
        "",
        jojobot_domain::clock::Clock::Real,
    )
    .await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;

    let page = read(&client, addr, "/thread:simpson-kitchen/", &cookie)
        .await
        .text()
        .await
        .unwrap();
    let list = page
        .split("id=\"decisions\"")
        .nth(1)
        .unwrap_or_else(|| panic!("the page lists its decisions: {page}"));
    let (roof, bridge) = (
        list.find("The roof is slate").expect("decision 2 is said"),
        list.find("The bridge is oak").expect("decision 10 is said"),
    );
    assert!(roof < bridge, "number order, not handle order: {list}");
    assert!(
        !page.contains("walls are cream"),
        "a replaced decision stands nowhere"
    );
    ct.cancel();
}
