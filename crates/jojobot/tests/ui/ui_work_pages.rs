use crate::html_assertions::element;
use crate::support;
use crate::support::ui_board::*;
use crate::support::{browser, log_in, spawn_idp};
use crate::ui_home::page_through;
use crate::ui_views::memory_with_a_board;
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::testing::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test]
async fn a_pieces_of_work_page_leads_with_its_status_needs_owner_and_history() {
    let board = memory_with_a_board().await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let page = |path: &'static str| {
        let client = client.clone();
        let cookie = cookie.clone();
        async move { read_text(&client, addr, path, &cookie).await }
    };

    // The work that is under way, owned, and needed by other work.
    let omicron = page("/project:atlas/work:omicron/").await;
    let work = element(&omicron, "work", "section");
    assert!(work.contains("<dd>now</dd>"), "{work}");
    assert!(
        work.contains("href=\"/bot:marge/\""),
        "the owner is a link: {work}"
    );
    // Its status was "next" before it was "now": the newest write leads.
    let history = element(&omicron, "status-history", "ul");
    assert!(
        history.contains(">now<") && history.contains(">next<"),
        "{history}"
    );

    // The work that needs it says so, as a link, and has no owner to name.
    let tau = page("/project:atlas/work:tau/").await;
    let work = element(&tau, "work", "section");
    assert!(
        work.contains("href=\"/project:atlas/work:omicron/\""),
        "what it needs is a link: {work}"
    );
    assert!(work.contains("<dd>next</dd>"), "{work}");
    // The generic page follows, and a page of another kind carries no such box.
    assert!(tau.contains("<h2>Below here</h2>"), "{tau}");
    assert!(!page("/project:atlas/").await.contains("id=\"work\""));
    ct.cancel();
}

// The typed pages read their data through the shared read, not through the
// store: what a page shows is what the verb's answer carries.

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
            .capture(set_on(
                build_new_fact(
                    work.clone(),
                    "where the work stands",
                    jiff::civil::Date::constant(2026, 3, day),
                )
                .with_fields(
                    [("status".to_string(), word.to_string())]
                        .into_iter()
                        .collect(),
                ),
            ))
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

/// **A work page names the run that declared it, read through the query handle
/// and not the sessions port.** The write keeps the run's public name; the card
/// the bot's runs hold answers to it. A page that was given no runs would list the
/// declaration with no session link.
#[tokio::test]
async fn a_work_page_names_the_run_that_declared_it() {
    use jojobot_domain::memory::NewEntity;
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    let work = EntityId("work:sigma".into());
    memory
        .add_entity(NewEntity::new(work.clone(), "Sigma", "the fixture roster"))
        .await
        .expect("the work is written");
    let mut declared = build_new_fact(
        EntityId("bot:otto".into()),
        jojobot_domain::memory::review::WORKING_ON_RECORD,
        jiff::civil::Date::constant(2026, 3, 10),
    );
    declared.fields = [(
        jojobot_domain::memory::kinds::WORKING_ON.to_string(),
        work.as_str().to_string(),
    )]
    .into();
    declared.sets = [jojobot_domain::memory::kinds::WORKING_ON.to_string()].into();
    declared.session = Some("pt1x".to_string());
    memory
        .capture(declared)
        .await
        .expect("the declaration is written");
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

    let page = read(&client, addr, "/work:sigma/", &cookie)
        .await
        .text()
        .await
        .unwrap();

    assert!(
        page.contains("#session-pt1x\">pt1x</a>"),
        "the declaring run is linked on the work page: {page}"
    );
    ct.cancel();
}

/// **A work page lists the things once, however many bots there are.** It reads
/// every bot's declarations in one question; a question for each bot listed every
/// thing again for each one. The lists are counted and the page is not timed.
#[tokio::test]
async fn a_work_page_lists_the_things_no_more_often_for_more_bots() {
    let board = seeded_log_board().await;
    let writes = &board.stack.harness.writes;
    writes
        .add_entity(NewEntity::new(
            EntityId("work:sigma".into()),
            "Sigma",
            "the fixture roster",
        ))
        .await
        .expect("the work is written");
    let listed = Arc::new(AtomicUsize::new(0));
    let counted = listed.clone();
    let reads = board.reads().with_subject_fault(move |read, _| {
        if read == "list_entities" {
            counted.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    });
    let queries = jojobot_mcp::memory::view_run::handle(
        reads,
        board.stack.harness.sessions.clone(),
        board.stack.search.clone(),
    );
    page_through(&board, queries.clone(), "/work:sigma/").await;
    let before = listed.swap(0, Ordering::Relaxed);
    for (handle, name) in [("bot:milhouse", "Milhouse"), ("bot:nelson", "Nelson")] {
        writes
            .add_entity(NewEntity::new(
                EntityId(handle.into()),
                name,
                "the fixture roster",
            ))
            .await
            .expect("the bot is written");
    }
    page_through(&board, queries, "/work:sigma/").await;

    assert_eq!(listed.load(Ordering::Relaxed), before);
}
