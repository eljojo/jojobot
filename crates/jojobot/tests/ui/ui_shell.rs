use crate::html_assertions::section;
use crate::support;
use crate::support::ui_board::*;
use crate::support::{browser, log_in, spawn_idp};
use crate::ui_views::{memory_with_a_board, memory_with_a_kitchen_thread, memory_with_two_loops};

/// Every rail a page can reach, read the way the next reader would read it:
/// `scan` is the memory rail whole — every doc, its entity, its prose and the
/// facts in its table — beside the mail on the board and the runs on record.
///
/// Rendered to strings so a difference prints as one, and sorted so a store's
/// ordering is never mistaken for a change.
struct Rails {
    memory: Vec<String>,
    mail: Vec<String>,
    runs: Vec<String>,
}

async fn rails(board: &LogBoard) -> Rails {
    use jojobot_domain::log::{LogStore, Position};
    let mut memory: Vec<String> = board
        .stack
        .harness
        .log()
        .read_from(Position::default(), usize::MAX)
        .await
        .expect("the log is readable")
        .iter()
        .map(|batch| format!("{batch:?}"))
        .collect();
    let mut mail: Vec<String> = board
        .mailboxes
        .scan_messages()
        .await
        .expect("the mail rail is readable")
        .iter()
        .map(|message| format!("{message:?}"))
        .collect();
    let mut runs: Vec<String> = board
        .stack
        .harness
        .sessions
        .read(|view| jojobot_domain::log::sessions::all_sessions(view.sessions))
        .expect("the State is lent")
        .expect("the runs are readable")
        .iter()
        .map(|run| format!("{run:?}"))
        .collect();
    memory.sort();
    mail.sort();
    runs.sort();
    Rails { memory, mail, runs }
}

/// **The listing is a window, and this is the pane.**
///
/// Looking through it must not change what is on the other side: a page that
/// took delivery of a message, began a run, or touched a doc would alter the
/// thing it was built to observe, and the bot on the other end would pay for it
/// — a message it never saw, gone from its next delivery.
///
/// **Every page kind, and every rail.** Each handler reaches a different set of
/// verbs — the index lists, a node page also recalls and scans, a bot page adds
/// the mail and the runs — and a rail nobody reads back is a rail a page is free
/// to write to.
#[tokio::test]
async fn looking_through_the_listing_writes_to_no_rail() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = seeded_log_board().await;
    let (addr, ct) = serve_over(endpoints, &[READER], &idp, &board).await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;

    let before = rails(&board).await;
    assert!(
        !before.memory.is_empty() && !before.mail.is_empty() && !before.runs.is_empty(),
        "two empty rails compare equal and prove nothing: {:?}",
        (&before.memory, &before.mail, &before.runs)
    );

    let index = read_text(&client, addr, "/", &cookie).await;
    let node = read_text(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;
    let bot = read_text(&client, addr, "/bot:otto/", &cookie).await;

    // The positive half, one per page: each really did serve the records it is
    // about to be checked against. Without it a handler that returned nothing
    // would pass every assertion below.
    assert!(
        index.contains("href=\"/person:alpha/\""),
        "the index must render the roots it is being checked for: {index}"
    );
    assert!(
        node.contains("The widget stall runs on Thursdays"),
        "the node page must render the facts held there: {node}"
    );
    assert!(
        section(&bot, "mailbox").contains("A second pair of eyes"),
        "the bot page must render the mail: {bot}"
    );
    assert!(
        section(&bot, "sessions").contains("pt1x"),
        "the bot page must render the runs: {bot}"
    );

    let after = rails(&board).await;
    assert_eq!(
        before.memory, after.memory,
        "serving a page rewrote the entity store"
    );
    assert_eq!(
        before.mail, after.mail,
        "serving a page took delivery, or moved mail the bot has never seen"
    );
    assert_eq!(
        before.runs, after.runs,
        "serving a page began, ended or swept a run — the page is not a boot"
    );
    ct.cancel();
}

