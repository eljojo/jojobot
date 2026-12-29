//! **A skill fetched by a session that names its own bot.**
//!
//! A fetch starts no session, so a call that asks for a skill and a bot at once
//! would hand back a body and no handle. That reason does not hold when the call
//! carries the `sid` of a live run of that same bot: the caller is already booted
//! and has its handle. A booted session names its bot beside the skill as a
//! matter of course, so the door serves the skill then and refuses every other
//! pairing.

use super::*;

/// **The boot arguments a fetch would drop**, as the names a caller sent them
/// under. A fetch answers before the boot and touches no run, so none of these
/// can act beside it. `sid` and `bot` are not here: `sid` is read, and `bot`
/// has its own rule.
pub(crate) fn dropped_by_a_fetch(args: &OrientArgs, what: &str) -> Vec<&'static str> {
    [
        ("resume", args.resume.is_some()),
        ("claim", args.claim.is_some()),
        ("agent", args.agent.is_some()),
        ("ask_for_code", args.ask_for_code.is_some()),
        ("challenge", args.challenge.is_some()),
        ("code", args.code.is_some()),
        ("offer_code", args.offer_code.is_some()),
        ("timezone", args.timezone.is_some()),
        ("today", args.today.is_some()),
        ("brief", args.brief.is_some()),
        ("request_id", args.request_id.is_some()),
        // A skill is answered first, so a section beside it is a second fetch.
        (
            "section",
            what == "a skill"
                && args
                    .section
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty()),
        ),
    ]
    .into_iter()
    .filter_map(|(name, sent)| sent.then_some(name))
    .collect()
}

