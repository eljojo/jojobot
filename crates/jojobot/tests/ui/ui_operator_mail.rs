//! **The operator's mail page asks the one owner who the operator is and which
//! box is theirs**, so a record that names something that is not a person, or a
//! person who owns two boxes, is refused there exactly as it is over `/mcp`.
//!
//! Each refusal is paired, in the same case, with the healthy instance: the same
//! POSTs on the same kind of message land.

use crate::html_assertions::section;
use crate::support;
use crate::support::ui_board::*;
use crate::support::{browser, location, log_in, session_pair, spawn_idp};
use jiff::civil::Date;
use jojobot::config::UiConfig;
use jojobot::ui::Ui;
use jojobot::{AppState, build_app};
use jojobot_domain::log::mail::Mail;
use jojobot_domain::mailbox::{MailboxName, MessageId, NewMessage};
use jojobot_domain::memory::{EntityId, NewEntity, NewFact, Provenance};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tokio_util::sync::CancellationToken;

// --- the operator's own mail ------------------------------------------------

/// A mark-processed POST the way the page's own form sends it: from this
/// origin, with the session cookie.
async fn mark_processed_in_the_ui(
    addr: SocketAddr,
    cookie: &str,
    id: &str,
    note: &str,
    origin: Option<&str>,
) -> reqwest::Response {
    let mut request = browser()
        .post(format!("http://{addr}/ui/mail/processed"))
        .header(reqwest::header::COOKIE, cookie)
        .form(&[("id", id), ("note", note)]);
    if let Some(origin) = origin {
        request = request.header(reqwest::header::ORIGIN, origin);
    }
    request.send().await.unwrap()
}

/// Whether the page carries the mark-processed form for this message id.
fn mark_form_for(page: &str, id: &str) -> bool {
    page.contains(&format!(
        "action=\"/ui/mail/processed\"><input type=\"hidden\" name=\"id\" value=\"{id}\">"
    ))
}

/// The state a message is in, read from the store rather than the page.
async fn state_in_the_store(mailboxes: &Mail, id: &jojobot_domain::mailbox::MessageId) -> String {
    mailboxes
        .message_by_id(id)
        .await
        .expect("reads")
        .expect("the message is there")
        .state
        .as_token()
        .to_string()
}

/// **The operator's box is on the operator's page, to the operator, and on no
/// other page.** A non-operator person's page, the instance's own page and a
/// bot's page leave the message out. The bot's own box on its own page is the
/// positive: the window does show mail where it shows any.
#[tokio::test]
async fn the_operators_mail_is_on_the_operators_page_and_no_other() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = seeded_log_board().await;
    let mail = with_an_operators_mail_over_the_log(&board).await;
    let (addr, ct) = serve_over(endpoints, &[READER], &idp, &board).await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;

    let operator_page = read_text(&client, addr, "/person:lisa/", &cookie).await;
    let box_section = section(&operator_page, "mailbox");
    assert!(
        box_section.contains(OPERATOR_SUBJECT),
        "the operator's page shows their box: {operator_page}"
    );
    assert!(
        !operator_page.contains(OPERATOR_BODY),
        "a new message's body is not shown by a GET: {operator_page}"
    );
    assert!(
        box_section.contains(mail.to_the_operator.as_str()),
        "each message is shown by its id, which is what the action names: {operator_page}"
    );

    for other in [
        "/person:milhouse/",
        "/topic:instance/",
        "/bot:otto/",
        "/person:alpha/",
    ] {
        let page = read_text(&client, addr, other, &cookie).await;
        assert!(
            !page.contains(OPERATOR_BODY) && !page.contains(OPERATOR_SUBJECT),
            "{other} carries the operator's mail: {page}"
        );
    }
    let bot_page = read_text(&client, addr, "/bot:otto/", &cookie).await;
    assert!(
        bot_page.contains("A note for a bot"),
        "a bot's own box is still on its own page: {bot_page}"
    );
    assert!(
        !operator_page.contains("A note for a bot"),
        "a bot's mail is not the operator's: {operator_page}"
    );
    ct.cancel();
}