/// **Escaping is a property of the served page, not of a function.**
///
/// Every value below is free text somebody wrote, and each reaches the browser
/// through a different call site. A pure-function test proves the escaper
/// transforms a string; it says nothing about whether the twenty places that
/// render one call it, and against a corpus with no markup in it the escaper is
/// the identity — so the corpus carries the markup and the assertion reads the
/// page.
#[tokio::test]
async fn markup_a_writer_typed_arrives_as_text_and_not_as_document() {
    let (addr, ct, client, cookie) = signed_in().await;

    for (path, fields) in [
        ("/", &["place-name"][..]),
        ("/place:shelbyville/", &["place-name"][..]),
        (
            "/person:alpha/topic:widgets/",
            &["fact-content", "prose"][..],
        ),
        (
            "/bot:otto/",
            &["message-subject", "message-body", "chronology-beat"][..],
        ),
    ] {
        let page = read_text(&client, addr, path, &cookie).await;
        for field in fields {
            let raw = typed(field);
            // The pair, in the same read: the value is on the page, and it is on
            // it as text. Either alone passes against a page that dropped the
            // value entirely.
            assert!(
                page.contains(&as_text(&raw)),
                "{path} must carry the {field} a writer typed, escaped: {page}"
            );
            assert!(
                !page.contains(&raw),
                "{path} handed a writer's markup to the browser as document, at the {field}: {page}"
            );
        }
    }
    ct.cancel();
}

// --- the one page style -----------------------------------------------------

/// The pages a logged-in browser can reach, each of a different kind: the index
/// of the roots, a bot's page with its box and runs, a nested node, and the page
/// a missing handle answers with.
const PAGES: [&str; 4] = [
    "/",
    "/bot:otto/",
    "/person:alpha/topic:widgets/",
    "/person:contract-ghost/",
];

#[tokio::test]
async fn every_page_wears_the_one_stylesheet_and_the_shell() {
    let (addr, ct, client, cookie) = signed_in().await;

    for path in PAGES {
        let page = read_text(&client, addr, path, &cookie).await;
        // The positive: the page carries the mockup's palette, once.
        assert_eq!(
            page.matches("<style>").count(),
            1,
            "{path} carries one stylesheet: {page}"
        );
        for colour in ["--ai: #2e4a7a", "--shu: #c8553d"] {
            assert!(page.contains(colour), "{path} lacks {colour}: {page}");
        }
        // The shell: a header bar with the mark, and the content in a main.
        assert!(
            page.contains("<header class=\"bar\"><span class=\"mark\">jojobot</span>"),
            "{path} has no header bar: {page}"
        );
        assert!(page.contains("<main>\n"), "{path} has no main: {page}");
        // The negative the positive depends on: the old page's own style is gone.
        assert!(
            !page.contains("max-width:60rem"),
            "{path} still carries the old inline style: {page}"
        );
    }
    ct.cancel();
}

