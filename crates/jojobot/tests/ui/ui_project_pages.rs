use crate::html_assertions::{element, listed_handles};
use crate::support::ui_board::*;
use crate::ui_views::{
    memory_with_a_board, memory_with_views, price_written_twice_then_the_older_rewritten,
    put_entity, recall_body, rewrite_price, set_fields,
};
use jiff::civil::Date;
use jojobot_adapters::testing::log_harness::LogHarness;
use jojobot_domain::memory::{Entity, EntityId, NewEntity, Provenance};
use jojobot_domain::testing::*;
use jojobot_ui::typed::project_rest;
use jojobot_ui::typed::testing::contents;
use std::collections::{BTreeMap, HashMap};

/// **A project's page links to the ready view narrowed to that project**, and
/// the page that link opens lists what `recall` of the view with that input
/// lists. **Paired**: the other project's link opens its own work and not this
/// one's, and a page that is not a project's carries no such link.
#[tokio::test]
async fn a_projects_page_links_to_the_ready_work_of_that_project() {
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    for (handle, name) in [("project:atlas", "Atlas"), ("project:the-move", "The Move")] {
        put_entity(memory, EntityId(handle.into()), name, "the fixture roster").await;
    }
    for (handle, parent) in [
        ("work:omega", "project:atlas"),
        ("work:kappa", "project:atlas"),
        ("work:lambda", "project:the-move"),
    ] {
        let mut new = NewEntity::new(EntityId(handle.into()), handle, "the fixture roster");
        new.parent = Some(EntityId(parent.into()));
        memory
            .add_entity(new)
            .await
            .expect("the work is written")
            .written()
            .expect("nothing on this board collides with it");
        memory
            .capture(set_on(
                build_new_fact(EntityId(handle.into()), "to do", Date::constant(2026, 3, 5))
                    .with_fields(
                        [("status".to_string(), "next".to_string())]
                            .into_iter()
                            .collect(),
                    ),
            ))
            .await
            .expect("the status is written");
    }
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let page = |path: String| {
        let client = client.clone();
        let cookie = cookie.clone();
        async move { read_text(&client, addr, &path, &cookie).await }
    };

    // ── the project's page carries the link, and the link opens its work ────
    let atlas = page("/project:atlas/".into()).await;
    let link = "/view:ready/?project=project%3Aatlas";
    assert!(
        atlas.contains(&format!("<a href=\"{link}\">")),
        "the project's page links to the ready view narrowed to it: {atlas}"
    );
    let opened = page(link.into()).await;
    let from_the_page = listed_handles(&opened);
    let from_recall = recall_body(
        addr,
        serde_json::json!({"view": "ready", "inputs": {"project": "project:atlas"}}),
    )
    .await["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .map(|o| o["id"].as_str().expect("an id").to_string())
        .collect::<Vec<_>>();
    assert_eq!(from_the_page, ["work:kappa", "work:omega"], "{opened}");
    assert_eq!(from_the_page, from_recall, "the page and the verb agree");

    // ── the other project's link is its own ──────────────────────────────────
    let the_move = page("/project:the-move/".into()).await;
    assert!(
        the_move.contains("<a href=\"/view:ready/?project=project%3Athe-move\">")
            && !the_move.contains(link),
        "each project links to itself: {the_move}"
    );
    assert_eq!(
        listed_handles(&page("/view:ready/?project=project:the-move".into()).await),
        ["work:lambda"]
    );

    // ── a page that is not a project's has no such link ──────────────────────
    let work = page("/project:atlas/work:omega/".into()).await;
    assert!(
        !work.contains("/view:ready/"),
        "a piece of work is not a project: {work}"
    );
    ct.cancel();
}

#[tokio::test]
async fn a_projects_page_is_a_board_with_a_column_for_each_status_word() {
    let board = memory_with_a_board().await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let project = read_text(&client, addr, "/project:atlas/", &cookie).await;
    let board = element(&project, "board", "section");

    // The column of a status word: its cards, and no other column's.
    let column = |word: &str| -> &str {
        let anchor = format!("data-status=\"{word}\"");
        let start = board
            .find(&anchor)
            .unwrap_or_else(|| panic!("a column for {word}: {board}"));
        let rest = &board[start + 1..];
        rest.split("data-status=").next().unwrap_or(rest)
    };
    // The five shipped words, then the project's own, then a word nobody listed,
    // in that order.
    let order: Vec<usize> = [
        "someday",
        "next",
        "now",
        "waiting",
        "done",
        "considering",
        "review",
        "parked",
    ]
    .iter()
    .map(|word| {
        board
            .find(&format!("data-status=\"{word}\""))
            .unwrap_or_else(|| panic!("a column for {word}: {board}"))
    })
    .collect();
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{board}");
    // Each piece of work stands in its own column.
    for (word, name) in [
        ("someday", "Draft the plans"),
        ("next", "Order glazing"),
        ("now", "Raise the frame"),
        ("waiting", "Await the permit"),
        ("done", "Pour footings"),
        ("considering", "Compare builders"),
        ("parked", "Park the crane"),
    ] {
        assert!(
            column(word).contains(name),
            "{name} is under {word}: {board}"
        );
    }
    // …and not in another: the done column holds the done work only.
    assert!(!column("done").contains("Raise the frame"), "{board}");
    assert!(!column("now").contains("Pour footings"), "{board}");
    // A column the project lists and nothing stands in is still a column.
    assert!(!column("review").contains("class=\"card"), "{board}");
    // A card says what it needs and who owns it.
    let now = column("now");
    assert!(
        now.contains("Raise the frame") && now.contains("bot:marge"),
        "{now}"
    );
    let next = column("next");
    assert!(
        next.contains("href=\"/project:atlas/work:omicron/\""),
        "the card of work that needs other work links to it: {next}"
    );
    // The generic page is still below the board.
    assert!(project.contains("<h2>Below here</h2>"), "{project}");
    ct.cancel();
}

/// **A project over the pieces of work given, each holding its status word**, under an
/// instance that maps `shipped` to `done`.
async fn memory_with_a_project_of(project: &str, work: &[(&str, &str)]) -> LogBoard {
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    memory
        .capture(jojobot_domain::memory::testing::contract::state(
            build_new_fact(
                EntityId("topic:instance".into()),
                "what the operator's words mean",
                Date::constant(2026, 3, 5),
            )
            .with_fields(
                [("status_word/shipped".to_string(), "done".to_string())]
                    .into_iter()
                    .collect(),
            ),
        ))
        .await
        .expect("the mapping is written");
    put_entity(
        memory,
        EntityId(project.into()),
        "The plant",
        "the fixture roster",
    )
    .await;
    for (handle, word) in work {
        let mut new = NewEntity::new(EntityId((*handle).into()), *handle, "the fixture roster");
        new.parent = Some(EntityId(project.into()));
        memory
            .add_entity(new)
            .await
            .expect("the work is written")
            .written()
            .unwrap_or_else(|| panic!("{handle} collides with something on this board"));
        memory
            .capture(set_on(
                build_new_fact(
                    EntityId((*handle).into()),
                    "where the work stands",
                    Date::constant(2026, 3, 5),
                )
                .with_fields(
                    [("status".to_string(), (*word).to_string())]
                        .into_iter()
                        .collect(),
                ),
            ))
            .await
            .expect("the work's state is written")
            .written()
            .unwrap_or_else(|| panic!("the state of {handle} was refused"));
    }
    board
}

/// **The board counts finished work through the one reader recall uses.** Three
/// pieces of work hold `shipped`, a word the instance maps to `done`: the board
/// styles them done and its header counts three. Paired: work that holds `done`
/// still counts, and work in another status does not.
#[tokio::test]
async fn a_board_counts_work_in_a_word_the_instance_maps_to_done() {
    for (project, work, finished, label) in [
        (
            "project:atlas",
            vec![
                ("work:sigma", "shipped"),
                ("work:tau", "shipped"),
                ("work:theta", "shipped"),
                ("work:iota", "now"),
            ],
            3,
            "3 done",
        ),
        (
            "project:atlas-two",
            vec![("work:kappa", "done"), ("work:omicron", "next")],
            1,
            "1 done",
        ),
    ] {
        let board = memory_with_a_project_of(project, &work).await;
        let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
        let page = read_text(&client, addr, &format!("/{project}/"), &cookie).await;
        let board = element(&page, "board", "section");
        assert_eq!(
            board.matches("class=\"card done\"").count(),
            finished,
            "{project}: cards styled done: {board}"
        );
        assert!(
            board.contains(label),
            "{project}: the header says {label}: {board}"
        );
        ct.cancel();
    }
}

/// **A project's page carries what it is, what happened lately and what sits in
/// it.** The wiring only: the three boxes are on the page of a project that holds
/// an owner, a claim and a thing. What each box shows is `project_rest`'s own rule
/// (crates/jojobot-ui/src/typed.rs), checked beside it.
#[tokio::test]
async fn a_projects_page_carries_what_it_is_what_happened_lately_and_what_sits_in_it() {
    let board = memory_with_a_board().await;
    let memory = &board.stack.harness.writes;
    set_fields(
        memory,
        "project:atlas",
        "the owner of the atlas",
        &[("owner", "person:alpha")],
    )
    .await;
    memory
        .capture(build_new_fact(
            EntityId("project:atlas".into()),
            "Claim number 01",
            Date::constant(2026, 4, 1),
        ))
        .await
        .expect("the claim is written");
    let mut bench = NewEntity::new(
        EntityId("thing:omega".into()),
        "The tool bench",
        "the fixture roster",
    );
    bench.parent = Some(EntityId("project:atlas".into()));
    memory
        .add_entity(bench)
        .await
        .expect("the bench is written")
        .written()
        .expect("nothing on this board collides with it");
    let body = page_over_the_log(&board, "/project:atlas/").await;

    assert!(
        element(&body, "about", "section").contains("href=\"/person:alpha/\""),
        "{body}"
    );
    assert!(
        element(&body, "recent", "section").contains("Claim number 01"),
        "{body}"
    );
    assert!(
        element(&body, "contents", "section").contains("href=\"/project:atlas/thing:omega/\""),
        "{body}"
    );
}

/// **A project's page names the write the fold took a value from.** The same
/// pair as a thing's page, through the project's own "who wrote each value":
/// before the rewrite beta (inference) is named for `price`, after it alpha
/// (testimony) is.
#[tokio::test]
async fn a_projects_page_names_the_write_the_fold_took_the_value_from_after_an_in_place_rewrite() {
    let (board, alpha, _) =
        price_written_twice_then_the_older_rewritten("project:donut-fund", "Donut fund").await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;

    let who = |page: &str| -> String {
        let at = page
            .find("who wrote each value")
            .expect("the project says who wrote each value");
        let rest = &page[at..];
        let from = rest
            .find("<dt>price</dt>")
            .expect("price is among the values");
        rest[from..]
            .split_once("</dd>")
            .expect("…and its row closes")
            .0
            .to_string()
    };
    let before = read_text(&client, addr, "/project:donut-fund/", &cookie).await;
    assert!(
        who(&before).contains("inference"),
        "beta wrote the newest price: {}",
        who(&before)
    );

    rewrite_price(&board.stack.harness.writes, &alpha, "6").await;

    let after = read_text(&client, addr, "/project:donut-fund/", &cookie).await;
    assert!(
        who(&after).contains("testimony"),
        "alpha's rewrite is the newest: {}",
        who(&after)
    );
    assert!(!who(&after).contains("inference"), "{}", who(&after));
    ct.cancel();
}

// The rest of a project's page: what it is, what happened lately, what sits in it.

// Fixtures use the same log read and write handles as served pages.

fn day(day: i8) -> jiff::civil::Date {
    jiff::civil::date(2026, 4, day)
}

async fn put(memory: &LogHarness, handle: &str, name: &str, parent: Option<&str>) {
    let mut new = NewEntity::new(EntityId(handle.into()), name, "the fixture roster");
    new.parent = parent.map(|parent| EntityId(parent.into()));
    memory
        .writes
        .add_entity(new)
        .await
        .expect("the entity is written")
        .written()
        .expect("nothing collides with it");
}

async fn set(memory: &LogHarness, project: &EntityId, key: &str, value: &str, how: Provenance) {
    let mut claim = build_new_fact(project.clone(), format!("the {key}"), day(1));
    claim.provenance = how;
    claim.fields = BTreeMap::from([(key.to_string(), value.to_string())]);
    claim.sets = [key.to_string()].into();
    memory
        .writes
        .capture(claim)
        .await
        .expect("the key is written");
}

/// The atlas project with an owner somebody said, a budget worked out, the
/// board's own `columns` key, twelve dated claims and two things under it of two
/// kinds, read back through the store as the page reads it.
async fn rendered() -> String {
    let memory = LogHarness::boot(
        &Default::default(),
        &jojobot_domain::memory::kinds::shipped_declarations(),
    )
    .await;
    let atlas = EntityId("project:atlas".into());
    put(&memory, "person:alpha", "Alpha", None).await;
    put(&memory, "project:atlas", "Atlas", None).await;
    put(
        &memory,
        "thing:omega",
        "The tool bench",
        Some("project:atlas"),
    )
    .await;
    put(&memory, "work:tau", "Paint the wall", Some("project:atlas")).await;
    set(
        &memory,
        &atlas,
        "owner",
        "person:alpha",
        Provenance::Testimony,
    )
    .await;
    set(&memory, &atlas, "budget", "40k", Provenance::Inference).await;
    set(
        &memory,
        &atlas,
        "columns",
        "someday, next, now, waiting, done, considering, review",
        Provenance::Inference,
    )
    .await;
    for number in 1..=12 {
        memory
            .writes
            .capture(build_new_fact(
                atlas.clone(),
                format!("Claim number {number:02}"),
                day(number),
            ))
            .await
            .expect("the claim is written");
    }
    let entities = memory.reads.list_entities(None).expect("the index reads");
    let by_id: HashMap<&EntityId, &Entity> = entities.iter().map(|e| (&e.id, e)).collect();
    let children: Vec<&Entity> = entities
        .iter()
        .filter(|e| e.parent.as_ref() == Some(&atlas))
        .collect();
    project_rest(
        &memory.reads.fields(&atlas).expect("fields read"),
        &memory.reads.backing(&atlas).expect("backing reads"),
        &memory.reads.recall(&atlas).expect("facts read"),
        &children,
        &by_id,
    )
}

/// **About shows what the project holds and who wrote each value behind a fold**,
/// and the board's own `columns` key is not a value of the project. Paired: the
/// owner (said) and the budget (worked out) are each named by their own write.
#[tokio::test]
async fn about_shows_the_values_and_who_wrote_each_behind_a_fold() {
    let page = rendered().await;
    let about = page.split("id=\"recent\"").next().expect("about leads");
    assert!(about.contains("href=\"/person:alpha/\""), "{about}");
    assert!(about.contains("40k"), "{about}");
    assert!(
        !about.contains("considering"),
        "the board's columns are not a value: {about}"
    );
    let (shown, behind) = about
        .split_once("<details>")
        .unwrap_or_else(|| panic!("who wrote each value is behind a fold: {about}"));
    assert!(!shown.contains("testimony"), "{shown}");
    let owner = behind.split("<dt>owner</dt>").nth(1).expect("the owner");
    assert!(owner.starts_with("<dd>testimony"), "{behind}");
    let budget = behind.split("<dt>budget</dt>").nth(1).expect("the budget");
    assert!(budget.starts_with("<dd>inference"), "{behind}");
}

/// **Recent shows the newest ten claims, newest first, and counts the older
/// ones.** Paired: the tenth newest is shown, the eleventh is not.
#[tokio::test]
async fn recent_shows_the_newest_ten_and_counts_the_rest() {
    let page = rendered().await;
    let recent = page
        .split_once("id=\"recent\"")
        .and_then(|(_, rest)| rest.split_once("id=\"contents\""))
        .expect("recent sits between about and contents")
        .0;
    assert!(recent.contains("Claim number 12"), "{recent}");
    assert!(recent.contains("Claim number 03"), "{recent}");
    assert!(
        !recent.contains("Claim number 02"),
        "the eleventh newest is not shown: {recent}"
    );
    assert!(
        recent.contains("5 older"),
        "and the older ones are counted: {recent}"
    );
    assert!(
        recent.find("Claim number 12") < recent.find("Claim number 11"),
        "newest first: {recent}"
    );
}

/// **A project with nothing under it has no contents box**, where the same
/// function over a project with children makes one. Paired in the same read.
#[tokio::test]
async fn a_project_with_nothing_under_it_has_no_contents_box() {
    assert_eq!(contents(&[], &HashMap::new()), "");
    assert!(rendered().await.contains("id=\"contents\""));
}

/// **Contents lists everything under the project with its kind**, work included.
#[tokio::test]
async fn contents_lists_everything_under_the_project_with_its_kind() {
    let page = rendered().await;
    let contents = page
        .split_once("id=\"contents\"")
        .expect("contents ends the page")
        .1;
    assert!(
        contents.contains("href=\"/project:atlas/thing:omega/\""),
        "{contents}"
    );
    assert!(
        contents.contains("href=\"/project:atlas/work:tau/\""),
        "{contents}"
    );
    assert!(
        contents.contains(">thing<") && contents.contains(">work<"),
        "{contents}"
    );
}