/// **A message the sender replaced shows as replaced on the operator's page, and
/// names its replacement.** The mistake keeps its row and its state, and has no
/// button: it is superseded, a final state, so marking it processed would write
/// nothing. The correction beside it carries no such mark and keeps its button.
/// The box counts one new message, not two.
#[tokio::test]
async fn a_replaced_message_shows_as_replaced_on_the_operators_page_and_names_its_replacement() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = seeded_log_board().await;
    let mail = with_an_operators_mail_over_the_log(&board).await;
    let replacement = board
        .mailboxes
        .post_message(NewMessage {
            mailbox: MailboxName::named_for(&EntityId("person:lisa".into())),
            body: "the corrected figure".to_string(),
            subject: Some("A correction for the operator".to_string()),
            sender: "bot:otto".to_string(),
            sent_at: FIXED_INSTANT,
            in_reply_to: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
            supersedes: Some(mail.to_the_operator.clone()),
        })
        .await
        .expect("posted")
        .written()
        .expect("the replacement landed")
        .id;
    let (addr, ct) = serve_over(endpoints, &[READER], &idp, &board).await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;

    let page = read_text(&client, addr, "/person:lisa/", &cookie).await;

    let row_for = |id: &str| -> String {
        let anchor = format!("<tr><td>{id}</td>");
        let start = page
            .find(&anchor)
            .unwrap_or_else(|| panic!("no row for {id}: {page}"));
        let rest = &page[start..];
        rest[..rest.find("</tr>").expect("the row ends")].to_string()
    };
    let mistake = row_for(mail.to_the_operator.as_str());
    let correction = row_for(replacement.as_str());
    assert!(
        mistake.contains(&format!("data-replaced-by=\"{replacement}\"")),
        "the replaced row names its replacement: {mistake}"
    );
    assert!(
        !correction.contains("data-replaced-by"),
        "the replacement is not marked as replaced: {correction}"
    );
    assert!(
        !mark_form_for(&page, mail.to_the_operator.as_str()),
        "a superseded message offers no Mark processed button: {page}"
    );
    assert!(
        mark_form_for(&page, replacement.as_str()),
        "its replacement keeps the button: {page}"
    );
    assert!(
        page.contains("<p>1 new,"),
        "the box counts one new message, not two: {page}"
    );
    ct.cancel();
}

/// **A GET of the operator's page moves no mail**, so a prefetch of it cannot
/// mark anything seen. The message stays `new` after the operator's page, and
/// after another person's, is opened; the page shows its row and an Open
/// button, and none of its body.
#[tokio::test]
async fn opening_the_operators_page_leaves_new_mail_new() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = seeded_log_board().await;
    let mail = with_an_operators_mail_over_the_log(&board).await;
    let mailboxes = board.mailboxes.clone();
    let (addr, ct) = serve_over(endpoints, &[READER], &idp, &board).await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    assert_eq!(
        state_in_the_store(&mailboxes, &mail.to_the_operator).await,
        "new"
    );

    read(&client, addr, "/person:milhouse/", &cookie).await;
    let page = read_text(&client, addr, "/person:lisa/", &cookie).await;
    read(&client, addr, "/person:lisa/", &cookie).await;

    assert!(
        page.contains("action=\"/ui/mail/open\"") && page.contains(mail.to_the_operator.as_str()),
        "a new message carries the button that opens it: {page}"
    );
    assert!(
        !page.contains(OPERATOR_BODY),
        "and its body is not on a GET: {page}"
    );
    assert_eq!(
        state_in_the_store(&mailboxes, &mail.to_the_operator).await,
        "new",
        "a GET of the operator's page took delivery"
    );
    assert_eq!(state_in_the_store(&mailboxes, &mail.to_a_bot).await, "new");
    ct.cancel();
}

