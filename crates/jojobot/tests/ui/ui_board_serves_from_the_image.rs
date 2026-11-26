//! **A page served by the log board reads the claims State** (decision log 292, rule 498).
//! The board holds no store to fall back to, so a page that showed a thing written after the
//! server started can only have read the State the write landed in.

use jojobot_domain::memory::{EntityId, NewEntity};

use crate::support;
use support::ui_board::{CLIENT_ID, READER, read, seeded_log_board, spawn_log_jojobot_clocked};
use support::{browser, log_in, spawn_idp};

#[tokio::test]
async fn a_page_over_the_log_board_shows_a_thing_written_after_the_server_started() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = seeded_log_board().await;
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

    let before = read(&client, addr, "/person:alpha/", &cookie).await;
    assert_eq!(before.status(), reqwest::StatusCode::OK);
    let before = before.text().await.unwrap();
    assert!(
        before.contains("href=\"/person:alpha/topic:widgets/\""),
        "{before}"
    );
    assert!(
        !before.contains("topic:sigma"),
        "the page cannot show what is not written yet: {before}"
    );

    let mut sigma = NewEntity::new(
        EntityId("topic:sigma".into()),
        "Sigma topic",
        "the fixture roster",
    );
    sigma.parent = Some(EntityId("person:alpha".into()));
    board
        .stack
        .harness
        .writes
        .add_entity(sigma)
        .await
        .expect("the topic is written");

    let after = read(&client, addr, "/person:alpha/", &cookie).await;
    assert_eq!(after.status(), reqwest::StatusCode::OK);
    let after = after.text().await.unwrap();
    assert!(
        after.contains("href=\"/person:alpha/topic:sigma/\""),
        "the page shows a thing written after the server started: {after}"
    );
    ct.cancel();
}
