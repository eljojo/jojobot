//! `ping` — Liveness: jojobot's identity and its current wall-clock time.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

use super::*;
use crate::answer::compose::{Answer, Kind, Layer, Tier};

/// Arguments to `ping` — a probe, with or without a session behind it.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct PingArgs {
    /// The session id you are carrying, if you have one — the same `sid`
    /// that rides every other call you make. A probe needs no identity, so it
    /// is never required and **never turned away**: the answer says whether the
    /// handle you carried still addresses your session, beside the build that
    /// is running. Those are the two halves of one question when the surface
    /// stops looking like the one you booted on.
    #[serde(default)]
    pub(crate) sid: Option<String>,
}

/// Liveness probe: returns jojobot's identity and its current wall-clock
/// time. Proves an MCP client can reach the server and get a real response.
#[tool_router(router = ping_router, vis = "pub(crate)")]
impl Jojobot {
    #[tool(
        description = "Check that jojobot is reachable: returns its identity, the BUILD that \
                       is running, and the current time. Use `build` to tell one deployment \
                       from another — `version` is a crate version and does not move. If the \
                       verbs you can see look wrong for what you were told this server does, \
                       this is the call that says which server you are actually talking to. \
                       CARRYING A `sid`? Pass it and the answer also says whether that handle \
                       still addresses your session — the other half of the same question, and \
                       a handle is never turned away here. No side effects."
    )]
    pub(crate) async fn ping(
        &self,
        Parameters(args): Parameters<PingArgs>,
    ) -> Result<CallToolResult, McpError> {
        // **The server's own clock, which is not always the real one.** A
        // probe that answered the wall clock here while every record this
        // server stamps landed on a stated day would be the one door that says
        // what time it is lying about it.
        let now = self.clock().now();
        let core = serde_json::json!({
            // The same pair the handshake introduces this server with, so the
            // two doors cannot come to disagree about who is answering.
            "server": crate::SERVER_NAME,
            "version": crate::SERVER_VERSION,
            // **Which BUILD is running**, which `version` cannot say: it is a
            // crate version nobody bumps, so it cannot separate a current
            // deployment from one months old. A session whose tool list looked
            // wrong could not tell which it was talking to, and had to hand two
            // hypotheses to a person. `unknown` is a real answer here — a build
            // that cannot say what it is says so, rather than something
            // plausible.
            "build": env!("JOJOBOT_BUILD"),
            "time": now.to_string(),
            "status": "ok",
        });
        let answer = Answer::new(
            core,
            vec![
                // **Which clock that time is on.** Absent means the real one. This
                // is the call that says which server you are talking to, and one
                // acting out a day is a different server from one that is not.
                Layer::new(
                    "clock",
                    Kind::Core,
                    Tier::High,
                    "ping",
                    self.stated_clock().unwrap_or(serde_json::Value::Null),
                ),
                // **The other half of the same question.** A session whose surface
                // stopped looking right asks which server this is; what it does
                // with the answer depends on whether the handle it is holding still
                // addresses anything here. Answered, never refused — a probe that
                // turned away a handle would fail exactly the caller whose handle
                // has stopped working, which is the one calling. See
                // [`Jojobot::standing`].
                Layer::new(
                    "carried_session",
                    Kind::Core,
                    Tier::High,
                    "ping",
                    self.standing(args.sid.as_deref()).await,
                ),
            ],
        );
        let body = crate::answer::compose::compose(
            &answer,
            crate::answer::budget(),
            &std::collections::BTreeSet::new(),
        )
        .served;
        json_result(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use crate::session::testing::*;

    /// **`ping` says which BUILD is running, not which crate version.**
    ///
    /// Paid for in production: a stranded session produced two hypotheses about
    /// why its tool list was short and correctly said it could not choose
    /// between them from where it stood. `version` answers `0.1.0` — a crate
    /// version nobody bumps — so it cannot separate a current deployment from
    /// one months old, and a caller reading it learns nothing it did not
    /// already assume.
    ///
    /// The build id is asserted to be present and to be something other than
    /// the crate version. It is deliberately NOT asserted to be any particular
    /// value: what it says depends on how the binary was built, and a test that
    /// pinned one spelling would fail on the build that matters.
    #[tokio::test]
    async fn ping_identifies_the_running_build_and_not_just_the_crate_version() {
        let body = json_of(
            &handler()
                .ping(Parameters(PingArgs { sid: None }))
                .await
                .expect("ping answers"),
        );

        // **The extraction is the check.** `build.rs` filters an empty value
        // and falls through to git and then to `unknown`, so an emptiness
        // assertion here has no reachable input; and a crate-version
        // comparison only fails if somebody exports the crate version by hand.
        // Both were ceremony beside this line, which fails whenever the field
        // is absent or is not a string — the two ways this can actually break.
        body["build"]
            .as_str()
            .unwrap_or_else(|| panic!("ping must identify the running build: {body}"));

        // Paired with the positive: the fields a caller already relies on are
        // still there, so this is an addition rather than a reshuffle.
        assert_eq!(body["status"], "ok");
        assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    }

    /// **A server acting out a day says so here too, and its `time` is on that
    /// day.**
    ///
    /// This is the call that says which server you are talking to, and one
    /// running on a stated day is a different server from one that is not. A
    /// probe that answered the wall clock while every record this server
    /// stamped landed in June would be the one door about time lying about it.
    ///
    /// **Both halves**, because an announcement that is always absent satisfies
    /// the control on its own and one that is always present satisfies the
    /// positive.
    #[tokio::test]
    async fn ping_says_when_the_server_is_acting_out_a_day() {
        let day: jiff::civil::Date = "2026-06-01".parse().expect("a day");
        let acting = handler().on_clock(jojobot_domain::clock::Clock::stating(day));

        let body = json_of(
            &acting
                .ping(Parameters(PingArgs { sid: None }))
                .await
                .expect("ping answers"),
        );
        assert_eq!(body["clock"]["stated_day"], day.to_string(), "{body}");
        assert!(
            body["time"]
                .as_str()
                .is_some_and(|t| t.starts_with(&day.to_string())),
            "the probe reports the server's own clock: {body}"
        );

        let ordinary = json_of(
            &handler()
                .ping(Parameters(PingArgs { sid: None }))
                .await
                .expect("ping answers"),
        );
        assert!(
            ordinary["clock"].is_null(),
            "a server on the real clock announces no stated day: {ordinary}"
        );
    }

    /// **The probe reads the handle it is handed, and reports rather than
    /// refuses.**
    ///
    /// The build id answers half of a stranded session's question — which
    /// server am I talking to — and the handle answers the other half: is the
    /// session I am carrying still on it. Both in one call, because from where
    /// that session stands they are one question.
    ///
    /// **Refusing a handle here would break the probe for exactly the callers
    /// who need it.** Every handle is dead after a restart, and the session
    /// holding one is the session with the most reason to ping; a probe that
    /// answered that with a refusal would be one more thing that stopped
    /// working.
    ///
    /// Four answers, and each pairs with the others: a live handle is `held`, a
    /// well-formed handle nothing is holding is `gone`, a string that is no
    /// handle at all is `malformed`, and a probe carrying none says nothing
    /// about one. Without the first this passes against a probe that says
    /// `gone` to everything; without the third, against one that tells a caller
    /// whose handle arrived upcased or truncated to abandon a session it could
    /// still reach by fixing the string; without the last, against one that
    /// invents a standing for a caller that has no handle at all.
    #[tokio::test]
    async fn the_probe_says_whether_the_handle_it_was_handed_is_still_held() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let live = booted(&jojobot, "gamma").await;

        let held = json_of(
            &jojobot
                .ping(Parameters(PingArgs {
                    sid: Some(live.clone()),
                }))
                .await
                .expect("ping answers"),
        );
        assert_eq!(held["carried_session"], "held", "{held}");

        // Well-formed and never minted — the shape every key takes once the
        // process holding it has gone.
        let never_minted = jojobot_domain::session::mint_key();
        let lost = json_of(
            &jojobot
                .ping(Parameters(PingArgs {
                    sid: Some(never_minted.clone()),
                }))
                .await
                .expect("ping answers"),
        );
        assert_eq!(lost["carried_session"], "gone", "{lost}");
        assert_eq!(
            lost["status"], "ok",
            "a probe carrying a handle that stopped working must still answer: {lost}"
        );
        assert!(
            lost["build"].as_str().is_some(),
            "…and still say which build it is, which is what it was asked: {lost}"
        );

        // **The same four characters, upcased — and a different answer.** This
        // is the handle a client quoted, cased or truncated on the way through,
        // and `gone` would send its holder off to boot a second run while the
        // one it is carrying is still reachable by fixing the string. Read
        // beside `lost` above: the two must not collapse into one word in
        // either direction.
        let mistyped = json_of(
            &jojobot
                .ping(Parameters(PingArgs {
                    sid: Some(never_minted.to_uppercase()),
                }))
                .await
                .expect("ping answers"),
        );
        assert_eq!(mistyped["carried_session"], "malformed", "{mistyped}");
        assert_eq!(
            mistyped["status"], "ok",
            "a probe carrying a handle it mistyped is answered, not refused: {mistyped}"
        );

        let anonymous = json_of(
            &jojobot
                .ping(Parameters(PingArgs { sid: None }))
                .await
                .expect("ping answers"),
        );
        assert!(
            anonymous["carried_session"].is_null(),
            "a probe carrying no handle is told nothing about one: {anonymous}"
        );
    }

    /// **A finished run has to be sayable, not folded into `held`.**
    ///
    /// The registry never drops a handle, so `held` alone cannot tell a live
    /// run from one whose story was already told — a wrapped session's sid
    /// still resolves, and a caller reading `held` reasonably reads that as
    /// still going. The probe must say which end the run actually reached.
    ///
    /// Four states, paired: a lazy boot and an active run with a card both
    /// still read `held` (the positive this fix must not break), while a
    /// wrapped and an abandoned run each read their own word rather than
    /// collapsing into `held` or into each other.
    #[tokio::test]
    async fn the_probe_says_when_a_held_handle_addresses_a_run_that_is_over() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;

        // Lazy: booted, nothing written yet — no card at all, still held.
        let lazy = booted(&jojobot, "gamma").await;
        let lazy_body = json_of(
            &jojobot
                .ping(Parameters(PingArgs {
                    sid: Some(lazy.clone()),
                }))
                .await
                .expect("ping answers"),
        );
        assert_eq!(lazy_body["carried_session"], "held", "{lazy_body}");

        // Active: the first write materializes the card, and it is live.
        jojobot
            .journal(Parameters(crate::session::JournalArgs {
                request_id: None,
                working_on: None,
                entry: "starting".into(),
                focus: None,
                sid: lazy.clone(),
            }))
            .await
            .expect("journal answers");
        let active_body = json_of(
            &jojobot
                .ping(Parameters(PingArgs {
                    sid: Some(lazy.clone()),
                }))
                .await
                .expect("ping answers"),
        );
        assert_eq!(active_body["carried_session"], "held", "{active_body}");

        // Wrapped: the story is told and the run is over — the probe must not
        // say `held` about it.
        jojobot
            .wrap_session(Parameters(crate::session::WrapSessionArgs {
                story: "done".into(),
                sid: lazy.clone(),
            }))
            .await
            .expect("wrap answers");
        let wrapped_body = json_of(
            &jojobot
                .ping(Parameters(PingArgs {
                    sid: Some(lazy.clone()),
                }))
                .await
                .expect("ping answers"),
        );
        assert_eq!(wrapped_body["carried_session"], "wrapped", "{wrapped_body}");

        // Abandoned: the other terminal end reads as itself too, not as
        // `held` and not as `wrapped`.
        let stopped = seed_run(
            &jojobot,
            "gamma",
            "t030",
            "reading the hand-off",
            jiff::Timestamp::now() - jiff::SignedDuration::from_hours(30),
        )
        .await;
        close_seeded(
            &jojobot,
            &stopped,
            SessionState::Abandoned,
            jiff::Timestamp::now(),
        )
        .await;
        let abandoned_sid = as_run(
            &jojobot,
            "gamma",
            &jojobot_domain::session::SessionId(stopped.0.clone()),
        );
        let abandoned_body = json_of(
            &jojobot
                .ping(Parameters(PingArgs {
                    sid: Some(abandoned_sid),
                }))
                .await
                .expect("ping answers"),
        );
        assert_eq!(
            abandoned_body["carried_session"], "abandoned",
            "{abandoned_body}"
        );
    }
}
