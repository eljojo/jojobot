//! **A claim that takes a role over from another run of the bot**, at the operator's word or because
//! that run went quiet, and one that does not.

use super::*;
use crate::harness::*;
use crate::memory::testing::{Down, healthy_and_down};
use crate::session::testing::with_sessions;
use jojobot_domain::session::SessionState;
use serde_json::json;

/// A new run of `bot` that claims `role` at the door: the whole boot answer.
async fn claiming(jojobot: &Jojobot, bot: &str, role: &str) -> serde_json::Value {
    boot_new(jojobot, bot, Some(role)).await
}

/// A new run of `bot`, claiming `role` when one is named.
async fn boot_new(jojobot: &Jojobot, bot: &str, role: Option<&str>) -> serde_json::Value {
    json_of(
        &jojobot
            .call(
                "start_here",
                json!({"claim": role,"bot": bot,"resume": "new"}),
            )
            .await
            .expect("start_here ok"),
    )
}

async fn claim_args_at_the_operators_word(
    jojobot: &Jojobot,
    bot: &str,
    role: &str,
) -> serde_json::Value {
    crate::mailboxes::testing::name_the_operator(jojobot, "milhouse").await;
    let today = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
    let asked = json_of(
        &jojobot
            .ask_for_code(
                &jojobot_domain::memory::EntityId(format!("bot:{bot}")),
                today,
            )
            .await
            .expect("ask answers"),
    );
    let handle = asked["challenge"]["handle"]
        .as_str()
        .unwrap_or_else(|| panic!("a challenge was made: {asked}"))
        .to_string();
    let mut mail = jojobot.mailboxes.scan_messages().await.expect("scan ok");
    mail.sort_by_key(|message| message.sent_at);
    let code = mail
        .iter()
        .rev()
        .find_map(|message| message.body.split("Code: ").nth(1))
        .and_then(|rest| rest.split_whitespace().next())
        .expect("the code is in the operator's mail")
        .trim_end_matches('.')
        .to_string();
    json!({"claim": role,"bot": bot,"resume": "new","challenge": handle,"code": code})
}

/// One journal beat by the run behind `sid`.
async fn journalled(jojobot: &Jojobot, sid: &str) -> serde_json::Value {
    json_of(
        &jojobot
            .call("journal", json!({"entry": "read the hand-off","sid": sid}))
            .await
            .expect("an answer"),
    )
}

/// **A run the sweep closed is refused without any displacing run.** A run that
/// the operator's code displaced is refused naming the run that took its role; that
/// half is a story (`role_takeover`), because only the operator's code can displace
/// an active run.
#[tokio::test]
async fn a_swept_run_is_refused_naming_no_displacing_run() {
    let jojobot = with_sessions();
    make_bot(&jojobot, "gamma").await;
    // Another run of the bot holds a role, so there is a run a refusal could name.
    let holder = claiming(&jojobot, "gamma", "dev-dispatch").await;
    assert_eq!(holder["session"]["claim"]["status"], "taken", "{holder}");
    let holder_run = run_of(&holder).expect("a run");
    journalled(&jojobot, &sid_of(&holder).expect("a handle")).await;
    // A run the sweep closed: no displacing run, so no run is named.
    let quiet = sid_of(&boot_new(&jojobot, "gamma", None).await).expect("a handle");
    journalled(&jojobot, &quiet).await;
    let quiet_run = crate::session::probes::runs_of(&jojobot, "bot:gamma")
        .into_iter()
        .find(|run| {
            run.sid
                .as_ref()
                .is_some_and(|sid| sid.as_str() == run_name(&jojobot, &quiet))
        })
        .expect("the quiet run has a card");
    crate::session::testing::close_seeded(
        &jojobot,
        &quiet_run.run,
        SessionState::Abandoned,
        jiff::Timestamp::now(),
    )
    .await;
    let swept = journalled(&jojobot, &quiet).await;
    assert_eq!(swept["status"], "blocked", "{swept}");
    let refusal = swept.to_string();
    assert!(
        !refusal.contains(&holder_run),
        "a swept run names no holder {holder_run}: {swept}"
    );
    assert!(
        !refusal.contains("displaced_by"),
        "a swept run carries no displacement field: {swept}"
    );
}

