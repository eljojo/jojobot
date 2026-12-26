use crate::support;
use crate::support::ui_board::*;
use jiff::civil::Date;
use jojobot_domain::memory::{EntityId, NewEntity, Provenance};
use jojobot_domain::testing::*;
use std::net::SocketAddr;

// --- a view's page runs the view -------------------------------------------

/// The seeded roster, plus the views this build supplies, over a store that
/// resolves them.
///
/// **The suite's ordinary board's store is told nothing the build supplies**, so
/// no shipped view exists on any page it serves and a view page cannot be
/// exercised at all. This store is told the build's provisions, and its claims
/// State serves them, as the binary's does.
///
/// Two loops sit under a root, one long past due and one not due for
/// centuries. **The dates are far from any day this runs on**, because the
/// page reads the server's clock and a case whose verdict moved with the
/// calendar would be a case nobody can trust.
pub(crate) async fn memory_with_views() -> LogBoard {
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;

    for (handle, name) in [
        ("rhythm:descale", "Descale the machine"),
        ("rhythm:worming", "Worm the dog"),
        // Alphabetically ahead of "descale", and overdue less long than it —
        // the disagreement between handle order and staleness order is what
        // makes an ordering case mean something. See
        // `a_view_that_asks_for_what_is_overdue_renders_oldest_first`.
        ("rhythm:abseiling", "Check the abseiling gear"),
    ] {
        let mut new = NewEntity::new(EntityId(handle.into()), name, "the fixture roster");
        new.parent = Some(EntityId("person:alpha".into()));
        memory
            .add_entity(new)
            .await
            .expect("the loop is written")
            .written()
            .expect("nothing on this board collides with it");
    }
    // The loop that has gone quiet, one that has not, and one that went
    // quiet more recently than the first — three points, so an ordering case
    // can tell "sorted" from "sorted by something else".
    for (handle, counts_from) in [
        ("rhythm:descale", "2020-01-06"),
        ("rhythm:worming", "2400-01-06"),
        ("rhythm:abseiling", "2024-01-06"),
    ] {
        memory
            .capture(set_on(
                build_new_fact(
                    EntityId(handle.into()),
                    "the loop was set up",
                    Date::constant(2026, 3, 5),
                )
                .with_fields(
                    [
                        ("cadence_days".to_string(), "7".to_string()),
                        ("advances_from".to_string(), "due_date".to_string()),
                        ("counts_from".to_string(), counts_from.to_string()),
                    ]
                    .into_iter()
                    .collect(),
                ),
            ))
            .await
            .expect("the schedule is written");
    }

    // The operator's own, beside the two the build ships: one that narrows the
    // same kind to what is late, and one nobody has finished writing.
    put_entity(
        memory,
        EntityId("view:my-week".into()),
        "My Week",
        "the operator",
    )
    .await;
    set_fields(
        memory,
        "view:my-week",
        "what has gone quiet",
        &[("selects", "rhythm"), ("asks", "overdue")],
    )
    .await;
    // A question whose selection finds a loop that is not due, so its answer is
    // empty and the page has something to say about why.
    put_entity(
        memory,
        EntityId("view:nothing-owed".into()),
        "Nothing Owed",
        "the operator",
    )
    .await;
    set_fields(
        memory,
        "view:nothing-owed",
        "the loops counted from a far day",
        &[
            ("selects", "rhythm"),
            ("asks", "overdue"),
            ("where", "counts_from = 2400-01-06"),
        ],
    )
    .await;
    put_entity(
        memory,
        EntityId("view:matches-nothing".into()),
        "The Empty Shelf",
        "the operator",
    )
    .await;
    set_fields(
        memory,
        "view:matches-nothing",
        "which pets are here",
        &[("selects", "pet")],
    )
    .await;
    put_entity(
        memory,
        EntityId("view:names-no-kind".into()),
        "The Sandwich Board",
        "the operator",
    )
    .await;
    set_fields(
        memory,
        "view:names-no-kind",
        "which sandwiches are here",
        &[("selects", "sandwich")],
    )
    .await;
    put_entity(
        memory,
        EntityId("view:my-people".into()),
        "My People",
        "the operator",
    )
    .await;

    // **A view that narrows by a key filter, not only by `selects`.** The
    // three loops above share a kind and a cadence but differ in
    // `counts_from`, so a filter on that key keeps exactly one.
    put_entity(
        memory,
        EntityId("view:the-old-loop".into()),
        "The Old Loop",
        "the operator",
    )
    .await;
    set_fields(
        memory,
        "view:the-old-loop",
        "which loop is the old one",
        &[("selects", "rhythm")],
    )
    .await;
    set_fields(
        memory,
        "view:the-old-loop",
        "filters to counts_from 2020-01-06",
        &[("key", "counts_from"), ("value", "2020-01-06")],
    )
    .await;
    // **A view that narrows by an expression and orders by a key**, which is
    // what the same page has to run beside a filter record. `counts_from` is a
    // date the rhythm kind declares, so the comparison is licensed; the order
    // runs against handle order, so a page that ignored it would list the other
    // loop first.
    put_entity(
        memory,
        EntityId("view:latest-first".into()),
        "Latest First",
        "the operator",
    )
    .await;
    set_fields(
        memory,
        "view:latest-first",
        "the loops counted from after 2021, latest first",
        &[
            ("selects", "rhythm"),
            ("where", "counts_from > 2021-01-01"),
            ("order", "counts_from descending"),
        ],
    )
    .await;

    // **Work in three conditions, for the ready view**: one that can start, one
    // that is finished, and one that waits on work that is not. The fourth is
    // what the third waits on, and it can start too.
    for (handle, name, fields) in [
        ("work:delta", "Wash the car", vec![("status", "next")]),
        ("work:epsilon", "File the taxes", vec![("status", "done")]),
        ("work:phi", "Buy the paint", vec![("status", "next")]),
        (
            "work:gamma",
            "Paint the fence",
            vec![("status", "next"), ("depends_on", "work:phi")],
        ),
    ] {
        put_entity(memory, EntityId(handle.into()), name, "the fixture roster").await;
        memory
            .capture(set_on(
                build_new_fact(
                    EntityId(handle.into()),
                    "where the work stands",
                    Date::constant(2026, 3, 5),
                )
                .with_fields(
                    fields
                        .into_iter()
                        .map(|(key, value)| (key.to_string(), value.to_string()))
                        .collect(),
                ),
            ))
            .await
            .expect("the work's state is written");
    }
    // **Two colleagues, one reporting to the other**, for the directory view.
    for (handle, name) in [("bot:lisa", "Lisa"), ("bot:marge", "Marge")] {
        put_entity(memory, EntityId(handle.into()), name, "the fixture roster").await;
    }
    set_fields(
        memory,
        "bot:marge",
        "who marge reports to",
        &[("reports_to", "bot:lisa")],
    )
    .await;

    board
}

