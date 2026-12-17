use crate::html_assertions::{element, left_out, place, section};
use crate::support;
use crate::support::ui_board::*;
use crate::ui_views::memory_with_a_reporting_line;
use jiff::Timestamp;
use jiff::civil::Date;
use jojobot_adapters::testing::log_harness::LogHarness;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::mail::Mail;
use jojobot_domain::mailbox::{MailboxName, NewMessage};
use jojobot_domain::memory::{EntityId, NewEntity, NewFact};
use jojobot_mcp::orientation::instance_zone::unzoned_frame;
use std::sync::Arc;

/// The text of the one folded block in this chunk of a page.
fn summary_of(chunk: &str) -> &str {
    let opened = chunk
        .split_once("<summary>")
        .unwrap_or_else(|| panic!("nothing is folded here: {chunk}"))
        .1;
    opened
        .split_once("</summary>")
        .unwrap_or_else(|| panic!("a summary that never closes: {chunk}"))
        .0
}

// --- the other record types -------------------------------------------------

#[tokio::test]
async fn a_bot_page_shows_the_mailbox_it_owns_and_the_mail_in_it() {
    let (addr, ct, client, cookie) = signed_in().await;

    let body = read_text(&client, addr, "/bot:otto/", &cookie).await;

    let mail = section(&body, "mailbox");
    assert!(
        mail.contains("A second pair of eyes"),
        "a message's subject is what a reader scans: {body}"
    );
    assert!(
        mail.contains("bot:assistant"),
        "who sent it is half of what a message is: {body}"
    );
    assert!(
        mail.contains("new"),
        "the state is what says whether anybody has taken it: {body}"
    );
    ct.cancel();
}

/// `n` moments one minute apart, the first at the fixed instant.
fn minute(n: usize) -> jiff::Timestamp {
    FIXED_INSTANT + jiff::SignedDuration::from_secs(60 * n as i64)
}

/// Otto and the box it owns, with no mail in it and no run.
async fn otto_bare_over_the_log() -> LogBoard {
    let board = otto_without_mail_over_the_log_at(jojobot_domain::clock::Clock::Real).await;
    board
        .mailboxes
        .create_mailbox(
            &MailboxName("otto".to_string()),
            &EntityId("bot:otto".into()),
            None,
        )
        .await
        .expect("the box opens");
    board
}

/// The page of a bot holding `n` messages, the first sent earliest.
async fn otto_page_with_mail(n: usize) -> String {
    let board = otto_bare_over_the_log().await;
    for i in 1..=n {
        board
            .mailboxes
            .post_message(NewMessage {
                mailbox: MailboxName("otto".to_string()),
                body: format!("body {i}"),
                subject: Some(format!("mail-{i:02}")),
                sender: "bot:assistant".to_string(),
                sent_at: minute(i),
                in_reply_to: None,
                sender_mail_waiting_at_send: None,
                posted_by_session: None,
                supersedes: None,
            })
            .await
            .expect("the message is posted");
    }
    page_over_the_log(&board, "/bot:otto/").await
}

/// **A bot's page holds the newest twenty messages, newest first, and says how
/// many it left out.** Over the limit: the newest twenty are there and the five
/// before them are not, and the count is five. At the limit: all twenty and no
/// line, so a page that always said something would fail here, and a page that
/// always cut would fail above.
#[tokio::test]
async fn a_bot_page_holds_the_newest_twenty_messages_and_counts_the_rest() {
    let over = otto_page_with_mail(25).await;
    for kept in 6..=25 {
        assert!(
            over.contains(&format!("mail-{kept:02}")),
            "mail-{kept:02}: {over}"
        );
    }
    for dropped in 1..=5 {
        assert!(
            !over.contains(&format!("mail-{dropped:02}")),
            "mail-{dropped:02} is older than the twenty: {over}"
        );
    }
    assert!(
        place(&over, "mail-25") < place(&over, "mail-24"),
        "the newest comes first: {over}"
    );
    assert_eq!(left_out(&over, "mailbox-left-out"), Some(5), "{over}");
    assert!(
        over.contains("25 new"),
        "the counts above the table still count the whole box: {over}"
    );

    let at = otto_page_with_mail(20).await;
    for kept in 1..=20 {
        assert!(
            at.contains(&format!("mail-{kept:02}")),
            "mail-{kept:02}: {at}"
        );
    }
    assert_eq!(left_out(&at, "mailbox-left-out"), None, "{at}");
}