/// **The one refusal for a fetch that carries more than itself**, naming each argument. The
/// whole call is refused, because serving the body would leave the caller believing the rest had
/// happened. A report that the context was compacted is one of them: a fetch starts nothing, so
/// the run would go on believing the server had forgotten what it was taught and shown.
pub(crate) fn fetch_refusal(args: &OrientArgs, what: &str, bot_dropped: bool) -> Option<Answer> {
    let mut dropped = dropped_by_a_fetch(args, what);
    if bot_dropped {
        dropped.push("bot");
    }
    if args.compacted == Some(true) {
        dropped.push("compacted");
    }
    if dropped.is_empty() {
        return None;
    }
    let ticked = |names: &[&str]| {
        names
            .iter()
            .map(|name| format!("`{name}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let named = ticked(&dropped);
    let mut how = format!(
        "reading {what} and acting on {named} are two calls: a fetch touches no run, so \
         honouring {named} here would drop it in silence. Nothing was read and nothing was done. \
         Call start_here again without {named} to read."
    );
    // The way back for what was left out, and for nothing the call did not send.
    if dropped.contains(&"section") {
        how.push_str(" `section` is a second fetch: ask for it in a call of its own.");
    }
    let booting: Vec<&str> = dropped
        .iter()
        .copied()
        .filter(|name| !["section", "compacted"].contains(name))
        .collect();
    if !booting.is_empty() {
        how.push_str(&format!(
            " A boot takes {} in a call with no fetch.",
            ticked(&booting)
        ));
    }
    if dropped.contains(&"compacted") {
        how.push_str(" A compaction report takes `compacted` and your `sid`, with no fetch.");
    }
    if bot_dropped {
        how.push_str(match what {
            "a skill" => " A booted session can send `skill`, `bot` and its own `sid` together.",
            _ => " A section takes your `sid` beside it, and no `bot`.",
        });
    }
    Some(misused(how))
}

impl Jojobot {
    /// **Whether `bot` may stand beside a skill**: it may when `sid` opens a live run of that
    /// bot. The run is resolved by [`Jojobot::caller`], the one place a key becomes a run (rule
    /// 498). A key that stopped opening its run gets that key's own refusal, and a run that
    /// stopped without wrapping is named. No key and another bot's run are `false`. `carried` is
    /// [`Jojobot::standing`] of the same key.
    pub(crate) fn skill_beside_bot(
        &self,
        bot: &EntityId,
        sid: Option<&str>,
        carried: &serde_json::Value,
    ) -> Result<bool, Answer> {
        match self.caller(sid)? {
            Some(caller) if caller.bot == *bot => {
                if carried == "held" {
                    return Ok(true);
                }
                Err(misused(format!(
                    "that run is {}, not live, so a skill is not served beside it. Resume it \
                     with start_here, `bot` and `resume` set to {}, then fetch.",
                    carried.as_str().unwrap_or("not live"),
                    caller.sid.as_str(),
                )))
            }
            _ => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use crate::session::testing::with_sessions;
    use serde_json::json;

    async fn fetch(jojobot: &Jojobot, bot: &str, sid: Option<String>) -> serde_json::Value {
        fetch_with(jojobot, Some(bot), sid, |_| {}).await
    }

    /// A skill fetch whose other arguments the case sets.
    async fn fetch_with(
        jojobot: &Jojobot,
        bot: Option<&str>,
        sid: Option<String>,
        set: impl FnOnce(&mut serde_json::Value),
    ) -> serde_json::Value {
        let mut args = json!({"bot": bot,"skill": "evidence","sid": sid});
        set(&mut args);
        json_of(
            &jojobot
                .call("start_here", args)
                .await
                .expect("start_here ok"),
        )
    }

    fn assert_refused(body: &serde_json::Value) {
        assert_eq!(body["status"], "blocked", "{body}");
        assert!(body.get("skill").is_none(), "no body is served: {body}");
    }

    /// **The booted session gets the skill** when it names its own bot beside
    /// its own key, and the fetch begins nothing.
    #[tokio::test]
    async fn a_live_session_fetches_a_skill_beside_its_own_bot() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let live = booted(&jojobot, "gamma").await;

        let fetched = fetch(&jojobot, "gamma", Some(live)).await;

        assert!(
            fetched["skill"]["body"]
                .as_str()
                .is_some_and(|body| !body.is_empty()),
            "{fetched}"
        );
        assert_eq!(fetched["carried_session"], "held", "{fetched}");
        assert!(
            crate::session::probes::runs_of(&jojobot, "bot:gamma").is_empty(),
            "a fetch is a read: it begins nothing"
        );
    }

    /// A handler with two booted bots, after proving the positive the refusals
    /// rest on: the first bot's own key fetches its skill.
    async fn two_bots() -> (Jojobot, String, String) {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;
        let gamma = booted(&jojobot, "gamma").await;
        let delta = booted(&jojobot, "delta").await;
        assert!(
            fetch(&jojobot, "gamma", Some(gamma.clone())).await["skill"]["body"].is_string(),
            "the positive the refusals rest on"
        );
        (jojobot, gamma, delta)
    }

    #[tokio::test]
    async fn a_skill_beside_a_bot_with_no_key_is_refused() {
        let (jojobot, _, _) = two_bots().await;
        assert_refused(&fetch(&jojobot, "gamma", None).await);
    }

    #[tokio::test]
    async fn a_skill_beside_a_bot_with_the_key_of_another_bots_run_is_refused() {
        let (jojobot, _, delta) = two_bots().await;
        assert_refused(&fetch(&jojobot, "gamma", Some(delta)).await);
    }

    #[tokio::test]
    async fn a_skill_beside_a_bot_with_the_key_of_a_wrapped_run_is_refused() {
        let (jojobot, _, _) = two_bots().await;
        let finished = booted(&jojobot, "gamma").await;
        jojobot
            .call(
                "wrap_session",
                json!({"story": "done","sid": finished.clone()}),
            )
            .await
            .expect("wrap ok");
        assert_refused(&fetch(&jojobot, "gamma", Some(finished)).await);
    }

    #[tokio::test]
    async fn a_skill_beside_a_bot_with_a_key_jojobot_never_held_is_refused() {
        let (jojobot, _, _) = two_bots().await;
        let unknown = format!("sk-{}", "a".repeat(26));
        assert_refused(&fetch(&jojobot, "gamma", Some(unknown)).await);
    }

    /// One boot argument per class, each set to a value that would act if the
    /// call booted.
    type Set = Box<dyn Fn(&mut serde_json::Value)>;

    fn dropped_classes() -> Vec<(&'static str, Set)> {
        vec![
            ("claim", Box::new(|a| a["claim"] = "role-x".into())),
            ("resume", Box::new(|a| a["resume"] = "new".into())),
            (
                "ask_for_code",
                Box::new(|a| a["ask_for_code"] = true.into()),
            ),
            ("challenge", Box::new(|a| a["challenge"] = "ch-x".into())),
            ("code", Box::new(|a| a["code"] = "123456".into())),
            ("offer_code", Box::new(|a| a["offer_code"] = "oc-x".into())),
            (
                "timezone",
                Box::new(|a| a["timezone"] = "Europe/Paris".into()),
            ),
            ("today", Box::new(|a| a["today"] = "2026-01-02".into())),
            ("brief", Box::new(|a| a["brief"] = true.into())),
            ("request_id", Box::new(|a| a["request_id"] = "req-x".into())),
            ("section", Box::new(|a| a["section"] = "opening".into())),
        ]
    }

    /// **A call never has an argument silently ignored.** A skill beside a live
    /// run's own key serves the skill, and any other boot argument beside it
    /// refuses the whole call and names that argument.
    #[tokio::test]
    async fn a_boot_argument_beside_a_skill_and_a_live_run_is_refused_by_name() {
        let (jojobot, gamma, _) = two_bots().await;
        for (name, set) in dropped_classes() {
            let refused =
                fetch_with(&jojobot, Some("gamma"), Some(gamma.clone()), |a| set(a)).await;
            assert_refused(&refused);
            assert!(
                refused["how_to_proceed"]
                    .as_str()
                    .is_some_and(|how| how.contains(&format!("`{name}`"))),
                "{name} is named: {refused}"
            );
        }
    }

    /// **A blank or false argument counts as sent**, and a zone is named
    /// before it is read. A blank `section` and `compacted: false` do not
    /// count.
    #[tokio::test]
    async fn a_blank_false_or_malformed_argument_beside_a_skill_is_refused_by_name() {
        let (jojobot, gamma, _) = two_bots().await;
        for (name, value) in [
            ("claim", json!("")),
            ("resume", json!("")),
            ("agent", json!("")),
            ("ask_for_code", json!(false)),
            ("challenge", json!("")),
            ("code", json!("")),
            ("offer_code", json!("")),
            ("timezone", json!("")),
            ("timezone", json!("Mars/Base")),
            ("today", json!("")),
            ("brief", json!(false)),
        ] {
            let refused = fetch_with(&jojobot, Some("gamma"), Some(gamma.clone()), |a| {
                a[name] = value.clone()
            })
            .await;
            assert_refused(&refused);
            assert!(
                refused["how_to_proceed"]
                    .as_str()
                    .is_some_and(|how| how.contains(&format!("`{name}`"))),
                "{name} is named: {refused}"
            );
        }
        for (name, value) in [("section", json!("")), ("compacted", json!(false))] {
            let fetched = fetch_with(&jojobot, Some("gamma"), Some(gamma.clone()), |a| {
                a[name] = value.clone()
            })
            .await;
            assert!(fetched["skill"]["body"].is_string(), "{name}: {fetched}");
        }
    }

    /// The same rule with no bot: the argument is dropped just the same.
    #[tokio::test]
    async fn a_boot_argument_beside_a_skill_with_no_bot_is_refused_by_name() {
        let (jojobot, _, _) = two_bots().await;
        for (name, set) in dropped_classes() {
            if name == "resume" {
                continue; // refused earlier as a resume with no bot
            }
            let refused = fetch_with(&jojobot, None, None, |a| set(a)).await;
            assert_refused(&refused);
            assert!(
                refused["how_to_proceed"]
                    .as_str()
                    .is_some_and(|how| how.contains(&format!("`{name}`"))),
                "{name} is named: {refused}"
            );
        }
    }

    /// The same rule for a section, which also touches no run.
    #[tokio::test]
    async fn a_boot_argument_beside_a_section_is_refused_by_name() {
        let (jojobot, _, _) = two_bots().await;
        for (name, set) in dropped_classes() {
            if name == "resume" || name == "section" {
                continue;
            }
            let refused = fetch_with(&jojobot, None, None, |a| {
                a["skill"] = serde_json::Value::Null;
                a["section"] = "opening".into();
                set(a)
            })
            .await;
            assert_refused(&refused);
            assert!(
                refused["how_to_proceed"]
                    .as_str()
                    .is_some_and(|how| how.contains(&format!("`{name}`"))),
                "{name} is named: {refused}"
            );
        }
    }

    /// **A key that stopped opening its run is told why**, as every other verb
    /// tells it, and not sent to "two calls".
    #[tokio::test]
    async fn a_skill_beside_a_bot_with_a_retired_key_gets_the_keys_own_refusal() {
        let (jojobot, _, _) = two_bots().await;
        let finished = booted(&jojobot, "gamma").await;
        jojobot
            .call(
                "wrap_session",
                json!({"story": "done","sid": finished.clone()}),
            )
            .await
            .expect("wrap ok");
        let own = match jojobot.caller(Some(&finished)) {
            Err(refusal) => json_of(&refusal),
            Ok(_) => panic!("a wrapped run's key opens nothing"),
        };
        let refused = fetch(&jojobot, "gamma", Some(finished)).await;
        assert_eq!(refused, own);
    }

    /// **An abandoned run is not a live run.** Its key still opens it, but the
    /// door that serves a skill beside a bot serves a live one only.
    #[tokio::test]
    async fn a_skill_beside_a_bot_with_the_key_of_an_abandoned_run_is_refused() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        let live = booted(&jojobot, "gamma").await;
        crate::session::testing::journal_entry(&jojobot, &live, "a beat").await;
        assert!(
            fetch(&jojobot, "gamma", Some(live.clone())).await["skill"]["body"].is_string(),
            "the positive the refusal rests on"
        );
        let card = jojobot
            .run_opened(&live)
            .and_then(|held| held.card)
            .expect("the run has a card");
        crate::session::testing::close_seeded(
            &jojobot,
            &jojobot_domain::log::RunId(card.as_str().to_string()),
            jojobot_domain::session::SessionState::Abandoned,
            jiff::Timestamp::now(),
        )
        .await;
        assert_refused(&fetch(&jojobot, "gamma", Some(live)).await);
    }

    /// **A refusal names only what the call sent and the way back for it.** Two
    /// fetches in one call are told nothing about a boot.
    #[tokio::test]
    async fn a_section_beside_a_skill_is_not_told_how_to_boot() {
        let (jojobot, _, _) = two_bots().await;
        let refused = fetch_with(&jojobot, None, None, |a| a["section"] = "opening".into()).await;
        assert_refused(&refused);
        let how = refused["how_to_proceed"].as_str().expect("how");
        assert!(how.contains("`section`"), "{how}");
        assert!(!how.contains("`bot`"), "{how}");
        assert!(!how.contains("`compacted`"), "{how}");
    }

    /// **A section takes a live session's `sid` and no `bot`**, so the refusal of
    /// a bot beside it offers the `sid`, and that call is served.
    #[tokio::test]
    async fn a_bot_beside_a_section_is_told_the_sid_may_stay() {
        let (jojobot, gamma, _) = two_bots().await;
        let section = |a: &mut serde_json::Value| {
            a["skill"] = serde_json::Value::Null;
            a["section"] = "opening".into();
        };
        let refused = fetch_with(&jojobot, Some("gamma"), Some(gamma.clone()), section).await;
        assert_refused(&refused);
        let how = refused["how_to_proceed"].as_str().expect("how");
        assert!(how.contains("`sid`"), "{how}");
        assert!(!how.contains("`skill`"), "{how}");

        let retried = fetch_with(&jojobot, None, Some(gamma), section).await;
        assert!(retried["section"]["body"].is_string(), "{retried}");
    }
}
