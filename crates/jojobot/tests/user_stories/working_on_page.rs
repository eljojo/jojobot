//! "If I visit the project's page, I should see the bot is working on it
//! through the graph connections."
//!
//! A piece of work's page names each bot whose live `working_on` points at it or
//! at a piece of work under it, and below that lists the past runs that declared
//! it. A project's page shows the same, rolled up from everything under it. A
//! bot whose writing session wrapped or was abandoned is no longer on it now and
//! is in the past list. A write alone never counts: only a declared `working_on`
//! does.
//!
//! The roster names are the cast: a project, two pieces of work under it, and
//! bots Otto and the assistant the software ships.

use serde_json::json;

use super::dsl::Story;

/// How the session that said what Otto is working on has ended, if it has.
#[derive(Clone, Copy)]
enum Writer {
    Live,
    Wrapped,
    /// Stopped without a wrap, and swept by a later boot.
    Abandoned,
}

/// A project with two pieces of work under it, and Otto declaring `work:sigma`.
/// Returns the story and Otto's run name.
async fn otto_on_sigma(writer: Writer) -> (Story, String) {
    let story = match writer {
        Writer::Abandoned => Story::begin_pretending_it_is("bot:otto", "2026-06-01").await,
        _ => Story::begin("bot:otto").await,
    };
    let otto = story.session().await;
    otto.add("project:atlas", "Atlas").await;
    otto.add_under("project:atlas", "work:sigma", "Sigma").await;
    otto.add_under("project:atlas", "work:phi", "Phi").await;
    otto.call(
        "journal",
        json!({"entry": "picked up sigma", "working_on": "work:sigma"}),
    )
    .await;
    let run = otto.run().to_string();
    match writer {
        Writer::Live => (story, run),
        Writer::Wrapped => {
            otto.call("wrap_session", json!({"story": "done for now"}))
                .await;
            (story, run)
        }
        Writer::Abandoned => {
            let july = story.restarted_pretending_it_is("2026-07-20").await;
            let _ = july.full_boot().await;
            (july, run)
        }
    }
}

/// **A bot working on a piece of work is on its page, and on its project's.**
/// The sibling that nobody declared is the paired negative.
#[tokio::test]
async fn a_live_bot_is_on_the_page_of_its_work_and_of_the_project_above_it() {
    let (story, _) = otto_on_sigma(Writer::Live).await;

    let work = story.page("project:atlas/work:sigma").await;
    work.section("working-on-now").says("bot:otto");
    let project = story.page("project:atlas").await;
    project
        .section("working-on-now")
        .says("bot:otto")
        .says("work:sigma");
    story
        .page("project:atlas/work:phi")
        .await
        .never_says("id=\"working-on-now\"")
        .says("id=\"working-on-none\"");
}

/// **After its writer wraps, the bot is in the past list and not on the page
/// as working on it now**, on the work and on the project.
#[tokio::test]
async fn a_bot_whose_writer_wrapped_moves_to_the_past_list() {
    let (story, _) = otto_on_sigma(Writer::Wrapped).await;
    for handle in ["project:atlas/work:sigma", "project:atlas"] {
        let page = story.page(handle).await;
        page.never_says("id=\"working-on-now\"")
            .says("id=\"working-on-none\"");
        page.section("working-on-past").says("bot:otto");
    }
}

/// **An abandoned writer likewise**, and the past list is dated.
#[tokio::test]
async fn a_bot_whose_writer_was_abandoned_moves_to_the_past_list_with_its_day() {
    let (story, _) = otto_on_sigma(Writer::Abandoned).await;
    for handle in ["project:atlas/work:sigma", "project:atlas"] {
        let page = story.page(handle).await;
        page.never_says("id=\"working-on-now\"");
        page.section("working-on-past")
            .says("bot:otto")
            .says("2026-06-01");
    }
}

