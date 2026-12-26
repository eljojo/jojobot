use crate::html_assertions::{answer_rows, listed_handles};
use crate::support;
use crate::support::ui_board::*;
use crate::support::{browser, log_in, spawn_idp};
use crate::ui_views::{
    memory_with_a_board, memory_with_views, put_entity, recall_body, set_fields,
};
use jiff::civil::Date;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::memory::kinds::NotAKind;
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::testing::*;
use jojobot_query_api::{Question, ViewOutcome};
use jojobot_ui::pages::testing::answer_table;
use std::net::SocketAddr;
use tokio_util::sync::CancellationToken;

/// **[`signed_in`] over the board that holds the views this build supplies.**
async fn signed_in_over_views() -> (SocketAddr, CancellationToken, reqwest::Client, String) {
    signed_in_over_the_log(&memory_with_views().await).await
}

/// The refusal sentence alone — everything the page says about why the view
/// could not be run, and nothing else it happens to carry.
fn refusal_on(page: &str) -> &str {
    let why = page
        .split_once("This view cannot be run:")
        .expect("the page says the view cannot be run")
        .1
        .split_once("</p>")
        .expect("…and the sentence closes")
        .0;
    // **A sentence whose whole purpose is to be read is asserted on its
    // shape.** A wrapped literal whose continuation collapses serves a run of
    // spaces mid-sentence and passes every check that only asks whether the
    // words are there.
    assert!(
        !why.contains("  "),
        "the refusal reads as one line: {why:?}"
    );
    why
}

/// **A view's page runs the view.**
///
/// A view IS a node, so its page rendered what the node holds — the keys of its
/// own definition — and never the answer. A reader who went looking for a view
/// found a page that reads as empty.
///
/// **Both halves in one read**: the definition stays, because a reader has to
/// see what question they just asked, and the answer arrives beside it with
/// each result linking onward.
#[tokio::test]
async fn a_views_page_runs_the_view_and_shows_the_result() {
    let (addr, ct, client, cookie) = signed_in_over_views().await;

    let page = read_text(&client, addr, "/view:loops/", &cookie).await;

    let answer = page
        .split_once("id=\"answer\"")
        .expect("the page carries the view's answer")
        .1;
    let answer = answer.split_once("</table>").expect("…and it closes").0;
    assert!(
        answer.contains("rhythm:descale") && answer.contains("rhythm:worming"),
        "every loop the view selects is in the answer: {answer}"
    );
    assert!(
        answer.contains("href=\"/person:alpha/rhythm:descale/\""),
        "each result links onward to where it lives: {answer}"
    );
    // **The definition stays.** A page that swapped the keys for the answer
    // would leave a reader unable to see which question they asked.
    assert!(
        page.contains("id=\"fields\"") && page.contains("selects"),
        "the view's own definition is still on the page: {page}"
    );
    ct.cancel();
}

/// **A view's page runs the view's expression and its order.** The page reads
/// `where` and `order` where the verb reads them, so the loop counted from
/// before the cut is not on the page and the other two come latest first, against
/// the handle order they would otherwise take.
#[tokio::test]
async fn a_views_page_runs_the_views_expression_and_order() {
    let (addr, ct, client, cookie) = signed_in_over_views().await;

    let page = read_text(&client, addr, "/view:latest-first/", &cookie).await;

    let answer = page
        .split_once("id=\"answer\"")
        .unwrap_or_else(|| panic!("the page carries the view's answer: {page}"))
        .1;
    let answer = answer.split_once("</table>").expect("…and it closes").0;
    assert!(
        !answer.contains("rhythm:descale"),
        "the loop counted from before the cut is not on the page: {answer}"
    );
    let (worming, abseiling) = (
        answer.find("rhythm:worming"),
        answer.find("rhythm:abseiling"),
    );
    assert!(
        worming.is_some() && abseiling.is_some() && worming < abseiling,
        "both later loops are there, latest first: {answer}"
    );
    ct.cancel();
}

/// **A view's page shows the keys the view says it shows.** The directory view
/// shows each colleague's one-liner and who they report to; the page carries a
/// column for each and the value in the colleague's own row, not in another's.
#[tokio::test]
async fn the_colleagues_views_page_shows_who_each_bot_reports_to() {
    let (addr, ct, client, cookie) = signed_in_over_views().await;

    let page = read_text(&client, addr, "/view:colleagues/", &cookie).await;
    let rows = answer_rows(&page);
    let row_of = |handle: &str| {
        rows.iter()
            .find(|row| row.contains(&format!("{handle}/")))
            .unwrap_or_else(|| panic!("{handle} is a colleague: {rows:?}"))
    };
    assert!(
        rows[0].contains("reports_to"),
        "the header names the key: {rows:?}"
    );
    assert!(
        row_of("bot:marge").contains("bot:lisa"),
        "the row of the bot that reports to another says so: {rows:?}"
    );
    assert!(
        !row_of("bot:lisa").contains("bot:marge"),
        "…and the other row does not: {rows:?}"
    );
    ct.cancel();
}

/// **A view whose question legitimately matches nothing says so**, and says it
/// differently from a view that could not be run at all.
#[tokio::test]
async fn a_view_that_matches_nothing_says_so() {
    let (addr, ct, client, cookie) = signed_in_over_views().await;

    let page = read_text(&client, addr, "/view:matches-nothing/", &cookie).await;

    let said = page
        .split_once("This view matches nothing")
        .expect("a question with no answer says so")
        .1
        .split_once("</p>")
        .expect("…and the sentence closes")
        .0;
    assert!(!said.contains("  "), "…and it reads as one line: {said:?}");
    assert!(
        !page.contains("cannot be run"),
        "…and it is not reported as a view that could not be run: {page}"
    );
    ct.cancel();
}