/// The page of a bot holding `n` runs, each with one beat, the first earliest.
async fn otto_page_with_runs(n: usize) -> String {
    let board = otto_bare_over_the_log().await;
    for i in 1..=n {
        support::ui_board::seed_log_run(
            &board.stack.harness.sessions,
            "bot:otto",
            &format!("r{i:03}"),
            &format!("focus-{i:02}"),
            minute(i),
            &[(&format!("beat-{i:02}"), minute(i))],
        )
        .await;
    }
    page_over_the_log(&board, "/bot:otto/").await
}

/// **A bot's page lists every run and writes out the chronologies of the newest
/// twenty**, then says how many it left out. The table is one line a run, so it
/// is the index of what exists; the chronologies are what grows.
#[tokio::test]
async fn a_bot_page_writes_out_the_newest_twenty_chronologies_and_counts_the_rest() {
    let over = otto_page_with_runs(25).await;
    let runs = section(&over, "sessions");
    for every in 1..=25 {
        assert!(
            runs.contains(&format!("focus-{every:02}")),
            "the table keeps a line for run {every}: {over}"
        );
    }
    for kept in 6..=25 {
        assert!(
            over.contains(&format!("beat-{kept:02}")),
            "beat-{kept:02}: {over}"
        );
    }
    for dropped in 1..=5 {
        assert!(
            !over.contains(&format!("beat-{dropped:02}")),
            "beat-{dropped:02} is in a run older than the twenty: {over}"
        );
    }
    assert!(
        place(&over, "Chronology of r025") < place(&over, "Chronology of r024"),
        "the newest run comes first: {over}"
    );
    assert_eq!(left_out(&over, "sessions-left-out"), Some(5), "{over}");

    let at = otto_page_with_runs(20).await;
    for kept in 1..=20 {
        assert!(
            at.contains(&format!("beat-{kept:02}")),
            "beat-{kept:02}: {at}"
        );
    }
    assert_eq!(left_out(&at, "sessions-left-out"), None, "{at}");
}

#[tokio::test]
async fn a_bot_page_shows_its_runs_and_what_each_one_recorded() {
    let (addr, ct, client, cookie) = signed_in().await;

    let body = read_text(&client, addr, "/bot:otto/", &cookie).await;

    let runs = section(&body, "sessions");
    assert!(
        runs.contains("pt1x"),
        "a run is told from another by its sid: {body}"
    );
    assert!(
        runs.contains("Reading the survey"),
        "the focus says what the run is for: {body}"
    );
    assert!(
        runs.contains("abandoned"),
        "the run's last beat is months old, so the page reads it as stopped: {body}"
    );
    assert!(
        body.contains("Set out to read the survey end to end."),
        "the chronology is the record of the run, so it is on the page: {body}"
    );
    ct.cancel();
}

