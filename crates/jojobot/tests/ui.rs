use crate::support;
use crate::support::ui_board::*;
use crate::support::{browser, location, log_in, log_in_raw, query_of, session_pair, spawn_idp};
use std::sync::Arc;

// --- the tests -------------------------------------------------------------

/// **Every gated route sends a browser with no session to the login, carrying
/// the page it wanted.** One row per route family: the index, a node page and
/// the search page, so a route added outside the gate fails on its own row.
#[tokio::test]
async fn a_browser_with_no_session_is_sent_to_the_login() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_jojobot(endpoints, &[READER], &idp).await;

    for (path, carried) in [
        ("/", "next="),
        ("/person:alpha/", "person%3Aalpha"),
        ("/ui/search?q=widgets", "next="),
    ] {
        let response = browser()
            .get(format!("http://{addr}{path}"))
            .send()
            .await
            .unwrap();

        assert!(
            response.status().is_redirection(),
            "{path}: {}",
            response.status()
        );
        let to = location(&response);
        assert!(
            to.starts_with("/ui/login"),
            "the gate must send a person to the login, not refuse them: {path} -> {to}"
        );
        assert!(
            to.contains(carried),
            "the login must be told where the browser was going: {path} -> {to}"
        );
    }
    ct.cancel();
}

#[tokio::test]
async fn the_login_sends_the_browser_to_the_issuer_with_a_pkce_challenge() {
    let idp = support::TestIdp::new();
    let (idp_addr, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_jojobot(endpoints, &[], &idp).await;

    let response = browser()
        .get(format!("http://{addr}/ui/login?next=%2F"))
        .send()
        .await
        .unwrap();

    let to = location(&response);
    assert!(
        to.starts_with(&format!("http://{idp_addr}/authorize?")),
        "the login must go to the issuer's authorization endpoint: {to}"
    );
    let query = query_of(&to);
    assert_eq!(query.get("client_id").map(String::as_str), Some(CLIENT_ID));
    assert_eq!(query.get("response_type").map(String::as_str), Some("code"));
    assert_eq!(
        query.get("redirect_uri").map(String::as_str),
        Some(format!("http://{addr}/ui/callback").as_str())
    );
    assert_eq!(
        query.get("code_challenge_method").map(String::as_str),
        Some("S256"),
        "a login without PKCE is a code anybody who intercepts it can redeem"
    );
    assert!(query.contains_key("code_challenge"));
    assert!(query.contains_key("state"));
    ct.cancel();
}

#[tokio::test]
async fn a_subject_off_the_allowlist_is_refused_and_gets_no_session() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for("sub-somebody-else", CLIENT_ID)).await;
    // The allowlist names the reader; the issuer will vouch for somebody else.
    let (addr, ct) = spawn_jojobot(endpoints, &[READER], &idp).await;
    let client = browser();

    let turned_away = client.get(format!("http://{addr}/")).send().await.unwrap();
    let sent_out = client
        .get(format!("http://{addr}{}", location(&turned_away)))
        .send()
        .await
        .unwrap();
    let back = client.get(location(&sent_out)).send().await.unwrap();
    let refused = client.get(location(&back)).send().await.unwrap();

    assert_eq!(refused.status(), reqwest::StatusCode::FORBIDDEN);
    assert!(
        refused.headers().get(reqwest::header::SET_COOKIE).is_none(),
        "a refused login must not open a session"
    );
    ct.cancel();
}

#[tokio::test]
async fn a_callback_this_server_never_started_is_refused() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_jojobot(endpoints, &[READER], &idp).await;

    let response = browser()
        .get(format!(
            "http://{addr}/ui/callback?code=made-up&state=made-up"
        ))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
    assert!(
        response
            .headers()
            .get(reqwest::header::SET_COOKIE)
            .is_none()
    );
    ct.cancel();
}