/// **A view short of a key it needs says which key**, rather than rendering as
/// a view whose answer is empty.
///
/// The two are different states with different repairs: one is a question
/// nobody can ask, the other is a question with no answer today.
#[tokio::test]
async fn a_view_short_of_a_key_names_the_key_rather_than_reading_as_empty() {
    let (addr, ct, client, cookie) = signed_in_over_views().await;

    let page = read_text(&client, addr, "/view:my-people/", &cookie).await;

    let why = refusal_on(&page);
    assert!(
        why.contains("selects"),
        "the refusal names the key the view lacks: {why}"
    );
    assert!(
        !page.contains("matches nothing"),
        "…and it does not read as a question that simply found none: {page}"
    );
    ct.cancel();
}

/// **A view whose `selects` names no kind cannot be run either**, and the page
/// says what it holds rather than reporting an empty answer.
///
/// It is the same repair as a view short of the key — the value is on the view
/// — and a different sentence, because *there is no such key* and *that key
/// holds something that is no kind* send a reader to different places.
#[tokio::test]
async fn a_view_selecting_something_that_is_no_kind_says_what_it_holds() {
    let (addr, ct, client, cookie) = signed_in_over_views().await;

    let page = read_text(&client, addr, "/view:names-no-kind/", &cookie).await;

    // **Scoped to the sentence**, because the view's own definition is on the
    // page too: a substring over the whole page finds `sandwich` in the fields
    // table and calls it an explanation.
    let why = refusal_on(&page);
    assert!(
        why.contains("sandwich"),
        "the refusal names the value the view holds: {why}"
    );
    assert!(
        !page.contains("id=\"answer\""),
        "…and answers nothing: {page}"
    );
    ct.cancel();
}

/// **A view narrows by what it ASKS as well as by what it selects.**
///
/// `asks: overdue` is the one question a selection cannot express, and a page
/// that ran the selection alone would answer with more than the view asked
/// for. Asserted against the view one key away from it: the same kind, and a
/// different answer.
#[tokio::test]
async fn a_view_that_asks_for_what_is_overdue_leaves_out_what_is_not() {
    let (addr, ct, client, cookie) = signed_in_over_views().await;

    let page = read_text(&client, addr, "/view:my-week/", &cookie).await;
    let answer = page
        .split_once("id=\"answer\"")
        .expect("the page carries the view's answer")
        .1;
    let answer = answer.split_once("</table>").expect("…and it closes").0;

    assert!(
        answer.contains("rhythm:descale"),
        "the loop that has gone quiet is in the answer: {answer}"
    );
    assert!(
        !answer.contains("rhythm:worming"),
        "…and the loop that is not due is left out, which is what `asks` narrows: {answer}"
    );
    ct.cancel();
}

/// **The overdue view renders oldest due first, not in whatever order the
/// selection happened to find things.**
///
/// `rhythm:abseiling` sorts ahead of `rhythm:descale` alphabetically and is
/// overdue since 2024; `rhythm:descale` has been overdue since 2020. A view
/// that rendered in handle order — or in whatever order the store's own
/// selection returns — would put abseiling first. Ordered by staleness, the
/// more overdue one comes first. The disagreement between the two orderings
/// is what makes finding descale before abseiling mean the sort ran, rather
/// than passing on a page that was never reordered at all.
#[tokio::test]
async fn a_view_that_asks_for_what_is_overdue_renders_oldest_first() {
    let (addr, ct, client, cookie) = signed_in_over_views().await;

    let page = read_text(&client, addr, "/view:my-week/", &cookie).await;
    let answer = page
        .split_once("id=\"answer\"")
        .expect("the page carries the view's answer")
        .1;
    let answer = answer.split_once("</table>").expect("…and it closes").0;

    let descale_at = answer
        .find("rhythm:descale")
        .expect("the loop overdue since 2020 is in the answer");
    let abseiling_at = answer
        .find("rhythm:abseiling")
        .expect("the loop overdue since 2024 is in the answer");
    assert!(
        descale_at < abseiling_at,
        "the loop overdue longer must render first, even though its handle sorts after the \
         other's alphabetically: {answer}"
    );
    ct.cancel();
}

/// **The overdue page reads today in the instance's zone, the same fallback the
/// verbs use.** A browser states no timezone, so the page falls back to the
/// instance's, then UTC. Reading UTC always puts the page a day out of step
/// with every verb for the hours the instance's zone is on another day.
///
/// One of the two widest zones is on another day than UTC at any instant. A loop
/// that falls due on the later of the two days is owed in exactly the frame
/// standing on it; a loop that fell due on the earlier day is owed in both, so
/// the page is shown to answer at all. The instance's record holds the zone.
#[tokio::test]
async fn the_overdue_page_reads_today_in_the_instances_zone() {
    let utc = jojobot_domain::clock::Clock::default().today_in(&jiff::tz::TimeZone::UTC);
    let (zone, there) = ["Etc/GMT+12", "Pacific/Kiritimati"]
        .into_iter()
        .map(|zone| {
            let tz = jiff::tz::TimeZone::get(zone).expect("a zone");
            (zone, jojobot_domain::clock::Clock::default().today_in(&tz))
        })
        .find(|(_, there)| *there != utc)
        .expect("one of the widest zones is on another day than UTC");
    let (earlier, later) = (utc.min(there), utc.max(there));
    let a_week_before = |day: Date| {
        day.checked_sub(jiff::Span::new().days(7))
            .expect("a week before a day is a day")
    };

    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    for (handle, due) in [("rhythm:polish", later), ("rhythm:swim", earlier)] {
        let mut new = NewEntity::new(EntityId(handle.into()), handle, "the fixture roster");
        new.parent = Some(EntityId("person:alpha".into()));
        memory
            .add_entity(new)
            .await
            .expect("the loop is written")
            .written()
            .expect("nothing on this board collides with it");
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
                        ("counts_from".to_string(), a_week_before(due).to_string()),
                    ]
                    .into_iter()
                    .collect(),
                ),
            ))
            .await
            .expect("the schedule is written");
    }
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

    let page = read_text(&client, addr, "/view:my-week/", &cookie).await;
    let answer = page
        .split_once("id=\"answer\"")
        .expect("the page carries the view's answer")
        .1;
    let answer = answer.split_once("</table>").expect("…and it closes").0;

    assert!(
        answer.contains("rhythm:swim"),
        "a loop due on the earlier day is owed in either frame: {answer}"
    );
    assert_eq!(
        answer.contains("rhythm:polish"),
        there > utc,
        "a loop due on the later day is owed exactly when the instance's day is the later \
         one: the zone is on {there}, UTC on {utc}: {answer}"
    );
    ct.cancel();
}

