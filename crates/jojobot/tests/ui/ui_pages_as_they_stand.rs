//! **What the pages do with damaged, folded, renamed and archived things.** Each case
//! holds what the server answers, odd answers included, so a change to how a page reads
//! cannot move one without a red case.

use crate::html_assertions::{element, place, section};
use crate::support::ui_board::*;
use crate::support::{self, browser, location, log_in, spawn_idp};
use jiff::civil::Date;
use jojobot_domain::mailbox::MailboxName;
use jojobot_domain::memory::{Edge, EdgeShape, EntityId, NewEntity, NewFact};
use jojobot_domain::testing::*;

const WIDGETS: &str = "/person:alpha/topic:widgets/";

async fn add(board: &LogBoard, handle: &str, name: &str) {
    board
        .stack
        .harness
        .writes
        .add_entity(NewEntity::new(
            EntityId(handle.into()),
            name,
            "the fixture roster",
        ))
        .await
        .expect("the write lands")
        .written()
        .unwrap_or_else(|| panic!("{handle} collides with something on this board"));
}

async fn archive(board: &LogBoard, handle: &str) {
    board
        .stack
        .harness
        .writes
        .archive_entity(&EntityId(handle.into()), "a mistaken write", None)
        .await
        .expect("the archive lands");
}

async fn fold(board: &LogBoard, from: &str, into: &str) {
    let into = EntityId(into.into());
    board
        .stack
        .harness
        .writes
        .merge(
            &EntityId(from.into()),
            &into,
            Some("filed twice"),
            Date::constant(2026, 3, 9),
            &into,
            None,
        )
        .await
        .expect("the merge lands");
}

/// The page of a damaged thing is a 502. Its parent still lists it.
#[tokio::test]
async fn a_damaged_things_own_page_is_a_bad_gateway_and_its_parent_still_lists_it() {
    let board = seeded_log_board().await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let healthy = read(&client, addr, WIDGETS, &cookie).await;
    assert_eq!(healthy.status(), reqwest::StatusCode::OK);

    board
        .damage_the_merge_chain_of(&EntityId("topic:widgets".into()))
        .await;

    let damaged = read(&client, addr, WIDGETS, &cookie).await;
    assert_eq!(damaged.status(), reqwest::StatusCode::BAD_GATEWAY);
    let parent = read(&client, addr, "/person:alpha/", &cookie).await;
    assert_eq!(parent.status(), reqwest::StatusCode::OK);
    let parent = parent.text().await.unwrap();
    assert!(parent.contains(&format!("href=\"{WIDGETS}\"")), "{parent}");
    ct.cancel();
}

/// One damaged thing closes "Around" on a thing that has no link to it.
#[tokio::test]
async fn one_damaged_thing_closes_around_on_a_thing_it_does_not_touch() {
    let board = seeded_log_board().await;
    add(&board, "thing:handcart", "Handcart").await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let before = read_text(&client, addr, WIDGETS, &cookie).await;
    assert!(
        section(&before, "around").contains("href=\"/place:shelbyville/\""),
        "{before}"
    );

    board
        .damage_the_merge_chain_of(&EntityId("thing:handcart".into()))
        .await;

    let after = read(&client, addr, WIDGETS, &cookie).await;
    assert_eq!(after.status(), reqwest::StatusCode::OK);
    let after = after.text().await.unwrap();
    assert!(!after.contains("id=\"around\""), "{after}");
    assert!(
        after.contains("id=\"unreadable-what-is-around-this\""),
        "{after}"
    );
    ct.cancel();
}

/// One damaged bot adds the note about missing runs to the page of a work item
/// that no bot declared.
#[tokio::test]
async fn a_damaged_bot_adds_the_missing_runs_note_to_a_work_page() {
    let board = seeded_log_board().await;
    add(&board, "work:sigma", "Sigma").await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let before = read_text(&client, addr, "/work:sigma/", &cookie).await;
    assert!(!before.contains("id=\"working-on-incomplete\""), "{before}");

    board
        .damage_the_merge_chain_of(&EntityId("bot:otto".into()))
        .await;

    let after = read_text(&client, addr, "/work:sigma/", &cookie).await;
    assert!(after.contains("id=\"working-on-incomplete\""), "{after}");
    ct.cancel();
}