#[tokio::test]
async fn a_long_body_and_a_long_beat_are_collapsed_to_their_opening_and_still_whole_on_the_page() {
    let (addr, ct, client, cookie) = signed_in().await;

    let body = read_text(&client, addr, "/bot:otto/", &cookie).await;
    let mail = section(&body, "mailbox");

    // Collapsed: the ellipsis is what the digest strategy adds when it cuts, so
    // a summary carrying one is a body shown by its opening.
    let summary = summary_of(mail);
    assert!(
        summary.contains('…'),
        "a long body is folded to the opening the digest strategy renders: {mail}"
    );
    assert!(
        summary.contains("bytes"),
        "a folded block states how much of it there is: {mail}"
    );
    // And whole: the full text is on this page, not a fetch away. Without this
    // the assertion above passes against a page that threw the body out.
    assert!(
        mail.contains("This closing sentence is the tail of the long body."),
        "the whole body stays on the page: {mail}"
    );
    // The pairing that makes both mean something: the short message is NOT
    // collapsed, so a page that folded everything would fail here.
    assert_eq!(
        mail.matches("<details>").count(),
        1,
        "only the body that outgrew the budget is collapsed: {mail}"
    );

    // A chronology entry is somebody's writing at the same lengths a message
    // body reaches, so it is folded by the same rule rather than a second one.
    let chronology = body
        .split_once("<h3>")
        .expect("the chronology is on the page")
        .1;
    assert!(
        summary_of(chronology).contains('…'),
        "a long beat is folded to its opening: {chronology}"
    );
    assert!(
        chronology.contains("This closing sentence is the tail of the long beat."),
        "the whole beat stays on the page: {chronology}"
    );
    assert_eq!(
        chronology.matches("<details>").count(),
        1,
        "only the beat that outgrew the budget is collapsed: {chronology}"
    );
    ct.cancel();
}

#[tokio::test]
async fn a_bots_page_shows_the_chain_it_reports_through_and_who_reports_to_it() {
    let board = memory_with_a_reporting_line().await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let page = |path: &'static str| {
        let client = client.clone();
        let cookie = cookie.clone();
        async move { read_text(&client, addr, path, &cookie).await }
    };

    // ── upsilon: the chain from the head down to it, each step a link ─────────
    let upsilon = page("/bot:upsilon/").await;
    let chain = element(&upsilon, "chain", "p");
    let at = |handle: &str| {
        chain
            .find(&format!(">{handle}</a>"))
            .unwrap_or_else(|| panic!("{handle} is a step of upsilon's chain: {chain}"))
    };
    assert!(
        at("bot:rho") < at("bot:psi"),
        "the head comes first: {chain}"
    );
    assert!(
        chain.contains("href=\"/bot:rho/\"") && chain.contains("href=\"/bot:psi/\""),
        "{chain}"
    );
    // The page's own bot closes the chain and is not a link to itself.
    assert!(
        chain.trim_end().ends_with("bot:upsilon"),
        "the chain ends on the bot: {chain}"
    );
    assert!(
        !chain.contains("bot:nelson") && !chain.contains("bot:smithers"),
        "another line of reports is not upsilon's chain: {chain}"
    );

    // ── psi: upsilon is its report, and its own manager is not ──────────────
    let psi = page("/bot:psi/").await;
    let reports = element(&psi, "reports", "ul");
    assert!(
        reports.contains("href=\"/bot:upsilon/\"") && !reports.contains("bot:rho"),
        "{reports}"
    );

    // ── rho has no manager: a root, not an error ───────────────────────────
    let rho = page("/bot:rho/").await;
    let chain = element(&rho, "chain", "p");
    assert!(
        chain.trim_end().ends_with("bot:rho") && !chain.contains("href=\"/bot:"),
        "a bot with no manager is the whole of its own chain: {chain}"
    );
    assert!(
        !rho.contains("cannot be run") && element(&rho, "reports", "ul").contains("bot:psi"),
        "{rho}"
    );
    ct.cancel();
}

