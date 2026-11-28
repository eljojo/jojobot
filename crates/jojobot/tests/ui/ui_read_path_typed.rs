//! The typed pages read their data through the shared read, not through the
//! store: what a page shows is what the verb's answer carries.

use crate::support;

use support::ui_board::{
    CLIENT_ID, READER, read, seeded_log_board, set_on, spawn_log_jojobot_clocked,
};
use support::{browser, log_in, spawn_idp};

use jojobot_domain::memory::{EntityId, NewEntity, NewFact};

/// **A piece of work's page lists the writes of its status, newest first, and
/// takes them from the one answer it asks for.** The list is on the page, so a
/// page that dropped it cannot pass.
#[tokio::test]
async fn a_works_status_history_comes_with_the_pages_one_answer() {
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    let work = EntityId("work:omicron".into());
    memory
        .add_entity(NewEntity::new(
            work.clone(),
            "Raise the frame",
            "the fixture roster",
        ))
        .await
        .unwrap();
    for (word, day) in [("next", 10), ("now", 12)] {
        memory
            .capture(set_on(NewFact {
                fields: [("status".to_string(), word.to_string())]
                    .into_iter()
                    .collect(),
                ..NewFact::about(
                    work.clone(),
                    "where the work stands",
                    jiff::civil::Date::constant(2026, 3, day),
                )
            }))
            .await
            .unwrap();
    }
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

    let page = read(&client, addr, "/work:omicron/", &cookie)
        .await
        .text()
        .await
        .unwrap();
    let list = page
        .split("id=\"status-history\"")
        .nth(1)
        .expect("the page lists the writes of its status");
    let (now, next) = (
        list.find(">now<").expect("the write that holds it now"),
        list.find(">next<").expect("the write before it"),
    );
    assert!(now < next, "newest first: {list}");
    ct.cancel();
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
        .capture(NewFact::about(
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

/// **The org chart links each bot at the path its ancestry spells.** A bot filed
/// under a topic sits at the topic's path, and a topic renamed since reaches the
/// bot by the name it wears now, as the node page's ancestry does.
#[tokio::test]
async fn the_org_chart_takes_each_bots_path_from_the_graphs_ancestry() {
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    let staff = EntityId("topic:lambda".into());
    memory
        .add_entity(NewEntity::new(staff.clone(), "Staff", "the fixture roster"))
        .await
        .unwrap();
    for (handle, boss, parent) in [
        ("bot:rho", None, None),
        ("bot:psi", Some("bot:rho"), Some(&staff)),
    ] {
        let mut new = NewEntity::new(EntityId(handle.into()), handle, "the fixture roster");
        new.parent = parent.cloned();
        memory.add_entity(new).await.unwrap();
        if let Some(boss) = boss {
            memory
                .capture(set_on(NewFact {
                    fields: [("reports_to".to_string(), boss.to_string())].into(),
                    ..NewFact::about(
                        EntityId(handle.into()),
                        "who this bot reports to",
                        jiff::civil::Date::constant(2026, 3, 5),
                    )
                }))
                .await
                .unwrap();
        }
    }
    memory
        .rename_entity(
            &staff,
            &EntityId("topic:tarps".into()),
            None,
            jiff::civil::Date::constant(2026, 3, 10),
            jojobot_domain::memory::Override::none(),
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

    let chart = read(&client, addr, "/ui/org/", &cookie)
        .await
        .text()
        .await
        .unwrap();
    assert!(chart.contains("href=\"/topic:tarps/bot:psi/\""), "{chart}");
    assert!(chart.contains("href=\"/bot:rho/\""), "{chart}");
    ct.cancel();
}
/// A node page keeps its fields when their backing cannot be read.
#[tokio::test]
async fn an_unreadable_backing_marks_its_section_and_leaves_the_page() {
    let board = seeded_log_board().await;
    board.fail_read("backing", "topic:widgets", true);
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
    let page = read(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;
    assert_eq!(page.status().as_u16(), 200);
    let body = page.text().await.unwrap();
    assert!(
        body.contains("id=\"unreadable-where-the-fields-come-from\""),
        "the lost part is marked: {body}"
    );
    assert!(
        body.contains("?history=pitch\""),
        "the fields are still drawn: {body}"
    );
    ct.cancel();
}
/// A failed due-day read keeps the readable rhythm rows through recovery.
#[tokio::test]
async fn a_rhythms_failed_due_read_is_a_blind_section() {
    let clock = jojobot_domain::clock::Clock::stating(jiff::civil::Date::constant(2026, 3, 10));
    let board = support::ui_board::seeded_log_board_at(clock).await;
    let memory = &board.stack.harness.writes;
    let rhythm = EntityId("rhythm:descale".into());
    let mut new = NewEntity::new(rhythm.clone(), "Descale the machine", "the fixture roster");
    new.parent = Some(EntityId("person:alpha".into()));
    memory.add_entity(new).await.unwrap();
    memory
        .capture(set_on(NewFact {
            fields: [
                ("cadence_days".to_string(), "7".to_string()),
                ("advances_from".to_string(), "due_date".to_string()),
                ("counts_from".to_string(), "2026-03-01".to_string()),
            ]
            .into(),
            ..NewFact::about(
                rhythm,
                "the loop was set up",
                jiff::civil::Date::constant(2026, 3, 5),
            )
        }))
        .await
        .unwrap();
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) =
        spawn_log_jojobot_clocked(endpoints, &[READER], &idp, &board, "http", None, "", clock)
            .await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    let mut held_rows = None;
    for failed in [false, true, false] {
        board
            .instance_fields_down
            .store(failed, std::sync::atomic::Ordering::SeqCst);
        let page = read(&client, addr, "/person:alpha/rhythm:descale/", &cookie).await;
        assert_eq!(page.status(), reqwest::StatusCode::OK);
        let body = page.text().await.unwrap();
        let rhythm = body
            .split_once("id=\"rhythm\"")
            .expect("the rhythm box remains")
            .1
            .split_once("</section>")
            .unwrap()
            .0;
        let rows = ["cadence", "last check-in"].map(|label| {
            let marker = format!("<dt>{label}</dt><dd>");
            rhythm
                .split_once(&marker)
                .expect("the readable row remains")
                .1
                .split_once("</dd>")
                .unwrap()
                .0
                .to_string()
        });
        if let Some(expected) = &held_rows {
            assert_eq!(
                &rows, expected,
                "the due-read failure must keep the readable rows"
            );
        } else {
            held_rows = Some(rows);
        }
        assert_eq!(
            rhythm.contains("id=\"unreadable-the-due-day\""),
            failed,
            "the due-day section must distinguish an unreadable answer: {body}"
        );
        assert_eq!(rhythm.contains("2026-03-08"), !failed, "{body}");
    }
    ct.cancel();
}
/// An org chart refuses unreadable ancestry in plain words; the same chart reads first.
#[tokio::test]
async fn an_unreadable_ancestry_refuses_the_org_chart_in_plain_words() {
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    let staff = EntityId("topic:widgets".into());
    for (handle, boss, parent) in [
        ("bot:rho", None, None),
        ("bot:psi", Some("bot:rho"), Some(&staff)),
    ] {
        let mut new = NewEntity::new(EntityId(handle.into()), handle, "the fixture roster");
        new.parent = parent.cloned();
        memory.add_entity(new).await.unwrap();
        if let Some(boss) = boss {
            memory
                .capture(set_on(NewFact {
                    fields: [("reports_to".to_string(), boss.to_string())].into(),
                    ..NewFact::about(
                        EntityId(handle.into()),
                        "who this bot reports to",
                        jiff::civil::Date::constant(2026, 3, 5),
                    )
                }))
                .await
                .unwrap();
        }
    }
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
    let chart = read(&client, addr, "/ui/org/", &cookie).await;
    assert_eq!(chart.status().as_u16(), 200);
    let chart = chart.text().await.unwrap();
    assert!(
        chart.contains("bot:rho") && chart.contains("bot:psi"),
        "the healthy chart lists both bots before the ancestry fault: {chart}"
    );
    board.fail_read("recall", "topic:widgets", true);
    let refused = read(&client, addr, "/ui/org/", &cookie).await;
    assert_eq!(refused.status().as_u16(), 502);
    let body = refused.text().await.unwrap();
    assert!(
        !body.contains("&lt;"),
        "escaped markup shows as text: {body}"
    );
    assert_eq!(
        body.matches("jojobot could not read where its bots live, so this page would be empty rather than accurate.").count(),
        1,
        "the page explains why the ancestry is refused: {body}"
    );
    ct.cancel();
}