/// The page of a folded thing answers under its own handle with its own prose. It
/// holds no claim, does not name the survivor, and `?history=` shows the writes
/// that now belong to the survivor.
#[tokio::test]
async fn a_folded_things_page_holds_its_prose_and_the_survivors_history() {
    let board = seeded_log_board().await;
    add(&board, "topic:tarps", "Tarps").await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    fold(&board, "topic:widgets", "topic:tarps").await;

    let folded = read(&client, addr, WIDGETS, &cookie).await;
    assert_eq!(folded.status(), reqwest::StatusCode::OK);
    let folded = folded.text().await.unwrap();
    assert!(
        folded.contains("<h1>Index of /person:alpha/topic:widgets/</h1>"),
        "{folded}"
    );
    assert!(folded.contains("What the stall is for"), "{folded}");
    assert!(
        !folded.contains("The widget stall runs on Thursdays"),
        "{folded}"
    );
    assert!(!folded.contains("topic:tarps"), "{folded}");

    let survivor = read_text(&client, addr, "/topic:tarps/", &cookie).await;
    assert!(
        survivor.contains("The widget stall runs on Thursdays"),
        "{survivor}"
    );

    let history = read_text(
        &client,
        addr,
        &format!("{WIDGETS}?history=takings"),
        &cookie,
    )
    .await;
    let history = element(&history, "history", "table");
    assert!(
        history.contains(">40<") && history.contains(">45<"),
        "{history}"
    );
    ct.cancel();
}

