use crate::html_assertions::element;
use crate::support;
use crate::support::ui_board::*;
use crate::support::{browser, log_in, spawn_idp};
use crate::ui_views::memory_with_two_loops;
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::testing::*;

#[tokio::test]
async fn a_rhythms_page_says_its_cadence_last_check_in_next_due_and_how_late() {
    let (board, fell_due, today) = memory_with_two_loops().await;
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
        jojobot_domain::clock::Clock::stating(today),
    )
    .await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    let page = |path: &'static str| {
        let client = client.clone();
        let cookie = cookie.clone();
        async move { read_text(&client, addr, path, &cookie).await }
    };

    // The loop that fell due three days ago says so, with the day it fell due.
    let late = page("/person:alpha/rhythm:polish/").await;
    let rhythm = element(&late, "rhythm", "section");
    assert!(rhythm.contains("every 7 days"), "{rhythm}");
    assert!(
        rhythm.contains(&fell_due.to_string()),
        "the day it fell due: {rhythm}"
    );
    assert!(rhythm.contains("3 days overdue"), "{rhythm}");
    assert!(rhythm.contains("last check-in"), "{rhythm}");

    // The loop that falls due far ahead has a next due day and is not late.
    let ahead = page("/person:alpha/rhythm:swim/").await;
    let rhythm = element(&ahead, "rhythm", "section");
    assert!(rhythm.contains("next due"), "{rhythm}");
    assert!(rhythm.contains("2036-04-24"), "{rhythm}");
    assert!(!rhythm.contains("overdue"), "{rhythm}");
    // A page of another kind has no such box.
    assert!(!page("/person:alpha/").await.contains("id=\"rhythm\""));
    ct.cancel();
}

/// **The box of a rhythm as its page draws it** on `today`, for a loop that holds these keys.
async fn rhythm_box(keys: &[(&str, &str)], today: jiff::civil::Date) -> String {
    let board = seeded_log_board_at(jojobot_domain::clock::Clock::stating(today)).await;
    let memory = &board.stack.harness.writes;
    let id = EntityId("rhythm:polish".into());
    let mut new = NewEntity::new(id.clone(), "Polish the silver", "the fixture roster");
    new.parent = Some(EntityId("person:alpha".into()));
    memory.add_entity(new).await.expect("the loop is written");
    if !keys.is_empty() {
        let fields = keys
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()));
        let fact = build_new_fact(id, "the loop was set up", today).with_fields(fields.collect());
        memory
            .capture(set_on(fact))
            .await
            .expect("the schedule is written");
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
        jojobot_domain::clock::Clock::stating(today),
    )
    .await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    let page = read_text(&client, addr, "/person:alpha/rhythm:polish/", &cookie).await;
    ct.cancel();
    element(&page, "rhythm", "section").to_string()
}

/// **A loop that fell due says how late, and is the only one drawn late**: a loop is not late
/// on its day.
#[tokio::test]
async fn a_loop_past_its_day_says_how_late_and_one_on_its_day_does_not() {
    let day = |day: i8| jiff::civil::date(2026, 4, day);
    let held = [
        ("cadence_days", "7"),
        ("last_check_in", "2026-04-02"),
        ("advances_from", "due_date"),
        ("counts_from", "2026-04-02"),
    ];

    let late = rhythm_box(&held, day(12)).await;
    assert!(
        late.contains("every 7 days") && late.contains("2026-04-02"),
        "{late}"
    );
    assert!(
        late.contains("3 days overdue (fell due 2026-04-09)"),
        "{late}"
    );
    assert!(late.contains("class=\"late\""), "{late}");

    let due = rhythm_box(&held, day(9)).await;
    assert!(due.contains("next due 2026-04-09"), "{due}");
    assert!(
        !due.contains("overdue") && !due.contains("class=\"late\""),
        "{due}"
    );
}

/// **A loop with no due day says why**, a calendar rule shows in words and no cadence as a dash.
#[tokio::test]
async fn a_loop_without_a_due_day_says_why_and_a_calendar_rule_shows_in_words() {
    let today = jiff::civil::date(2026, 4, 12);
    let unopened = rhythm_box(&[("cadence_days", "7")], today).await;
    assert!(unopened.contains("not checked in yet"), "{unopened}");
    assert!(!unopened.contains("class=\"late\""), "{unopened}");

    let ruled = rhythm_box(&[("rrule", "FREQ=MONTHLY;BYMONTHDAY=1")], today).await;
    assert!(
        ruled.contains("<dt>cadence</dt><dd>on day 1 of every month</dd>"),
        "{ruled}"
    );
    assert!(!ruled.contains("FREQ="), "{ruled}");

    let bare = rhythm_box(&[], today).await;
    assert!(bare.contains("<dt>cadence</dt><dd>—</dd>"), "{bare}");
    assert!(bare.contains("<dt>last check-in</dt><dd>—</dd>"), "{bare}");
}