/// **The Open button takes delivery of that one message and no other.** The
/// operator's box holds a second new message; opening the first moves only the
/// first to `read`, lands the operator back on their page, and the page now
/// shows the body it held back. A bot's message is not touched.
#[tokio::test]
async fn the_open_button_takes_delivery_of_one_message_only() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = seeded_log_board().await;
    let mail = with_an_operators_mail_over_the_log(&board).await;
    let mailboxes = board.mailboxes.clone();
    let second = mailboxes
        .post_message(NewMessage {
            mailbox: MailboxName::named_for(&EntityId("person:lisa".into())),
            body: "the second report is about the kiln".to_string(),
            subject: Some("A second report".to_string()),
            sender: "bot:assistant".to_string(),
            sent_at: FIXED_INSTANT,
            in_reply_to: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
            supersedes: None,
        })
        .await
        .expect("posted")
        .written()
        .expect("the post landed")
        .id;
    assert_eq!(state_in_the_store(&mailboxes, &mail.to_a_bot).await, "new");
    let (addr, ct) = serve_over(endpoints, &[READER], &idp, &board).await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    let origin = format!("http://{addr}");

    let opened = open_in_the_ui(addr, &cookie, mail.to_the_operator.as_str(), Some(&origin)).await;
    assert!(
        opened.status().is_redirection(),
        "the button lands the operator back on the page: {}",
        opened.status()
    );
    assert_eq!(location(&opened), "/person:lisa/");
    assert_eq!(
        state_in_the_store(&mailboxes, &mail.to_the_operator).await,
        "read"
    );
    assert_eq!(
        state_in_the_store(&mailboxes, &second).await,
        "new",
        "opening one message took delivery of another"
    );
    assert_eq!(state_in_the_store(&mailboxes, &mail.to_a_bot).await, "new");

    let page = read_text(&client, addr, "/person:lisa/", &cookie).await;
    assert!(
        page.contains(OPERATOR_BODY),
        "an opened message shows its body: {page}"
    );
    assert!(
        mark_form_for(&page, mail.to_the_operator.as_str()),
        "an opened message still carries the mark-processed form: {page}"
    );
    assert!(
        !page.contains("the second report is about the kiln"),
        "a message still new keeps its body back: {page}"
    );
    ct.cancel();
}

/// **The Open action checks where it came from and whose box the message is
/// in**, exactly as the mark-processed action does. Another origin, no origin,
/// no session and a bot's message each move nothing; the same POST from this
/// origin lands in the case above.
#[tokio::test]
async fn the_open_action_refuses_another_origin_no_session_and_a_bots_message() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = seeded_log_board().await;
    let mail = with_an_operators_mail_over_the_log(&board).await;
    let mailboxes = board.mailboxes.clone();
    let (addr, ct) = serve_over(endpoints, &[READER], &idp, &board).await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    let origin = format!("http://{addr}");
    let id = mail.to_the_operator.as_str();

    for (what, origin) in [
        ("from another origin", Some("https://elsewhere.example")),
        ("with no origin at all", None),
    ] {
        let refused = open_in_the_ui(addr, &cookie, id, origin).await;
        assert_eq!(
            refused.status(),
            reqwest::StatusCode::FORBIDDEN,
            "an Open {what} with a valid cookie was not refused"
        );
        assert_eq!(
            state_in_the_store(&mailboxes, &mail.to_the_operator).await,
            "new",
            "an Open {what} moved the message"
        );
    }

    let no_session = browser()
        .post(format!("http://{addr}/ui/mail/open"))
        .header(reqwest::header::ORIGIN, &origin)
        .form(&[("id", id)])
        .send()
        .await
        .unwrap();
    assert!(
        !no_session.status().is_success() && !no_session.status().is_redirection(),
        "an Open with no session was accepted: {}",
        no_session.status()
    );
    assert_eq!(
        state_in_the_store(&mailboxes, &mail.to_the_operator).await,
        "new"
    );

    let bots = open_in_the_ui(addr, &cookie, mail.to_a_bot.as_str(), Some(&origin)).await;
    assert!(
        !bots.status().is_success() && !bots.status().is_redirection(),
        "a bot's message was opened from the operator's action: {}",
        bots.status()
    );
    assert_eq!(state_in_the_store(&mailboxes, &mail.to_a_bot).await, "new");
    ct.cancel();
}