/// **The past list is dated in the instance's zone**, the day the rest of the
/// window reads. The instance is set to whichever of the two widest zones is on
/// another day than UTC at the moment, so the run's day differs between the two
/// frames and the cell shows which one the page used.
#[tokio::test]
async fn the_past_list_dates_a_run_in_the_instances_zone() {
    let day_in = |zone: &str| {
        jiff::Timestamp::now()
            .to_zoned(jiff::tz::TimeZone::get(zone).expect("a zone"))
            .date()
    };
    let (zone, _) = ["Etc/GMT+12", "Pacific/Kiritimati"]
        .into_iter()
        .map(|zone| (zone, day_in(zone)))
        .find(|(_, there)| *there != day_in("UTC"))
        .expect("one of the widest zones is on another day than UTC");

    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("project:atlas", "Atlas").await;
    otto.add_under("project:atlas", "work:sigma", "Sigma").await;
    otto.event_with(
        "topic:instance",
        "where the operator lives",
        json!({ "timezone": zone }),
        &[],
    )
    .await;
    otto.call(
        "journal",
        json!({"entry": "picked up sigma", "working_on": "work:sigma"}),
    )
    .await;
    otto.call("wrap_session", json!({"story": "done for now"}))
        .await;
    let days_before = day_in(zone);
    let past = story
        .page("project:atlas/work:sigma")
        .await
        .section("working-on-past");
    let wanted = [days_before, day_in(zone)];
    assert!(
        wanted
            .iter()
            .any(|day| past.raw().contains(&day.to_string())),
        "the past list dates the run in the instance's zone, {wanted:?} ({zone}): {}",
        past.raw(),
    );
}

/// **Each past run links to its session**, and the bot's page carries the run's
/// row under that anchor, so the link lands on it.
#[tokio::test]
async fn a_past_run_links_to_its_session_on_the_bots_page() {
    let (story, run) = otto_on_sigma(Writer::Wrapped).await;
    let past = story
        .page("project:atlas/work:sigma")
        .await
        .section("working-on-past");
    past.says(&format!("#session-{run}"));
    story
        .page("bot:otto")
        .await
        .says(&format!("id=\"session-{run}\""));
}

/// **A bot that only wrote to the work is not shown as on it**: a write alone
/// never counts, so only the bot that declared appears.
#[tokio::test]
async fn a_bot_that_only_wrote_to_the_work_is_absent() {
    let (story, _) = otto_on_sigma(Writer::Live).await;
    let writer = story.as_bot("bot:assistant").await;
    writer
        .call(
            "capture",
            json!({"subject": "work:sigma", "content": "looked at it",
                   "provenance": "testimony", "sets": {"status": "now"}}),
        )
        .await;

    let page = story.page("project:atlas/work:sigma").await;
    page.section("working-on-now")
        .says("bot:otto")
        .never_says("bot:assistant");
}

/// Declarations elsewhere do not add workers to a work page; projects still roll them up.
#[tokio::test]
async fn unrelated_declarations_keep_the_same_workers_on_the_work_page() {
    let (story, _) = otto_on_sigma(Writer::Live).await;
    let other = story.as_bot("bot:assistant").await;
    other
        .call(
            "journal",
            json!({"entry": "picked up phi", "working_on": "work:phi"}),
        )
        .await;
    story
        .page("project:atlas/work:sigma")
        .await
        .section("working-on-now")
        .says("bot:otto")
        .says("work:sigma")
        .never_says("bot:assistant")
        .never_says("work:phi");
    story
        .page("project:atlas")
        .await
        .section("working-on-now")
        .says("bot:otto")
        .says("bot:assistant")
        .says("work:sigma")
        .says("work:phi");
}

/// Otto's story with a second bot that declared `work:sigma` and wrapped before
/// Otto did the same, so the order of the handles is not the order of the runs.
async fn marge_then_otto_declared_sigma() -> (Story, super::dsl::Session) {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("project:atlas", "Atlas").await;
    otto.add_under("project:atlas", "work:sigma", "Sigma").await;
    otto.add_under("project:atlas", "work:phi", "Phi").await;
    otto.add("bot:marge", "Marge").await;
    for bot in ["bot:marge", "bot:otto"] {
        let session = story.as_bot(bot).await;
        session
            .call(
                "journal",
                json!({"entry": "picked up sigma", "working_on": "work:sigma"}),
            )
            .await;
        session
            .call("wrap_session", json!({"story": "done for now"}))
            .await;
    }
    let reader = story.as_bot("bot:assistant").await;
    (story, reader)
}

