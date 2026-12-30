use crate::html_assertions::{element, place, section};
use crate::support;
use crate::support::ui_board::*;
use crate::support::{browser, log_in, spawn_idp};
use crate::ui_views::memory_with_views;
use jiff::civil::Date;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::ObjectId;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::log::claims::entity_change::{EntityChange, entity_change_events};
use jojobot_domain::log::claims::import::EntityRow;
use jojobot_domain::memory::{EntityId, NewEntity, NewFact};
use jojobot_domain::testing::*;

#[tokio::test]
async fn a_logged_in_browser_reads_the_index_of_the_roots() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_jojobot(endpoints, &[READER], &idp).await;
    let client = browser();

    let cookie = log_in(&client, addr, "/").await;

    let page = client
        .get(format!("http://{addr}/"))
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(page.status(), reqwest::StatusCode::OK);
    let body = page.text().await.unwrap();

    assert!(
        body.contains("href=\"/person:alpha/\""),
        "a root must be listed and be a link into its own index: {body}"
    );
    assert!(
        body.contains("href=\"/place:shelbyville/\""),
        "every root is listed, not just the first: {body}"
    );
    // The pairing that makes the two assertions above mean something: the page
    // is the index of the ROOTS, so a child is not on it.
    assert!(
        !element(&body, "roots", "table").contains("topic:widgets"),
        "a child belongs under its parent, not at the top: {body}"
    );
    // Nothing here is damaged, so the damaged section is not here. A standing
    // empty one would teach a reader to skip it.
    assert!(
        !body.contains("id=\"unreachable\""),
        "a healthy store shows no damage report: {body}"
    );
    ct.cancel();
}

#[tokio::test]
async fn an_entity_whose_parent_is_missing_is_shown_as_damaged_rather_than_hidden() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = serve_over(
        endpoints,
        &[READER],
        &idp,
        &seeded_log_board().await.with_an_orphan().await,
    )
    .await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;

    let body = read_text(&client, addr, "/", &cookie).await;

    // It sits under a handle nobody has, so it is nobody's child — and it is
    // not a root either. Without a place of its own it is on no page at all.
    assert!(
        section(&body, "unreachable").contains("href=\"/thing:sigma/\""),
        "an entity whose parent is missing must still be reachable: {body}"
    );
    // Promoting it to a root would show a damaged record as a normal one.
    assert!(
        !section(&body, "roots").contains("thing:sigma"),
        "a record with a dangling parent is not a root: {body}"
    );
    // The pairing: the roots list still works in the same read, so the
    // assertion above cannot pass against a page that files everything as
    // damaged.
    assert!(
        section(&body, "roots").contains("href=\"/person:alpha/\""),
        "a genuine root is still a root: {body}"
    );
    ct.cancel();
}

#[tokio::test]
async fn an_archived_entity_is_excluded_from_every_browse_but_still_serves_its_own_page() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = serve_over(
        endpoints,
        &[READER],
        &idp,
        &seeded_log_board().await.with_an_archived_entity().await,
    )
    .await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;

    let roots = read_text(&client, addr, "/", &cookie).await;
    assert!(
        !section(&roots, "roots").contains("shelbyville"),
        "an archived root must not be on the default browse: {roots}"
    );
    // The pairing: a live root is still listed in the same read.
    assert!(
        section(&roots, "roots").contains("href=\"/person:alpha/\""),
        "a live root is still a root: {roots}"
    );

    let parent = read_text(&client, addr, "/person:alpha/", &cookie).await;
    assert!(
        !parent.contains("topic:widgets"),
        "an archived child must not be listed below its parent: {parent}"
    );

    let direct = read(&client, addr, "/place:shelbyville/", &cookie).await;
    assert_eq!(
        direct.status(),
        reqwest::StatusCode::OK,
        "a direct handle still serves an archived entity whole"
    );
    ct.cancel();
}