/// **The operator's mail is served only while the allowlist admits exactly one
/// person.** A UI session carries no subject, so with two people admitted, or
/// with the allowlist open (which admits every subject), the operator's page
/// withholds the box and both actions refuse, and no message moves. One person
/// is the positive: the same page shows the box and the same actions land.
#[tokio::test]
async fn the_operators_mail_is_withheld_unless_the_allowlist_is_one_person() {
    for (what, allowed) in [
        ("two people", vec![READER, "sub-of-a-second-person"]),
        ("an open allowlist", vec![]),
    ] {
        let idp = support::TestIdp::new();
        let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
        let board = seeded_log_board().await;
        let mail = with_an_operators_mail_over_the_log(&board).await;
        let mailboxes = board.mailboxes.clone();
        let (addr, ct) = serve_over(endpoints, &allowed, &idp, &board).await;
        let client = browser();
        let cookie = log_in(&client, addr, "/").await;
        let origin = format!("http://{addr}");

        let page = read_text(&client, addr, "/person:lisa/", &cookie).await;
        assert!(
            page.contains("id=\"mailbox-withheld\""),
            "with {what} the page says the mail is not shown: {page}"
        );
        // Everything but the stylesheet, the header and its breadcrumbs
        // included: a message id is a short number here, and the stylesheet is
        // full of digits that are not mail.
        let (before_style, rest) = page
            .split_once("<style>")
            .unwrap_or_else(|| panic!("a page with a stylesheet: {page}"));
        let after_style = rest
            .split_once("</style>")
            .unwrap_or_else(|| panic!("a stylesheet that closes: {page}"))
            .1;
        let unstyled = format!("{before_style}{after_style}");
        assert!(
            unstyled.contains("<header class=\"bar\">"),
            "the header is among what is checked: {page}"
        );
        assert!(
            !unstyled.contains(OPERATOR_SUBJECT)
                && !unstyled.contains(mail.to_the_operator.as_str())
                && !unstyled.contains("/ui/mail/"),
            "with {what} the page carries the box: {page}"
        );

        let opened =
            open_in_the_ui(addr, &cookie, mail.to_the_operator.as_str(), Some(&origin)).await;
        assert_eq!(
            opened.status(),
            reqwest::StatusCode::FORBIDDEN,
            "with {what} the Open action was not refused"
        );
        let marked = mark_processed_in_the_ui(
            addr,
            &cookie,
            mail.to_the_operator.as_str(),
            "x",
            Some(&origin),
        )
        .await;
        assert_eq!(
            marked.status(),
            reqwest::StatusCode::FORBIDDEN,
            "with {what} the mark-processed action was not refused"
        );
        assert_eq!(
            state_in_the_store(&mailboxes, &mail.to_the_operator).await,
            "new",
            "with {what} an action moved the message"
        );
        ct.cancel();
    }
}

/// **A base URL that carries a path still matches the browser's own origin.**
/// An instance is configured with the URL its people reach it at, which may
/// have a path, and a browser's `Origin` header is the scheme and the authority
/// and never the path. Both actions on the operator's mail are POSTs that check
/// it, so a path in the configured URL must not make every one of them a 403.
/// The proxy that serves the path takes it off before the request arrives, so
/// the case logs in the way that proxy would deliver the callback.
///
/// Paired with the same actions from another origin, and from an `Origin` that
/// carries the path (which no browser sends), both refused.
#[tokio::test]
async fn a_base_url_with_a_path_still_accepts_the_browsers_origin() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = seeded_log_board().await;
    let mail = with_an_operators_mail_over_the_log(&board).await;
    let mailboxes = board.mailboxes.clone();
    let (addr, ct) = spawn_log_jojobot_clocked(
        endpoints,
        &[READER],
        &idp,
        &board,
        "http",
        None,
        "/jojobot",
        jojobot_domain::clock::Clock::Real,
    )
    .await;
    let client = browser();
    let cookie = log_in_behind_a_path(&client, addr, "/jojobot").await;
    let origin = format!("http://{addr}");
    let id = mail.to_the_operator.as_str();

    for (what, sent) in [
        (
            "from another origin",
            "https://elsewhere.example".to_string(),
        ),
        (
            "with the path in the origin",
            format!("http://{addr}/jojobot"),
        ),
    ] {
        let refused = open_in_the_ui(addr, &cookie, id, Some(&sent)).await;
        assert_eq!(
            refused.status(),
            reqwest::StatusCode::FORBIDDEN,
            "an Open {what} was not refused"
        );
    }
    assert_eq!(
        state_in_the_store(&mailboxes, &mail.to_the_operator).await,
        "new",
        "a refused Open moved the message"
    );

    let opened = open_in_the_ui(addr, &cookie, id, Some(&origin)).await;
    assert!(
        opened.status().is_redirection(),
        "an Open from the browser's own origin was refused behind a base path: {}",
        opened.status()
    );
    assert_eq!(
        state_in_the_store(&mailboxes, &mail.to_the_operator).await,
        "read"
    );
    let marked = mark_processed_in_the_ui(addr, &cookie, id, "done", Some(&origin)).await;
    assert!(
        marked.status().is_redirection(),
        "a mark-processed from the browser's own origin was refused behind a base path: {}",
        marked.status()
    );
    assert_eq!(
        state_in_the_store(&mailboxes, &mail.to_the_operator).await,
        "processed"
    );
    ct.cancel();
}

