use crate::html_assertions::{left_out, place, row_of, section};
use crate::support;
use crate::support::ui_board::*;
use crate::support::{browser, location, log_in, spawn_idp};
use crate::ui_views::{
    memory_with_views, price_written_twice_then_the_older_rewritten, rewrite_price,
};
use jiff::civil::Date;
use jojobot_adapters::testing::log_harness::LogHarness;
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::{
    Edge, EdgeShape, EntityId, FactId, FieldBacking, Guarded, NewEntity, NewFact, Provenance,
    Standing,
};
use jojobot_ui::pages::testing::how_known;
use std::collections::BTreeMap;

#[tokio::test]
async fn a_node_page_lists_what_is_below_it() {
    let (addr, ct, client, cookie) = signed_in().await;

    let page = read(&client, addr, "/person:alpha/", &cookie).await;
    assert_eq!(page.status(), reqwest::StatusCode::OK);
    let body = page.text().await.unwrap();

    assert!(
        body.contains("href=\"/person:alpha/topic:widgets/\""),
        "a child must be a link to its own place in the tree: {body}"
    );
    // The pairing: a sibling of this node is not below it, so a page that
    // listed everything would pass the assertion above and fail this one.
    assert!(
        !body.contains("href=\"/person:alpha/place:shelbyville/\""),
        "a root is not a child of another root: {body}"
    );
    ct.cancel();
}