// --- the homepage ----------------------------------------------------------

/// The board for the homepage: topics written one after another so their last
/// writes have an order, a topic archived after the newest write, two roots
/// written last in a known order, and the rhythms and views the build supplies.
async fn memory_for_the_homepage() -> LogBoard {
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    let day = Date::constant(2026, 3, 5);
    for (handle, name) in [
        ("topic:stunt-rehearsals", "Rehearsals"),
        ("topic:stunt-schedule", "Schedule"),
        ("topic:the-five-words", "Five words"),
        ("topic:all-rules", "All of the rules"),
        ("topic:upgrade-fixture-ordinances", "Ordinances"),
    ] {
        memory
            .add_entity(NewEntity::new(
                EntityId(handle.into()),
                name,
                "the fixture roster",
            ))
            .await
            .expect("the topic is written")
            .written()
            .unwrap_or_else(|| panic!("{handle} collides with something on this board"));
        memory
            .capture(build_new_fact(EntityId(handle.into()), "a note", day))
            .await
            .expect("the note is written");
    }
    // `topic:stunt-rehearsals`, the topic written FIRST, is written once more
    // after the rest: a thing's last write is its newest claim, not its first.
    memory
        .capture(build_new_fact(
            EntityId("topic:stunt-rehearsals".into()),
            "a second note",
            day,
        ))
        .await
        .expect("the second note is written");
    memory
        .archive_entity(
            &EntityId("topic:upgrade-fixture-ordinances".into()),
            "a mistaken write",
            None,
        )
        .await
        .expect("archive_entity ok");
    // **The instance record is written after every fixture topic**, as the started server's
    // passes write it in a world that boots after its fixtures. The log board booted before
    // them, so the record is noted again here and leads the newest-first box.
    memory
        .capture(build_new_fact(
            EntityId("topic:instance".into()),
            "the instance was noted last",
            day,
        ))
        .await
        .expect("the instance record is noted");
    // Two roots, written last: the place after the person.
    for handle in ["person:alpha", "place:shelbyville"] {
        memory
            .capture(build_new_fact(EntityId(handle.into()), "a late note", day))
            .await
            .expect("the note is written");
    }
    board
}

#[tokio::test]
async fn the_homepage_has_a_box_for_each_kind_that_has_members_and_counts_them_truly() {
    let board = memory_for_the_homepage().await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let home = read_text(&client, addr, "/", &cookie).await;

    // ── topics: six stand (widgets, four more and the instance record the start
    // passes seed), the archived one does not ─
    let topics = element(&home, "kind-topic", "section");
    assert!(topics.contains("<span class=\"n\">6</span>"), "{topics}");
    let at = |handle: &str| topics.find(&format!("href=\"/{handle}/\""));
    // The three written last, the newest first: the start passes wrote the
    // instance record after every fixture, so it leads; the rehearsals topic was
    // created first and written again last, so it follows.
    let (instance, rehearsals, rules) = (
        at("topic:instance").expect("the topic written last is listed"),
        at("topic:stunt-rehearsals").expect("the next is listed"),
        at("topic:all-rules").expect("the third is listed"),
    );
    assert!(
        instance < rehearsals && rehearsals < rules,
        "newest first: {topics}"
    );
    assert!(
        at("topic:the-five-words").is_none()
            && at("topic:stunt-schedule").is_none()
            && !topics.contains(">Widgets</a>"),
        "only the three written last: {topics}"
    );
    assert!(
        at("topic:upgrade-fixture-ordinances").is_none()
            && !home.contains("topic:upgrade-fixture-ordinances"),
        "an archived thing is in no box: {home}"
    );
    // The link to all of them.
    assert!(topics.contains("href=\"/ui/kind/topic/\""), "{topics}");

    // ── a kind with no members has no box, and one with members has ──────────
    assert!(!home.contains("id=\"kind-pet\""), "{home}");
    assert!(home.contains("id=\"kind-person\""), "{home}");
    // ── the org chart is linked from the bots box and from no other ──────────
    let bots = element(&home, "kind-bot", "section");
    assert!(bots.contains("href=\"/ui/org/\""), "{bots}");
    assert!(!topics.contains("/ui/org/"), "{topics}");
    ct.cancel();
}