/// **A bot's page leaves out jojobot's record of the release notes the bot was
/// told, as `recall` does** (rule 498). The record is the one the start writes,
/// by the code that writes it in production, and not one made up here: the start
/// sends the bot the shipped notes and records that it was told. The bot's own
/// record is the paired positive: the page shows it.
#[tokio::test]
async fn a_bots_page_leaves_out_the_record_of_the_release_notes_it_was_told() {
    let board = otto_bare_over_the_log().await;
    let otto = EntityId("bot:otto".into());
    board
        .stack
        .harness
        .writes
        .capture(NewFact::about(
            otto.clone(),
            "keeps the kiln lit",
            Date::constant(2026, 3, 4),
        ))
        .await
        .expect("the claim is written");
    let mailboxes: Arc<Mail> = board.mailboxes.clone();
    jojobot_mcp::release_notes::send_unsent_notes(
        &board.stack.harness.writes,
        &board.stack.harness.reads,
        &mailboxes,
        &Default::default(),
    )
    .await;
    let recorded = board
        .stack
        .harness
        .reads
        .fields(&otto)
        .await
        .expect("otto reads")
        .contains_key(jojobot_domain::memory::RELEASE_NOTES_TOLD);
    assert!(recorded, "the start recorded what it sent otto");
    // The control for the absences below: the record, with its words, is in the
    // store, so a page that showed it would carry them.
    let held = board
        .stack
        .harness
        .reads
        .recall(&otto)
        .await
        .expect("otto reads");
    assert!(
        held.iter()
            .any(|fact| fact.content.contains("keeps here the release notes")),
        "the ledger record is held, with its words: {held:?}"
    );
    let page = page_over_the_log(&board, "/bot:otto/").await;
    assert!(page.contains("keeps the kiln lit"), "{page}");
    assert!(
        !page.contains("keeps here the release notes"),
        "the ledger is left out of the page: {page}"
    );
    assert!(
        !page.contains("release_notes_told"),
        "and so is the key it keeps on the bot: {page}"
    );
}

// **The day a past run is dated with is read in the instance's zone, and a UTC
// instance reads the day UTC does.** The page of a piece of work lists the past
// runs that declared it and gives each the day its moment falls on; the page
// asks the instance's zone for that day, then the clock turns the moment into a
// day in it. This holds the two pieces the page composes, at a moment close
// enough to midnight that the zones disagree about the day. The story
// `working_on_page` holds the page itself.

/// An instance whose record states `zone`, or states none.
async fn instance(zone: Option<&str>) -> LogHarness {
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    let memory = LogHarness::boot(&Default::default(), &shipped).await;
    let record = EntityId("topic:instance".to_string());
    memory
        .writes
        .add_entity(NewEntity::new(
            record.clone(),
            "Our instance",
            "the operator",
        ))
        .await
        .expect("the record is written")
        .written()
        .expect("nothing collides with it");
    if let Some(zone) = zone {
        let mut stated = NewFact::about(
            record,
            "the zone the instance dates a day in",
            jiff::civil::date(2026, 3, 1),
        );
        stated.fields = [("timezone".to_string(), zone.to_string())]
            .into_iter()
            .collect();
        stated.sets = ["timezone".to_string()].into_iter().collect();
        memory
            .writes
            .capture(stated)
            .await
            .expect("the zone is written");
    }
    memory
}

/// The day the page would give a run at `moment`, on an instance in `zone`.
async fn dated(zone: Option<&str>, moment: &str) -> String {
    let memory = instance(zone).await;
    let frame = unzoned_frame(&memory.reads).await;
    Clock::default()
        .day_of(moment.parse::<Timestamp>().expect("a moment"), &frame)
        .to_string()
}

/// A run at half past two in the morning UTC is still the evening before in
/// New York and already the next day in Auckland, and a UTC instance, or one that
/// states no zone, dates it the day UTC does. Each zone is paired with the UTC
/// reading of the same moment, so the case cannot pass on a build that always
/// reads UTC.
#[tokio::test]
async fn a_run_near_midnight_is_dated_by_the_instances_zone_and_a_utc_instance_agrees_with_utc() {
    let moment = "2026-03-05T02:30:00Z";
    assert_eq!(dated(Some("UTC"), moment).await, "2026-03-05");
    assert_eq!(dated(None, moment).await, "2026-03-05", "no zone is UTC");
    assert_eq!(
        dated(Some("America/New_York"), moment).await,
        "2026-03-04",
        "the evening before, west of UTC"
    );
    assert_eq!(
        dated(Some("Pacific/Auckland"), "2026-03-05T12:30:00Z").await,
        "2026-03-06",
        "already the next day"
    );
    assert_eq!(
        dated(Some("UTC"), "2026-03-05T12:30:00Z").await,
        "2026-03-05",
        "the same moment on a UTC instance"
    );
}

