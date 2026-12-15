use crate::html_assertions::{element, place, section};
use crate::support;
use crate::support::ui_board::*;
use crate::support::{browser, log_in, spawn_idp};
use crate::ui_views::memory_with_views;
use jiff::civil::Date;
use jojobot_domain::actor::Actor;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::memory::{Entity, EntityId, FactPatch, MemoryError, NewEntity, NewFact};
use jojobot_query_api::{
    Answered, Answerer, Failed, QueryHandle, Question, SearchQuestion, Searched,
};
use std::sync::Arc;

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
            .capture(NewFact::about(EntityId(handle.into()), "a note", day))
            .await
            .expect("the note is written");
    }
    // `topic:stunt-rehearsals`, the topic written FIRST, is written once more
    // after the rest: a thing's last write is its newest claim, not its first.
    memory
        .capture(NewFact::about(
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
        .capture(NewFact::about(
            EntityId("topic:instance".into()),
            "the instance was noted last",
            day,
        ))
        .await
        .expect("the instance record is noted");
    // Two roots, written last: the place after the person.
    for handle in ["person:alpha", "place:shelbyville"] {
        memory
            .capture(NewFact::about(EntityId(handle.into()), "a late note", day))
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
        .await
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
        .capture(set_on(NewFact {
            fields: [("timezone".to_string(), zone.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                EntityId("topic:instance".into()),
                "where the operator lives",
                Date::constant(2026, 3, 5),
            )
        }))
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

/// **Answers as the handle it holds, and notes each read the page makes**: which
/// read it was, and how long it took.
struct TimedQueries {
    inner: QueryHandle,
    phases: Arc<std::sync::Mutex<Vec<(&'static str, std::time::Duration)>>>,
}
#[async_trait::async_trait]
impl Answerer for TimedQueries {
    async fn ask(&self, asker: &Actor, question: Question) -> Result<Answered, Failed> {
        let phase = if question.view.is_some() {
            "due"
        } else if question.query.include.counted {
            "counted_question"
        } else {
            "other_query"
        };
        let started = std::time::Instant::now();
        let answer = self.inner.ask(asker, question).await;
        self.phases.lock().unwrap().push((phase, started.elapsed()));
        answer
    }
    async fn search(
        &self,
        asker: &Actor,
        question: SearchQuestion,
    ) -> Result<Searched, MemoryError> {
        self.inner.search(asker, question).await
    }
    async fn entity_index(&self, asker: &Actor) -> Result<Vec<Entity>, MemoryError> {
        let started = std::time::Instant::now();
        let answer = self.inner.entity_index(asker).await;
        self.phases
            .lock()
            .unwrap()
            .push(("entity_index", started.elapsed()));
        answer
    }
    async fn counted(
        &self,
        asker: &Actor,
        things: &[EntityId],
    ) -> Result<std::collections::HashMap<EntityId, jojobot_query_api::Counts>, MemoryError> {
        let started = std::time::Instant::now();
        let answer = self.inner.counted(asker, things).await;
        self.phases
            .lock()
            .unwrap()
            .push(("counted", started.elapsed()));
        answer
    }
}

/// The index must stay usable at the instance's entity and claim counts.
#[tokio::test]
async fn the_homepage_renders_a_production_sized_world_within_its_budget() {
    use jojobot_domain::log::claims::entity_change::{EntityChange, entity_change_events};
    use jojobot_domain::log::claims::{emit, import};
    use jojobot_domain::log::{ObjectId, RecordId};
    use tower::ServiceExt;

    let board = memory_for_the_homepage().await;
    let sample = board
        .reads()
        .recall(&EntityId("topic:stunt-rehearsals".into()))
        .await
        .expect("sample claims")
        .remove(0);
    let at: jiff::Timestamp = "2026-10-09T12:00:00Z".parse().unwrap();
    let origin = emit::Origin {
        written_at: Some(at),
        ..Default::default()
    };
    let mut events = Vec::new();
    for n in 0..3700 {
        let kind = if n < 2300 {
            "work"
        } else {
            jojobot_domain::memory::kinds::SHIPPED[(n - 2300) % 25]
        };
        let key = ObjectId(format!("load-{n}"));
        let row = import::EntityRow {
            key: key.clone(),
            handle: match n {
                0 => "work:alpha".into(),
                99 => "work:omega".into(),
                _ => format!("{kind}:alpha-{n}"),
            },
            kind: kind.into(),
            name: format!("Alpha {n}"),
            source: "contract-fixture".into(),
            boot: None,
            parent: (n >= 100).then(|| ObjectId(format!("load-{}", n % 100))),
            aliases: Vec::new(),
            crm: None,
            prose: String::new(),
            badge: Some(key.0.clone()),
            archived: None,
            merged_into: None,
            taken_in: Some(at),
        };
        events.extend(entity_change_events(&row, EntityChange::Created, at, None));
        for claim in 0..7 {
            let record = RecordId(format!("load-{n}-{claim}"));
            let body = emit::claim_body(
                &sample,
                emit::Served {
                    home: key.clone(),
                    label: format!("f{claim}"),
                    edge: None,
                    derived_from: None,
                    refs: Vec::new(),
                    stands_for: Vec::new(),
                },
            );
            for ordinal in 1..=if claim < 5 { 2 } else { 1 } {
                events.push(emit::claim_write(
                    record.clone(),
                    ordinal,
                    body.clone(),
                    &origin,
                ));
            }
            events.push(emit::key_write(
                record,
                key.clone(),
                "status",
                1,
                jojobot_domain::memory::WriteClass::Sets,
                &Some("next".into()),
                Vec::new(),
                &origin,
            ));
        }
    }
    board.stack.harness.submit_events(events).await;
    let phases = Arc::new(std::sync::Mutex::new(Vec::new()));
    let queries = QueryHandle::from(Arc::new(TimedQueries {
        inner: jojobot_mcp::memory::view_run::handle(
            board.reads(),
            board.stack.harness.sessions.clone(),
            board.stack.search.clone(),
        ),
        phases: phases.clone(),
    }) as Arc<dyn Answerer>);
    // The production page router and query implementation, with timing only in this test.
    let router: axum::Router = jojobot_ui::pages_router(jojobot_ui::PageState {
        queries,
        mail: jojobot_mcp::mailboxes::operator_rail::rail(board.reads(), board.mailboxes.clone()),
        commands: jojobot_mcp::mailboxes::operator_rail::commands(
            board.reads(),
            board.mailboxes.clone(),
            Clock::Real,
        ),
        clock: Clock::Real,
        admits_exactly_one_person: true,
        origin: "http://localhost".into(),
    });
    let started = std::time::Instant::now();
    let response = router
        .oneshot(
            axum::http::Request::builder()
                .uri("/")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let elapsed = started.elapsed();
    let body = String::from_utf8(bytes.to_vec()).unwrap();
    let measured = phases.lock().unwrap();
    let mut queries_elapsed = std::time::Duration::ZERO;
    let mut table = String::new();
    for (phase, duration) in measured.iter() {
        queries_elapsed += *duration;
        let line = format!("INDEXPHASE {phase} {duration:?}");
        eprintln!("{line}");
        table.push_str(&line);
        table.push('\n');
    }
    let remaining = elapsed.saturating_sub(queries_elapsed);
    let tail = format!("INDEXPHASE html_and_handler {remaining:?}\nINDEXPHASE total {elapsed:?}");
    eprintln!("{tail}");
    table.push_str(&tail);
    assert_eq!(status, axum::http::StatusCode::OK, "{table}");
    let work = element(&body, "kind-work", "section");
    assert!(work.contains("<span class=\"n\">2360</span>"), "{work}");
    let projects = element(&body, "kind-project", "section");
    assert!(
        projects.contains("<span class=\"n\">56</span>"),
        "{projects}"
    );
    let topics = element(&body, "kind-topic", "section");
    assert!(topics.contains("<span class=\"n\">62</span>"), "{topics}");
    let roots = element(&body, "roots", "table");
    for handle in ["work:alpha", "work:omega"] {
        let row = roots
            .split("<tr>")
            .find(|row| row.contains(&format!("href=\"/{handle}/\"")))
            .unwrap_or_else(|| panic!("seeded root {handle} is absent: {roots}"));
        assert!(row.contains("<td class=\"k\">work</td>"), "{row}");
        assert!(row.contains("<td class=\"n\">36</td>"), "{row}");
    }
    assert!(
        elapsed < std::time::Duration::from_millis(500),
        "index render exceeded 500ms: {elapsed:?}\n{table}"
    );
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
    NewFact::about(EntityId(handle.into()), words, Date::constant(2026, 4, 1))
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

// The homepage asks for its counts by handle. The question it asked before, a
// counted question over the same things, is the reference: both must render the
// same page, byte for byte.

/// **Answers every read as the production handle does, and the counts through a
/// counted question**, as the homepage asked for them before it named its things.
struct ThroughTheCountedQuestion(jojobot_query_api::QueryHandle);

#[async_trait::async_trait]
impl jojobot_query_api::Answerer for ThroughTheCountedQuestion {
    async fn ask(
        &self,
        asker: &jojobot_domain::actor::Actor,
        question: jojobot_query_api::Question,
    ) -> Result<jojobot_query_api::Answered, jojobot_query_api::Failed> {
        self.0.ask(asker, question).await
    }

    async fn search(
        &self,
        asker: &jojobot_domain::actor::Actor,
        question: jojobot_query_api::SearchQuestion,
    ) -> Result<jojobot_query_api::Searched, jojobot_domain::memory::MemoryError> {
        self.0.search(asker, question).await
    }

    async fn entity_index(
        &self,
        asker: &jojobot_domain::actor::Actor,
    ) -> Result<Vec<jojobot_domain::memory::Entity>, jojobot_domain::memory::MemoryError> {
        self.0.entity_index(asker).await
    }

    async fn counted(
        &self,
        asker: &jojobot_domain::actor::Actor,
        things: &[EntityId],
    ) -> Result<
        std::collections::HashMap<EntityId, jojobot_query_api::Counts>,
        jojobot_domain::memory::MemoryError,
    > {
        let asked = jojobot_query_api::Question::new(
            jojobot_query_api::Selection {
                candidates: Some(things.to_vec()),
                ..Default::default()
            },
            jojobot_query_api::Include {
                facts: false,
                prose: false,
                stood_for: false,
                counted: true,
                status: None,
            },
            None,
            None,
        );
        let answer = self
            .0
            .ask(asker, asked)
            .await
            .map_err(|failed| match failed {
                jojobot_query_api::Failed::Selection(error)
                | jojobot_query_api::Failed::Readiness(error)
                | jojobot_query_api::Failed::Preparation(_, error) => error,
            })?;
        Ok(answer
            .selected
            .objects
            .into_iter()
            .map(|object| {
                (
                    object.entity.id,
                    jojobot_query_api::Counts {
                        written: object.ages.and_then(|ages| ages.newest),
                        children: object.children,
                    },
                )
            })
            .collect())
    }
}

/// **A page as the production router renders it over `queries`.**
async fn page_through(
    board: &LogBoard,
    queries: jojobot_query_api::QueryHandle,
    uri: &str,
) -> String {
    use tower::ServiceExt;
    let router: axum::Router = jojobot_ui::pages_router(jojobot_ui::PageState {
        queries,
        mail: jojobot_mcp::mailboxes::operator_rail::rail(board.reads(), board.mailboxes.clone()),
        commands: jojobot_mcp::mailboxes::operator_rail::commands(
            board.reads(),
            board.mailboxes.clone(),
            Clock::Real,
        ),
        clock: Clock::Real,
        admits_exactly_one_person: true,
        origin: "http://localhost".into(),
    });
    let response = router
        .oneshot(
            axum::http::Request::builder()
                .uri(uri)
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK, "{uri}");
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// **The homepage's counts by handle render the page the counted question
/// renders**, byte for byte and in both orders, over a world with a nested
/// branch under an archived parent and a thing folded into another.
#[tokio::test]
async fn the_homepage_counts_render_the_page_the_counted_question_renders() {
    let board = memory_for_the_homepage().await;
    let writes = &board.stack.harness.writes;
    for (handle, name, parent) in [
        ("topic:tarps", "Tarps", "topic:stunt-schedule"),
        ("topic:pegs", "Pegs", "topic:tarps"),
    ] {
        let mut child = NewEntity::new(EntityId(handle.into()), name, "the fixture roster");
        child.parent = Some(EntityId(parent.into()));
        writes
            .add_entity(child)
            .await
            .expect("the child is written")
            .written()
            .unwrap_or_else(|| panic!("{handle} collides with something on this board"));
    }
    writes
        .archive_entity(&EntityId("topic:tarps".into()), "a mistaken write", None)
        .await
        .expect("archive_entity ok");
    let survivor = EntityId("topic:the-five-words".into());
    writes
        .merge(
            &EntityId("topic:all-rules".into()),
            &survivor,
            Some("filed twice"),
            Date::constant(2026, 3, 6),
            &survivor,
            None,
        )
        .await
        .expect("the merge is written");
    let production = jojobot_mcp::memory::view_run::handle(
        board.reads(),
        board.stack.harness.sessions.clone(),
        board.stack.search.clone(),
    );
    let reference = jojobot_query_api::QueryHandle::from(Arc::new(ThroughTheCountedQuestion(
        production.clone(),
    ))
        as Arc<dyn jojobot_query_api::Answerer>);
    // The reference counts something of each kind the page shows, so an equal
    // page is not two pages with nothing counted on them.
    let standing: Vec<EntityId> = production
        .entity_index(&jojobot_domain::actor::Actor::Operator)
        .await
        .expect("the index is read")
        .into_iter()
        .filter(|entity| entity.browsable())
        .map(|entity| entity.id)
        .collect();
    let counts = reference
        .counted(&jojobot_domain::actor::Actor::Operator, &standing)
        .await
        .expect("the reference counts are read");
    assert!(
        counts.values().any(|counts| counts.written.is_some()),
        "{counts:?}"
    );
    assert!(
        counts
            .values()
            .any(|counts| counts.children.as_ref().is_some_and(|c| c.archived > 0)),
        "{counts:?}"
    );
    for uri in ["/", "/?sort=written"] {
        let phases = Arc::new(std::sync::Mutex::new(Vec::new()));
        let noted = QueryHandle::from(Arc::new(TimedQueries {
            inner: production.clone(),
            phases: phases.clone(),
        }) as Arc<dyn Answerer>);
        assert_eq!(
            page_through(&board, noted, uri).await,
            page_through(&board, reference.clone(), uri).await,
            "{uri}"
        );
        // Both reads give one page, so the bytes cannot say which one it used. A
        // counted question reads the document of every thing it answers.
        let reads: Vec<&str> = phases
            .lock()
            .unwrap()
            .iter()
            .map(|(read, _)| *read)
            .collect();
        let asked = |wanted: &str| reads.iter().filter(|read| **read == wanted).count();
        assert_eq!(asked("counted"), 1, "{uri}: {reads:?}");
        assert_eq!(asked("counted_question"), 0, "{uri}: {reads:?}");
    }
}