#[tokio::test]
async fn the_header_walks_the_handle_path_and_the_page_content_is_unchanged_inside_main() {
    let (addr, ct, client, cookie) = signed_in().await;

    let page = read_text(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;
    let header = page
        .split_once("<header class=\"bar\">")
        .and_then(|(_, rest)| rest.split_once("</header>"))
        .unwrap_or_else(|| panic!("a header on the page: {page}"))
        .0;
    // Every step up is a link; the page you are on is not.
    assert!(header.contains("<a href=\"/\">/</a>"), "{header}");
    assert!(
        header.contains("<a href=\"/person:alpha/\">person:alpha</a>"),
        "{header}"
    );
    assert!(
        !header.contains("<a href=\"/person:alpha/topic:widgets/\">"),
        "the current page is not a link to itself: {header}"
    );
    assert!(header.contains("topic:widgets"), "{header}");
    // The content is what the page showed before the shell, byte for byte at
    // its edges: its heading opens the main and its last table closes it.
    let main = page
        .split_once("<main>\n")
        .and_then(|(_, rest)| rest.split_once("</main>"))
        .unwrap_or_else(|| panic!("a main on the page: {page}"))
        .0;
    assert!(
        main.starts_with("<h1>Index of /person:alpha/topic:widgets/</h1>\n"),
        "{main}"
    );
    ct.cancel();
}

/// **A typed page keeps the generic sections behind one closed fold.** For each
/// of project, work, rhythm and thread: the fields, facts and children sections
/// are inside the one fold and not on the typed page above it. Paired in the same
/// read: a kind with no renderer keeps those sections on the page and has no fold.
#[tokio::test]
async fn a_typed_page_keeps_the_generic_sections_behind_one_closed_fold() {
    let fold = "<details><summary>Everything held</summary>";
    let board = || async { memory_with_a_board().await };
    let loops = || async { memory_with_two_loops().await.0 };
    let kitchen = || async { memory_with_a_kitchen_thread().await };
    let pages = [
        (
            "project",
            page_over_the_log(&board().await, "/project:atlas/").await,
        ),
        (
            "work",
            page_over_the_log(&board().await, "/project:atlas/work:omicron/").await,
        ),
        (
            "rhythm",
            page_over_the_log(&loops().await, "/person:alpha/rhythm:polish/").await,
        ),
        (
            "thread",
            page_over_the_log(&kitchen().await, "/thread:simpson-kitchen/").await,
        ),
    ];
    for (kind, body) in &pages {
        let (typed, folded) = body.split_once(fold).unwrap_or_else(|| {
            panic!("the {kind} page has its generic sections in a fold: {body}")
        });
        assert_eq!(body.matches(fold).count(), 1, "one fold on the {kind} page");
        assert!(!body.contains("<details open"), "the {kind} fold is closed");
        for heading in ["<h2>Fields</h2>", "<h2>Facts</h2>", "<h2>Below here</h2>"] {
            assert!(
                !typed.contains(heading),
                "{heading} is not on the {kind} page itself: {typed}"
            );
        }
        // A value only the generic sections hold is still in the HTML, inside the fold.
        assert!(
            folded.contains("<td>source</td><td>the fixture roster</td>")
                && !typed.contains("the fixture roster"),
            "the {kind} page keeps what only the generic sections hold, in the fold: {body}"
        );
        assert!(
            folded.contains("<h2>Fields</h2>") && folded.contains("<h2>Facts</h2>"),
            "the {kind} page's fold holds them: {folded}"
        );
    }
    let person = page_over_the_log(&seeded_log_board().await, "/person:alpha/").await;
    assert!(person.contains("<h2>Fields</h2>"), "{person}");
    assert!(!person.contains("Everything held"), "{person}");
}

/// **Every page carries a search box, and it asks the search page.** The box is
/// in the page's own bar, beside the path, so a reader never has to go back to
/// the root to look something up. A GET form with one field named `q`, so the
/// result is an address a person can keep.
#[tokio::test]
async fn every_page_carries_a_search_box_that_asks_the_search_page() {
    let (addr, ct, client, cookie) = signed_in().await;

    for path in ["/", "/person:alpha/", "/person:alpha/topic:widgets/"] {
        let body = read_text(&client, addr, path, &cookie).await;
        assert!(
            body.contains("<form class=\"find\" action=\"/ui/search\" method=\"get\">")
                && body.contains("name=\"q\""),
            "{path} carries no search box that asks /ui/search: {body}"
        );
    }
    ct.cancel();
}

/// **A grid track has a minimum of zero, so a column never grows past the window
/// and a long title ends in its ellipsis.** A bare `1fr` track takes its
/// content's min-content width as its minimum, and a title that does not wrap
/// then widens the column. Read off the page a browser is served: the
/// stylesheet inlined in it and the inline style on the board both count.
/// **Paired**: the declarations were found, and the title cell is the one that
/// is cut with an ellipsis.
#[tokio::test]
async fn every_grid_track_on_a_page_has_a_minimum_of_zero() {
    let board = memory_with_a_board().await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let page = read_text(&client, addr, "/project:atlas/", &cookie).await;
    ct.cancel();

    let property = "grid-template-columns:";
    let declarations: Vec<&str> = page
        .match_indices(property)
        .map(|(at, _)| {
            let rest = &page[at + property.len()..];
            &rest[..rest.find([';', '"', '}']).expect("the declaration ends")]
        })
        .collect();
    // The stylesheet's four rules and the board's inline style.
    assert!(
        declarations.len() >= 5,
        "the page must carry the stylesheet's grids and the board's: {declarations:?}"
    );
    for declaration in &declarations {
        for (at, _) in declaration.match_indices("fr") {
            let before =
                declaration[..at].trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
            assert!(
                before.ends_with("minmax(0, "),
                "a track in `{declaration}` has a minimum wider than zero"
            );
        }
        assert!(
            declaration.contains("fr"),
            "`{declaration}` was meant to be a flexible grid: the check above saw no track"
        );
    }
    assert!(
        page.contains("text-overflow: ellipsis"),
        "a long title is cut with an ellipsis"
    );
}