/// A run of `bot` that began `n` minutes after the epoch, with `beats` beats.
async fn begin_run(board: &support::ui_board::LogBoard, bot: &str, n: i64, beats: usize) {
    // The bot is a thing a run belongs to; one that is already there answers blocked, which
    // is fine here.
    let _ = board
        .stack
        .harness
        .writes
        .add_entity(jojobot_domain::memory::NewEntity::new(
            EntityId(bot.into()),
            bot,
            "the fixture roster",
        ))
        .await;
    let sessions = &board.stack.harness.sessions;
    let at = |minute: i64| jiff::Timestamp::from_second(1_700_000_000 + minute * 60).unwrap();
    let texts: Vec<String> = (0..beats)
        .map(|beat| format!("beat-{n:02}-{beat}"))
        .collect();
    let beats: Vec<(&str, jiff::Timestamp)> =
        texts.iter().map(|text| (text.as_str(), at(n))).collect();
    support::ui_board::seed_log_run(
        sessions,
        bot,
        &format!("r{n:03}"),
        &format!("focus-{n:02}"),
        at(n),
        &beats,
    )
    .await;
}

/// **Runs asked of the shared boundary** as the asker, the way the page asks.
async fn runs_asked(
    queries: &jojobot_query_api::QueryHandle,
    asker: &jojobot_domain::actor::Actor,
    bot: &EntityId,
    chronologies: usize,
) -> Result<jojobot_query_api::Runs, jojobot_query_api::RunsFailed> {
    let asked = jojobot_query_api::Question::of_runs(jojobot_query_api::RunsAsk {
        bot: Some(bot.clone()),
        chronologies,
        ..Default::default()
    });
    queries
        .ask(asker, asked)
        .await
        .unwrap_or_else(|_| panic!("a runs question walks nothing and cannot fail there"))
        .runs
        .expect("the answer carries the runs asked for")
}

/// **The operator reads a bot's runs through the shared boundary: every run,
/// newest first, and the chronologies of the newest few that wrote any.** A run
/// with no beat is in the list and has no chronology, so the count of
/// chronologies is of runs with beats and not of runs.
#[tokio::test]
async fn the_operator_reads_a_bots_runs_newest_first_with_the_chronologies_of_the_newest_few() {
    use jojobot_domain::actor::Actor;
    let board = seeded_log_board().await;
    for n in 1..=5 {
        begin_run(&board, "bot:lambda", n, 2).await;
    }
    // The newest run wrote nothing: it is in the table and has no chronology.
    begin_run(&board, "bot:lambda", 6, 0).await;
    let queries = jojobot_mcp::memory::view_run::handle(
        board.reads(),
        board.stack.harness.sessions.clone(),
        board.stack.search.clone(),
    );

    let read = runs_asked(
        &queries,
        &Actor::Operator,
        &EntityId("bot:lambda".into()),
        2,
    )
    .await
    .expect("the operator reads a bot's runs");
    let focuses: Vec<&str> = read
        .summaries
        .iter()
        .map(|run| run.focus.as_str())
        .collect();
    assert_eq!(
        focuses,
        [
            "focus-06", "focus-05", "focus-04", "focus-03", "focus-02", "focus-01"
        ],
        "every run, newest first"
    );
    let written: Vec<String> = read
        .chronologies
        .iter()
        .map(|run| run.entries[0].text.clone())
        .collect();
    assert_eq!(
        written,
        ["beat-05-0", "beat-04-0"],
        "the chronologies of the two newest runs that wrote a beat, and none for the empty one"
    );
}

