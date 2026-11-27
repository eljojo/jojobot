//! **The operator's mail page tells an instance with no operator from an
//! instance whose record cannot be read** (rule 130).
//!
//! One server, three states of the same action. With no operator recorded the
//! action is a 404 that says there is no operator. With the State unable to
//! answer, so that the instance's record cannot be read, it is a 502, never that
//! 404. Once an operator is recorded and the State answers again, the same action
//! lands.

use std::sync::atomic::Ordering;

use crate::support;
use support::ui_board::{
    CLIENT_ID, OPERATOR_SUBJECT, READER, open_in_the_ui, read, seeded_log_board,
    spawn_log_jojobot_clocked, with_an_operators_mail_over_the_log,
};
use support::{browser, log_in, spawn_idp};

#[tokio::test]
async fn an_unreadable_instance_record_is_not_an_instance_with_no_operator() {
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
    let origin = format!("http://{addr}");

    // No operator recorded: the instance's record does not exist, and the action
    // says so.
    let absent = open_in_the_ui(addr, &cookie, "nobody-needs-this-id", Some(&origin)).await;
    assert_eq!(absent.status(), reqwest::StatusCode::NOT_FOUND);
    let said = absent.text().await.unwrap();
    assert!(said.contains("no operator"), "{said}");

    // The State cannot answer: a failed read, and never the answer above.
    board.state_down.store(true, Ordering::SeqCst);
    let unread = open_in_the_ui(addr, &cookie, "nobody-needs-this-id", Some(&origin)).await;
    assert_eq!(unread.status(), reqwest::StatusCode::BAD_GATEWAY);
    let said = unread.text().await.unwrap();
    assert!(!said.contains("no operator"), "{said}");

    // An operator recorded and the State answering: the same action lands.
    board.state_down.store(false, Ordering::SeqCst);
    let mail = with_an_operators_mail_over_the_log(&board).await;
    let opened = open_in_the_ui(addr, &cookie, mail.to_the_operator.as_str(), Some(&origin)).await;
    assert!(opened.status().is_redirection(), "{}", opened.status());
    ct.cancel();
}

/// Sabotage: omit the blind mailbox notice when the operator lookup fails in pages::node.
#[tokio::test]
async fn an_unreadable_instance_record_is_said_on_the_operators_page_and_shows_no_box() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = seeded_log_board().await;
    with_an_operators_mail_over_the_log(&board).await;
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
    let words = "id=\"unreadable-the-instance-s-record\"";
    let page = read(&client, addr, "/person:lisa/", &cookie)
        .await
        .text()
        .await
        .unwrap();
    assert!(page.contains(OPERATOR_SUBJECT), "{page}");
    assert!(!page.contains(words), "{page}");
    board.instance_fields_down.store(true, Ordering::SeqCst);
    let page = read(&client, addr, "/person:lisa/", &cookie)
        .await
        .text()
        .await
        .unwrap();
    assert!(page.contains(words), "{page}");
    assert!(!page.contains(OPERATOR_SUBJECT), "{page}");
    ct.cancel();
}