/// Walk the login for an instance whose base URL has a path: the issuer sends
/// the browser back to the callback under that path, and the proxy in front
/// takes the path off, so the callback is delivered at the root.
async fn log_in_behind_a_path(client: &reqwest::Client, jojobot: SocketAddr, path: &str) -> String {
    let turned_away = client
        .get(format!("http://{jojobot}/"))
        .send()
        .await
        .unwrap();
    let to_login = location(&turned_away);
    let sent_out = client
        .get(format!("http://{jojobot}{to_login}"))
        .send()
        .await
        .unwrap();
    let back = client.get(location(&sent_out)).send().await.unwrap();
    let callback = location(&back).replacen(&format!("{path}/ui/callback"), "/ui/callback", 1);
    let opened = client.get(&callback).send().await.unwrap();
    assert!(
        opened.status().is_redirection(),
        "a completed login lands the browser back, got {}",
        opened.status()
    );
    session_pair(
        opened
            .headers()
            .get(reqwest::header::SET_COOKIE)
            .expect("a completed login sets a session cookie")
            .to_str()
            .unwrap(),
    )
}

/// **One person listed twice is still one person.** The allowlist is a set of
/// subjects, and a subject named twice (by a deployment that lists the same id
/// under two names it knows it by, or by a stray repeat) admits the same one
/// person. The operator's mail is served only while the allowlist admits exactly
/// one person, so counting list entries would withhold the page from the one
/// person it is for.
///
/// Paired with two different subjects, which still withhold it, in the case
/// above.
#[tokio::test]
async fn one_person_listed_twice_still_gets_the_operators_mail() {
    for (what, allowed) in [
        ("listed twice", vec![READER, READER]),
        (
            "listed twice, once with a blank beside it",
            vec![READER, " sub-reader ", ""],
        ),
    ] {
        let idp = support::TestIdp::new();
        let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
        let board = seeded_log_board().await;
        let mail = with_an_operators_mail_over_the_log(&board).await;
        let mailboxes = board.mailboxes.clone();
        let (addr, ct) = serve_over(endpoints, &allowed, &idp, &board).await;
        let client = browser();
        let cookie = log_in(&client, addr, "/").await;
        let origin = format!("http://{addr}");

        let page = read_text(&client, addr, "/person:lisa/", &cookie).await;
        assert!(
            !page.contains("id=\"mailbox-withheld\"") && page.contains(OPERATOR_SUBJECT),
            "with one person {what} the page withheld the box: {page}"
        );
        let opened =
            open_in_the_ui(addr, &cookie, mail.to_the_operator.as_str(), Some(&origin)).await;
        assert!(
            opened.status().is_redirection(),
            "with one person {what} the Open action was refused: {}",
            opened.status()
        );
        assert_eq!(
            state_in_the_store(&mailboxes, &mail.to_the_operator).await,
            "read",
            "with one person {what} the Open did not land"
        );
        ct.cancel();
    }
}

/// **Mark-processed in the UI moves the message to processed with its note**,
/// read back from the store and from the page. A bot's message is not the
/// operator's to process here.
#[tokio::test]
async fn the_operator_marks_a_message_processed_with_a_note() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = seeded_log_board().await;
    let mail = with_an_operators_mail_over_the_log(&board).await;
    let mailboxes = board.mailboxes.clone();
    let (addr, ct) = serve_over(endpoints, &[READER], &idp, &board).await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    let origin = format!("http://{addr}");

    // **A message still new carries the mark-processed form**, beside its Open
    // button: the operator may finish it without opening it, and nothing but
    // Open sets `read`.
    let page = read_text(&client, addr, "/person:lisa/", &cookie).await;
    assert!(
        mark_form_for(&page, mail.to_the_operator.as_str()) && page.contains("name=\"note\""),
        "a new message carries a mark-processed form with a note: {page}"
    );
    assert_eq!(
        state_in_the_store(&mailboxes, &mail.to_the_operator).await,
        "new",
        "the page showed the form without opening the message"
    );

    let done = mark_processed_in_the_ui(
        addr,
        &cookie,
        mail.to_the_operator.as_str(),
        "paid on the second",
        Some(&origin),
    )
    .await;
    assert!(
        done.status().is_redirection(),
        "the action lands the operator back on the page: {}",
        done.status()
    );
    assert_eq!(location(&done), "/person:lisa/");
    let held = mailboxes
        .message_by_id(&mail.to_the_operator)
        .await
        .expect("reads")
        .expect("the message is there");
    assert_eq!(held.state.as_token(), "processed");
    assert_eq!(held.notes.as_deref(), Some("paid on the second"));
    let after = read_text(&client, addr, "/person:lisa/", &cookie).await;
    assert!(
        after.contains("paid on the second"),
        "the note is on the page: {after}"
    );

    // A message in a bot's box is not the operator's to process here.
    let refused = mark_processed_in_the_ui(
        addr,
        &cookie,
        mail.to_a_bot.as_str(),
        "not mine",
        Some(&origin),
    )
    .await;
    assert!(
        !refused.status().is_success() && !refused.status().is_redirection(),
        "a bot's message was processed from the operator's action: {}",
        refused.status()
    );
    let bots = mailboxes
        .message_by_id(&mail.to_a_bot)
        .await
        .expect("reads")
        .expect("there");
    assert_ne!(bots.state.as_token(), "processed");
    ct.cancel();
}