#[tokio::test]
async fn the_homepage_lists_every_top_level_thing_and_sorts_by_name_or_last_write() {
    let board = memory_for_the_homepage().await;
    let children_of_alpha = board
        .reads()
        .children(&EntityId("person:alpha".into()))
        .expect("children")
        .len();
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let page = |path: &'static str| {
        let client = client.clone();
        let cookie = cookie.clone();
        async move { read_text(&client, addr, path, &cookie).await }
    };
    let by_name = page("/").await;
    let roots = element(&by_name, "roots", "table");
    // path · kind · inside · last write, one row to a top-level thing.
    for head in ["path", "kind", "inside", "last write"] {
        assert!(roots.contains(&format!("<th>{head}</th>")), "{roots}");
    }
    let row = |handle: &str| -> String {
        roots
            .split("<tr>")
            .find(|row| row.contains(&format!("href=\"/{handle}/\"")))
            .unwrap_or_else(|| panic!("{handle} is a top-level thing: {roots}"))
            .to_string()
    };
    let alpha = row("person:alpha");
    assert!(
        alpha.contains(&format!("<td class=\"n\">{children_of_alpha}</td>"))
            && alpha.contains("<td class=\"k\">person</td>"),
        "a row says its kind and how many things sit inside: {alpha}"
    );
    assert!(row("place:shelbyville").contains("<td class=\"n\">—</td>"));
    assert!(
        !roots.contains("href=\"/topic:widgets/\""),
        "a child is not top level: {roots}"
    );
    // Default order is by handle, and sorting by last write puts the thing
    // written last first: the same page, two orders.
    let position = |page: &str, handle: &str| {
        element(page, "roots", "table")
            .find(&format!("href=\"/{handle}/\""))
            .unwrap_or_else(|| panic!("{handle} is listed"))
    };
    assert!(position(&by_name, "person:alpha") < position(&by_name, "place:shelbyville"));
    let sorted_by_name = page("/?sort=name").await;
    assert!(
        position(&sorted_by_name, "person:alpha") < position(&sorted_by_name, "place:shelbyville")
    );
    let by_write = page("/?sort=written").await;
    assert!(
        position(&by_write, "place:shelbyville") < position(&by_write, "person:alpha"),
        "the thing written last comes first: {by_write}"
    );
    // The two sorts are links on the listing's heading.
    assert!(
        by_name.contains("href=\"/?sort=name\"") && by_name.contains("href=\"/?sort=written\""),
        "{by_name}"
    );
    ct.cancel();
}

#[tokio::test]
async fn the_homepage_has_a_due_box_from_the_due_view_and_a_kind_has_a_page_of_its_own() {
    let board = memory_for_the_homepage().await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;

    let home = read_text(&client, addr, "/", &cookie).await;
    let due = element(&home, "due", "section");
    // The loop that went quiet long ago is due; the one counted from 2400 is not.
    assert!(
        due.contains("href=\"/person:alpha/rhythm:descale/\""),
        "{due}"
    );
    assert!(
        due.contains(">Descale the machine</a>") && !due.contains("Worm the dog"),
        "{due}"
    );

    // The page of a kind lists every thing of it that stands, in the same shell.
    let topics = read_text(&client, addr, "/ui/kind/topic/", &cookie).await;
    let table = element(&topics, "things", "table");
    for stands in [
        "person:alpha/topic:widgets",
        "topic:stunt-rehearsals",
        "topic:stunt-schedule",
        "topic:the-five-words",
        "topic:all-rules",
    ] {
        assert!(table.contains(&format!("href=\"/{stands}/\"")), "{table}");
    }
    assert!(
        !table.contains("topic:upgrade-fixture-ordinances"),
        "{table}"
    );
    assert!(topics.contains("<header class=\"bar\">"), "{topics}");
    // A kind nothing holds has no page, rather than an empty one.
    let none = read(&client, addr, "/ui/kind/pet/", &cookie).await;
    assert_eq!(none.status(), reqwest::StatusCode::NOT_FOUND);
    ct.cancel();
}