#[tokio::test]
async fn a_node_page_shows_the_facts_held_there_and_who_backs_them() {
    let (addr, ct, client, cookie) = signed_in().await;

    let body = read_text(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;

    assert!(
        body.contains("The widget stall runs on Thursdays"),
        "the claim itself must be on the page: {body}"
    );
    assert!(
        body.contains("testimony"),
        "a claim is read differently depending on who backs it, so the page says: {body}"
    );
    assert!(
        body.contains("2026-03-04"),
        "a fact carries its date: {body}"
    );
    ct.cancel();
}

/// **A thing's page lists what recall lists, and recall leaves the review mark
/// out.** The mark is the one record defrag leaves on a thing it has read; it
/// holds no content a reader chose to keep. The pairing: the ordinary record on
/// the same page is still listed, so a page that listed no records at all would
/// not pass.
#[tokio::test]
async fn a_node_page_leaves_a_review_mark_out_of_its_records() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = seeded_log_board().await;
    let (addr, ct) = serve_over(endpoints, &[READER], &idp, &board).await;
    let mut mark = NewFact::about(
        EntityId("topic:widgets".into()),
        "Perused whole by the tidier.",
        Date::constant(2026, 3, 10),
    );
    mark.fields = [(
        jojobot_domain::memory::review::REVIEW_MARK.to_string(),
        "2026-03-10".to_string(),
    )]
    .into_iter()
    .collect();
    board
        .stack
        .harness
        .writes
        .capture(mark)
        .await
        .expect("the review mark is written");
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;

    let body = read_text(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;

    assert!(
        body.contains("The widget stall runs on Thursdays"),
        "the ordinary record is still on the page: {body}"
    );
    assert!(
        !body.contains("Perused"),
        "the review mark is bookkeeping and is not listed as a record: {body}"
    );
    ct.cancel();
}

/// **A mention in served text becomes a link to that thing's own page.**
///
/// Four plays in one read, because a linkifier that wrapped every `@`-shaped
/// run in an anchor would pass on the genuine case alone: a real mention
/// becomes a followable link; text shaped like a handle that never named
/// anything renders distinctly and is never a link; the unrelated claim
/// already on this page (`The widget stall runs on Thursdays`, which mentions
/// nothing) is unchanged in the same body — a page with no mentions on it is
/// not something a passing linkifier gets to touch; and a mention in the
/// entity's own PROSE follows the same rule as one in a record's content —
/// the page has one linker, not two, and the map it needs (`by_id`) is
/// already read for the fact table above it.
///
/// **The rename case is here too.** `rename_entity` moves a thing's badge
/// while a stored mention keeps pointing at the same row — proven below by
/// renaming `thing:handcart` after the mention above is captured and reading
/// the same page again: the link follows the new handle, and the anchor the
/// old handle rendered is gone. `merge` is a different move and stays
/// distinct: it folds a losing entity's facts into a survivor and marks it
/// `merged_into`, without touching either side's badge. Read at the source in
/// `jojobot-domain/src/memory/testing.rs`'s `merge`.
#[tokio::test]
async fn a_mention_in_served_text_becomes_a_followable_link() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let board = seeded_log_board().await;
    let (addr, ct) = serve_over(endpoints, &[READER], &idp, &board).await;
    let memory = &board.stack.harness.writes;

    let written = memory
        .add_entity(NewEntity::new(
            EntityId("thing:handcart".into()),
            "Handcart",
            "the fixture roster",
        ))
        .await
        .expect("the mentioned thing is written");
    assert!(
        matches!(written, jojobot_domain::memory::Guarded::Written(_)),
        "thing:handcart was blocked rather than written: {written:?}",
    );
    memory
        .capture(NewFact::about(
            EntityId("topic:widgets".into()),
            "@person:alpha rode @thing:handcart",
            Date::constant(2026, 3, 9),
        ))
        .await
        .expect("the mention-bearing claim is written");
    memory
        .set_prose(
            &EntityId("topic:widgets".into()),
            "it is kept near @place:shelbyville",
            None,
        )
        .await
        .expect("the prose mention is written");

    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    let body = read_text(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;

    assert!(
        body.contains("<a href=\"/person:alpha/\">@person:alpha</a>"),
        "a mention of a root becomes a link to its own page: {body}"
    );
    assert!(
        body.contains("<a href=\"/thing:handcart/\">@thing:handcart</a>"),
        "a mention of a root thing becomes a link to its own page: {body}"
    );
    assert!(
        body.contains("<a href=\"/place:shelbyville/\">@place:shelbyville</a>"),
        "a mention in the entity's own prose becomes a link exactly as one in a record's \
         content does: {body}"
    );

    // **The rename case.** Nothing about the claim above is rewritten — what
    // changes is what a read of its stored mention renders back.
    memory
        .rename_entity(
            &EntityId("thing:handcart".into()),
            &EntityId("thing:handcart-2".into()),
            None,
            Date::constant(2026, 3, 10),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename is written");

    let after = read_text(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;
    assert!(
        after.contains("<a href=\"/thing:handcart-2/\">@thing:handcart-2</a>"),
        "the mention did not follow the rename to the thing's new page: {after}"
    );
    assert!(
        !after.contains("<a href=\"/thing:handcart/\">@thing:handcart</a>"),
        "the mention still renders under the handle it wore before the rename: {after}"
    );
    ct.cancel();
}

/// **A key on the page opens to the writes behind it.**
///
/// The fold says what the thing holds NOW, which is one value and the answer
/// most of the time. The writes behind that value are the other question the
/// same data answers — every time the key was written, and when — and the page
/// showed no way to ask it.
///
/// Both halves in one case: a plain page carries no history at all, and the
/// page for one key carries that key's writes, oldest first.
#[tokio::test]
async fn a_key_on_a_node_page_opens_to_the_writes_behind_it() {
    let (addr, ct, client, cookie) = signed_in().await;

    let plain = read_text(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;
    assert!(
        plain.contains("?history=takings"),
        "the key is a link to its own writes — a page nobody can ask is a \
         capability nobody finds: {plain}"
    );
    assert!(
        !plain.contains("id=\"history\""),
        "…and a page nobody asked carries no history: {plain}"
    );

    let opened = read_text(
        &client,
        addr,
        "/person:alpha/topic:widgets/?history=takings",
        &cookie,
    )
    .await;
    let table = opened
        .split_once("id=\"history\"")
        .expect("the opened page carries the history table")
        .1;
    let table = table.split_once("</table>").expect("…and it closes").0;
    // **Scoped to the table**, because the current value appears in the fold
    // above it: a substring over the whole page would find "45" there and call
    // it a history.
    table.find(">40<").expect("the write that came first");
    table.find(">45<").expect("…and the one that replaced it");
    assert!(
        table.contains("2026-03-07") && table.contains("2026-03-08"),
        "each write says when it happened: {table}"
    );
    ct.cancel();
}

/// **One word, one axis — across both tables on the page.**
///
/// A record's status (active · archived) and a claim's standing
/// (settled · open) are two different questions, and the facts table asks both
/// of them in columns of their own. The writes table carries the first and no
/// second, so whichever word it heads that column with is read against the
/// facts table one screen below: heading the status column "Standing" tells a
/// reader either that a write can be settled or that a standing can be
/// retracted.
///
/// Asserted on the page that serves both, because the collision is between
/// them: either header read on its own is defensible.
#[tokio::test]
async fn the_two_tables_head_one_axis_with_one_word() {
    let (addr, ct, client, cookie) = signed_in().await;

    let page = read_text(
        &client,
        addr,
        "/person:alpha/topic:widgets/?history=takings",
        &cookie,
    )
    .await;

    let facts = page
        .split_once("<h2>Facts</h2>")
        .expect("the page carries the facts table")
        .1;
    assert!(
        facts.contains("<th>Standing</th>") && facts.contains("<th>State</th>"),
        "the facts table asks both questions, in columns of their own — which is what makes \
         either word ambiguous when the other table reuses it: {facts}"
    );

    let writes = page
        .split_once("id=\"history\"")
        .expect("the page carries the writes table")
        .1
        .split_once("</table>")
        .expect("…and it closes")
        .0;
    assert!(
        writes.contains("active"),
        "the writes table carries each write's status, which is the column at issue: {writes}"
    );
    assert!(
        writes.contains("<th>State</th>"),
        "…and heads it with the word the facts table gives that same axis: {writes}"
    );
    assert!(
        !writes.contains("<th>Standing</th>"),
        "…never with the word the facts table spends on the other one: {writes}"
    );
    ct.cancel();
}

/// **A thing nobody has recorded a field on says so**, rather than carrying an
/// empty table. Most things have no fields, and a page that grew a blank
/// scaffold on every one of them teaches a reader to skip the section that
/// matters on the few that do.
#[tokio::test]
async fn a_node_page_with_no_fields_says_so_rather_than_showing_an_empty_table() {
    let (addr, ct, client, cookie) = signed_in().await;

    let body = read_text(&client, addr, "/place:shelbyville/", &cookie).await;

    assert!(
        body.contains("Fields"),
        "the section is there, so a reader learns the difference between \
         nothing recorded and nothing shown: {body}"
    );
    assert!(
        !body.contains("id=\"fields\""),
        "…and there is no table to read: {body}"
    );
    // A thing with no fields conforms to nothing, and a heading saying so on
    // every page would be a judgement nobody asked for.
    assert!(
        !body.contains("Conforms"),
        "a thing answering no type carries no conformance section: {body}"
    );
    ct.cancel();
}

#[tokio::test]
async fn a_relation_is_a_link_to_the_entity_on_the_other_end() {
    let (addr, ct, client, cookie) = signed_in().await;

    let body = read_text(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;

    assert!(
        body.contains("location"),
        "the relation's shape is what it means, so it is named: {body}"
    );
    assert!(
        body.contains("href=\"/place:shelbyville/\""),
        "a relation must be followable to where that entity actually lives: {body}"
    );
    ct.cancel();
}

#[tokio::test]
async fn a_path_that_is_not_where_an_entity_lives_lands_at_the_one_that_is() {
    let (addr, ct, client, cookie) = signed_in().await;

    // The handle is identity and the path is position. A handle typed at the
    // top is the same entity, so it is sent to where that entity sits rather
    // than served at a second URL of its own.
    let response = read(&client, addr, "/topic:widgets/", &cookie).await;
    assert!(
        response.status().is_redirection(),
        "got {}",
        response.status()
    );
    assert_eq!(location(&response), "/person:alpha/topic:widgets/");
    ct.cancel();
}

#[tokio::test]
async fn a_handle_nobody_has_is_not_found() {
    let (addr, ct, client, cookie) = signed_in().await;

    for missing in ["/person:contract-ghost/", "/not-a-handle/"] {
        let response = read(&client, addr, missing, &cookie).await;
        assert_eq!(
            response.status(),
            reqwest::StatusCode::NOT_FOUND,
            "{missing} names nothing, so it is missing rather than empty"
        );
    }
    ct.cancel();
}

/// The page of `person:alpha` holding `n` keys, written one day apart, the
/// first earliest.
async fn alpha_page_with_keys(n: usize) -> String {
    let board = seeded_log_board_at(Clock::stating(Date::constant(2026, 4, 1))).await;
    for i in 1..=n {
        let day = Date::constant(2026, 4, 1) + jiff::Span::new().days(i as i64);
        let memory = board.stack.harness.writes_at(Clock::stating(day));
        let mut piece = NewFact::about(
            EntityId("person:alpha".into()),
            format!("wrote key {i}"),
            Date::constant(2026, 4, 1),
        );
        piece.fields = [(format!("key-{i:02}"), format!("value-{i:02}"))]
            .into_iter()
            .collect();
        piece.sets = piece.fields.keys().cloned().collect();
        memory.capture(piece).await.expect("the field is written");
    }
    page_over_the_log(&board, "/person:alpha/").await
}

/// **A page shows the forty keys written most recently, newest first, and says
/// how many it left out.** The age is the moment of the write holding the value
/// now, so a key written again moves up.
#[tokio::test]
async fn a_node_page_shows_the_forty_newest_keys_and_counts_the_rest() {
    let over = alpha_page_with_keys(45).await;
    let fields = section(&over, "fields");
    for kept in 6..=45 {
        assert!(
            fields.contains(&format!("key-{kept:02}")),
            "key-{kept:02}: {over}"
        );
    }
    for dropped in 1..=5 {
        assert!(
            !fields.contains(&format!("key-{dropped:02}")),
            "key-{dropped:02} is older than the forty: {over}"
        );
    }
    assert!(
        place(fields, "key-45") < place(fields, "key-44"),
        "the newest comes first: {over}"
    );
    assert_eq!(left_out(&over, "fields-left-out"), Some(5), "{over}");

    let at = alpha_page_with_keys(40).await;
    let fields = section(&at, "fields");
    for kept in 1..=40 {
        assert!(
            fields.contains(&format!("key-{kept:02}")),
            "key-{kept:02}: {at}"
        );
    }
    assert_eq!(left_out(&at, "fields-left-out"), None, "{at}");
}

/// 🚨 **A record shows what it set on its thing apart from its own fields**, the
/// way every served read does. A claim with an own `note` and a set `status`
/// showed both on one line of "fields", so a reader took the label for a property
/// of the thing. Two lines now: the record's own fields, then its settings.
///
/// **Both halves**: each line carries its keys and not the other's, and a claim
/// that set nothing has no settings line.
#[tokio::test]
async fn a_record_shows_its_own_fields_and_its_settings_on_separate_lines() {
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    let mut both = NewFact::about(
        EntityId("person:alpha".into()),
        "a claim with one of each",
        Date::constant(2026, 4, 1),
    );
    both.fields = [
        ("note".to_string(), "kept on the claim".to_string()),
        ("status".to_string(), "now".to_string()),
    ]
    .into_iter()
    .collect();
    both.sets = ["status".to_string()].into_iter().collect();
    memory.capture(both).await.expect("the claim is written");

    let page = page_over_the_log(&board, "/person:alpha/").await;
    let own = row_of(&page, "fields").unwrap_or_else(|| panic!("no fields line: {page}"));
    let set = row_of(&page, "sets").unwrap_or_else(|| panic!("no sets line: {page}"));
    assert!(own.contains("note = kept on the claim"), "{own}");
    assert!(
        !own.contains("status"),
        "a setting is not an own field: {own}"
    );
    assert!(set.contains("status = now"), "{set}");
    assert!(
        !set.contains("note"),
        "an own field is not a setting: {set}"
    );

    // A claim that set nothing has no settings line.
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    let mut label = NewFact::about(
        EntityId("person:alpha".into()),
        "a claim that only labels itself",
        Date::constant(2026, 4, 2),
    );
    label.fields = [("note".to_string(), "only a label".to_string())]
        .into_iter()
        .collect();
    memory.capture(label).await.expect("the claim is written");
    let page = page_over_the_log(&board, "/person:alpha/").await;
    assert!(row_of(&page, "fields").is_some(), "{page}");
    assert!(row_of(&page, "sets").is_none(), "{page}");
}

/// **A value says how it is known only behind its fold.** The fields table leads
/// with the value and keeps the rest out of sight: whether it was said, read or
/// worked out, and the day the write holding it was made. `takings` was written
/// twice, so the fold has to name the second write and not the first. Read from
/// the page: outside the fold the row says none of it, inside it says all of it.
#[tokio::test]
async fn a_value_says_how_it_is_known_only_behind_its_fold() {
    let (addr, ct, client, cookie) = signed_in().await;

    let page = read_text(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;
    let fields = section(&page, "fields");
    let row = fields
        .split_once("?history=takings")
        .expect("the takings key is in the fields table")
        .1
        .split_once("</tr>")
        .expect("…and its row closes")
        .0;
    let (shown, folded) = row
        .split_once("<details>")
        .unwrap_or_else(|| panic!("the row has no fold: {row}"));
    assert!(
        shown.ends_with("<td>45"),
        "the value leads the row, outside the fold: {row}"
    );
    assert!(
        !shown.contains("worked out") && !shown.contains("2026-03-08"),
        "how it is known stays out of sight until the fold opens: {shown}"
    );
    assert!(
        folded.contains("worked out") && folded.contains("2026-03-08"),
        "the fold says how it is known and the day of the write holding it: {folded}"
    );
    assert!(
        !folded.contains("2026-03-07"),
        "the day is the newest write's, not the first one's: {folded}"
    );
    ct.cancel();
}

/// The row of the `price` key in a page's fields table.
fn price_row(page: &str) -> &str {
    section(page, "fields")
        .split_once("?history=price")
        .expect("the price key is in the fields table")
        .1
        .split_once("</tr>")
        .expect("…and its row closes")
        .0
}

/// **A page names the write the fold took a value from, and so does the verb's
/// backing.** Before the rewrite the newest write of `price` is beta's (7, worked
/// out). Alpha is then rewritten in place: that is the newest write of the key,
/// though alpha entered the record first, so the value is 6, said, backed by
/// alpha. A page that picked the newest-entered record would keep naming beta.
#[tokio::test]
async fn a_page_names_the_write_the_fold_took_the_value_from_after_an_in_place_rewrite() {
    let (board, alpha, _beta) =
        price_written_twice_then_the_older_rewritten("work:donut-budget", "Donut budget").await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;

    let before = read_text(&client, addr, "/work:donut-budget/", &cookie).await;
    let row = price_row(&before);
    assert!(
        row.contains("<td>7"),
        "the newest write of the key holds 7: {row}"
    );
    assert!(row.contains("worked out"), "and it is worked out: {row}");
    assert!(
        !row.contains("said"),
        "the older write is not the one named: {row}"
    );

    rewrite_price(&board.stack.harness.writes, &alpha, "6").await;

    let after = read_text(&client, addr, "/work:donut-budget/", &cookie).await;
    let row = price_row(&after);
    assert!(
        row.contains("<td>6"),
        "the rewrite is the newest write of the key: {row}"
    );
    assert!(row.contains("said"), "and alpha said it: {row}");
    assert!(
        !row.contains("worked out"),
        "beta is not the one named now: {row}"
    );
    ct.cancel();
}

/// The cells of the row of the table `id` whose first cell says `label`.
fn labelled_row<'a>(body: &'a str, id: &str, label: &str) -> &'a str {
    let table = section(body, id);
    table
        .split("<tr>")
        .find(|row| row.starts_with(&format!("<td>{label}</td>")))
        .unwrap_or_else(|| panic!("no row {label:?} in {id}: {table}"))
}

/// **A thing's page says what is around it.** The parent, what the thing points
/// at and what points at it, each a link to that page. The stall's claim draws a
/// location edge at the town, so the stall points at the town and the town is
/// pointed at by the stall. Paired both ways in one read: each direction's row
/// holds its own neighbour and not the other's.
#[tokio::test]
async fn a_things_page_says_its_parent_and_what_points_at_it_and_what_it_points_at() {
    let (addr, ct, client, cookie) = signed_in().await;

    let stall = read_text(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;
    assert!(
        labelled_row(&stall, "around", "parent").contains("href=\"/person:alpha/\""),
        "the parent is a link: {stall}"
    );
    let out = labelled_row(&stall, "around", "points at");
    assert!(
        out.contains("href=\"/place:shelbyville/\""),
        "what the stall points at is a link: {out}"
    );
    assert!(
        !labelled_row(&stall, "around", "pointed at by").contains("shelbyville"),
        "the town does not point at the stall"
    );

    let town = read_text(&client, addr, "/place:shelbyville/", &cookie).await;
    assert!(
        labelled_row(&town, "around", "pointed at by")
            .contains("href=\"/person:alpha/topic:widgets/\""),
        "what points at the town is a link: {town}"
    );
    assert!(
        !labelled_row(&town, "around", "points at").contains("widgets"),
        "the town points at nothing"
    );
    ct.cancel();
}

/// **A topic that holds standing decisions says what is around it.** The
/// decisions are read in front of the topic, so a page that took the first
/// object of the read as the topic would show a decision's neighbours, which
/// are none. The widget topic points at the town through its stall claim, and
/// the town's own claim points back at it; both rows must name their neighbour.
#[tokio::test]
async fn a_topic_holding_decisions_still_says_what_is_around_it() {
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    for (handle, name, said) in [
        (
            "decision:cabinets-oak",
            "Cabinets in oak",
            "The cabinets are oak, not pine",
        ),
        (
            "decision:floor-tile",
            "Floor in tile",
            "The floor is slate tile, not vinyl",
        ),
    ] {
        let mut new = NewEntity::new(EntityId(handle.into()), name, "the fixture roster");
        new.parent = Some(EntityId("topic:widgets".into()));
        memory
            .add_entity(new)
            .await
            .expect("the decision is written")
            .written()
            .unwrap_or_else(|| panic!("{handle} collides with something on this board"));
        memory
            .capture(NewFact::about(
                EntityId(handle.into()),
                said,
                Date::constant(2026, 3, 5),
            ))
            .await
            .expect("the decision is said");
    }
    let mut back = NewFact::about(
        EntityId("place:shelbyville".into()),
        "the widget stall trades here",
        Date::constant(2026, 3, 6),
    );
    back.edge = Some(Edge::new(
        EdgeShape::About,
        EntityId("topic:widgets".into()),
    ));
    memory
        .capture(back)
        .await
        .expect("the town's claim is written");

    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let page = read_text(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;

    // The positive: the decisions are on this page, so the read had them in front.
    assert!(page.contains("decision:cabinets-oak"), "{page}");
    let out = labelled_row(&page, "around", "points at");
    assert!(
        out.contains("href=\"/place:shelbyville/\""),
        "what the topic points at is a link: {out}"
    );
    let inbound = labelled_row(&page, "around", "pointed at by");
    assert!(
        inbound.contains("href=\"/place:shelbyville/\""),
        "what points at the topic is a link: {inbound}"
    );
    ct.cancel();
}

/// The page preserves a field's stored value without a declared type-fit
/// verdict (rule 742), for both malformed and well-formed date values.
#[tokio::test]
async fn a_date_key_keeps_its_stored_value_without_a_type_fit_verdict() {
    fn opens_row(page: &str) -> &str {
        section(page, "fields")
            .split_once("?history=opens")
            .expect("the opens key is in the fields table")
            .1
            .split_once("</tr>")
            .expect("the opens row closes")
            .0
    }

    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    let mut market = NewEntity::new(EntityId("topic:flea".into()), "Flea", "the fixture roster");
    market.parent = Some(EntityId("person:alpha".into()));
    memory
        .add_entity(market)
        .await
        .expect("the market is written")
        .written()
        .expect("the market collides with nothing on this board");
    let mut piece = NewFact::about(
        EntityId("topic:flea".into()),
        "it opens next spring, and takes fourteen pitches",
        Date::constant(2026, 3, 9),
    );
    piece.fields = [
        ("opens".to_string(), "next spring".to_string()),
        ("pitch".to_string(), "14".to_string()),
    ]
    .into_iter()
    .collect();
    piece.sets = ["opens".to_string(), "pitch".to_string()]
        .into_iter()
        .collect();
    memory.capture(piece).await.expect("the claim is written");
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = serve_over(endpoints, &[READER], &idp, &board).await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;

    let flea = read_text(&client, addr, "/person:alpha/topic:flea/", &cookie).await;
    let badly = opens_row(&flea);
    assert!(
        badly.contains("next spring"),
        "the stored date value is kept: {badly}"
    );
    assert!(!flea.contains("id=\"conforms\""));
    let stall = read_text(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;
    let well = opens_row(&stall);
    assert!(
        well.contains("2026-03-05"),
        "the well-formed stored date is kept too: {well}"
    );
    assert!(!stall.contains("id=\"conforms\""));
    ct.cancel();
}

// The node page links a mention in a claim, and reads the claim's content and
// details as one text for what is code.

/// **A handle inside a fence that opens on a claim's content and closes in its
/// details is not a link on the page.** Neither field alone holds a block, so the
/// page has to read them as one text. **Paired**: a handle in a sentence of
/// another claim, and one in the details after the fence closes, are still
/// anchors. The second keeps the case red when the details are not read at all.
#[tokio::test]
async fn a_fence_across_content_and_details_is_not_a_link_on_the_page() {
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
    let memory = &board.stack.harness.writes;

    for (handle, name) in [
        ("person:milhouse", "Milhouse"),
        ("thing:handcart", "Handcart"),
        ("person:marge", "Marge"),
    ] {
        let written = memory
            .add_entity(NewEntity::new(
                EntityId(handle.into()),
                name,
                "the fixture roster",
            ))
            .await
            .expect("the mentioned thing is written");
        assert!(
            matches!(written, Guarded::Written(_)),
            "{handle} was blocked rather than written: {written:?}",
        );
    }
    memory
        .capture(NewFact {
            details: Some("run @person:milhouse here\n```\nthen @person:marge".into()),
            ..NewFact::about(
                EntityId("topic:widgets".into()),
                "```text",
                Date::constant(2026, 3, 9),
            )
        })
        .await
        .expect("the fenced claim is written");
    memory
        .capture(NewFact::about(
            EntityId("topic:widgets".into()),
            "@person:alpha rode @thing:handcart",
            Date::constant(2026, 3, 9),
        ))
        .await
        .expect("the sentence claim is written");

    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    let body = read(&client, addr, "/person:alpha/topic:widgets/", &cookie)
        .await
        .text()
        .await
        .unwrap();
    ct.cancel();

    assert!(
        body.contains("<a href=\"/thing:handcart/\">@thing:handcart</a>"),
        "a handle in a sentence is an anchor: {body}"
    );
    assert!(
        body.contains("<a href=\"/person:marge/\">@person:marge</a>"),
        "a handle in the details after the fence closes is an anchor: {body}"
    );
    assert!(
        body.contains("run @person:milhouse here")
            && !body.contains("<a href=\"/person:milhouse/\">"),
        "a handle inside the fence is text and not an anchor: {body}"
    );
}

// **A page served by the log board reads the claims State** (decision log 292, rule 498).
// The board holds no store to fall back to, so a page that showed a thing written after the
// server started can only have read the State the write landed in.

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

// Declared type fit is retired from the node page under rule 742, while the
// folded fields remain readable.

fn question() -> jojobot_query_api::Question {
    let mut question = jojobot_query_api::Question::new(
        jojobot_query_api::Selection {
            subject: Some(EntityId("topic:widgets".into())),
            ..Default::default()
        },
        jojobot_query_api::Include {
            facts: true,
            prose: true,
            stood_for: true,
            counted: false,
            status: None,
        },
        None,
        None,
    );
    question.asks.backing = true;
    question
}

#[tokio::test]
async fn node_read_path_keeps_unreadable_parts_in_the_shared_answer_and_each_renderer() {
    use jojobot_domain::memory::{NewEntity, NewFact};
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    for (handle, key, value) in [
        ("topic:beta", "pitch", "15"),
        ("view:bare-listing", "selects", "topic"),
    ] {
        let id = EntityId(handle.into());
        memory
            .add_entity(NewEntity::new(id.clone(), handle, "the fixture roster"))
            .await
            .unwrap();
        let mut fact = NewFact::about(
            id,
            "the question's fields",
            jiff::civil::Date::constant(2026, 3, 10),
        );
        fact.fields = [(key.into(), value.into())].into();
        fact.sets = [key.into()].into();
        memory.capture(fact).await.unwrap();
    }
    memory
        .set_prose(&EntityId("topic:widgets".into()), "alpha", None)
        .await
        .unwrap();
    let reads = board.reads();
    let queries = jojobot_mcp::memory::view_run::handle(
        reads.clone(),
        board.stack.harness.sessions.clone(),
        board.stack.search.clone(),
    );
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
    for damaged in [false, true] {
        if damaged {
            // The State holds the topic under a merge chain a log damaged: its read is
            // the store's to answer, and the State has no store to ask.
            board
                .damage_the_merge_chain_of(&EntityId("topic:widgets".into()))
                .await;
        }
        let shared = queries
            .ask(&jojobot_domain::actor::Actor::Operator, question())
            .await
            .unwrap_or_else(|_| panic!("the shared answer keeps unreadability, damaged {damaged}"));
        assert_eq!(
            shared
                .selected
                .unreadable_scans
                .contains_key(&EntityId("topic:widgets".into())),
            damaged
        );
        if !damaged {
            let object = shared
                .selected
                .subject_object(&EntityId("topic:widgets".into()))
                .unwrap();
            assert_eq!(object.fields.get("pitch").map(String::as_str), Some("14"));
            assert_eq!(object.prose.as_deref(), Some("alpha"));
            assert!(!object.facts.is_empty());
            let page = read(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;
            assert_eq!(page.status().as_u16(), 200);
            assert!(page.text().await.unwrap().contains("<pre>alpha</pre>"));
        }
        // **The view page is a reader too.** A thing that cannot be read is said on
        // the page in its own section, never drawn as an empty answer.
        let listing = read(&client, addr, "/view:bare-listing/", &cookie).await;
        assert_eq!(
            listing.status().as_u16(),
            200,
            "view page, damaged {damaged}"
        );
        let listing_body = listing.text().await.unwrap();
        assert_eq!(
            listing_body.contains("id=\"unreadable-the-records-it-selects\""),
            damaged,
            "view page, damaged {damaged}: {listing_body}"
        );
        assert_eq!(
            listing_body.contains("topic:widgets"),
            !damaged,
            "the view's answer lists the topic only when its records read, damaged {damaged}"
        );
        for view in [None, Some("bare-listing")] {
            let recall = recall_body(addr, view).await;
            if damaged {
                // **The verb names the thing it cannot read and serves the rest**: the
                // subject is the one unreadable thing, so no object comes back and the
                // damage is named with `fix_by: person`, never an error for the call.
                assert!(recall.get("code").is_none(), "{recall}");
                assert_eq!(
                    recall["objects"].as_array().map(Vec::len),
                    Some(0),
                    "{recall}"
                );
                assert_eq!(
                    recall["unreadable"][0]["handle"], "topic:widgets",
                    "{recall}"
                );
                assert_eq!(recall["unreadable"][0]["fix_by"], "person", "{recall}");
            } else {
                assert_eq!(recall["objects"][0]["fields"]["pitch"], "14", "{recall}");
                assert!(recall.get("unreadable").is_none(), "{recall}");
            }
        }
    }
    ct.cancel();
}

/// **A thing keeps its place when the thing above it cannot be read**: the path is made of
/// handles, and the handle of a damaged thing still stands.
#[tokio::test]
async fn a_child_of_an_unreadable_thing_is_served_at_its_full_path() {
    let board = seeded_log_board().await;
    board
        .damage_the_merge_chain_of(&EntityId("person:alpha".into()))
        .await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;

    let bare = read(&client, addr, "/topic:widgets/", &cookie).await;
    assert_eq!(location(&bare), "/person:alpha/topic:widgets/");
    let page = read(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;
    assert_eq!(page.status(), reqwest::StatusCode::OK);
    ct.cancel();
}

async fn recall_body(addr: std::net::SocketAddr, view: Option<&str>) -> serde_json::Value {
    let http = reqwest::Client::new();
    let url = format!("http://{addr}/mcp");
    let (session, _) = support::open_with(&http, &url, "2025-06-18").await;
    let mut request = http
        .post(&url)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .json(
            &serde_json::json!({"jsonrpc":"2.0", "id":2, "method":"tools/call",
            "params":{"name":"recall", "arguments":{"subject":"topic:widgets", "facts":true, "view":view}}}),
        );
    if let Some(session) = session {
        request = request.header("mcp-session-id", session);
    }
    let body = request.send().await.unwrap().text().await.unwrap();
    support::tool_body(&support::event_stream_result(&body))
}

#[tokio::test]
async fn node_read_path_backing_follows_rewrites_omits_sum_winners_and_keeps_cleared_fields_absent()
{
    use jojobot_domain::memory::types::{DeclaredType, Field};
    use jojobot_domain::memory::{FactPatch, NewFact, Provenance};
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    let id = EntityId("topic:widgets".into());
    memory
        .declare_type(
            DeclaredType::new("donut-eaten", vec![Field::summing("donuts")]),
            None,
        )
        .await
        .unwrap();
    let mut addresses = Vec::new();
    for (value, count, provenance) in [
        ("5", "1", Provenance::Testimony),
        ("7", "2", Provenance::Inference),
    ] {
        let mut claim = NewFact::about(
            id.clone(),
            "the price and donut count",
            jiff::civil::Date::constant(2026, 3, 10),
        );
        claim.session = Some("alpha-run".into());
        claim.provenance = provenance;
        claim.fields = [
            ("price".into(), value.into()),
            ("donuts".into(), count.into()),
            ("cleared".into(), "value".into()),
        ]
        .into();
        claim.sets = claim.fields.keys().cloned().collect();
        addresses.push(
            memory
                .capture(claim)
                .await
                .unwrap()
                .written()
                .unwrap()
                .address(),
        );
    }
    let queries = jojobot_mcp::memory::view_run::handle(
        board.reads(),
        board.stack.harness.sessions.clone(),
        board.stack.search.clone(),
    );
    let read = queries
        .ask(&jojobot_domain::actor::Actor::Operator, question())
        .await
        .unwrap_or_else(|_| panic!("the read succeeds"));
    assert_eq!(
        read.backing[&id].as_ref().unwrap()["price"].fact,
        addresses[1].local
    );
    memory
        .update_fact(
            &addresses[0],
            FactPatch {
                fields: [("price".into(), "6".into())].into(),
                sets: ["price".into()].into(),
                session: Some("alpha-run".into()),
                ..Default::default()
            },
            &EntityId("person:alpha".into()),
        )
        .await
        .unwrap();
    memory
        .update_fact(
            &addresses[1],
            FactPatch {
                clear_fields: vec!["cleared".into()],
                session: Some("alpha-run".into()),
                ..Default::default()
            },
            &EntityId("person:alpha".into()),
        )
        .await
        .unwrap();
    let read = queries
        .ask(&jojobot_domain::actor::Actor::Operator, question())
        .await
        .unwrap_or_else(|_| panic!("the read succeeds"));
    assert_eq!(
        read.backing[&id].as_ref().unwrap()["price"].fact,
        addresses[0].local
    );
    assert_eq!(
        read.backing[&id].as_ref().unwrap()["price"].provenance,
        Provenance::Testimony
    );
    assert!(!read.backing[&id].as_ref().unwrap().contains_key("donuts"));
    assert!(!read.backing[&id].as_ref().unwrap().contains_key("cleared"));
    let object = read.selected.subject_object(&id).unwrap();
    assert_eq!(object.fields.get("price").map(String::as_str), Some("6"));
    assert_eq!(object.fields.get("donuts").map(String::as_str), Some("3"));
    assert!(!object.fields.contains_key("cleared"));
}

#[tokio::test]
async fn node_read_path_keeps_folded_fields_without_type_fit() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_jojobot(endpoints, &[READER], &idp).await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    let response = read(&client, addr, "/person:alpha/topic:widgets/", &cookie).await;
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let body = response.text().await.unwrap();
    let fields = body
        .split_once("id=\"fields\"")
        .expect("the folded fields are present")
        .1
        .split_once("</table>")
        .expect("the fields table closes")
        .0;
    assert!(fields.contains("opens") && fields.contains("2026-03-05"));
    assert!(fields.contains("pitch") && fields.contains(">14<"));
    assert!(fields.contains("?history=pitch\""), "{fields}");
    assert!(!body.contains("id=\"unreadable-where-the-fields-come-from\""));
    assert!(!body.contains("id=\"conforms\""), "{body}");
    ct.cancel();
}

#[tokio::test]
async fn node_key_history_shows_every_write_oldest_first_and_names_no_bot_verb() {
    use jojobot_domain::memory::{NewFact, graph};
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    let id = EntityId("topic:widgets".into());
    let writes = graph::WRITES_SHOWN + 5;
    for n in 0..writes {
        let mut claim = NewFact::about(
            id.clone(),
            "a gate write",
            jiff::civil::Date::constant(2026, 3, 10),
        );
        claim.fields = [("gate_count".into(), format!("{n}"))].into();
        claim.sets = ["gate_count".into()].into();
        memory.capture(claim).await.unwrap();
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
    let page = read(
        &client,
        addr,
        "/person:alpha/topic:widgets/?history=gate_count",
        &cookie,
    )
    .await
    .text()
    .await
    .unwrap();
    let table = page
        .split_once("id=\"history\"")
        .expect("the history table is present")
        .1
        .split_once("</table>")
        .expect("the history table closes")
        .0;
    assert_eq!(table.matches("<tr><td>").count(), writes);
    let first = table.split_once("<tr><td>").unwrap().1;
    assert!(first.starts_with("0<"), "oldest first: {first}");
    let last = table.rsplit_once("<tr><td>").unwrap().1;
    assert!(last.starts_with(&format!("{}<", writes - 1)), "{last}");
    assert!(
        !page.contains("history-left-out") && !page.contains("history_most"),
        "the page cuts nothing and names no bot verb: {page}"
    );
    ct.cancel();
}

#[tokio::test]
async fn node_key_history_shows_a_clear_as_a_clear() {
    use jojobot_domain::memory::{FactPatch, NewFact};
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    let id = EntityId("topic:widgets".into());
    let mut claim = NewFact::about(
        id.clone(),
        "a gate count",
        jiff::civil::Date::constant(2026, 3, 10),
    );
    claim.fields = [("gate_count".into(), "7".into())].into();
    claim.sets = ["gate_count".into()].into();
    let address = memory
        .capture(claim)
        .await
        .unwrap()
        .written()
        .unwrap()
        .address();
    memory
        .update_fact(
            &address,
            FactPatch {
                clear_fields: vec!["gate_count".into()],
                ..Default::default()
            },
            &EntityId("person:alpha".into()),
        )
        .await
        .unwrap();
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
    let page = read(
        &client,
        addr,
        "/person:alpha/topic:widgets/?history=gate_count",
        &cookie,
    )
    .await
    .text()
    .await
    .unwrap();
    let table = page
        .split_once("id=\"history\"")
        .expect("the history table is present")
        .1
        .split_once("</table>")
        .expect("the history table closes")
        .0;
    assert!(table.contains("<em>taken off</em>"), "{table}");
    ct.cancel();
}

// A key's value says how it is known only when the domain's backing names a write
// for it, and says nothing rather than guess when it does not.

// Fixtures use the same log read and write handles as served pages.

/// **A key the backing names a write for says how it is known; a key it names none
/// for says nothing, which is how a summing key reads.** The verb omits a total
/// from the backing because no one write holds it. Paired in one read of a real
/// record: `price` is backed by the record and says "said", `donuts` has no
/// backing and says nothing, and a backing that names a record the page does not
/// list says nothing either, since a fold the page cannot place would be a guess.
#[tokio::test]
async fn a_key_says_how_it_is_known_only_when_the_backing_names_a_write_for_it() {
    let memory = LogHarness::boot(
        &Default::default(),
        &jojobot_domain::memory::kinds::shipped_declarations(),
    )
    .await;
    let thing = EntityId("thing:handcart".into());
    memory
        .writes
        .add_entity(NewEntity::new(
            thing.clone(),
            "Handcart",
            "the fixture roster",
        ))
        .await
        .expect("the thing is written");
    let mut claim = NewFact::about(
        thing.clone(),
        "the price is five",
        jiff::civil::date(2026, 3, 10),
    );
    claim.provenance = Provenance::Testimony;
    claim.fields = BTreeMap::from([
        ("price".to_string(), "5".to_string()),
        ("donuts".to_string(), "3".to_string()),
    ]);
    claim.sets = claim.fields.keys().cloned().collect();
    memory
        .writes
        .capture(claim)
        .await
        .expect("the claim is written");
    let facts = memory
        .reads
        .recall(&thing)
        .await
        .expect("the claim is read back");
    let held = facts[0].id.clone();

    let backing = |fact: FactId| {
        BTreeMap::from([(
            "price".to_string(),
            FieldBacking {
                fact,
                provenance: Provenance::Testimony,
                standing: Standing::Settled,
                note: None,
                recorded_by: None,
            },
        )])
    };
    let named = how_known(&facts, &backing(held), "price");
    assert!(
        named.contains("said") && named.contains("2026-03-10"),
        "{named}"
    );
    assert_eq!(
        how_known(&facts, &backing(facts[0].id.clone()), "donuts"),
        "",
        "a key the backing names no write for says nothing"
    );
    assert_eq!(
        how_known(&facts, &backing(FactId("unlisted".into())), "price"),
        "",
        "a backing that names a record the page does not list says nothing"
    );
}