/// **The action is a POST that checks where it came from.** A cookie alone is
/// not enough: a request from another origin, or from none, is refused and moves
/// nothing. Paired with the same POST from this origin in the case above, which
/// lands. A request with no session is refused as well.
#[tokio::test]
async fn the_action_refuses_a_post_from_another_origin_and_one_with_no_session() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = seeded_log_board().await;
    let mail = with_an_operators_mail_over_the_log(&board).await;
    let mailboxes = board.mailboxes.clone();
    let (addr, ct) = serve_over(endpoints, &[READER], &idp, &board).await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    let id = mail.to_the_operator.as_str();

    for (what, origin) in [
        ("from another origin", Some("https://elsewhere.example")),
        ("with an origin that only starts like ours", {
            // Held outside the call: the string must outlive the borrow.
            None
        }),
        ("with no origin at all", None),
    ] {
        let origin_owned = format!("http://{addr}.elsewhere.example");
        let origin = if what.starts_with("with an origin") {
            Some(origin_owned.as_str())
        } else {
            origin
        };
        let refused = mark_processed_in_the_ui(addr, &cookie, id, "x", origin).await;
        assert_eq!(
            refused.status(),
            reqwest::StatusCode::FORBIDDEN,
            "a POST {what} with a valid cookie was not refused"
        );
        let held = mailboxes
            .message_by_id(&mail.to_the_operator)
            .await
            .expect("reads")
            .expect("there");
        assert_ne!(
            held.state.as_token(),
            "processed",
            "a POST {what} moved the message"
        );
    }

    let no_session = browser()
        .post(format!("http://{addr}/ui/mail/processed"))
        .header(reqwest::header::ORIGIN, format!("http://{addr}"))
        .form(&[("id", id), ("note", "x")])
        .send()
        .await
        .unwrap();
    assert!(
        !no_session.status().is_success(),
        "a POST with no session was accepted: {}",
        no_session.status()
    );
    let held = mailboxes
        .message_by_id(&mail.to_the_operator)
        .await
        .expect("reads")
        .expect("there");
    assert_ne!(held.state.as_token(), "processed");
    ct.cancel();
}

const FIXED_INSTANT: jiff::Timestamp = jiff::Timestamp::constant(1_780_000_000, 0);

/// A running server and the stores it was spawned over.
struct Served {
    addr: SocketAddr,
    ct: CancellationToken,
    mailboxes: Arc<Mail>,
    cookie: String,
    /// The message in the operator's box, and the one in the bot's.
    to_homer: MessageId,
    to_gamma: MessageId,
}