/// **The past list puts the newest declaration first.**
#[tokio::test]
async fn the_past_list_puts_the_newest_declaration_first() {
    let (story, _) = marge_then_otto_declared_sigma().await;
    let past = story
        .page("project:atlas/work:sigma")
        .await
        .section("working-on-past");
    let at = |needle: &str| {
        past.raw()
            .find(needle)
            .unwrap_or_else(|| panic!("no {needle} in {}", past.raw()))
    };
    assert!(at("bot:otto/") < at("bot:marge/"), "{}", past.raw());
}

/// **After the work is folded, its declarations stand on the survivor's page**,
/// and the folded page says nobody.
#[tokio::test]
async fn declarations_of_folded_work_stand_on_the_survivors_page() {
    let (story, reader) = marge_then_otto_declared_sigma().await;
    reader
        .merge_entities(
            "work:sigma",
            "work:phi",
            "one piece of work, filed twice",
            None,
        )
        .await;

    story
        .page("project:atlas/work:phi")
        .await
        .section("working-on-past")
        .says("bot:otto")
        .says("bot:marge");
    story
        .page("project:atlas/work:sigma")
        .await
        .says("id=\"working-on-none\"")
        .never_says("id=\"working-on-past\"");
}

/// **A folded bot's declaration stands under the survivor with its run**, which
/// is the survivor's from the merge. The other bot's row keeps its link.
#[tokio::test]
async fn a_folded_bots_declaration_stands_under_the_survivor_with_its_run() {
    let (story, reader) = marge_then_otto_declared_sigma().await;
    reader.add("bot:lisa", "Lisa").await;
    reader
        .merge_entities("bot:marge", "bot:lisa", "one bot, two records", None)
        .await;

    let past = story
        .page("project:atlas/work:sigma")
        .await
        .section("working-on-past");
    past.never_says("bot:marge");
    let row = |bot: &str| {
        past.raw()
            .split("<tr>")
            .find(|row| row.contains(bot))
            .unwrap_or_else(|| panic!("no row for {bot}: {}", past.raw()))
            .to_string()
    };
    assert!(
        row("bot:lisa/").contains("/bot:lisa/#session-"),
        "{}",
        row("bot:lisa/")
    );
    assert!(
        row("bot:otto/").contains("#session-"),
        "{}",
        row("bot:otto/")
    );
}

/// **A cleared declaration leaves nobody on the work now.** The declaration
/// before it stays in the past list, and the clear adds no row.
#[tokio::test]
async fn a_cleared_declaration_leaves_one_past_row_and_nobody_now() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("project:atlas", "Atlas").await;
    otto.add_under("project:atlas", "work:sigma", "Sigma").await;
    for (entry, on) in [("picked up sigma", "work:sigma"), ("put it down", "")] {
        otto.call("journal", json!({"entry": entry, "working_on": on}))
            .await;
    }

    let page = story.page("project:atlas/work:sigma").await;
    page.says("id=\"working-on-none\"")
        .never_says("id=\"working-on-now\"");
    let past = page.section("working-on-past");
    past.says("bot:otto");
    assert_eq!(past.raw().matches("<tr><td>").count(), 1, "{}", past.raw());
}

/// **Archived work still counts under "Working on"** on its project's page.
#[tokio::test]
async fn archived_work_stays_in_its_projects_working_on_list() {
    let (story, reader) = marge_then_otto_declared_sigma().await;
    reader
        .call(
            "archive_entity",
            json!({"handle": "work:sigma", "reason": "a mistaken filing"}),
        )
        .await;

    story
        .page("project:atlas")
        .await
        .section("working-on-past")
        .says("work:sigma")
        .says("bot:otto")
        .says("bot:marge");
}