/// **Write one entity to a store and insist it was written**, not blocked: nothing
/// on these boards collides with a fixture name.
pub(crate) async fn put_entity(
    memory: &jojobot_domain::log::claims::Writes,
    id: EntityId,
    name: &str,
    source: &str,
) {
    memory
        .add_entity(NewEntity::new(id.clone(), name, source))
        .await
        .unwrap_or_else(|error| panic!("{id:?} is written: {error:?}"))
        .written()
        .unwrap_or_else(|| panic!("nothing on this board collides with {id:?}"));
}

/// **Set keys on a thing through one claim**, written on the suite's fixed day as a
/// setting, so the keys reach the thing and not only the claim.
pub(crate) async fn set_fields(
    memory: &jojobot_domain::log::claims::Writes,
    handle: &str,
    content: &str,
    keys: &[(&str, &str)],
) {
    memory
        .capture(set_on(
            build_new_fact(EntityId(handle.into()), content, Date::constant(2026, 3, 5))
                .with_fields(
                    keys.iter()
                        .map(|(key, value)| (key.to_string(), value.to_string()))
                        .collect(),
                ),
        ))
        .await
        .unwrap_or_else(|error| panic!("{content:?} on {handle} is written: {error:?}"));
}

/// **The whole body the served `recall` answers with** for these arguments.
pub(crate) async fn recall_body(
    addr: SocketAddr,
    arguments: serde_json::Value,
) -> serde_json::Value {
    let http = reqwest::Client::new();
    let url = format!("http://{addr}/mcp");
    let (session, _) = support::open_with(&http, &url, "2025-06-18").await;
    let mut asking = http
        .post(&url)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": "recall", "arguments": arguments },
            })
            .to_string(),
        );
    if let Some(session) = session {
        asking = asking.header("mcp-session-id", session);
    }
    let answered = asking.send().await.unwrap().text().await.unwrap();
    support::tool_body(&support::event_stream_result(&answered))
}

// --- a bot's place in the org chart ----------------------------------------