#[tokio::test]
async fn a_last_write_is_the_day_it_fell_on_in_the_instances_zone() {
    // The widest zones are on another day than UTC for part of every day; the one
    // that is now is the instance's, so a write made now falls on one day there
    // and another in UTC.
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

    let board = memory_for_the_homepage().await;
    let memory = &board.stack.harness.writes;
    memory
        .capture(set_on(
            build_new_fact(
                EntityId("topic:instance".into()),
                "where the operator lives",
                Date::constant(2026, 3, 5),
            )
            .with_fields(
                [("timezone".to_string(), zone.to_string())]
                    .into_iter()
                    .collect(),
            ),
        ))
        .await
        .expect("the zone is written");

    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let home = read_text(&client, addr, "/", &cookie).await;

    // The thing written last, in the box and in the listing: the day in the
    // instance's zone, and not the day in UTC.
    let people = element(&home, "kind-person", "section");
    let alpha = element(&home, "roots", "table")
        .split("<tr>")
        .find(|row| row.contains("href=\"/person:alpha/\""))
        .expect("person:alpha is a root")
        .to_string();
    let kind_page = read_text(&client, addr, "/ui/kind/person/", &cookie).await;
    let kind_row = element(&kind_page, "things", "table");
    for (what, cell) in [
        ("the box", people),
        ("the listing", alpha.as_str()),
        ("the page of a kind", kind_row),
    ] {
        assert!(
            cell.contains(&format!(">{there}<")),
            "{what} shows the day in the instance's zone ({zone}, {there}): {cell}"
        );
        assert!(
            !cell.contains(&format!(">{utc}<")),
            "{what} does not show the UTC day ({utc}): {cell}"
        );
    }
    ct.cancel();
}

/// **A listing row says how much sits under a thing, directly and in all.** One
/// number when the two are the same, and both when the subtree is deeper than
/// the first level, so a row never makes a deep branch look shallow.
#[tokio::test]
async fn a_listing_row_says_how_much_sits_under_a_thing_directly_and_in_all() {
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    for (handle, name, parent) in [
        ("topic:tarps", "Tarps", "topic:widgets"),
        ("topic:pegs", "Pegs", "topic:tarps"),
    ] {
        let mut deeper = NewEntity::new(EntityId(handle.into()), name, "the fixture roster");
        deeper.parent = Some(EntityId(parent.into()));
        memory
            .add_entity(deeper)
            .await
            .expect("the child is written")
            .written()
            .unwrap_or_else(|| panic!("{handle} collides with something on this board"));
    }
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = serve_over(endpoints, &[READER], &idp, &board).await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;

    let index = read_text(&client, addr, "/", &cookie).await;
    let alpha = element(&index, "roots", "table")
        .split("<tr>")
        .find(|row| row.contains("href=\"/person:alpha/\""))
        .expect("alpha is a top-level thing")
        .to_string();
    assert!(
        alpha.contains("<td class=\"n\">1<span class=\"m\"> · 3 in all</span></td>"),
        "one thing sits directly under it and three in all: {alpha}"
    );
    let town = element(&index, "roots", "table")
        .split("<tr>")
        .find(|row| row.contains("href=\"/place:shelbyville/\""))
        .expect("the town is a top-level thing")
        .to_string();
    assert!(
        town.contains("<td class=\"n\">—</td>"),
        "a thing with nothing under it says so, with no second number: {town}"
    );
    ct.cancel();
}