#[tokio::test]
async fn a_login_is_spent_once() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_jojobot(endpoints, &[READER], &idp).await;
    let client = browser();

    // Walk the flow by hand so the callback URL is still in hand to replay.
    let turned_away = client.get(format!("http://{addr}/")).send().await.unwrap();
    let sent_out = client
        .get(format!("http://{addr}{}", location(&turned_away)))
        .send()
        .await
        .unwrap();
    let back = client.get(location(&sent_out)).send().await.unwrap();
    let callback = location(&back);

    let first = client.get(&callback).send().await.unwrap();
    assert!(first.status().is_redirection(), "the first use logs in");

    let replayed = client.get(&callback).send().await.unwrap();
    assert_eq!(
        replayed.status(),
        reqwest::StatusCode::BAD_REQUEST,
        "a callback replayed with a spent state must not open a second session"
    );
    ct.cancel();
}

/// **The flags are the session's whole defence, so they are asserted, not
/// discarded.** The cookie value alone says nothing about what reaches it:
/// `HttpOnly` is what keeps a script on the page from reading it, and
/// `SameSite` is what stops another site spending it on the reader's behalf.
///
/// `Secure` is the one that is conditional — it is taken from the **configured
/// origin**, so both branches are walked here. An instance served over https
/// must never hand its cookie to a plain-http request; an instance configured
/// over http would never see the cookie come back at all if it did.
#[tokio::test]
async fn the_session_cookie_is_closed_to_script_and_to_another_site() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_jojobot(endpoints, &[READER], &idp).await;
    let client = browser();

    let set_cookie = log_in_raw(&client, addr, "/").await;

    // The positive the negatives lean on: this is a real session cookie, not an
    // empty header a `contains` would be asked about in vain.
    assert!(
        session_pair(&set_cookie).contains('=')
            && session_pair(&set_cookie).split('=').nth(1) != Some(""),
        "a completed login must set a session cookie with a value: {set_cookie}"
    );
    assert!(
        set_cookie.contains("HttpOnly"),
        "a cookie a script can read is a cookie an XSS takes: {set_cookie}"
    );
    assert!(
        set_cookie.contains("SameSite=Lax"),
        "without SameSite another site spends the session on the reader's behalf: {set_cookie}"
    );
    assert!(
        !set_cookie.contains("; Secure"),
        "an origin configured over plain http would never get a Secure cookie back: {set_cookie}"
    );
    ct.cancel();

    // The other branch of the one conditional flag. The process still listens on
    // plain TCP — there is no TLS in this test — so the issuer's callback comes
    // back addressed `https` and the scheme is swapped to reach the same
    // handler. What is under test is the cookie that handler writes.
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_log_jojobot_clocked(
        endpoints,
        &[READER],
        &idp,
        &seeded_log_board().await,
        "https",
        None,
        "",
        jojobot_domain::clock::Clock::Real,
    )
    .await;
    let client = browser();

    let turned_away = client.get(format!("http://{addr}/")).send().await.unwrap();
    let sent_out = client
        .get(format!("http://{addr}{}", location(&turned_away)))
        .send()
        .await
        .unwrap();
    let back = client.get(location(&sent_out)).send().await.unwrap();
    let callback = location(&back);
    assert!(
        callback.starts_with(&format!("https://{addr}/ui/callback")),
        "the configured origin is what the issuer sends the browser back to: {callback}"
    );
    let opened = client
        .get(callback.replace("https://", "http://"))
        .send()
        .await
        .unwrap();
    let secure = opened
        .headers()
        .get(reqwest::header::SET_COOKIE)
        .expect("a completed login sets a session cookie")
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        secure.contains("; Secure"),
        "an origin configured over https must never hand its cookie to a plain-http request: \
         {secure}"
    );
    ct.cancel();
}