/// **A bot reads its own runs and no other bot's, and an app reads none.** Beside
/// the refusals the same asker reads what it may, so a refusal is not an
/// empty read.
#[tokio::test]
async fn a_bot_reads_its_own_runs_not_another_bots_and_an_app_reads_none() {
    use jojobot_domain::actor::Actor;
    use jojobot_query_api::RunsFailed;
    let board = seeded_log_board().await;
    begin_run(&board, "bot:lambda", 1, 1).await;
    begin_run(&board, "bot:omega", 2, 1).await;
    let queries = jojobot_mcp::memory::view_run::handle(
        board.reads(),
        board.stack.harness.sessions.clone(),
        board.stack.search.clone(),
    );
    let lambda = EntityId("bot:lambda".into());

    let own = runs_asked(&queries, &Actor::Bot(lambda.clone()), &lambda, 5)
        .await
        .expect("a bot reads its own runs");
    assert_eq!(own.summaries.len(), 1);

    let other = runs_asked(
        &queries,
        &Actor::Bot(EntityId("bot:omega".into())),
        &lambda,
        5,
    )
    .await;
    assert!(
        matches!(other, Err(RunsFailed::NotYours)),
        "another bot's runs are not a bot's to read: {other:?}"
    );
    let app = runs_asked(
        &queries,
        &Actor::App(jojobot_domain::app::AppId::parse("springfield-watch").unwrap()),
        &lambda,
        5,
    )
    .await;
    assert!(
        matches!(app, Err(RunsFailed::NotYours)),
        "an app reads no run: {app:?}"
    );
}

/// **A read that names no bot reads no run and still counts them, and what a bot
/// is served is the days of the runs it is given, not of every bot.** The counts
/// are what a browse is told it was not shown.
#[tokio::test]
async fn a_read_with_no_bot_counts_and_the_served_days_are_those_of_the_runs_returned() {
    use jojobot_domain::actor::Actor;
    let board = seeded_log_board().await;
    begin_run(&board, "bot:lambda", 1, 1).await;
    begin_run(&board, "bot:omega", 2, 1).await;
    let queries = jojobot_mcp::memory::view_run::handle(
        board.reads(),
        board.stack.harness.sessions.clone(),
        board.stack.search.clone(),
    );
    let lambda = EntityId("bot:lambda".into());
    let day = jiff::civil::date(2026, 9, 2);
    for run in ["r001", "r002"] {
        support::ui_board::seed_log_served(&board.stack.harness.sessions, run, day, 100).await;
    }

    let asked = |bot: Option<EntityId>| {
        jojobot_query_api::Question::of_runs(jojobot_query_api::RunsAsk {
            bot,
            counts: true,
            served: true,
            ..Default::default()
        })
    };
    let counted = queries
        .ask(&Actor::System("probe".into()), asked(None))
        .await
        .unwrap_or_else(|_| panic!("a runs question cannot fail in the walk"))
        .runs
        .expect("the answer carries the runs")
        .unwrap_or_else(|_| panic!("a read that names no bot is not refused"));
    assert!(counted.summaries.is_empty(), "no bot named, no run read");
    assert_eq!(counted.counts.get(&lambda), Some(&1));
    assert_eq!(counted.counts.get(&EntityId("bot:omega".into())), Some(&1));

    let own = queries
        .ask(&Actor::Bot(lambda.clone()), asked(Some(lambda.clone())))
        .await
        .unwrap_or_else(|_| panic!("a runs question cannot fail in the walk"))
        .runs
        .expect("the answer carries the runs")
        .unwrap_or_else(|_| panic!("a bot reads its own runs"));
    let ids: Vec<_> = own.summaries.iter().map(|run| &run.run).collect();
    assert_eq!(ids.len(), 1, "only the bot's own run");
    assert_eq!(
        own.served.iter().map(|held| &held.run).collect::<Vec<_>>(),
        ids,
        "the days served are those of the run returned, not of another bot's"
    );
}