/// A handle a thing no longer wears is not found, and no redirect leads to the
/// name it has now.
#[tokio::test]
async fn a_former_handle_is_not_found() {
    let board = seeded_log_board().await;
    add(&board, "thing:handcart", "Handcart").await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let worn = read(&client, addr, "/thing:handcart/", &cookie).await;
    assert_eq!(worn.status(), reqwest::StatusCode::OK);

    board
        .stack
        .harness
        .writes
        .rename_entity(
            &EntityId("thing:handcart".into()),
            &EntityId("thing:handcart-2".into()),
            None,
            Date::constant(2026, 3, 10),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename lands");

    let former = read(&client, addr, "/thing:handcart/", &cookie).await;
    assert_eq!(former.status(), reqwest::StatusCode::NOT_FOUND);
    let present = read(&client, addr, "/thing:handcart-2/", &cookie).await;
    assert_eq!(present.status(), reqwest::StatusCode::OK);
    ct.cancel();
}

/// A numbered address and a handle with an encoded colon are not found before any
/// login.
#[tokio::test]
async fn a_numbered_address_and_an_encoded_colon_are_not_found_without_a_session() {
    let board = seeded_log_board().await;
    let (addr, ct, _, _) = signed_in_over_the_log(&board).await;

    for path in ["/topic:widgets/32", "/person%3Aalpha/"] {
        let answer = browser()
            .get(format!("http://{addr}{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status(), reqwest::StatusCode::NOT_FOUND, "{path}");
    }
    // Paired: the handle spelled plainly is sent to the login.
    let plain = browser()
        .get(format!("http://{addr}/person:alpha/"))
        .send()
        .await
        .unwrap();
    assert!(location(&plain).starts_with("/ui/login"));
    ct.cancel();
}

/// A child of an archived parent stands on its kind page, and in neither table of
/// the front page.
#[tokio::test]
async fn a_child_of_an_archived_parent_stands_only_on_its_kind_page() {
    let board = seeded_log_board().await;
    archive(&board, "person:alpha").await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;

    let kind = read_text(&client, addr, "/ui/kind/topic/", &cookie).await;
    assert!(kind.contains(&format!("href=\"{WIDGETS}\"")), "{kind}");
    let front = read_text(&client, addr, "/", &cookie).await;
    assert!(
        !element(&front, "roots", "table").contains("topic:widgets"),
        "{front}"
    );
    assert!(!front.contains("id=\"unreachable\""), "{front}");
    ct.cancel();
}

/// A bot that owns two boxes shows both, each under its own heading.
#[tokio::test]
async fn a_bot_that_owns_two_boxes_shows_both() {
    let board = seeded_log_board().await;
    board
        .mailboxes
        .create_mailbox(
            &MailboxName("kiln-spare".to_string()),
            &EntityId("bot:otto".into()),
            None,
        )
        .await
        .expect("the second box opens")
        .written()
        .expect("the second box is admitted");

    let page = page_over_the_log(&board, "/bot:otto/").await;

    assert!(page.contains("<h2>Mailbox otto</h2>"), "{page}");
    assert!(page.contains("<h2>Mailbox kiln-spare</h2>"), "{page}");
}

/// The operator's box lists the oldest message first. The message posted second is
/// dated first, so the order of posting cannot give this answer.
#[tokio::test]
async fn the_operators_box_lists_the_oldest_first() {
    let board = seeded_log_board().await;
    with_an_operators_mail_over_the_log(&board).await;
    let earlier = jiff::Timestamp::constant(FIXED_INSTANT.as_second() - 86_400, 0);
    let message = build_new_message(
        MailboxName::named_for(&EntityId("person:lisa".into())),
        "the earlier note".to_string(),
        "bot:otto".to_string(),
        earlier,
    )
    .with_subject(Some("Sent a day before".to_string()));
    board
        .mailboxes
        .post_message(message)
        .await
        .expect("posted")
        .written()
        .expect("the post landed");

    let page = page_over_the_log(&board, "/person:lisa/").await;

    assert!(
        place(&page, "Sent a day before") < place(&page, OPERATOR_SUBJECT),
        "{page}"
    );
}

/// A view's form offers archived and folded things of the input's kind.
#[tokio::test]
async fn a_views_form_offers_archived_and_folded_things() {
    let board = crate::ui_views::memory_with_views().await;
    for (handle, name) in [
        ("topic:tarps", "Tarps"),
        ("topic:pegs", "Pegs"),
        ("topic:stunt-schedule", "Stunt schedule"),
    ] {
        add(&board, handle, name).await;
    }
    archive(&board, "topic:pegs").await;
    fold(&board, "topic:stunt-schedule", "topic:tarps").await;
    add(&board, "view:my-things-of", "My things of").await;
    let mut declared = build_new_fact(
        EntityId("view:my-things-of".into()),
        "what is under a topic",
        Date::constant(2026, 3, 5),
    );
    for (key, value) in [("selects", "topic"), ("inputs", "about: kind topic")] {
        declared.fields.insert(key.to_string(), value.to_string());
    }
    board
        .stack
        .harness
        .writes
        .capture(set_on(declared))
        .await
        .expect("the view is declared");

    let page = page_over_the_log(&board, "/view:my-things-of/").await;

    for handle in ["topic:tarps", "topic:pegs", "topic:stunt-schedule"] {
        assert!(
            page.contains(&format!("<option value=\"{handle}\">")),
            "{handle}: {page}"
        );
    }
}

/// Capture one claim through the writes of the board, and give its address.
async fn claim(board: &LogBoard, fact: NewFact) -> jojobot_domain::memory::FactAddress {
    board
        .stack
        .harness
        .writes
        .capture(fact)
        .await
        .expect("the claim lands")
        .written()
        .expect("the claim is admitted")
        .address()
}

/// An archived thing's page does not say it is archived, and a thing that points
/// at it still lists it under "Around".
#[tokio::test]
async fn an_archived_things_page_carries_no_mark_and_it_stays_around_its_neighbour() {
    let board = seeded_log_board().await;
    archive(&board, "place:shelbyville").await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;

    let archived = read_text(&client, addr, "/place:shelbyville/", &cookie).await;
    assert!(!archived.contains("archived"), "{archived}");
    assert!(!archived.contains("mistaken"), "{archived}");
    let neighbour = read_text(&client, addr, WIDGETS, &cookie).await;
    assert!(
        section(&neighbour, "around").contains("href=\"/place:shelbyville/\""),
        "{neighbour}"
    );
    ct.cancel();
}

/// "Around" lists six neighbours by handle, each once, and counts the rest. A
/// link that a second claim still draws is not marked as taken back. A neighbour
/// linked in two ways is judged on the first: a taken-back edge marks it while a
/// standing mention still links it.
#[tokio::test]
async fn around_lists_six_neighbours_once_each_and_marks_a_first_link_taken_back() {
    let board = seeded_log_board().await;
    let handles = [
        "topic:beta",
        "topic:epsilon",
        "topic:gamma",
        "topic:kappa",
        "topic:lambda",
        "topic:omicron",
        "topic:tarps",
    ];
    let pointing = |handle: &str, said: &str| {
        let mut fact = build_new_fact(EntityId(handle.into()), said, Date::constant(2026, 3, 5));
        fact.edge = Some(Edge::new(
            EdgeShape::Location,
            EntityId("place:shelbyville".into()),
        ));
        fact
    };
    let mut first_claims = Vec::new();
    for handle in handles {
        add(&board, handle, &handle["topic:".len()..]).await;
        first_claims.push(claim(&board, pointing(handle, "stands in the town")).await);
    }
    claim(&board, pointing("topic:beta", "and was seen there again")).await;
    claim(
        &board,
        build_new_fact(
            EntityId("topic:epsilon".into()),
            "spoke of @place:shelbyville",
            Date::constant(2026, 3, 6),
        ),
    )
    .await;
    for (handle, address) in handles.iter().zip(&first_claims).take(2) {
        board
            .stack
            .harness
            .writes
            .retract(
                address,
                Some("it never happened"),
                Date::constant(2026, 3, 9),
                &EntityId((*handle).into()),
                None,
            )
            .await
            .expect("the claim is taken back");
    }

    let page = page_over_the_log(&board, "/place:shelbyville/").await;

    let around = section(&page, "around");
    for handle in ["topic:beta", "topic:epsilon"] {
        let listed = around.matches(&format!(">{handle}</a>")).count();
        assert_eq!(listed, 1, "{handle}: {around}");
    }
    assert!(!around.contains(">topic:beta</a> (taken back)"), "{around}");
    assert!(
        around.contains(">topic:epsilon</a> (taken back)"),
        "{around}"
    );
    assert!(
        around.contains(">topic:omicron</a> · 2 more</td>"),
        "{around}"
    );
    assert!(!around.contains(">topic:tarps</a>"), "{around}");
}

/// The search page cuts a claim at 160 characters and escapes what is left, so
/// an escape is never cut in half.
#[tokio::test]
async fn the_search_page_cuts_a_claim_before_it_escapes_it() {
    let board = seeded_log_board().await;
    let kept = format!("quoin {}", "a".repeat(153));
    claim(
        &board,
        build_new_fact(
            EntityId("topic:widgets".into()),
            format!("{kept}<tail"),
            Date::constant(2026, 3, 9),
        ),
    )
    .await;

    let page = page_over_the_log(&board, "/ui/search?q=quoin").await;

    assert!(page.contains(&format!("<td>{kept}&lt;</td>")), "{page}");
}

/// While the instance's record cannot be read, every person's page says the
/// mailbox could not be read, and a page of another kind does not.
#[tokio::test]
async fn an_unreadable_instance_record_shows_on_every_persons_page_and_no_other() {
    let board = seeded_log_board().await;
    with_an_operators_mail_over_the_log(&board).await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let notice = "id=\"unreadable-the-instance-s-record\"";
    let before = read_text(&client, addr, "/person:alpha/", &cookie).await;
    assert!(!before.contains(notice), "{before}");

    board
        .damage_the_merge_chain_of(&EntityId("topic:instance".into()))
        .await;

    for path in ["/person:alpha/", "/person:milhouse/", "/person:lisa/"] {
        let page = read_text(&client, addr, path, &cookie).await;
        assert!(page.contains(notice), "{path}: {page}");
    }
    let topic = read_text(&client, addr, WIDGETS, &cookie).await;
    assert!(!topic.contains(notice), "{topic}");
    ct.cancel();
}

/// The front page dates a write in the instance's zone. It dates it in UTC when
/// the zone is unknown, and when the instance's record cannot be read.
#[tokio::test]
async fn an_unknown_zone_or_an_unreadable_record_dates_the_front_page_in_utc() {
    let clock = jojobot_domain::clock::Clock::default();
    let utc = clock.today_in(&jiff::tz::TimeZone::UTC);
    let (zone, there) = ["Etc/GMT+12", "Pacific/Kiritimati"]
        .into_iter()
        .map(|zone| {
            let tz = jiff::tz::TimeZone::get(zone).expect("a zone");
            (zone, clock.today_in(&tz))
        })
        .find(|(_, there)| *there != utc)
        .expect("one of the widest zones is on another day than UTC");
    let board = seeded_log_board().await;
    let zoned = |zone: &str| {
        let mut fact = build_new_fact(
            EntityId("topic:instance".into()),
            "where the operator lives",
            Date::constant(2026, 3, 5),
        );
        fact.fields.insert("timezone".into(), zone.into());
        set_on(fact)
    };
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let row = async || {
        let front = read_text(&client, addr, "/", &cookie).await;
        element(&front, "roots", "table")
            .split("<tr>")
            .find(|row| row.contains("href=\"/person:alpha/\""))
            .expect("person:alpha is a root")
            .to_string()
    };

    claim(&board, zoned(zone)).await;
    let dated = row().await;
    assert!(dated.contains(&format!(">{there}<")), "{zone}: {dated}");

    claim(&board, zoned("Nowhere/Nothing")).await;
    let unknown = row().await;
    assert!(unknown.contains(&format!(">{utc}<")), "{unknown}");

    claim(&board, zoned(zone)).await;
    board
        .damage_the_merge_chain_of(&EntityId("topic:instance".into()))
        .await;
    let unread = row().await;
    assert!(unread.contains(&format!(">{utc}<")), "{unread}");
    ct.cancel();
}

/// While the instance's record cannot be read, a project's page shows no board.
#[tokio::test]
async fn an_unreadable_instance_record_closes_a_projects_board() {
    let board = crate::ui_views::memory_with_a_board().await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let before = read_text(&client, addr, "/project:atlas/", &cookie).await;
    assert!(before.contains("class=\"board\""), "{before}");

    board
        .damage_the_merge_chain_of(&EntityId("topic:instance".into()))
        .await;

    let after = read_text(&client, addr, "/project:atlas/", &cookie).await;
    assert!(!after.contains("class=\"board\""), "{after}");
    assert!(after.contains("id=\"unreadable-"), "{after}");
    ct.cancel();
}

/// A card on a board names its owner as text. The work's own page links it.
#[tokio::test]
async fn a_board_card_names_its_owner_without_a_link() {
    let board = crate::ui_views::memory_with_a_board().await;

    let page = page_over_the_log(&board, "/project:atlas/").await;

    let columns = element(&page, "board", "section");
    assert!(columns.contains(">bot:marge</span>"), "{columns}");
    assert!(!columns.contains("href=\"/bot:marge/\""), "{columns}");
}

/// A mention in a claim is a link. The same text in a field value, in a run's
/// journal and in a message is shown as text.
#[tokio::test]
async fn a_mention_in_a_field_a_journal_or_a_message_is_not_a_link() {
    let board = seeded_log_board().await;
    let mut noted = build_new_fact(
        EntityId("topic:widgets".into()),
        "claimed by @person:alpha",
        Date::constant(2026, 3, 9),
    );
    noted
        .fields
        .insert("note".into(), "field of @person:alpha".into());
    claim(&board, set_on(noted)).await;
    add(&board, "bot:marge", "Marge").await;
    seed_log_run(
        &board.stack.harness.sessions,
        "bot:marge",
        "rn1234",
        "working",
        FIXED_INSTANT,
        &[("journal of @person:alpha", FIXED_INSTANT)],
    )
    .await;
    board
        .mailboxes
        .create_mailbox(
            &MailboxName("marge".to_string()),
            &EntityId("bot:marge".into()),
            None,
        )
        .await
        .expect("the box opens");
    board
        .mailboxes
        .post_message(build_new_message(
            MailboxName("marge".to_string()),
            "message of @person:alpha".to_string(),
            "bot:otto".to_string(),
            FIXED_INSTANT,
        ))
        .await
        .expect("posted")
        .written()
        .expect("the post landed");
    let linked = "<a href=\"/person:alpha/\">@person:alpha</a>";

    let thing = page_over_the_log(&board, WIDGETS).await;
    assert!(thing.contains(&format!("claimed by {linked}")), "{thing}");
    assert!(thing.contains("field of @person:alpha"), "{thing}");
    assert!(!thing.contains(&format!("field of {linked}")), "{thing}");

    let bot = page_over_the_log(&board, "/bot:marge/").await;
    for said in ["journal of ", "message of "] {
        assert!(
            bot.contains(&format!("{said}@person:alpha")),
            "{said}: {bot}"
        );
    }
}

/// An action that is wrong in two ways is refused for the first: no session, then
/// a form that does not parse, then a withheld box, then the other origin, then
/// whose message it is.
#[tokio::test]
async fn an_action_wrong_in_two_ways_is_refused_for_the_first() {
    let board = seeded_log_board().await;
    let mail = with_an_operators_mail_over_the_log(&board).await;
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = serve_over(endpoints, &[READER], &idp, &board).await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    let own = format!("http://{addr}");
    let other = "http://elsewhere.test";
    let post = async |cookie: Option<&str>, id: Option<&str>, origin: &str| {
        let mut request = browser()
            .post(format!("http://{addr}/ui/mail/open"))
            .header(reqwest::header::ORIGIN, origin);
        if let Some(cookie) = cookie {
            request = request.header(reqwest::header::COOKIE, cookie);
        }
        let form: Vec<(&str, &str)> = id.map(|id| ("id", id)).into_iter().collect();
        request.form(&form).send().await.unwrap().status()
    };
    let bots = mail.to_a_bot.as_str();

    assert_eq!(
        post(None, None, other).await,
        reqwest::StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        post(Some(&cookie), None, other).await,
        reqwest::StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        post(Some(&cookie), Some(bots), other).await,
        reqwest::StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(Some(&cookie), Some(bots), &own).await,
        reqwest::StatusCode::NOT_FOUND
    );
    ct.cancel();
}