#[tokio::test]
async fn the_login_will_not_land_a_browser_off_this_server() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_jojobot(endpoints, &[READER], &idp).await;
    let client = browser();

    let cookie = log_in(&client, addr, "/").await;
    let _ = cookie;

    // A `next` pointing off-site is what turns a real login into an open
    // redirector, so it is dropped rather than honoured.
    let sent_out = client
        .get(format!(
            "http://{addr}/ui/login?next=https%3A%2F%2Felsewhere.example%2F"
        ))
        .send()
        .await
        .unwrap();
    let back = client.get(location(&sent_out)).send().await.unwrap();
    let landed = client.get(location(&back)).send().await.unwrap();

    assert_eq!(location(&landed), "/");
    ct.cancel();
}

/// **What a bot holds does not open a page.** A bot reaches this server with a
/// bearer token that `/mcp` accepts. The pages take a session cookie that only
/// a completed login mints, so the token is not a way in, however it is
/// presented: as the bearer it came as, as the value of the session cookie, or
/// as an ID token minted for the UI's own client. Every one of those is sent to
/// the login and shown no page. Paired with the same token at `/mcp`, which
/// lets it in (so it IS a real credential), and with a real login, which opens
/// the page (so the refusals are about the credential and not about the page).
#[tokio::test]
async fn what_a_bot_holds_does_not_open_a_page_and_a_real_session_does() {
    const BOT: &str = "sub-a-bot";
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let mcp = Arc::new(idp.validator(&[BOT]));
    let (addr, ct) = spawn_log_jojobot_clocked(
        endpoints,
        &[READER],
        &idp,
        &seeded_log_board().await,
        "http",
        Some(mcp),
        "",
        jojobot_domain::clock::Clock::Real,
    )
    .await;
    let bot_token = idp.token(BOT);
    let initialize = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"a-bot","version":"0"}}}"#;
    let at_mcp = |token: Option<String>| {
        let mut request = browser()
            .post(format!("http://{addr}/mcp"))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(initialize);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        request.send()
    };

    // ── the token is a real credential at /mcp, and nothing is not ──────────
    assert_eq!(
        at_mcp(None).await.unwrap().status(),
        reqwest::StatusCode::UNAUTHORIZED,
        "/mcp must refuse a call with no token, or the positive below proves nothing"
    );
    let let_in = at_mcp(Some(bot_token.clone())).await.unwrap().status();
    assert!(
        let_in.is_success(),
        "the bot's token must open /mcp, or it is no credential to refuse elsewhere: {let_in}"
    );

    // ── and it opens no page, in any of the shapes a bot could try ──────────
    let real_session = log_in(&browser(), addr, "/").await;
    let cookie_name = real_session
        .split_once('=')
        .map(|(name, _)| name.to_string())
        .expect("a session pair is name=value");
    let ui_id_token = idp.token_for(BOT, CLIENT_ID);
    for (how, request) in [
        (
            "as the bearer it came as",
            browser()
                .get(format!("http://{addr}/person:alpha/"))
                .bearer_auth(&bot_token),
        ),
        (
            "as the value of the session cookie",
            browser()
                .get(format!("http://{addr}/person:alpha/"))
                .header("cookie", format!("{cookie_name}={bot_token}")),
        ),
        (
            "as an ID token minted for the UI's client",
            browser()
                .get(format!("http://{addr}/person:alpha/"))
                .bearer_auth(&ui_id_token),
        ),
        (
            "as the bearer, at the index",
            browser()
                .get(format!("http://{addr}/"))
                .bearer_auth(&bot_token),
        ),
    ] {
        let response = request.send().await.unwrap();
        assert!(
            response.status().is_redirection(),
            "a bot's token {how} must be sent to the login, got {}",
            response.status()
        );
        let to = location(&response);
        assert!(to.starts_with("/ui/login"), "{how}: {to}");
        assert!(
            response.text().await.unwrap().is_empty(),
            "a bot's token {how} was shown a page body, not only redirected"
        );
    }

    // ── a real login does open the page ──────────────────────────────────────
    let opened = browser()
        .get(format!("http://{addr}/person:alpha/"))
        .header("cookie", &real_session)
        .send()
        .await
        .unwrap();
    assert_eq!(opened.status(), reqwest::StatusCode::OK);
    assert!(
        opened.text().await.unwrap().contains("person:alpha"),
        "the real session must be shown the page"
    );

    // ── and the session is no credential at /mcp ────────────────────────────
    let cookie_value = real_session
        .split_once('=')
        .map(|(_, value)| value.to_string())
        .expect("a session pair is name=value");
    assert_eq!(
        at_mcp(Some(cookie_value)).await.unwrap().status(),
        reqwest::StatusCode::UNAUTHORIZED,
        "the UI's session cookie must not be a bearer token for /mcp"
    );
    ct.cancel();
}

