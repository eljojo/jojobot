use crate::support;
use crate::support::ui_board::*;
use crate::support::{browser, log_in, spawn_idp};
use crate::ui_views::memory_with_a_reporting_line;
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::testing::*;

#[tokio::test]
async fn the_org_chart_page_folds_every_reporting_line_into_one_tree() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = memory_with_a_reporting_line().await;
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

    // ── closed to a browser with no session, like every page ─────────────────
    let closed = client
        .get(format!("http://{addr}/ui/org/"))
        .send()
        .await
        .unwrap();
    assert!(closed.status().is_redirection(), "{}", closed.status());

    let cookie = log_in(&client, addr, "/").await;
    let chart = read_text(&client, addr, "/ui/org/", &cookie).await;
    // Each bot is one line, deeper for each manager above it.
    let depth_of = |handle: &str| -> usize {
        let line = chart
            .lines()
            .find(|line| line.contains(&format!("href=\"/{handle}/\"")))
            .unwrap_or_else(|| panic!("{handle} is on the chart: {chart}"));
        let marker = "data-depth=\"";
        let from = line.find(marker).expect("a line carries its depth") + marker.len();
        line[from..]
            .split('"')
            .next()
            .and_then(|depth| depth.parse().ok())
            .expect("a depth is a number")
    };
    // The depth rules are the forest's own (crates/jojobot-ui/src/org.rs); the page carries them.
    assert_eq!(depth_of("bot:rho"), 0, "{chart}");
    assert_eq!(depth_of("bot:upsilon"), 2, "{chart}");
    // The chart is in a box of the grid, and a bot's page links to it.
    assert!(
        chart.contains("<section class=\"box\"><h2>Org chart"),
        "{chart}"
    );
    let upsilon = read_text(&client, addr, "/bot:upsilon/", &cookie).await;
    assert!(upsilon.contains("<a href=\"/ui/org/\">"), "{upsilon}");
    // A path no entity answers to is still missing, chart or no chart.
    let missing = read(&client, addr, "/ui/nothing/", &cookie).await;
    assert_eq!(missing.status(), reqwest::StatusCode::NOT_FOUND);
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
                .capture(set_on(
                    build_new_fact(
                        EntityId(handle.into()),
                        "who this bot reports to",
                        jiff::civil::Date::constant(2026, 3, 5),
                    )
                    .with_fields([("reports_to".to_string(), boss.to_string())].into()),
                ))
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