/// The board with the reporting lines the org cases read, all built here: a line
/// three deep (upsilon reports to psi, which reports to rho), a line beside it
/// (nelson reports to smithers), and a bot nobody reports to or through (moe).
pub(crate) async fn memory_with_a_reporting_line() -> LogBoard {
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    for (handle, name, boss) in [
        ("bot:rho", "The chief", None),
        ("bot:psi", "The deputy", Some("bot:rho")),
        ("bot:upsilon", "The intern", Some("bot:psi")),
        ("bot:smithers", "The aide", None),
        ("bot:nelson", "The messenger", Some("bot:smithers")),
        ("bot:moe", "The loner", None),
    ] {
        memory
            .add_entity(NewEntity::new(
                EntityId(handle.into()),
                name,
                "the fixture roster",
            ))
            .await
            .expect("the bot is written")
            .written()
            .unwrap_or_else(|| panic!("{handle} collides with something on this board"));
        if let Some(boss) = boss {
            memory
                .capture(set_on(
                    build_new_fact(
                        EntityId(handle.into()),
                        "who this bot reports to",
                        Date::constant(2026, 3, 5),
                    )
                    .with_fields(
                        [("reports_to".to_string(), boss.to_string())]
                            .into_iter()
                            .collect(),
                    ),
                ))
                .await
                .expect("the reporting line is written");
        }
    }
    board
}

// --- built-in kinds look like what they are ---------------------------------