/// **The overdue page leaves out a project whose status word the instance maps
/// to `done`, and keeps one whose word nobody mapped.** Two projects hold the
/// same past decide-by day. The instance's record maps `wrapped` to `done`, and
/// says nothing about `adrift`, so the first is finished and the second is not.
/// The page reads the instance's record the way the verbs do.
#[tokio::test]
async fn the_overdue_page_reads_the_words_the_instance_maps() {
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    for (handle, status) in [("project:atlas", "wrapped"), ("project:visa", "adrift")] {
        put_entity(
            memory,
            EntityId(handle.into()),
            handle,
            "the fixture roster",
        )
        .await;
        memory
            .capture(jojobot_domain::memory::testing::contract::state(
                build_new_fact(
                    EntityId(handle.into()),
                    "where it stands",
                    Date::constant(2026, 3, 5),
                )
                .with_fields(
                    [
                        ("decide_by".to_string(), "2020-01-01".to_string()),
                        ("status".to_string(), status.to_string()),
                    ]
                    .into_iter()
                    .collect(),
                ),
            ))
            .await
            .expect("the status is written");
    }
    memory
        .capture(jojobot_domain::memory::testing::contract::state(
            build_new_fact(
                EntityId("topic:instance".into()),
                "what the operator's words mean",
                Date::constant(2026, 3, 5),
            )
            .with_fields(
                [("status_word/wrapped".to_string(), "done".to_string())]
                    .into_iter()
                    .collect(),
            ),
        ))
        .await
        .expect("the mapping is written");
    put_entity(
        memory,
        EntityId("view:my-projects".into()),
        "My Projects",
        "the operator",
    )
    .await;
    memory
        .capture(jojobot_domain::memory::testing::contract::state(
            build_new_fact(
                EntityId("view:my-projects".into()),
                "which projects are late",
                Date::constant(2026, 3, 5),
            )
            .with_fields(
                [
                    ("selects".to_string(), "project".to_string()),
                    ("asks".to_string(), "overdue".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
        ))
        .await
        .expect("the question is written");

    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;

    let page = read_text(&client, addr, "/view:my-projects/", &cookie).await;
    let answer = page
        .split_once("id=\"answer\"")
        .expect("the page carries the view's answer")
        .1;
    let answer = answer.split_once("</table>").expect("…and it closes").0;

    assert!(
        answer.contains("project:visa"),
        "a word nobody mapped is not finished, so the project is late: {answer}"
    );
    assert!(
        !answer.contains("project:atlas"),
        "a word mapped to done finishes the project: {answer}"
    );
    ct.cancel();
}

/// **A handle that is no view is unaffected.**
#[tokio::test]
async fn a_page_that_is_no_view_carries_no_answer() {
    let (addr, ct, client, cookie) = signed_in_over_views().await;

    let page = read_text(&client, addr, "/person:alpha/", &cookie).await;

    assert!(
        page.contains("<h1>Index of /person:alpha/</h1>"),
        "the page renders as it does today: {page}"
    );
    assert!(
        !page.contains("id=\"answer\"") && !page.contains("cannot be run"),
        "…and carries nothing a view page carries: {page}"
    );
    ct.cancel();
}

/// **The whole body the served `recall` of a view answers with**, a refusal
/// included.
async fn recall_body_of_view(addr: SocketAddr, view: &str) -> serde_json::Value {
    recall_body(addr, serde_json::json!({ "view": view })).await
}

/// **A view that takes inputs renders them as a typed form on its page, prefilled
/// from the URL, and answers with what the form holds** as the served `recall`
/// does: the page and the verb fill a view through one function. **Paired**: the
/// same page with nothing asked lists every piece of ready work, an input of the
/// wrong kind or one nobody declared is refused on the page with the same words,
/// and a left-out optional input is the same as none.
#[tokio::test]
async fn a_views_page_renders_its_inputs_as_a_form_and_answers_with_them() {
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

    // ── the ready view: a form with its one input, and the whole answer ─────
    let everything = page("/view:ready/".into()).await;
    assert!(
        everything.contains("<form id=\"inputs\"")
            && everything.contains("name=\"project\" list=\"inputs-project\" value=\"\"")
            && everything.contains("<option value=\"project:atlas\">"),
        "the page offers the ready view's input as a form: {everything}"
    );
    let all_ready = listed_handles(&everything);
    assert_eq!(
        all_ready,
        [
            "work:delta",
            "work:kappa",
            "work:lambda",
            "work:omega",
            "work:phi"
        ],
        "{everything}"
    );

    // ── filled from the URL, it answers what the verb answers ───────────────
    let narrowed = page("/view:ready/?project=project:atlas".into()).await;
    let from_the_page = listed_handles(&narrowed);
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
    assert_eq!(from_the_page, ["work:kappa", "work:omega"], "{narrowed}");
    assert_eq!(from_the_page, from_recall, "the page and the verb agree");
    assert!(
        narrowed.contains("name=\"project\" list=\"inputs-project\" value=\"project:atlas\""),
        "the form comes back prefilled from the URL: {narrowed}"
    );

    // …and a left-out optional input is the same as none.
    let blank = page("/view:ready/?project=".into()).await;
    assert_eq!(listed_handles(&blank), all_ready, "{blank}");

    // ── refused on the page in the verb's words, with the form still there ──
    for (path, named) in [("/view:ready/?project=person:alpha", "person:alpha")] {
        let refused = page(path.into()).await;
        assert!(
            refused.contains("This view cannot be run")
                && refused.contains(named)
                && refused.contains("project: kind project?")
                && refused.contains("<form id=\"inputs\""),
            "{path} is refused on the page naming what the view takes: {refused}"
        );
        assert!(
            !refused.contains("<table id=\"answer\""),
            "a refused page lists nothing: {refused}"
        );
    }

    // ── a key the view does not declare is not the view's: it is ignored ─────
    // (a tracking parameter on a link must not turn a page into a refusal)
    for path in [
        "/view:ready/?utm_source=newsletter",
        "/view:ready/?projekt=project:atlas",
    ] {
        let ignored = page(path.into()).await;
        assert_eq!(
            listed_handles(&ignored),
            all_ready,
            "{path} answers as the page does with nothing asked: {ignored}"
        );
        assert!(
            !ignored.contains("This view cannot be run"),
            "{path} is not a refusal: {ignored}"
        );
    }
    ct.cancel();
}

/// **A view whose `answers_type` is an input asks for the type the URL names**, and
/// answers what the verb answers for the same type. **Paired**: the loop that does
/// not carry the type's key is left out, a name no type answers to is refused with
/// the form still on the page, and the page asks for the type before it answers.
#[tokio::test]
async fn a_views_page_asks_for_the_type_its_input_names() {
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    memory
        .declare_type(
            DeclaredType::new("marked", vec![Field::new("flagged", ValueType::Text)]),
            None,
        )
        .await
        .expect("the type is declared");
    for handle in ["rhythm:worming", "rhythm:abseiling"] {
        memory
            .capture(set_on(
                build_new_fact(
                    EntityId(handle.into()),
                    "set aside",
                    Date::constant(2026, 3, 5),
                )
                .with_fields(
                    [("flagged".to_string(), "yes".to_string())]
                        .into_iter()
                        .collect(),
                ),
            ))
            .await
            .expect("the key is written");
    }
    put_entity(
        memory,
        EntityId("view:my-things-of".into()),
        "My things of a type",
        "the operator",
    )
    .await;
    set_fields(
        memory,
        "view:my-things-of",
        "the loops that answer a type",
        &[
            ("selects", "rhythm"),
            ("inputs", "type: text"),
            ("answers_type", "$type"),
        ],
    )
    .await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let page = |path: String| {
        let client = client.clone();
        let cookie = cookie.clone();
        async move { read_text(&client, addr, &path, &cookie).await }
    };

    let asked = page("/view:my-things-of/".into()).await;
    assert!(
        asked.contains("Fill in the inputs") && !asked.contains("<table id=\"answer\""),
        "the page asks for the type before it answers: {asked}"
    );

    let marked = page("/view:my-things-of/?type=marked".into()).await;
    let mut from_the_page = listed_handles(&marked);
    from_the_page.sort();
    let mut from_recall = recall_body(
        addr,
        serde_json::json!({"view": "my-things-of", "inputs": {"type": "marked"}}),
    )
    .await["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .map(|o| o["id"].as_str().expect("an id").to_string())
        .collect::<Vec<_>>();
    from_recall.sort();
    assert_eq!(
        from_the_page,
        ["rhythm:abseiling", "rhythm:worming"],
        "{marked}"
    );
    assert_eq!(from_the_page, from_recall, "the page and the verb agree");

    let unknown = page("/view:my-things-of/?type=no-such-type".into()).await;
    let why = refusal_on(&unknown);
    assert!(why.contains("no-such-type"), "{why}");
    assert!(
        unknown.contains("<form id=\"inputs\"") && !unknown.contains("<table id=\"answer\""),
        "a refused page keeps the form and lists nothing: {unknown}"
    );
    ct.cancel();
}

/// **A ready view over something that is not work cannot be run on the page**,
/// and the page says why: readiness is a question about work.
#[tokio::test]
async fn a_ready_view_over_something_that_is_not_work_cannot_be_run() {
    // The half-written view the board already holds, given a question.
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    set_fields(
        memory,
        "view:my-people",
        "who is ready",
        &[("selects", "person"), ("asks", "ready")],
    )
    .await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;

    let page = read_text(&client, addr, "/view:my-people/", &cookie).await;

    let why = refusal_on(&page);
    assert!(
        why.contains("ready") && why.contains("work"),
        "the refusal names the ask and the kind that answers it: {why}"
    );
    assert!(
        !page.contains("id=\"answer\""),
        "…and answers nothing: {page}"
    );
    ct.cancel();
}

/// **A view that holds an EMPTY `answers_type` cannot be run, by the page or by
/// the verb.** An empty value is a stored value and not a removed key: recall
/// resolves it as a type name, finds none and refuses, so the page says the
/// same and lists nothing, where it once listed the whole kind.
#[tokio::test]
async fn a_view_holding_an_empty_type_cannot_be_run_by_the_page_or_the_verb() {
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    put_entity(
        memory,
        EntityId("view:unscoped".into()),
        "Unscoped",
        "the operator",
    )
    .await;
    memory
        .capture(set_on(
            build_new_fact(
                EntityId("view:unscoped".into()),
                "all work, with a type that was left empty",
                Date::constant(2026, 3, 5),
            )
            .with_fields(
                [
                    ("selects".to_string(), "work".to_string()),
                    ("answers_type".to_string(), String::new()),
                ]
                .into_iter()
                .collect(),
            ),
        ))
        .await
        .expect("the question is written");
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;

    let refused = recall_body_of_view(addr, "unscoped").await;
    assert_eq!(
        refused["status"], "blocked",
        "the verb refuses a view whose type is empty: {refused}"
    );

    let page = read_text(&client, addr, "/view:unscoped/", &cookie).await;
    refusal_on(&page);
    assert!(
        !page.contains("id=\"answer\""),
        "…and the page lists nothing, as the verb does: {page}"
    );
    ct.cancel();
}

/// **The count a page line carries**, taken from its attribute: the structure a
/// reader of the markup and a test both take the number from.
fn left_out_on(page: &str, id: &str) -> Option<u64> {
    let tag = page
        .split_once(&format!("<p id=\"{id}\" data-left-out=\""))?
        .1;
    tag.split_once('"')?.0.parse().ok()
}

/// **A view's page says what it left out, as the served `recall` of the view
/// says it.** The overdue view and the ready view each leave things out. The
/// page carries each count and the call that lists them, taken from the notes
/// `recall` serves, and the two agree: the same count, the same reasons and the
/// same reading instruction.
#[tokio::test]
async fn a_views_page_says_what_it_left_out_as_recall_does() {
    let (addr, ct, client, cookie) = signed_in_over_views().await;

    let week = read_text(&client, addr, "/view:my-week/", &cookie).await;
    let served = recall_body_of_view(addr, "my-week").await;
    let because = &served["overdue_excluded_because"];
    assert!(
        because["reasons"].is_object(),
        "the fixture leaves things out: {served}"
    );
    assert_eq!(
        left_out_on(&week, "left-out-owed"),
        served["overdue_excluded"].as_u64(),
        "the page carries the count recall serves: {week}"
    );
    let how_to_read = because["how_to_read"].as_str().expect("the call to read");
    assert!(
        week.contains(how_to_read),
        "the page serves recall's reading instruction: {week}"
    );
    for reason in because["reasons"].as_object().expect("reasons").keys() {
        assert!(
            week.contains(reason),
            "{reason} is named on the page: {week}"
        );
    }

    let ready = read_text(&client, addr, "/view:ready/", &cookie).await;
    let served = recall_body_of_view(addr, "ready").await;
    assert!(
        served["ready_left_out"]["count"].as_u64() > Some(0),
        "the fixture leaves work out: {served}"
    );
    assert_eq!(
        left_out_on(&ready, "left-out-ready"),
        served["ready_left_out"]["count"].as_u64(),
        "the page carries the count recall serves: {ready}"
    );
    let how_to_read = served["ready_left_out"]["how_to_read"]
        .as_str()
        .expect("the call to read");
    assert!(
        ready.contains(how_to_read),
        "the page serves recall's reading instruction: {ready}"
    );

    // An answer with nothing in it still says what the view left out.
    let empty = read_text(&client, addr, "/view:nothing-owed/", &cookie).await;
    assert!(
        empty.contains("This view matches nothing") && !empty.contains("cannot be run"),
        "the view answers empty: {empty}"
    );
    assert_eq!(left_out_on(&empty, "left-out-owed"), Some(1), "{empty}");

    // The positive beside the negative: a view that left nothing out says
    // nothing about it.
    let colleagues = read_text(&client, addr, "/view:colleagues/", &cookie).await;
    assert!(
        !colleagues.contains("data-left-out"),
        "a view that left nothing out has no such line: {colleagues}"
    );
    ct.cancel();
}

/// **The keys an answer table shows and the cells under them**, by the handle each
/// row stands for. Read off the header's key columns (after Name and Called) and
/// the cells of each row, so a page that drops a field leaves a cell empty here.
fn answer_cells(page: &str) -> (Vec<String>, Vec<(String, Vec<String>)>) {
    let answer = page
        .split_once("id=\"answer\"")
        .unwrap_or_else(|| panic!("the page carries the view's answer: {page}"))
        .1
        .split_once("</table>")
        .expect("…and it closes")
        .0;
    let cells = |row: &str, open: &str, close: &str| -> Vec<String> {
        row.split(open)
            .skip(1)
            .map(|cell| {
                cell.split_once(close)
                    .map_or(cell, |(text, _)| text)
                    .to_string()
            })
            .collect()
    };
    let mut rows = answer.split("<tr>").skip(1);
    let header = cells(rows.next().expect("a header row"), "<th>", "</th>");
    let keys = header[2..].to_vec();
    let body = rows
        .map(|row| {
            let cells = cells(row, "<td>", "</td>");
            let handle = cells[0]
                .split_once("\">")
                .and_then(|(_, rest)| rest.split_once("/</a>"))
                .unwrap_or_else(|| panic!("a row names its handle: {row}"))
                .0
                .to_string();
            (handle, cells[2..].to_vec())
        })
        .collect();
    (keys, body)
}

/// **A view's page shows the fields the view shows, and `recall` of the view
/// serves the same values.** The board view shows `status`, `depends_on` and
/// `owner`: each row of the page holds, under each of those, what the verb answers
/// for that thing, and an empty cell where it holds none. **Paired in one read**:
/// the page is not empty, a row with a value in every column is among them, and a
/// row with none is too.
#[tokio::test]
async fn a_views_page_shows_the_fields_the_view_shows_as_the_verb_serves_them() {
    let board = memory_with_a_board().await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let page = read_text(
        &client,
        addr,
        "/view:board/?project=project%3Aatlas",
        &cookie,
    )
    .await;
    let (keys, rows) = answer_cells(&page);
    assert_eq!(keys, ["status", "depends_on", "owner"], "{page}");
    assert!(
        rows.len() >= 3,
        "the board lists the project's work: {page}"
    );

    let served = recall_body(
        addr,
        serde_json::json!({"view": "board", "inputs": {"project": "project:atlas"}}),
    )
    .await;
    let objects = served["objects"].as_array().expect("objects");
    assert_eq!(rows.len(), objects.len(), "the same things: {page}");
    for (handle, cells) in &rows {
        let object = objects
            .iter()
            .find(|object| object["id"].as_str() == Some(handle))
            .unwrap_or_else(|| panic!("{handle} is in the verb's answer: {served}"));
        for (key, cell) in keys.iter().zip(cells) {
            let held = object["fields"][key].as_str().unwrap_or("");
            assert_eq!(
                cell, held,
                "{handle} under {key}: the page holds {cell:?} and the verb {held:?}"
            );
        }
    }
    let full = rows
        .iter()
        .filter(|(_, cells)| cells.iter().filter(|cell| !cell.is_empty()).count() >= 2)
        .count();
    let bare = rows
        .iter()
        .filter(|(_, cells)| cells.iter().skip(1).all(String::is_empty))
        .count();
    assert!(full >= 1 && bare >= 1, "rows of both shapes: {rows:?}");
    ct.cancel();
}

async fn recall_board(board: &LogBoard, offset: Option<usize>) -> serde_json::Value {
    let idp = support::TestIdp::new();
    let (_, endpoints) =
        support::spawn_idp(idp.token_for(support::ui_board::READER, support::ui_board::CLIENT_ID))
            .await;
    let (addr, cancel) = support::ui_board::spawn_log_jojobot_clocked(
        endpoints,
        &[support::ui_board::READER],
        &idp,
        board,
        "http",
        None,
        "",
        jojobot_domain::clock::Clock::Real,
    )
    .await;
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap();
    let url = format!("http://{addr}/mcp");
    let (session, _) = support::open_with(&http, &url, "2025-06-18").await;
    let mut args = serde_json::json!({"view":"board","inputs":{"project":"project:atlas"}});
    if let Some(offset) = offset {
        args["offset"] = offset.into();
        args["limit"] = 1.into();
        args["order"] = serde_json::json!({"key":"pitch"});
    }
    let mut request = http.post(url).header("content-type", "application/json").header("accept", "application/json, text/event-stream").json(&serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"recall","arguments":args}}));
    if let Some(session) = session {
        request = request.header("mcp-session-id", session);
    }
    let wire = request.send().await.unwrap().text().await.unwrap();
    let body = support::tool_body(&support::event_stream_result(&wire));
    cancel.cancel();
    body
}

#[tokio::test]
async fn view_read_path_windowed_board_keeps_the_full_count_and_status_words() {
    let (board, _) = fixture().await;
    let memory = &board.stack.harness.writes;
    // A numeric order lets the graph read only the requested window.
    put(memory, "work:sigma", &[("pitch", "1")]).await;
    put(memory, "work:tau", &[("pitch", "2")]).await;
    let mut seen = std::collections::BTreeSet::new();
    for offset in [1, 0] {
        let body = recall_board(&board, Some(offset)).await;
        let objects = body["objects"].as_array().unwrap();
        assert_eq!(objects.len(), 1, "offset {offset}: {body}");
        assert_eq!(body["board"]["done"], 1, "offset {offset}: {body}");
        assert!(
            body["board"]["status_words"]
                .as_array()
                .unwrap()
                .iter()
                .any(|word| word == "unlisted"),
            "offset {offset}: {body}"
        );
        let object = &objects[0];
        assert_eq!(object["finished"], object["id"] == "work:sigma", "{object}");
        seen.insert(object["id"].as_str().unwrap().to_string());
    }
    assert_eq!(seen, ["work:sigma".into(), "work:tau".into()].into());
}

#[tokio::test]
async fn view_read_path_invalid_default_substitution_is_refused_with_its_form() {
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    memory
        .add_entity(NewEntity::new(
            EntityId("view:gamma".into()),
            "The saved view",
            "the fixture roster",
        ))
        .await
        .unwrap();
    put(
        memory,
        "view:gamma",
        &[
            ("selects", "work"),
            ("inputs", "q: text? = a\"b"),
            ("where", "name = $q"),
        ],
    )
    .await;
    let queries = jojobot_mcp::memory::view_run::handle(
        board.reads(),
        board.stack.harness.sessions.clone(),
        board.stack.search.clone(),
    );
    let answer = queries
        .ask(
            &jojobot_domain::actor::Actor::Operator,
            named("view:gamma", &[]),
        )
        .await
        .unwrap_or_else(|why| {
            let (stage, error) = match why {
                jojobot_query_api::Failed::Preparation(stage, error) => (stage, error),
                jojobot_query_api::Failed::Selection(error) => ("selection", error),
                jojobot_query_api::Failed::Readiness(error) => ("readiness", error),
            };
            panic!("saved view refusal at {stage}: {error:?}")
        });
    let view = answer.view.unwrap();
    assert_eq!(view.inputs.len(), 1);
    assert!(matches!(view.outcome, ViewOutcome::Refused(_)));
}

async fn fixture() -> (LogBoard, jojobot_query_api::QueryHandle) {
    let board = seeded_log_board().await;
    let memory = &board.stack.harness.writes;
    for (handle, parent, fields) in [
        (
            "project:atlas",
            None,
            vec![(
                "columns",
                "someday, next, now, waiting, done, review, queued",
            )],
        ),
        (
            "work:sigma",
            Some("project:atlas"),
            vec![("status", "done")],
        ),
        (
            "work:tau",
            Some("project:atlas"),
            vec![("status", "unlisted"), ("depends_on", "work:sigma")],
        ),
        ("project:beta", None, vec![]),
        (
            "work:upsilon",
            Some("project:beta"),
            vec![("status", "next")],
        ),
    ] {
        let mut entity = NewEntity::new(EntityId(handle.into()), handle, "the fixture roster");
        entity.parent = parent.map(|p| EntityId(p.into()));
        memory.add_entity(entity).await.unwrap();
        put(memory, handle, &fields).await;
    }
    let queries = jojobot_mcp::memory::view_run::handle(
        board.reads(),
        board.stack.harness.sessions.clone(),
        board.stack.search.clone(),
    );
    (board, queries)
}

async fn put(memory: &Writes, handle: &str, fields: &[(&str, &str)]) {
    let mut fact = build_new_fact(
        EntityId(handle.into()),
        "the view's values",
        jiff::civil::Date::constant(2026, 3, 10),
    );
    fact.fields = fields
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    memory.capture(set_on(fact)).await.unwrap();
}

fn named(view: &str, inputs: &[(&str, &str)]) -> Question {
    Question::named_view(
        EntityId(view.into()),
        inputs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        jojobot_domain::clock::Clock::stating(jiff::civil::Date::constant(2026, 3, 10)),
    )
}

#[tokio::test]
async fn view_read_path_board_keeps_empty_and_unlisted_columns_and_counts_done() {
    let (log_board, queries) = fixture().await;
    let answer = queries
        .ask(
            &jojobot_domain::actor::Actor::Operator,
            named("view:board", &[("project", "project:atlas")]),
        )
        .await
        .unwrap_or_else(|_| panic!("board read"));
    let board = answer
        .view
        .expect("the view's answer")
        .board
        .expect("board annotations");
    assert_eq!(
        board.status_words,
        [
            "someday", "next", "now", "waiting", "done", "review", "queued", "unlisted"
        ]
    );
    assert_eq!(board.done, 1);
    assert_eq!(board.finished, [EntityId("work:sigma".into())].into());
    assert_eq!(answer.selected.objects.len(), 2);
    let body = recall_board(&log_board, None).await;
    assert_eq!(body["objects"].as_array().unwrap().len(), 2, "{body}");
    assert_eq!(body["board"]["done"], 1, "{body}");
    assert!(
        body["board"]["status_words"]
            .as_array()
            .unwrap()
            .iter()
            .any(|word| word == "unlisted")
    );
    for object in body["objects"].as_array().unwrap() {
        assert_eq!(object["finished"], object["id"] == "work:sigma", "{object}");
    }
}

#[tokio::test]
async fn view_read_path_inputs_defaults_overrides_days_and_readiness() {
    let (board, queries) = fixture().await;
    let memory = &board.stack.harness.writes;
    let mut rhythm = NewEntity::new(
        EntityId("rhythm:descale".into()),
        "Descale the machine",
        "the fixture roster",
    );
    rhythm.parent = Some(EntityId("person:alpha".into()));
    memory.add_entity(rhythm).await.unwrap();
    put(
        memory,
        "rhythm:descale",
        &[
            ("cadence_days", "7"),
            ("advances_from", "due_date"),
            ("counts_from", "2026-03-10"),
        ],
    )
    .await;
    let needs = queries
        .ask(
            &jojobot_domain::actor::Actor::Operator,
            named("view:board", &[]),
        )
        .await
        .unwrap_or_else(|_| panic!("input state"));
    assert!(matches!(
        needs.view.unwrap().outcome,
        ViewOutcome::NeedsInputs
    ));
    for (inputs, expected) in [
        (vec![], vec!["work:tau", "work:upsilon"]),
        (vec![("project", "project:atlas")], vec!["work:tau"]),
    ] {
        let answer = queries
            .ask(
                &jojobot_domain::actor::Actor::Operator,
                named("view:ready", &inputs),
            )
            .await
            .unwrap_or_else(|_| panic!("ready read"));
        assert!(matches!(
            answer.view.unwrap().outcome,
            ViewOutcome::Answered
        ));
        assert_eq!(
            answer
                .selected
                .objects
                .iter()
                .map(|o| o.entity.id.as_str())
                .collect::<Vec<_>>(),
            expected
        );
    }
    for (day, refused) in [("2026-03-11", false), ("not-a-day", true)] {
        let answer = queries
            .ask(
                &jojobot_domain::actor::Actor::Operator,
                named("view:due", &[("by", day)]),
            )
            .await
            .unwrap_or_else(|_| panic!("day read"));
        assert_eq!(
            matches!(answer.view.unwrap().outcome, ViewOutcome::Refused(_)),
            refused
        );
    }
    for (inputs, includes) in [(vec![], true), (vec![("by", "2026-03-11")], false)] {
        let answer = queries
            .ask(
                &jojobot_domain::actor::Actor::Operator,
                named("view:due", &inputs),
            )
            .await
            .unwrap_or_else(|_| panic!("due read"));
        assert_eq!(
            answer
                .selected
                .objects
                .iter()
                .any(|o| o.entity.id.as_str() == "rhythm:descale"),
            includes
        );
    }
    let invalid = queries
        .ask(
            &jojobot_domain::actor::Actor::Operator,
            named("view:board", &[("project", "person:alpha")]),
        )
        .await
        .unwrap_or_else(|_| panic!("refusal"));
    assert!(matches!(
        invalid.view.unwrap().outcome,
        ViewOutcome::Refused(_)
    ));
}

/// The text of each paragraph of a page that holds no form control. A page puts a
/// view's refusal in a paragraph, and the view's form echoes each entered value
/// inside a paragraph of its own (`<input value=…>`), so a needle found here was
/// said as the refusal and not echoed.
fn paragraphs(page: &str) -> impl Iterator<Item = &str> {
    page.split("<p>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</p>").map(|(text, _)| text))
        .filter(|text| !text.contains("<input"))
}