/// **A takeover the store refuses changes nothing.** The release of the holder's role fails, so no
/// run starts, the holder keeps its role and goes on writing, and the operator's code still stands:
/// the same call takes the role once the store answers.
#[tokio::test]
async fn a_takeover_the_store_refuses_leaves_the_holder_as_it_was() {
    let (healthy, blind) = healthy_and_down(Down::RoleRelease);
    make_bot(&healthy, "gamma").await;
    let first = claiming(&healthy, "gamma", "dev-dispatch").await;
    let (first_sid, first_run) = (
        sid_of(&first).expect("a handle"),
        run_of(&first).expect("a run"),
    );
    let args = claim_args_at_the_operators_word(&healthy, "gamma", "dev-dispatch").await;

    let refused = json_of(
        &blind
            .call("start_here", args.clone())
            .await
            .expect("start_here answers"),
    );
    assert_eq!(refused["session"]["available"], false, "{refused}");
    assert!(refused["session"]["sid"].is_null(), "{refused}");
    assert_eq!(
        refused["session"]["claim"]["role"], "dev-dispatch",
        "{refused}"
    );
    assert_eq!(
        refused["session"]["claim"]["status"], "unavailable",
        "{refused}"
    );
    let still = journalled(&healthy, &first_sid).await;
    assert_ne!(still["status"], "blocked", "the holder was closed: {still}");
    let role = healthy
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .expect("the role reads");
    assert_eq!(role.get("holder"), Some(&first_run), "{role:?}");

    let taken = json_of(
        &healthy
            .call("start_here", args)
            .await
            .expect("start_here answers"),
    );
    assert_eq!(taken["session"]["claim"]["status"], "taken", "{taken}");
    assert_eq!(
        taken["session"]["claim"]["took_over_from"], first_run,
        "{taken}"
    );
    let told = journalled(&healthy, &first_sid).await;
    assert_eq!(
        told["status"], "blocked",
        "the holder that lost its role was not told: {told}"
    );
}

/// A boot of `bot` that claims `role`, in the day `today` when one is named, and as the
/// run `sid` when one is named: the door a run already running claims by.
fn claim_args(
    bot: &str,
    role: &str,
    sid: Option<String>,
    today: Option<&str>,
) -> serde_json::Value {
    json!({"claim": role,"bot": bot,"resume": sid.is_none().then_some("new"),"sid": sid,"today": today})
}

/// `run` holds the role `dev-dispatch` of gamma.
async fn role_claimed_by(jojobot: &Jojobot, run: &str, now: jiff::Timestamp) {
    use jojobot_domain::session::role_write::RoleWrite;
    let (run, day) = (
        run.to_string(),
        jojobot.clock().today_in(&jiff::tz::TimeZone::UTC),
    );
    on_a_turn(jojobot, move |turn| {
        let (bot, role) = (
            EntityId("bot:gamma".into()),
            EntityId("role:dev-dispatch".into()),
        );
        let claim = RoleWrite::Claim {
            claimant: &run,
            now,
            agent: None,
            runs_agent: None,
        };
        turn.lease(&bot, &role, claim, day)
    })
    .await
    .expect("the run holds the role");
}

/// **A run already running that claims a role over a quiet holder is told the holder is
/// abandoned.** That door reads no board, so no boot has released the quiet run's roles
/// first. The close of a quiet run is refused, and the answer used to call the holder
/// still active.
#[tokio::test]
async fn a_running_run_that_claims_over_a_quiet_holder_is_not_told_it_is_still_active() {
    let jojobot = with_sessions();
    make_bot(&jojobot, "gamma").await;
    let mine = booted(&jojobot, "gamma").await;
    let quiet = crate::session::testing::seed_run(
        &jojobot,
        "gamma",
        "t001",
        "long over",
        jiff::Timestamp::now() - jiff::SignedDuration::from_hours(30),
    )
    .await;
    role_claimed_by(&jojobot, &quiet.0, jojobot.clock().now()).await;

    let answer = json_of(
        &jojobot
            .call(
                "start_here",
                claim_args("gamma", "dev-dispatch", Some(mine), None),
            )
            .await
            .expect("start_here ok"),
    );
    let claim = &answer["session"]["claim"];
    assert_eq!(claim["status"], "taken", "{answer}");
    assert_eq!(claim["took_over_from"], quiet.0.as_str(), "{answer}");
    assert!(
        claim.get("holder_still_active").is_none_or(|v| v.is_null()),
        "a quiet holder is not named as still active: {answer}"
    );
}

/// **A claim by a caller that states no day judges the holder the way its own boot did:
/// by the clock.** A holder that stated an old day and is writing now is live there, so
/// the claim is refused; judged in the day the clock names, it read as quiet and lost
/// the role to a claimant that never said which day it was in.
#[tokio::test]
async fn a_claim_that_states_no_day_does_not_take_a_role_from_a_live_holder_that_does() {
    let jojobot = with_sessions();
    make_bot(&jojobot, "gamma").await;
    let held = json_of(
        &jojobot
            .call(
                "start_here",
                claim_args("gamma", "dev-dispatch", None, Some("2026-03-01")),
            )
            .await
            .expect("start_here ok"),
    );
    assert_eq!(held["session"]["claim"]["status"], "taken", "{held}");

    let second = claiming(&jojobot, "gamma", "dev-dispatch").await;
    assert_eq!(second["session"]["claim"]["status"], "refused", "{second}");
}