/// A project whose work stands in every status word, a word its own list adds
/// and a word nobody listed.
pub(crate) async fn memory_with_a_board() -> LogBoard {
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    put_entity(
        memory,
        EntityId("project:atlas".into()),
        "Atlas",
        "the fixture roster",
    )
    .await;
    memory
        .capture(set_on(
            build_new_fact(
                EntityId("project:atlas".into()),
                "the columns this project lists",
                Date::constant(2026, 3, 5),
            )
            .with_fields(
                [(
                    "columns".to_string(),
                    "someday, next, now, waiting, done, considering, review".to_string(),
                )]
                .into_iter()
                .collect(),
            ),
        ))
        .await
        .expect("the columns are written");
    // The piece of work moving to "now" was "next" before: two writes of one key.
    let mut states = vec![("work:omicron", vec![("status", "next")])];
    for (handle, name, fields) in [
        ("work:sigma", "Draft the plans", vec![("status", "someday")]),
        (
            "work:tau",
            "Order glazing",
            vec![("status", "next"), ("depends_on", "work:omicron")],
        ),
        (
            "work:omicron",
            "Raise the frame",
            vec![("status", "now"), ("owner", "bot:marge")],
        ),
        (
            "work:theta",
            "Await the permit",
            vec![("status", "waiting")],
        ),
        ("work:iota", "Pour footings", vec![("status", "done")]),
        (
            "work:kappa",
            "Compare builders",
            vec![("status", "considering")],
        ),
        (
            "work:frame-the-wall",
            "Park the crane",
            vec![("status", "parked")],
        ),
    ] {
        let mut new = NewEntity::new(EntityId(handle.into()), name, "the fixture roster");
        new.parent = Some(EntityId("project:atlas".into()));
        memory
            .add_entity(new)
            .await
            .expect("the work is written")
            .written()
            .unwrap_or_else(|| panic!("{handle} collides with something on this board"));
        states.push((handle, fields));
    }
    // **The state is written after every piece of work exists**, because a handle
    // in a value must name something, and a write that is blocked is not an error.
    for (handle, fields) in states {
        memory
            .capture(set_on(
                build_new_fact(
                    EntityId(handle.into()),
                    "where the work stands",
                    Date::constant(2026, 3, 5),
                )
                .with_fields(
                    fields
                        .into_iter()
                        .map(|(key, value)| (key.to_string(), value.to_string()))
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

/// Two loops under a person: one that fell due three days before today and one
/// that falls due long after.
pub(crate) async fn memory_with_two_loops() -> (LogBoard, Date, Date) {
    // **A day the case states, not the machine's**: the page reads today off the
    // server's clock, which the case sets to this day, so "3 days overdue" is
    // three days from a fixed day and not from whichever day the suite runs.
    let today = Date::constant(2026, 4, 20);
    let days = |n: i32| {
        today
            .checked_add(jiff::Span::new().days(n))
            .expect("a day near today")
    };
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    for (handle, name, counts_from) in [
        ("rhythm:polish", "Polish the silver", days(-10)),
        ("rhythm:swim", "Swim a length", days(3650)),
    ] {
        let mut new = NewEntity::new(EntityId(handle.into()), name, "the fixture roster");
        new.parent = Some(EntityId("person:alpha".into()));
        memory
            .add_entity(new)
            .await
            .expect("the loop is written")
            .written()
            .unwrap_or_else(|| panic!("{handle} collides with something on this board"));
        memory
            .capture(set_on(
                build_new_fact(
                    EntityId(handle.into()),
                    "the loop was set up",
                    Date::constant(2026, 3, 5),
                )
                .with_fields(
                    [
                        ("name".to_string(), name.to_string()),
                        ("last_check_in".to_string(), days(-20).to_string()),
                        ("cadence_days".to_string(), "7".to_string()),
                        ("advances_from".to_string(), "due_date".to_string()),
                        ("counts_from".to_string(), counts_from.to_string()),
                    ]
                    .into_iter()
                    .collect(),
                ),
            ))
            .await
            .expect("the schedule is written")
            .written()
            .unwrap_or_else(|| panic!("the schedule of {handle} was refused"));
    }
    (board, days(-3), today)
}

/// The kitchen thread: two standing decisions, one decision replaced and
/// archived, and three findings on the thread itself, which is what a thread
/// holds.
pub(crate) async fn memory_with_a_kitchen_thread() -> LogBoard {
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    let day = Date::constant(2026, 3, 5);
    put_entity(
        memory,
        EntityId("thread:simpson-kitchen".into()),
        "The kitchen renovation",
        "the fixture roster",
    )
    .await;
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
        (
            "decision:paint-cream",
            "Walls in cream",
            "The walls are cream",
        ),
    ] {
        let mut new = NewEntity::new(EntityId(handle.into()), name, "the fixture roster");
        new.parent = Some(EntityId("thread:simpson-kitchen".into()));
        memory
            .add_entity(new)
            .await
            .expect("the decision is written")
            .written()
            .unwrap_or_else(|| panic!("{handle} collides with something on this board"));
        memory
            .capture(build_new_fact(EntityId(handle.into()), said, day))
            .await
            .expect("the decision is said");
    }
    memory
        .archive_entity(
            &EntityId("decision:paint-cream".into()),
            "replaced by a later choice",
            None,
        )
        .await
        .expect("archive_entity ok");
    for finding in 1..=3 {
        memory
            .capture(build_new_fact(
                EntityId("thread:simpson-kitchen".into()),
                format!("finding {finding}: a contractor quoted a different price"),
                day,
            ))
            .await
            .expect("the finding is written");
    }
    board
}

/// **Two claims set `price` on a thing, and the older is then rewritten in
/// place.** Alpha (testimony) sets 5, beta (inference) sets 7, then alpha is
/// rewritten to 6. Returns the board and the two addresses. The rewrite is in place,
/// so alpha keeps its old moment of first entry, which is the state a page that
/// picks the newest-entered record gets wrong.
pub(crate) async fn price_written_twice_then_the_older_rewritten(
    handle: &str,
    kind: &str,
) -> (
    LogBoard,
    jojobot_domain::memory::FactAddress,
    jojobot_domain::memory::FactAddress,
) {
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    let id = EntityId(handle.into());
    memory
        .add_entity(NewEntity::new(id.clone(), kind, "the fixture roster"))
        .await
        .expect("the thing is written");
    let mut both = Vec::new();
    for (value, provenance, said, day) in [
        ("5", Provenance::Testimony, "the price is five", 10),
        ("7", Provenance::Inference, "the price looks like seven", 11),
    ] {
        let mut claim = build_new_fact(id.clone(), said, Date::constant(2026, 3, day));
        claim.provenance = provenance;
        // Testimony is rewritten in place only by the session of its first write.
        claim.session = Some("alpha-run".to_string());
        claim.fields = [("price".to_string(), value.to_string())]
            .into_iter()
            .collect();
        claim.sets = ["price".to_string()].into_iter().collect();
        both.push(
            memory
                .capture(claim)
                .await
                .expect("the price is written")
                .written()
                .expect("nothing collides"),
        );
    }
    (board, both[0].address(), both[1].address())
}

/// Rewrite the claim at `address` so it sets `price` to `value`, in place.
pub(crate) async fn rewrite_price(
    memory: &jojobot_domain::log::claims::Writes,
    address: &jojobot_domain::memory::FactAddress,
    value: &str,
) {
    memory
        .update_fact(
            address,
            build_fact_patch()
                .with_fields(
                    [("price".to_string(), value.to_string())]
                        .into_iter()
                        .collect(),
                )
                .with_sets(["price".to_string()].into_iter().collect())
                .with_session(Some("alpha-run".to_string())),
            &EntityId("person:alpha".into()),
        )
        .await
        .expect("the claim is rewritten");
}