// The homepage orders its top level by the newest write of any kind on a thing,
// as recall's `written_at` says it.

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
    build_new_fact(EntityId(handle.into()), words, Date::constant(2026, 4, 1))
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
            build_fact_patch().with_fields([("weight".to_string(), "heavy".to_string())].into()),
            &EntityId("bot:otto".into()),
        )
        .await
        .expect("the key is written on the old claim");
    board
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

    let by_write = page_over_the_log(&board, "/?sort=written").await;
    let top = top_box(&by_write);
    assert!(
        place(top, &format!("href=\"/{NEW}/\"")) < place(top, &format!("href=\"/{OLD}/\"")),
        "by last write the roots table lists {NEW} first: {top}"
    );

    let by_name = page_over_the_log(&board, "/?sort=name").await;
    let top = top_box(&by_name);
    assert!(
        place(top, &format!("href=\"/{OLD}/\"")) < place(top, &format!("href=\"/{NEW}/\"")),
        "by handle the roots table lists {OLD} first: {top}"
    );
}

/// Stand `handle` up as written at exactly `at`. No verb takes a moment, so it is
/// staged as the events a creation records.
async fn created_at(board: &LogBoard, handle: &str, at: &str) {
    let key = ObjectId(format!("key-{}", handle.replace(':', "-")));
    let row = EntityRow {
        key: key.clone(),
        handle: handle.into(),
        kind: "thing".into(),
        name: handle.into(),
        source: "the fixture roster".into(),
        boot: None,
        parent: None,
        aliases: Vec::new(),
        crm: None,
        prose: String::new(),
        badge: Some(key.0),
        archived: None,
        merged_into: None,
        taken_in: None,
    };
    let at = at.parse().expect("a moment");
    let events = entity_change_events(&row, EntityChange::Created, at, None);
    board.stack.harness.submit_events(events).await;
}

/// **Equal write times either side of midnight in the instance's zone.** The later
/// pair stands first, each pair in handle order, and each shows its own day there.
/// All four moments fall on one day in UTC.
#[tokio::test]
async fn equal_write_times_either_side_of_the_instances_midnight_keep_day_and_handle_order() {
    let board = seeded_log_board().await;
    let writes = &board.stack.harness.writes;
    let record = EntityId("topic:instance".into());
    let _ = writes
        .add_entity(NewEntity::new(
            record.clone(),
            "Our instance",
            "the operator",
        ))
        .await;
    let mut zone = build_new_fact(record, "the zone", Date::constant(2026, 3, 1));
    zone.fields = [("timezone".to_string(), "America/New_York".to_string())].into();
    zone.sets = ["timezone".to_string()].into();
    writes.capture(zone).await.expect("the zone is written");
    // Staged against handle order, so arrival order cannot pass for it.
    for handle in ["thing:kappa", "thing:epsilon"] {
        created_at(&board, handle, "2026-03-05T04:59:00Z").await;
    }
    for handle in ["thing:tau", "thing:omega"] {
        created_at(&board, handle, "2026-03-05T05:01:00Z").await;
    }

    for path in ["/?sort=written", "/ui/kind/thing/?sort=written"] {
        let page = page_over_the_log(&board, path).await;
        let table = if path.starts_with("/ui") {
            &page[..]
        } else {
            top_box(&page)
        };
        let found = [
            ("thing:omega", "2026-03-05"),
            ("thing:tau", "2026-03-05"),
            ("thing:epsilon", "2026-03-04"),
            ("thing:kappa", "2026-03-04"),
        ]
        .map(|(handle, day)| {
            let at = place(table, &format!("href=\"/{handle}/\""));
            let row = table[at..].split("</tr>").next().unwrap_or_default();
            assert!(row.contains(day), "{path}: {handle} is dated {day}: {row}");
            at
        });
        assert!(found.is_sorted(), "{path}: {found:?}: {table}");
    }
}