#[tokio::test]
async fn the_listing_does_not_take_over_what_was_already_served() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_jojobot(endpoints, &[READER], &idp).await;
    let client = browser();

    // The listing is mounted on a catch-all, so the paths that were already
    // there have to keep winning — and none of them may start answering the
    // login redirect the listing answers with.
    let health = client
        .get(format!("http://{addr}/healthz"))
        .send()
        .await
        .unwrap();
    assert_eq!(health.status(), reqwest::StatusCode::OK);
    assert_eq!(health.text().await.unwrap(), "ok");

    let metadata = client
        .get(format!(
            "http://{addr}/.well-known/oauth-protected-resource"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(metadata.status(), reqwest::StatusCode::OK);
    assert!(
        metadata
            .text()
            .await
            .unwrap()
            .contains("authorization_servers"),
        "the protected-resource metadata must still be the metadata"
    );

    // The route the whole agent surface lives on. A catch-all in front of it
    // would not fail loudly: `/mcp` is not a handle path, so the listing would
    // report it missing, and every client would read that as a server that does
    // not speak MCP.
    let mcp = client
        .get(format!("http://{addr}/mcp"))
        .send()
        .await
        .unwrap();
    assert!(
        !mcp.status().is_redirection(),
        "/mcp answers a program, not a person, so it is never sent to a login: {} to {}",
        mcp.status(),
        mcp.headers()
            .get(reqwest::header::LOCATION)
            .map_or("nowhere", |to| to.to_str().unwrap_or("nowhere")),
    );
    assert_ne!(
        mcp.status(),
        reqwest::StatusCode::NOT_FOUND,
        "the listing's catch-all must not swallow the transport"
    );
    // And it is the transport itself answering, not merely something that is
    // not the listing: the words are the streamable-HTTP transport's own.
    let refusal = mcp.text().await.unwrap();
    assert!(
        refusal.contains("text/event-stream"),
        "/mcp must still be the MCP transport, stating its own terms: {refusal}"
    );
    ct.cancel();
}

#[tokio::test]
async fn a_path_that_could_never_be_a_handle_is_not_found_rather_than_a_login() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_jojobot(endpoints, &[READER], &idp).await;

    // The listing is mounted on a catch-all, so every path this server does not
    // implement now reaches it. A path that is not a handle path can never name
    // an entity, so it is missing — telling a client probing for an endpoint to
    // go and log in names the wrong problem, and it is the one a client
    // discovering this server actually hits.
    for probe in [
        "/.well-known/oauth-authorization-server",
        "/robots.txt",
        "/nope/nope",
    ] {
        let response = browser()
            .get(format!("http://{addr}{probe}"))
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            reqwest::StatusCode::NOT_FOUND,
            "{probe} is not a listing path, so it is missing"
        );
    }

    // The pairing: a path that COULD name an entity still asks for a login,
    // because whether it does is not something an anonymous caller may learn.
    let gated = browser()
        .get(format!("http://{addr}/person:contract-ghost/"))
        .send()
        .await
        .unwrap();
    assert!(
        gated.status().is_redirection(),
        "a handle path is behind the login whether or not anything is filed at it"
    );
    ct.cancel();
}