/// **A claim that states a day judges the holder in that day.** A holder that
/// stated a day a month earlier reads as quiet there, and the role is taken.
#[tokio::test]
async fn a_claim_that_states_a_later_day_takes_a_role_from_a_holder_quiet_by_that_day() {
    let jojobot = with_sessions();
    make_bot(&jojobot, "gamma").await;
    let mine = booted(&jojobot, "gamma").await;
    let held = json_of(
        &jojobot
            .call(
                "start_here",
                claim_args("gamma", "dev-dispatch", None, Some("2026-03-01")),
            )
            .await
            .expect("start_here ok"),
    );
    assert_eq!(held["session"]["claim"]["status"], "taken", "{held}");
    let holder = run_of(&held).expect("a run");

    let answer = json_of(
        &jojobot
            .call(
                "start_here",
                claim_args("gamma", "dev-dispatch", Some(mine), Some("2026-04-01")),
            )
            .await
            .expect("start_here ok"),
    );
    let claim = &answer["session"]["claim"];
    assert_eq!(claim["status"], "taken", "{answer}");
    assert_eq!(claim["took_over_from"], holder, "{answer}");
}

/// **A holder that is not a run of the claiming bot keeps the role**, against
/// the operator's code too, and the code is spent.
#[tokio::test]
async fn a_holder_that_is_not_a_run_of_the_bot_keeps_the_role_and_the_code_is_spent() {
    let jojobot = with_sessions();
    make_bot(&jojobot, "gamma").await;
    role_claimed_by(&jojobot, "t999", jojobot.clock().now()).await;

    let args = claim_args_at_the_operators_word(&jojobot, "gamma", "dev-dispatch").await;
    let challenge = EntityId(args["challenge"].as_str().expect("a challenge").to_string());
    let answer = json_of(
        &jojobot
            .call("start_here", args)
            .await
            .expect("start_here ok"),
    );
    assert_lease_was_held(&answer, "t999");
    let role = jojobot
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .expect("the role reads");
    assert_eq!(role.get("holder").map(String::as_str), Some("t999"));
    let spent = jojobot
        .reads
        .fields(&challenge)
        .expect("the challenge reads");
    assert_ne!(
        spent.get("state").map(String::as_str),
        Some("issued"),
        "{spent:?}"
    );
}

/// **A holder whose runs cannot be read counts as active.** The holder is quiet,
/// so the claim takes the role when the read answers, and is refused when the
/// one read that judges the holder fails.
#[tokio::test]
async fn a_holder_that_cannot_be_read_keeps_the_role() {
    let (jojobot, world) = crate::session::testing::with_sessions_port_and_memory();
    let (jojobot, faults) = crate::session::faults::SessionFaults::over(&world, jojobot);
    make_bot(&jojobot, "gamma").await;
    let mine = booted(&jojobot, "gamma").await;
    let quiet = crate::session::testing::seed_run(
        &jojobot,
        "gamma",
        "t001",
        "long over",
        jiff::Timestamp::now() - jiff::SignedDuration::from_hours(30),
    )
    .await;
    role_claimed_by(&jojobot, &quiet.0, jojobot.clock().now()).await;

    // The first read of the sessions State on this path is the holder's.
    faults.fail_after_reads(1);
    let blind = json_of(
        &jojobot
            .call(
                "start_here",
                claim_args("gamma", "dev-dispatch", Some(mine.clone()), None),
            )
            .await
            .expect("start_here ok"),
    );
    assert_lease_was_held(&blind, &quiet.0);

    let sighted = json_of(
        &jojobot
            .call(
                "start_here",
                claim_args("gamma", "dev-dispatch", Some(mine), None),
            )
            .await
            .expect("start_here ok"),
    );
    assert_eq!(sighted["session"]["claim"]["status"], "taken", "{sighted}");
}

/// **A lease that cannot be kept leaves the run's other leases renewed**, whichever of them is
/// asked first.
#[tokio::test]
async fn a_lease_that_is_not_kept_leaves_the_others_renewed() {
    use jojobot_domain::session::role_write::RoleWrite;
    for refused in 0..2 {
        let world = crate::harness::Served::bare();
        let jojobot = crate::harness::handler_on(&world);
        make_bot(&jojobot, "gamma").await;
        let (bot, start) = (EntityId("bot:gamma".into()), jojobot.clock().now());
        let run = run_of(&claiming(&jojobot, "gamma", "dev-dispatch").await).expect("a run");
        let (second, day) = (
            run.clone(),
            jojobot.clock().today_in(&jiff::tz::TimeZone::UTC),
        );
        on_a_turn(&jojobot, move |turn| {
            let (bot, role) = (
                EntityId("bot:gamma".into()),
                EntityId("role:carpool".into()),
            );
            let claim = RoleWrite::Claim {
                claimant: &second,
                now: start,
                agent: None,
                runs_agent: None,
            };
            turn.lease(&bot, &role, claim, day)
        })
        .await
        .expect("the run holds a second role");
        let later = |minutes| start + jiff::SignedDuration::from_mins(minutes);
        jojobot.renew_role_claims(&bot, &run, later(6)).await;
        let kept = world.beneath().lease_home().rows();
        assert_eq!(kept.len(), 2, "both leases were kept: {kept:?}");

        world.beneath().lease_home().refuse(&kept[refused].key);
        jojobot.renew_role_claims(&bot, &run, later(12)).await;
        let other = world
            .beneath()
            .lease_home()
            .moment_of(&kept[1 - refused].key);
        assert_eq!(
            other,
            Some(later(12).to_string()),
            "lease {refused} was not kept"
        );
    }
}
