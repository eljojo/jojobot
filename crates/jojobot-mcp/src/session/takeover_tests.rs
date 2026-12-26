//! **A same-bot claim takes a role over from a run that no longer works.**
//! A run that wrapped but could not release its role is such a run: its key is
//! void and its lease is the only thing that holds the role.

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

/// **A new run of `bot` that claims `role` at the operator's word**: the code is
/// asked for, read from the operator's box and presented on the boot, as the
/// operator types it into a session. The only way a claim takes a live role.
async fn claiming_at_the_operators_word(
    jojobot: &Jojobot,
    bot: &str,
    role: &str,
) -> serde_json::Value {
    let args = claim_args_at_the_operators_word(jojobot, bot, role).await;
    json_of(
        &jojobot
            .call("start_here", args)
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

async fn wrapped(jojobot: &Jojobot, sid: String) -> serde_json::Value {
    json_of(
        &jojobot
            .call(
                "wrap_session",
                json!({"story": "done with the dispatch for now","sid": sid}),
            )
            .await
            .expect("wrap ok"),
    )
}

/// **A run that wrapped with its role release failing no longer blocks a claim
/// by the next run of its bot**, which takes the role at once and names the
/// wrapped run it took it from. The pair is a wrap whose release landed: the
/// next claim finds nothing to take over.
#[tokio::test]
async fn a_wrapped_run_whose_release_failed_is_taken_over_like_an_open_one() {
    let (healthy, blind) = healthy_and_down(Down::RoleRelease);
    make_bot(&healthy, "gamma").await;

    let first = claiming(&blind, "gamma", "dev-dispatch").await;
    let first_run = run_of(&first).expect("a run");
    let wrap = wrapped(&blind, sid_of(&first).expect("a handle")).await;
    assert_eq!(
        wrap["roles"][0]["released"], false,
        "the release failed: {wrap}"
    );

    let second = claiming(&healthy, "gamma", "dev-dispatch").await;
    assert_eq!(second["session"]["claim"]["status"], "taken", "{second}");
    assert_eq!(
        second["session"]["claim"]["took_over_from"], first_run,
        "{second}"
    );

    let (healthy, _) = healthy_and_down(Down::RoleRelease);
    make_bot(&healthy, "gamma").await;
    let first = claiming(&healthy, "gamma", "dev-dispatch").await;
    let wrap = wrapped(&healthy, sid_of(&first).expect("a handle")).await;
    assert_eq!(wrap["roles"][0]["released"], true, "{wrap}");
    let second = claiming(&healthy, "gamma", "dev-dispatch").await;
    assert_lease_had_lapsed(&second);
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

/// **A holder is told it was displaced only when its role moved.** The release of
/// the holder's role fails, so the claimant is refused and the role stays where it
/// was: the holder is not closed, and its next verb lands and is not told another
/// run took its role. The pair is the case above, where the release lands.
#[tokio::test]
async fn a_holder_is_not_displaced_when_the_claimants_release_of_its_role_fails() {
    let (healthy, blind) = healthy_and_down(Down::RoleRelease);
    make_bot(&healthy, "gamma").await;

    let first = claiming(&healthy, "gamma", "dev-dispatch").await;
    let first_sid = sid_of(&first).expect("a handle");
    let second = claiming_at_the_operators_word(&blind, "gamma", "dev-dispatch").await;
    assert_eq!(
        second["session"]["claim"]["status"], "refused",
        "the role did not move, so the claim is refused: {second}"
    );

    let still_working = journalled(&healthy, &first_sid).await;
    assert_ne!(
        still_working["status"], "blocked",
        "the holder was closed as displaced though its role never moved: {still_working}"
    );
}

/// The run behind `sid` claims one more role, by its live handle.
async fn claiming_more(jojobot: &Jojobot, bot: &str, sid: &str, role: &str) -> serde_json::Value {
    json_of(
        &jojobot
            .call("start_here", json!({"claim": role,"bot": bot,"sid": sid}))
            .await
            .expect("start_here ok"),
    )
}

/// **A holder that lost the claimed role is told, though another role of its own
/// stayed held.** The holder has two roles and the release of one of them fails.
/// The claimed role moved, so the claim is taken in the same call and the holder
/// is closed as displaced at once: it is never left running on a role the
/// claimant now owns. The case before it is the pair: no role moved, so the claim
/// is refused and the holder is not told.
#[tokio::test]
async fn a_holder_that_lost_only_the_claimed_role_is_told_at_once() {
    let (healthy, blind) = healthy_and_down(Down::RoleReleaseExcept("dev-dispatch"));
    make_bot(&healthy, "gamma").await;

    let first = claiming(&healthy, "gamma", "dev-dispatch").await;
    let first_sid = sid_of(&first).expect("a handle");
    let more = claiming_more(&healthy, "gamma", &first_sid, "dev-review").await;
    assert_eq!(more["session"]["claim"]["status"], "taken", "{more}");

    let second = claiming_at_the_operators_word(&blind, "gamma", "dev-dispatch").await;
    assert_eq!(
        second["session"]["claim"]["status"], "taken",
        "the claimed role moved, so it is taken: {second}"
    );
    let told = journalled(&healthy, &first_sid).await;
    assert_eq!(
        told["status"], "blocked",
        "the holder lost the role the claimant owns and was not told: {told}"
    );
    // The role whose release failed is the one the holder kept.
    let kept = healthy
        .reads
        .fields(&EntityId("role:dev-review".into()))
        .expect("the role reads");
    assert!(
        kept.get("holder").is_some_and(|holder| !holder.is_empty()),
        "dev-review is still held: {kept:?}"
    );
}

/// **A displaced close that cannot be kept is told to the claimant and does not
/// refuse it.** Every role of the holder was released, so the role is free and
/// the claim lands. The holder could not be marked displaced, and the answer says
/// so, because the holder still runs and has no other way to learn it.
#[tokio::test]
async fn a_holder_whose_close_cannot_be_kept_is_named_to_the_claimant() {
    let (jojobot, world) = crate::session::testing::with_sessions_port_and_memory();
    let (jojobot, faults) = crate::session::faults::SessionFaults::over(&world, jojobot);
    make_bot(&jojobot, "gamma").await;

    let first = claiming(&jojobot, "gamma", "dev-dispatch").await;
    let first_run = run_of(&first).expect("a run");
    faults.refuse(|event| {
        matches!(
            event,
            jojobot_domain::log::sessions::SessionEvent::SessionChanged {
                change: jojobot_domain::log::sessions::Change::State {
                    displaced_by: Some(_),
                    ..
                },
                ..
            }
        )
    });
    let second = claiming_at_the_operators_word(&jojobot, "gamma", "dev-dispatch").await;
    assert_eq!(
        second["session"]["claim"]["status"], "taken",
        "every role was released, so the role is free and the claim lands: {second}"
    );
    assert_eq!(
        second["session"]["claim"]["holder_still_active"], first_run,
        "the answer names the holder that could not be closed: {second}"
    );
    assert!(
        second["session"]["claim"]["note"]
            .as_str()
            .is_some_and(|note| note.contains(&first_run)),
        "a taken role carries a note that names the holder: {second}"
    );
    assert!(
        !second["session"]["claim"]["note"]
            .as_str()
            .is_some_and(|note| note.contains("is now abandoned")),
        "the note does not call a holder abandoned that is still active: {second}"
    );
}

/// **A holder keeps the claimed role when only another role of its own was
/// released.** The release of `dev-review` lands and the release of the claimed
/// `dev-dispatch` fails, so the claimant is refused and the holder is not closed
/// as displaced: it still holds what the claimant asked for. The case before it is
/// the pair, where the claimed role is the one that moves.
#[tokio::test]
async fn a_holder_that_kept_the_claimed_role_is_not_closed_when_another_role_moved() {
    let (healthy, blind) = healthy_and_down(Down::RoleReleaseOnly("dev-dispatch"));
    make_bot(&healthy, "gamma").await;

    let first = claiming(&healthy, "gamma", "dev-dispatch").await;
    let first_sid = sid_of(&first).expect("a handle");
    let more = claiming_more(&healthy, "gamma", &first_sid, "dev-review").await;
    assert_eq!(more["session"]["claim"]["status"], "taken", "{more}");

    let second = claiming_at_the_operators_word(&blind, "gamma", "dev-dispatch").await;
    assert_eq!(
        second["session"]["claim"]["status"], "refused",
        "the claimed role did not move, so the claim is refused: {second}"
    );
    assert_eq!(second["session"]["claim"]["wrote"], true, "{second}");
    assert_eq!(
        second["session"]["claim"]["refusal_code"], "HandleDeclined",
        "{second}"
    );
    assert_eq!(
        second["session"]["claim"]["released_roles"],
        serde_json::json!(["role:dev-review"]),
        "{second}"
    );
    assert!(
        second["session"]["claim"].get("abandoned_run").is_none(),
        "{second}"
    );
    let still = journalled(&healthy, &first_sid).await;
    assert_ne!(
        still["status"], "blocked",
        "the holder still holds the claimed role and was closed as displaced: {still}"
    );
}

#[tokio::test]
async fn s3_a_refused_takeover_reports_the_roles_and_run_it_changed() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
    };
    let healthy = with_sessions();
    make_bot(&healthy, "gamma").await;
    let first = claiming(&healthy, "gamma", "dev-dispatch").await;
    assert_eq!(first["session"]["claim"]["status"], "taken", "{first}");
    let first_sid = sid_of(&first).expect("the holder's key");
    let first_run = run_of(&first).expect("the holder's run");
    let winner = boot_new(&healthy, "gamma", None).await;
    let winner_run = run_of(&winner).expect("the concurrent run");
    let won = Arc::new(AtomicBool::new(false));
    // Before each write of the claim, until the takeover has closed the holder and released its
    // role: the concurrent claim then wins the released role ahead of the claim's retry.
    let writes = healthy.writes.clone().with_before_write({
        let healthy = healthy.clone();
        let won = won.clone();
        let first_run = first_run.clone();
        let winner_run = winner_run.clone();
        move || {
            let healthy = healthy.clone();
            let won = won.clone();
            let first_run = first_run.clone();
            let winner_run = winner_run.clone();
            async move {
                if won.load(SeqCst) {
                    return;
                }
                let closed = crate::session::probes::runs_of(&healthy, "bot:gamma")
                    .into_iter()
                    .any(|run| {
                        run.sid.as_deref() == Some(first_run.as_str())
                            && run.state == SessionState::Abandoned
                    });
                if !closed {
                    return;
                }
                let role = EntityId("role:dev-dispatch".into());
                let fields = healthy
                    .reads
                    .fields(&role)
                    .expect("the actual released role");
                if fields
                    .get("holder")
                    .is_some_and(|holder| !holder.is_empty())
                {
                    return;
                }
                if won.swap(true, SeqCst) {
                    return;
                }
                let now = healthy.clock().now();
                healthy
                    .write_role_keys(
                        &EntityId("bot:gamma".into()),
                        "dev-dispatch",
                        crate::session::role_write::RoleWrite::Claim {
                            claimant: &winner_run,
                            now,
                            agent: None,
                            runs_agent: None,
                        },
                        healthy.clock().today_in(&jiff::tz::TimeZone::UTC),
                    )
                    .await
                    .expect("the concurrent claim wins the real released role");
            }
        }
    });
    let claimant = healthy.clone().with_writes(writes);
    let second = claiming_at_the_operators_word(&claimant, "gamma", "dev-dispatch").await;
    assert!(
        won.load(SeqCst),
        "the takeover must reach the concurrent winner"
    );
    let held = healthy
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .unwrap();
    assert_eq!(held.get("holder"), Some(&winner_run), "{held:?}");
    assert_eq!(second["session"]["claim"]["status"], "refused", "{second}");
    assert_eq!(second["session"]["claim"]["holder"], winner_run, "{second}");
    let old = journalled(&healthy, &first_sid).await;
    assert_eq!(
        old["status"], "blocked",
        "the original holder was closed: {old}"
    );
    let claim = &second["session"]["claim"];
    assert_eq!(
        claim["wrote"], true,
        "a refused retry must account for its takeover writes: {second}"
    );
    assert_eq!(claim["refusal_code"], "HandleDeclined", "{second}");
    assert_eq!(
        claim["released_roles"],
        serde_json::json!(["role:dev-dispatch"]),
        "{second}"
    );
    assert_eq!(claim["abandoned_run"], first_run, "{second}");
}

/// A claim of the released role meets the caller's typed conflict; other writes land.
struct ConflictsRoleClaim {
    inner: std::sync::Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    hits: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl jojobot_domain::log::projection::FamilyLender for ConflictsRoleClaim {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(self.inner.as_ref(), read)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::projection::FamilyPort for ConflictsRoleClaim {
    async fn settle(&self) -> Result<(), jojobot_domain::log::LogError> {
        self.inner.settle().await
    }

    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }

    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        members: Vec<jojobot_domain::log::projection::Member>,
        at: jiff::Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        use jojobot_domain::log::claims::{ClaimEvent, FieldValue};

        let mut retry = false;
        for member in &members {
            if let jojobot_domain::log::projection::Member::Claims(event) = member
                && let ClaimEvent::FieldWritten {
                    subject,
                    key,
                    write: FieldValue::Set(holder),
                    ..
                } = &event.payload
                && key.0 == jojobot_domain::session::ROLE_HOLDER
                && !holder.is_empty()
            {
                jojobot_domain::log::projection::FamilyLender::lend_claims(
                    self.inner.as_ref(),
                    &mut |state| {
                        retry |= state
                            .handle(subject)
                            .is_some_and(|handle| handle.as_str() == "role:dev-dispatch");
                    },
                );
            }
        }
        if retry {
            self.hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if let Some((reservation, _)) = receipt {
                reservation.failed();
            }
            return Err(jojobot_domain::log::LogError::Conflict);
        }
        self.inner.submit(receipt, members, at).await
    }
}

#[tokio::test]
async fn s3_a_conflicted_takeover_reports_the_roles_and_run_it_changed() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    };

    let world = Served::bare();
    let healthy = handler_on(&world);
    make_bot(&healthy, "gamma").await;
    let first = claiming(&healthy, "gamma", "dev-dispatch").await;
    assert_eq!(first["session"]["claim"]["status"], "taken", "{first}");
    let first_sid = sid_of(&first).expect("the holder's key");
    let first_run = run_of(&first).expect("the holder's run");
    let args = claim_args_at_the_operators_word(&healthy, "gamma", "dev-dispatch").await;
    let hits = Arc::new(AtomicUsize::new(0));
    let conflicting_world = world.over({
        let hits = hits.clone();
        move |inner| Arc::new(ConflictsRoleClaim { inner, hits })
    });
    let conflicting = healthy
        .clone()
        .with_writes(conflicting_world.writes.clone());
    let second = json_of(
        &conflicting
            .call("start_here", args)
            .await
            .expect("the boot reports the conflict"),
    );
    let claim = &second["session"]["claim"];
    assert!(
        hits.load(SeqCst) > 0,
        "the retry reaches the typed conflict"
    );
    assert_eq!(claim["status"], "conflict", "{second}");
    assert_eq!(claim["fix_by"], "retry", "{second}");
    let fields = healthy
        .reads
        .fields(&EntityId("role:dev-dispatch".into()))
        .expect("the released role remains readable");
    assert!(
        fields.get("holder").is_none_or(String::is_empty),
        "{fields:?}"
    );
    assert!(
        crate::session::probes::runs_of(&healthy, "bot:gamma")
            .iter()
            .any(|run| run.sid.as_deref() == Some(first_run.as_str())
                && run.state == SessionState::Abandoned),
        "the takeover closed the original holder"
    );
    let old = journalled(&healthy, &first_sid).await;
    assert_eq!(old["status"], "blocked", "{old}");
    assert_eq!(
        claim["wrote"], true,
        "a conflicted retry must account for its takeover writes: {second}"
    );
    assert_eq!(
        claim["released_roles"],
        serde_json::json!(["role:dev-dispatch"]),
        "{second}"
    );
    assert_eq!(claim["abandoned_run"], first_run, "{second}");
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
    let bot = jojobot_domain::memory::EntityId("bot:gamma".into());
    jojobot
        .write_role_keys(
            &bot,
            "dev-dispatch",
            crate::session::role_write::RoleWrite::Claim {
                claimant: &quiet.0,
                now: jojobot.clock().now(),
                agent: None,
                runs_agent: None,
            },
            jojobot.clock().today_in(&jiff::tz::TimeZone::UTC),
        )
        .await
        .expect("the quiet run holds the role");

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
    jojobot
        .write_role_keys(
            &EntityId("bot:gamma".into()),
            "dev-dispatch",
            crate::session::role_write::RoleWrite::Claim {
                claimant: "t999",
                now: jojobot.clock().now(),
                agent: None,
                runs_agent: None,
            },
            jojobot.clock().today_in(&jiff::tz::TimeZone::UTC),
        )
        .await
        .expect("the holder is written");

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
    jojobot
        .write_role_keys(
            &EntityId("bot:gamma".into()),
            "dev-dispatch",
            crate::session::role_write::RoleWrite::Claim {
                claimant: &quiet.0,
                now: jojobot.clock().now(),
                agent: None,
                runs_agent: None,
            },
            jojobot.clock().today_in(&jiff::tz::TimeZone::UTC),
        )
        .await
        .expect("the quiet run holds the role");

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
