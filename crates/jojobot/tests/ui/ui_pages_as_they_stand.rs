//! **What the pages do with damaged, folded, renamed and archived things.** Each case
//! holds what the server answers, odd answers included, so a change to how a page reads
//! cannot move one without a red case.

use crate::html_assertions::{element, place, section};
use crate::support::ui_board::*;
use crate::support::{browser, location};
use jiff::civil::Date;
use jojobot_domain::mailbox::MailboxName;
use jojobot_domain::memory::{EntityId, NewEntity};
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