/// An instance whose record names `operator`, with a person and a bot that each
/// own a box holding one message. `homer_boxes` is how many boxes the person owns.
async fn serve(operator: &str, homer_boxes: usize) -> Served {
    let opened =
        support::log_stack::LogStack::open(jojobot_domain::clock::Clock::default(), None).await;
    let mailboxes = opened.harness.mail.clone();
    let memory = opened.harness.writes.clone();
    let homer = EntityId("person:homer".into());
    let gamma = EntityId("bot:gamma".into());
    let instance = EntityId("topic:instance".into());
    for new in [
        NewEntity::new(homer.clone(), "Homer", "the fixture roster"),
        NewEntity::new(gamma.clone(), "Gamma", "the fixture roster"),
        NewEntity::new(instance.clone(), "This instance", "the fixture roster"),
    ] {
        memory.add_entity(new).await.expect("written");
    }
    // **A record that names a bot as the operator is one an older store holds**: the
    // `topic` kind refuses it at a write, so it is planted as events, and the page has to
    // answer it all the same. A record that names a person is an ordinary write.
    match operator.starts_with("bot:") {
        true => {
            opened
                .harness
                .plant_a_claim_past_the_kind(
                    &instance,
                    "who the operator is",
                    "operator",
                    operator,
                    Some(&EntityId(operator.to_string())),
                )
                .await;
        }
        false => {
            let mut naming = NewFact::about(
                instance.clone(),
                "who the operator is",
                Date::constant(2026, 3, 4),
            );
            naming.provenance = Provenance::Testimony;
            naming
                .fields
                .insert("operator".to_string(), operator.to_string());
            naming.sets.insert("operator".to_string());
            memory.capture(naming).await.expect("the operator is named");
        }
    }
    let stack = opened
        .start(jojobot_domain::clock::Clock::default(), &mailboxes)
        .await;

    let homers = MailboxName::named_for(&homer);
    let gammas = MailboxName::named_for(&gamma);
    mailboxes
        .create_mailbox(&homers, &homer, None)
        .await
        .expect("the person's box opens")
        .written()
        .expect("the person's box is admitted");
    for extra in 1..homer_boxes {
        mailboxes
            .create_mailbox(&MailboxName(format!("homer-{extra}")), &homer, None)
            .await
            .expect("another box of the person's opens")
            .written()
            .expect("the extra box is admitted");
    }
    mailboxes
        .create_mailbox(&gammas, &gamma, None)
        .await
        .expect("the bot's box opens")
        .written()
        .expect("the bot's box is admitted");
    let post = |mailbox: MailboxName, subject: &str| NewMessage {
        mailbox,
        body: format!("{subject}, in full"),
        subject: Some(subject.to_string()),
        sender: "bot:gamma".to_string(),
        sent_at: FIXED_INSTANT,
        in_reply_to: None,
        sender_mail_waiting_at_send: None,
        posted_by_session: None,
        supersedes: None,
    };
    let mut posted = Vec::new();
    for (mailbox, subject) in [(homers, "For the person"), (gammas, "For the bot")] {
        posted.push(
            mailboxes
                .post_message(post(mailbox, subject))
                .await
                .expect("posted")
                .written()
                .expect("the post landed")
                .id,
        );
    }
    let to_gamma = posted.pop().expect("two posts");
    let to_homer = posted.pop().expect("two posts");

    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let ui = Ui::new(
        &UiConfig {
            client_id: CLIENT_ID.to_string(),
            base_url: format!("http://{addr}"),
        },
        endpoints,
        idp.validator_for(CLIENT_ID, &[READER]),
        reqwest::Client::new(),
    );
    let state = AppState {
        apps: Default::default(),
        metrics: None,
        resource: format!("http://{addr}/mcp"),
        issuer: Some(support::ISS.to_string()),
        validator: None,
        metadata_url: format!("http://{addr}/.well-known/oauth-protected-resource"),
        reads: stack.harness.reads.clone(),
        writes: stack.harness.writes.clone(),
        search: stack.search.clone(),
        session_log: mailboxes.door("sessions"),
        counting: Arc::new(jojobot_adapters::counting::Counting::new(
            mailboxes.door("sessions"),
            jojobot_domain::clock::Clock::Real,
        )),
        mailboxes: mailboxes.clone(),
        teachings: Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        requests: None,
        registry: stack.registry.clone(),
        ui: Some(Arc::new(ui)),
        clock: jojobot_domain::clock::Clock::default(),
        quiet_after: None,
    };
    let ct = CancellationToken::new();
    let app = build_app(state, ct.child_token());
    let shutdown = ct.clone();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { shutdown.cancelled().await })
            .await
            .unwrap();
    });
    let cookie = log_in(&browser(), addr, "/").await;
    Served {
        addr,
        ct,
        mailboxes,
        cookie,
        to_homer,
        to_gamma,
    }
}

impl Served {
    /// A page, as the logged-in browser reads it.
    async fn page(&self, path: &str) -> String {
        browser()
            .get(format!("http://{}{path}", self.addr))
            .header(reqwest::header::COOKIE, &self.cookie)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap()
    }

