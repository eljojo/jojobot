//! The homepage orders its top level by the newest write of any kind on a thing,
//! as recall's `written_at` says it.

use crate::support;

use jiff::civil::Date;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::memory::{EntityId, FactPatch, NewEntity, NewFact};
use support::ui_board::{
    CLIENT_ID, LogBoard, READER, read, seeded_log_board_at, spawn_log_jojobot_clocked,
};
use support::{browser, log_in, spawn_idp};

const OLD: &str = "thing:kappa";
const NEW: &str = "thing:omega";

async fn claim_on(writes: &Writes, handle: &str, words: &str) -> NewFact {
    writes
        .add_entity(NewEntity::new(
            EntityId(handle.into()),
            handle,
            "the fixture roster",
        ))
        .await
        .expect("the thing is written");
    NewFact::about(EntityId(handle.into()), words, Date::constant(2026, 4, 1))
}

/// The page at `path` over `board`.
async fn page(board: &LogBoard, path: &str) -> String {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_log_jojobot_clocked(
        endpoints,
        &[READER],
        &idp,
        board,
        "http",
        None,
        "",
        Clock::Real,
    )
    .await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    let body = read(&client, addr, path, &cookie)
        .await
        .text()
        .await
        .unwrap();
    ct.cancel();
    body
}

fn place(page: &str, handle: &str) -> usize {
    page.find(&format!("href=\"/{handle}/\""))
        .unwrap_or_else(|| panic!("{handle} is listed: {page}"))
}

/// Two things: `NEW` was taken in first and its key written last, `OLD` was taken
/// in second. By handle `OLD` comes first; by last write `NEW` does.
async fn board_where_the_key_write_is_the_newest() -> LogBoard {
    let board = seeded_log_board_at(Clock::stating(Date::constant(2026, 4, 1))).await;
    let harness = &board.stack.harness;
    let on = |day: i8| harness.writes_at(Clock::stating(Date::constant(2026, 4, day)));
    let writes = on(2);
    let first = claim_on(&writes, NEW, "taken in first").await;
    let taken = writes
        .capture(first)
        .await
        .expect("the claim is written")
        .written()
        .expect("the guard lets it through");
    let writes = on(3);
    let second = claim_on(&writes, OLD, "taken in second").await;
    writes.capture(second).await.expect("the claim is written");
    on(4)
        .update_fact(
            &taken.address(),
            FactPatch {
                fields: [("weight".to_string(), "heavy".to_string())].into(),
                ..Default::default()
            },
            &EntityId("bot:otto".into()),
        )
        .await
        .expect("the key is written on the old claim");
    board
}

/// **A field written on an old claim is a newer write than a claim that was taken
/// in after it.** The thing whose claim was taken in first, and whose key was
/// written last, comes first when the top level is sorted by last write. Reading
/// only when each claim was taken in puts the other one first.
#[tokio::test]
async fn a_field_only_write_makes_a_thing_the_one_written_last() {
    let board = board_where_the_key_write_is_the_newest().await;

    let by_write = page(&board, "/?sort=written").await;
    assert!(
        place(&by_write, NEW) < place(&by_write, OLD),
        "the key written on {NEW}'s claim is the newest write: {by_write}"
    );
}

/// The top-level box, from its id to the end of its section.
fn top_box(page: &str) -> &str {
    let rest = &page[page
        .find("id=\"top\"")
        .unwrap_or_else(|| panic!("no top box on this page: {page}"))..];
    rest.split_once("</section>")
        .unwrap_or_else(|| panic!("the top box never closes: {page}"))
        .0
}

/// **The roots table is ordered by the sort it was asked for, whatever the
/// kind boxes above it show.** Each kind box lists its newest first whatever the
/// sort, so a page-wide search for the first link reads a kind box. Inside the top
/// box alone, by last write puts the key-written thing first and by handle puts
/// it second.
#[tokio::test]
async fn the_home_table_sorts_by_write_inside_the_top_box() {
    let board = board_where_the_key_write_is_the_newest().await;

    let by_write = page(&board, "/?sort=written").await;
    let top = top_box(&by_write);
    assert!(
        place(top, NEW) < place(top, OLD),
        "by last write the roots table lists {NEW} first: {top}"
    );

    let by_name = page(&board, "/?sort=name").await;
    let top = top_box(&by_name);
    assert!(
        place(top, OLD) < place(top, NEW),
        "by handle the roots table lists {OLD} first: {top}"
    );
}
