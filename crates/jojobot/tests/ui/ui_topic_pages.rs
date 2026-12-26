use crate::html_assertions::{element, place};
use crate::support;
use crate::support::ui_board::*;
use crate::support::{browser, log_in, spawn_idp};
use crate::ui_views::memory_with_views;
use jiff::civil::Date;
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::testing::*;

/// **A topic with a standing decision shows its decisions box first**, as a
/// thread's page does, before the topic's own claims.
#[tokio::test]
async fn a_topics_page_puts_its_standing_decisions_first() {
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    let mut topic = NewEntity::new(EntityId("topic:pegs".into()), "Pegs", "the fixture roster");
    topic.parent = Some(EntityId("person:alpha".into()));
    memory
        .add_entity(topic)
        .await
        .expect("the topic is written")
        .written()
        .expect("nothing on this board collides with it");
    let mut new = NewEntity::new(
        EntityId("decision:cabinets-oak".into()),
        "Cabinets in oak",
        "the fixture roster",
    );
    new.parent = Some(EntityId("topic:pegs".into()));
    memory
        .add_entity(new)
        .await
        .expect("the decision is written")
        .written()
        .expect("nothing on this board collides with it");
    memory
        .capture(build_new_fact(
            EntityId("decision:cabinets-oak".into()),
            "The cabinets are oak, not pine",
            Date::constant(2026, 3, 5),
        ))
        .await
        .expect("the decision is said");
    memory
        .capture(build_new_fact(
            EntityId("topic:pegs".into()),
            "the widget stall opens at nine",
            Date::constant(2026, 3, 5),
        ))
        .await
        .expect("the topic's own claim is written");

    let page = page_over_the_log(&board, "/person:alpha/topic:pegs/").await;
    element(&page, "decisions", "section");
    assert!(
        place(&page, "id=\"decisions\"") < place(&page, "<h2>Facts</h2>"),
        "{page}"
    );
}

/// **A topic's page leads with the decisions it holds**, from the same answer a
/// thread's page does.
#[tokio::test]
async fn a_topics_standing_decision_comes_with_the_pages_one_answer() {
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    let day = jiff::civil::Date::constant(2026, 3, 10);
    let mut new = NewEntity::new(
        EntityId("decision:cabinets-oak".into()),
        "decision:cabinets-oak",
        "the fixture roster",
    );
    new.parent = Some(EntityId("topic:widgets".into()));
    memory.add_entity(new).await.unwrap();
    memory
        .capture(build_new_fact(
            EntityId("decision:cabinets-oak".into()),
            "The cabinets are oak",
            day,
        ))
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
    let page = read(&client, addr, "/person:alpha/topic:widgets/", &cookie)
        .await
        .text()
        .await
        .unwrap();
    let list = page
        .split("id=\"decisions\"")
        .nth(1)
        .unwrap_or_else(|| panic!("the topic's page lists its decisions: {page}"));
    assert!(list.contains("The cabinets are oak"), "{list}");
    ct.cancel();
}