    /// One of the page's two POSTs, from this origin, with the session cookie.
    async fn post(&self, action: &str, id: &MessageId) -> reqwest::StatusCode {
        browser()
            .post(format!("http://{}/ui/mail/{action}", self.addr))
            .header(reqwest::header::COOKIE, &self.cookie)
            .header(reqwest::header::ORIGIN, format!("http://{}", self.addr))
            .form(&[("id", id.as_str()), ("note", "seen")])
            .send()
            .await
            .unwrap()
            .status()
    }

    /// The state a message is in, read from the store and not from a page.
    async fn state_of(&self, id: &MessageId) -> String {
        self.mailboxes
            .message_by_id(id)
            .await
            .expect("the board reads")
            .expect("the message exists")
            .state
            .to_string()
    }
}

/// **A record that names a bot as the operator opens no mail from the browser.**
/// Both POSTs on a message in the bot's box are refused and the message stays
/// new; the page of the handle the record names says it is not a person. Paired:
/// with a person named, the same two POSTs on that person's message land.
#[tokio::test]
async fn a_record_naming_a_bot_as_operator_opens_and_finishes_no_mail() {
    let bot_named = serve("bot:gamma", 1).await;
    for action in ["open", "processed"] {
        let status = bot_named.post(action, &bot_named.to_gamma).await;
        assert!(
            status.is_client_error(),
            "{action} on a bot's mail is refused when the record names the bot: {status}"
        );
        assert_eq!(bot_named.state_of(&bot_named.to_gamma).await, "new");
    }
    let page = bot_named.page("/bot:gamma/").await;
    assert!(
        page.contains("not a person"),
        "the page says why, in the MCP side's words: {page}"
    );
    let person_page = bot_named.page("/person:homer/").await;
    assert!(
        !person_page.contains("For the person"),
        "no box is shown while the operator is not a person: {person_page}"
    );
    bot_named.ct.cancel();

    let person_named = serve("person:homer", 1).await;
    let opened = person_named.post("open", &person_named.to_homer).await;
    assert!(opened.is_redirection(), "{opened}");
    assert_eq!(person_named.state_of(&person_named.to_homer).await, "read");
    let marked = person_named.post("processed", &person_named.to_homer).await;
    assert!(marked.is_redirection(), "{marked}");
    assert_eq!(
        person_named.state_of(&person_named.to_homer).await,
        "processed"
    );
    person_named.ct.cancel();
}

/// **A person who owns two boxes is damage, and the page does not pick one.** The
/// page names the damage and shows no box, and both POSTs are refused with the
/// message untouched. Paired: with one box they land.
#[tokio::test]
async fn an_operator_owning_two_boxes_is_damage_and_neither_is_picked() {
    let two = serve("person:homer", 2).await;
    let page = two.page("/person:homer/").await;
    let names: Vec<String> = two
        .mailboxes
        .list_mailboxes()
        .await
        .expect("the board reads")
        .into_iter()
        .filter(|held| held.owner.as_str() == "person:homer")
        .map(|held| held.name.as_str().to_string())
        .collect();
    assert!(
        page.contains(
            &jojobot_mcp::orientation::instance_zone::operator_owns_several_boxes(&names)
        ),
        "the page says the sentence the verbs say, naming both boxes: {page}"
    );
    assert!(
        !page.contains("For the person"),
        "the page does not pick a box: {page}"
    );
    for action in ["open", "processed"] {
        let status = two.post(action, &two.to_homer).await;
        assert!(
            !status.is_redirection() && !status.is_success(),
            "{action} is refused when the person owns two boxes: {status}"
        );
        assert_eq!(two.state_of(&two.to_homer).await, "new");
    }
    two.ct.cancel();

    let one = serve("person:homer", 1).await;
    let page = one.page("/person:homer/").await;
    assert!(page.contains("For the person"), "{page}");
    let opened = one.post("open", &one.to_homer).await;
    assert!(opened.is_redirection(), "{opened}");
    assert_eq!(one.state_of(&one.to_homer).await, "read");
    one.ct.cancel();
}

// **The operator's mail page tells an instance with no operator from an
// instance whose record cannot be read** (rule 130).
//
// One server, three states of the same action. With no operator recorded the
// action is a 404 that says there is no operator. With the State unable to
// answer, so that the instance's record cannot be read, it is a 502, never that
// 404. Once an operator is recorded and the State answers again, the same action
// lands.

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