/// **A keeper that runs one act after the `left`th moment it hands out.** The page holds its
/// moment already, so the act lands between that read and the next one.
struct Between {
    inner: std::sync::Arc<dyn jojobot_domain::log::projection::Keeper>,
    left: std::sync::atomic::AtomicUsize,
    act: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

#[async_trait::async_trait]
impl jojobot_domain::log::projection::Keeper for Between {
    fn now(&self) -> std::sync::Arc<jojobot_domain::log::projection::Memory> {
        let held = self.inner.now();
        if self.left.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) == 1 {
            let act = self.act.lock().unwrap().take();
            if let Some(act) = act {
                act();
            }
        }
        held
    }

    fn queued(
        &self,
        work: jojobot_domain::log::projection::Work,
    ) -> jojobot_domain::log::projection::Work {
        self.inner.queued(work)
    }

    async fn submit(
        &self,
        members: Vec<jojobot_domain::log::projection::Member>,
        at: jiff::Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        self.inner.submit(members, at).await
    }
}

/// **Which worlds a page speaks of**: a link to the old handle, a link to the new one and the
/// claim the second caller adds.
fn page_marks(page: &str) -> String {
    [
        "/place:shelbyville/",
        "/place:capital-city/",
        "the stall moved",
    ]
    .iter()
    .map(|mark| if page.contains(mark) { '1' } else { '0' })
    .collect()
}

/// **A page speaks of one world** (rule 806), wherever a second caller lands among the moments
/// it takes: the one before the write, or the one the page asked again reads.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_stopped_between_its_reads() {
    use std::sync::atomic::Ordering::SeqCst;
    let uri = "/person:alpha/topic:widgets/";
    let mut stops = 0;
    for read in 1.. {
        let mut board = seeded_log_board().await;
        let between = std::sync::Arc::new(Between {
            inner: board.stack.harness.port(),
            left: usize::MAX.into(),
            act: Default::default(),
        });
        let writes = board.stack.harness.writes.clone();
        board.stack.harness.reads = jojobot_domain::log::claims::Reads::new(between.clone());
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
            Clock::Real,
        )
        .await;
        let client = browser();
        let cookie = log_in(&client, addr, "/").await;
        let ask = || async {
            let page = client
                .get(format!("http://{addr}{uri}"))
                .header(reqwest::header::COOKIE, &cookie)
                .send()
                .await
                .unwrap();
            assert_eq!(page.status(), reqwest::StatusCode::OK);
            page_marks(&page.text().await.unwrap())
        };
        let earlier = ask().await;
        *between.act.lock().unwrap() = Some(Box::new(move || {
            std::thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(move_the_stall(&writes));
            })
            .join()
            .expect("the second caller writes");
        }));
        between.left.store(read, SeqCst);
        let stopped = ask().await;
        let never_reached = between.act.lock().unwrap().is_some();
        if never_reached {
            ct.cancel();
            break;
        }
        let next = ask().await;
        ct.cancel();
        assert_ne!(next, earlier, "the second caller shows");
        assert!(
            stopped == earlier || stopped == next,
            "stopped after moment {read}: {stopped}, neither {earlier} nor {next}"
        );
        stops += 1;
    }
    assert!(stops > 0, "the page was never stopped");
}

/// **What the second caller does**: renames the place the page links to and adds a claim.
async fn move_the_stall(writes: &Writes) {
    writes
        .rename_entity(
            &EntityId("place:shelbyville".into()),
            &EntityId("place:capital-city".into()),
            None,
            Date::constant(2026, 3, 7),
            Default::default(),
            None,
        )
        .await
        .expect("the rename lands")
        .written()
        .expect("the rename is not blocked");
    writes
        .capture(build_new_fact(
            EntityId("topic:widgets".into()),
            "the stall moved",
            Date::constant(2026, 3, 7),
        ))
        .await
        .expect("the claim lands");
}