/// **A view whose `selects` is blank is refused on its page, as the verb refuses
/// it.** The page used to drop a blank `selects` and list every kind that fell
/// due. Paired in the same read: a view that selects a kind lists that kind.
#[tokio::test]
async fn a_view_with_a_blank_selects_is_refused_and_one_that_selects_a_kind_lists_it() {
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    memory
        .add_entity(NewEntity::new(
            EntityId("view:bare-listing".into()),
            "Bare Listing",
            "the operator",
        ))
        .await
        .expect("the view is written")
        .written()
        .expect("nothing on this board collides with it");
    memory
        .capture(set_on(
            build_new_fact(
                EntityId("view:bare-listing".into()),
                "what has gone quiet, of no kind",
                Date::constant(2026, 3, 5),
            )
            .with_fields(
                [
                    ("selects".to_string(), String::new()),
                    ("asks".to_string(), "overdue".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
        ))
        .await
        .expect("the question is written");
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

    let refused = read(&client, addr, "/view:bare-listing/", &cookie)
        .await
        .text()
        .await
        .unwrap();
    assert!(
        !refused.contains("<table id=\"answer\">"),
        "the page refuses and lists nothing: {refused}"
    );
    // The reason is the kind resolver's own refusal for the blank value, as the
    // verb gives it, and it sits in a paragraph, not elsewhere on the page. The
    // expected text comes from the resolver's error, so the case follows the
    // verb's words and quotes none of the page's.
    let resolver = NotAKind::NotDeclared {
        token: String::new(),
        known: Vec::new(),
    }
    .to_string();
    let reason = jojobot_ui::pages::escape(
        resolver
            .split_once(". ")
            .map_or(resolver.as_str(), |(head, _)| head),
    );
    assert!(
        paragraphs(&refused).any(|paragraph| paragraph.contains(&reason)),
        "the page gives the verb's reason in a paragraph: {refused}"
    );

    let kept = read(&client, addr, "/view:my-week/", &cookie)
        .await
        .text()
        .await
        .unwrap();
    assert!(
        kept.contains("<table id=\"answer\">") && kept.contains("rhythm:descale"),
        "a view that selects a kind lists it: {kept}"
    );
    ct.cancel();
}

/// **A view whose day is no day is refused on its page, as the verb refuses it,
/// and the page no longer runs the list as of today.** Paired in the same read: a
/// view whose day reads draws its answer.
#[tokio::test]
async fn a_view_with_a_day_that_is_no_day_is_refused_on_its_page() {
    let board = memory_with_views().await;
    let memory = &board.stack.harness.writes;
    for (handle, name) in [("view:my-projects", "My Projects")] {
        memory
            .add_entity(NewEntity::new(
                EntityId(handle.into()),
                name,
                "the operator",
            ))
            .await
            .expect("the view is written")
            .written()
            .expect("nothing on this board collides with it");
        memory
            .capture(set_on(
                build_new_fact(
                    EntityId(handle.into()),
                    "what is owed on a day",
                    Date::constant(2026, 3, 5),
                )
                .with_fields(
                    [
                        ("selects".to_string(), "rhythm".to_string()),
                        ("asks".to_string(), "overdue".to_string()),
                        ("inputs".to_string(), "by: date?".to_string()),
                        ("as_of".to_string(), "$by".to_string()),
                    ]
                    .into_iter()
                    .collect(),
                ),
            ))
            .await
            .expect("the question is written");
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

    let refused = read(&client, addr, "/view:my-projects/?by=2026-13-45", &cookie)
        .await
        .text()
        .await
        .unwrap();
    assert!(
        !refused.contains("<table id=\"answer\">"),
        "the page refuses and lists nothing: {refused}"
    );
    assert!(
        paragraphs(&refused).any(|paragraph| paragraph.contains("2026-13-45")),
        "the refusal names the day it could not read, and not only the address: {refused}"
    );
    let kept = read(&client, addr, "/view:my-projects/?by=2026-03-10", &cookie)
        .await
        .text()
        .await
        .unwrap();
    assert!(
        kept.contains("<table id=\"answer\">")
            && listed_handles(&kept)
                .iter()
                .any(|id| id == "rhythm:descale")
            && !listed_handles(&kept)
                .iter()
                .any(|id| id == "rhythm:worming"),
        "the valid day renders the owed loops and leaves the future loop out: {kept}"
    );
    ct.cancel();
}

// List tick cells keep unreadable reads distinct from non-list rows.

/// **A list whose records could not be read shows `unreadable` in both tick
/// cells, where a row that has no tick cells shows nothing.** The objects
/// come from a real walk of a store holding two lists, so the row is the shape
/// a page is handed. **Paired**: the row beside it is no list's, and its cells
/// stay empty, so the word is not written into every row.
// The fixture walks entities read from the log State.
#[tokio::test]
async fn the_table_of_a_view_marks_a_list_it_could_not_read() {
    use jojobot_adapters::testing::log_harness::LogHarness;
    use jojobot_domain::memory::{EntityId, EntityKind, NewEntity, graph};
    let store = LogHarness::boot(&Default::default(), &[]).await;
    for handle in ["list:errands", "list:packing"] {
        store
            .writes
            .add_entity(NewEntity::new(EntityId(handle.into()), handle, "a test"))
            .await
            .expect("the list is added");
    }
    let walked = graph::walk(
        &store.reads,
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                kind: Some(EntityKind::LIST),
                ..Default::default()
            },
            include: graph::Include::default(),
            follow: None,
            history: None,
            masked: Default::default(),
        },
    )
    .await
    .expect("the walk runs")
    .objects;
    assert_eq!(walked.len(), 2, "both lists are selected");
    let by_id: std::collections::HashMap<_, _> = walked
        .iter()
        .map(|object| (&object.entity.id, &object.entity))
        .collect();
    let table = answer_table(
        walked.clone(),
        walked
            .iter()
            .map(|object| match object.entity.id.as_str() {
                "list:errands" => jojobot_query_api::TickCell::Unreadable,
                _ => jojobot_query_api::TickCell::NotAList,
            })
            .collect(),
        &by_id,
    );
    let row = |handle: &str| -> String {
        table
            .split("<tr>")
            .find(|row| row.contains(&format!("{handle}/</a>")))
            .unwrap_or_else(|| panic!("a row for {handle}: {table}"))
            .to_string()
    };
    let errands = row("list:errands");
    assert_eq!(
        errands.matches("<td>unreadable").count(),
        2,
        "both tick cells say so: {table}"
    );
    assert_eq!(
        errands.matches("<td>unreadable</td>").count(),
        1,
        "the cell that says what to do is more than the bare word: {table}"
    );
    assert!(
        !row("list:packing").contains("unreadable"),
        "the row beside it does not: {table}"
    );
}
