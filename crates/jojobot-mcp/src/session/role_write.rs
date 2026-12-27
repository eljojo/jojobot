//! **Who may act on a role object**: the bot it is filed under, and the bots that head the chart.
//! The lease on a role is one decision of the domain ([`jojobot_domain::log::claims::turn`]).

use jojobot_domain::log::claims::turn::chart_heads;
use jojobot_domain::memory::{EntityId, EntityKind, MemoryError};

use crate::Jojobot;

impl Jojobot {
    /// The bots that head the chart: each has somebody below it and nobody above.
    pub(crate) async fn live_chart_heads(&self) -> Result<Vec<EntityId>, MemoryError> {
        self.reads.over(|view| chart_heads(view.claims))?
    }

    /// **Refuse an act on a role object to a bot that may not do it.** Only the
    /// bot the object is a child of, its owner, and the bots heading the chart
    /// may archive it, restore it, move it to another bot or merge it. Without
    /// this, any of those hands the name to somebody else, and any bot could
    /// take another's role object and claim the role itself. `act` is said back
    /// in the refusal. `None` lets the call go on: the handle is not a role
    /// object, or the caller may.
    ///
    /// **A read that fails refuses**, because a check that could not be made is
    /// not a licence.
    pub(crate) async fn refuse_a_stranger_the_role_object(
        &self,
        by: &EntityId,
        handle: &EntityId,
        act: &str,
    ) -> Option<crate::Answer> {
        if handle.kind() != Some(EntityKind::ROLE) {
            return None;
        }
        let read = async {
            let parent = self
                .reads
                .list_entities(Some(EntityKind::ROLE))?
                .into_iter()
                .find(|entity| &entity.id == handle)
                .map(|entity| entity.parent);
            let Some(parent) = parent else {
                return Ok::<_, MemoryError>(None);
            };
            if parent.as_ref() == Some(by) {
                return Ok(None);
            }
            let heads = self.live_chart_heads().await?;
            if heads.contains(by) {
                return Ok(None);
            }
            Ok(Some((parent, heads)))
        }
        .await;
        match read {
            Ok(None) => None,
            Ok(Some((owner, heads))) => {
                let mut may: Vec<String> = owner.iter().map(|o| o.to_string()).collect();
                may.extend(heads.iter().map(|h| h.to_string()));
                // With no owner and no chart head nobody can act, so no change
                // to the call helps and the decision is a person's.
                if may.is_empty() {
                    return Some(crate::caller::handle_declined(
                        handle.as_str(),
                        crate::answer::WayForward::person(format!(
                            "This role object has no parent and the chart has no head, so no \
                             bot may {act}. A person has to decide. Nothing was written."
                        )),
                    ));
                }
                Some(crate::caller::handle_declined(
                    handle.as_str(),
                    format!(
                        "Only the bot this role object belongs to or a bot heading the chart may \
                         {act}: {}. Nothing was written.",
                        may.join(", ")
                    ),
                ))
            }
            Err(e) => {
                tracing::warn!(error = %e, %handle, "who may act on a role object could not be read");
                // **A read that failed decided nothing**, so it is the store's
                // failure and not a refusal of the caller: it wears the word a
                // memory-store failure wears, which is `retry`.
                Some(crate::caller::handle_declined(
                    handle.as_str(),
                    crate::answer::WayForward::memory_store_failure(
                        "Who may act on this role object could not be read just now, so \
                         nothing was written. Try again in a moment.",
                    ),
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use crate::harness::*;
    use crate::memory::testing::{capture_args, capture_ok, recall_args};
    use jojobot_domain::memory::NewEntity;
    use jojobot_domain::testing::*;
    use serde_json::json;

    fn boot(bot: &str, claim: Option<&str>) -> serde_json::Value {
        json!({"claim": claim.map(str::to_string),"bot": bot,"resume": "new"})
    }

    async fn booted(jojobot: &Jojobot, bot: &str, claim: Option<&str>) -> serde_json::Value {
        json_of(
            &jojobot
                .call("start_here", boot(bot, claim))
                .await
                .expect("start_here ok"),
        )
    }

    /// **A claim names a role by its bare name or by its handle, and both claim the
    /// same role.** `role:gamma` is the role `gamma`: the answer names the bare
    /// name, the role object is the one the bare name makes, and the run that
    /// claimed by handle holds it. Paired with a claim by the bare name from a
    /// second bot, which is refused for the holder the handle claim made.
    #[tokio::test]
    async fn a_claim_named_by_its_handle_claims_the_same_role_as_its_bare_name() {
        // **The padded spelling is read as the handle**: the claim is trimmed before
        // the kind is dropped.
        for spelling in ["role:gamma", "  role:gamma  "] {
            let jojobot = handler();
            make_bot(&jojobot, "gamma").await;
            make_bot(&jojobot, "delta").await;
            let by_handle = booted(&jojobot, "gamma", Some(spelling)).await;
            let claim = &by_handle["session"]["claim"];
            assert_eq!(claim["status"], "taken", "{spelling:?}: {by_handle}");
            assert_eq!(claim["role"], "gamma", "{spelling:?}: {by_handle}");
            let sid = sid_of(&by_handle).expect("a handle");
            let fields = jojobot
                .reads
                .fields(&EntityId("role:gamma".into()))
                .expect("fields ok");
            assert_eq!(
                fields.get("holder"),
                Some(&run_name(&jojobot, &sid)),
                "the run that claimed by handle holds the role: {spelling:?}: {fields:?}"
            );
            let rival = booted(&jojobot, "delta", Some("gamma")).await;
            assert_ne!(
                rival["session"]["claim"]["status"], "taken",
                "the role is held, whichever spelling took it: {spelling:?}: {rival}"
            );
        }
    }

    /// **A claim whose name builds no role handle is the caller's to change, and
    /// the answer names it.** A name with a space or a capital builds a handle no
    /// store holds. That is a refusal of the claim argument, so the answer wears the
    /// word for it, says which name it could not read, and is not `unavailable`,
    /// which would tell the caller to try again and to call the operator. Paired
    /// with the bare name, which is taken: nothing was held by the refused call.
    #[tokio::test]
    async fn a_claim_name_that_builds_no_role_handle_is_refused_naming_it() {
        // **Each name is read after one leading `role:` is dropped, and the answer
        // names what was left**: a capital and a space; the kind alone, with nothing
        // to drop; and the kind twice, which leaves `role:gamma`, no role name either.
        // The doubled name is built, not written out: the roster check reads a
        // written `role:` followed by a word as a handle of that kind.
        let doubled = format!("{0}{0}gamma", "role:");
        for (name, left) in [
            ("Role:A b", "Role:A b"),
            ("role:", "role:"),
            (doubled.as_str(), "role:gamma"),
        ] {
            let jojobot = handler();
            make_bot(&jojobot, "gamma").await;
            let spelled = booted(&jojobot, "gamma", Some(name)).await;
            let claim = &spelled["session"]["claim"];
            assert_eq!(claim["status"], "refused", "{name}: {spelled}");
            assert_eq!(claim["fix_by"], "change", "{name}: {spelled}");
            assert_eq!(claim["role"], left, "{name}: {spelled}");
            assert!(
                claim["how_to_proceed"]
                    .as_str()
                    .is_some_and(|way| way.contains(left)),
                "the answer names the name it could not read: {name}: {spelled}"
            );
            let bare = booted(&jojobot, "gamma", Some("gamma")).await;
            assert_eq!(
                bare["session"]["claim"]["status"], "taken",
                "nothing was held by the refused call: {name}: {bare}"
            );
        }
    }

    /// **A claim makes the role its own object, a child of the bot, and one read
    /// over the kind answers who holds what.** The positive: the object exists
    /// under the bot with the session as holder and a moment that reads as one.
    /// The reads: the bot's children name it, and a recall of the kind under that
    /// parent returns it with its own keys, and no other bot's role.
    #[tokio::test]
    async fn a_claim_makes_the_role_its_own_object_under_the_bot_and_one_recall_reads_it() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;
        let claimed = booted(&jojobot, "gamma", Some("dev-dispatch")).await;
        assert_eq!(claimed["session"]["claim"]["status"], "taken", "{claimed}");
        let sid = sid_of(&claimed).expect("a handle");
        let other = booted(&jojobot, "delta", Some("pm-seat")).await;
        assert_eq!(other["session"]["claim"]["status"], "taken", "{other}");

        let role = EntityId("role:dev-dispatch".into());
        let children = jojobot
            .reads
            .children(&EntityId("bot:gamma".into()))
            .expect("children ok");
        assert!(children.contains(&role), "{children:?}");
        let fields = jojobot.reads.fields(&role).expect("fields ok");
        assert_eq!(
            fields.get("holder"),
            Some(&run_name(&jojobot, &sid)),
            "{fields:?}"
        );
        assert!(
            fields
                .get("claimed_at")
                .is_some_and(|at| at.parse::<jiff::Timestamp>().is_ok()),
            "the moment reads as one: {fields:?}",
        );

        let under_gamma = json_of(
            &jojobot
                .call(
                    "recall",
                    with_args(
                        recall_args("bot:gamma"),
                        json!({"subject": null,"kind": "role","parent": "bot:gamma","facts": null}),
                    ),
                )
                .await
                .expect("recall ok"),
        );
        let ids: Vec<&str> = under_gamma["objects"]
            .as_array()
            .expect("objects")
            .iter()
            .filter_map(|o| o["id"].as_str())
            .collect();
        assert_eq!(ids, vec!["role:dev-dispatch"], "{under_gamma}");
        assert_eq!(
            under_gamma["objects"][0]["fields"]["holder"],
            run_name(&jojobot, &sid),
            "{under_gamma}"
        );

        let every_role = json_of(
            &jojobot
                .call(
                    "recall",
                    with_args(
                        recall_args("bot:gamma"),
                        json!({"subject": null,"kind": "role","facts": null}),
                    ),
                )
                .await
                .expect("recall ok"),
        );
        assert_eq!(
            every_role["objects"].as_array().map(Vec::len),
            Some(2),
            "one read over the kind returns every role: {every_role}",
        );
    }

    /// **Seats whose names are near misses of each other are all made.** The
    /// creation guard would hold `dev2` beside `dev`; the seat is jojobot's own
    /// creation, so its own token answers the guard, and a claim never reads as
    /// unavailable for the name its role was given.
    #[tokio::test]
    async fn seats_named_like_each_other_are_all_made() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        for role in ["dev", "dev2", "dev3"] {
            let claimed = booted(&jojobot, "gamma", Some(role)).await;
            assert_eq!(
                claimed["session"]["claim"]["status"], "taken",
                "{role}: {claimed}"
            );
        }
        let children = jojobot
            .reads
            .children(&EntityId("bot:gamma".into()))
            .expect("children ok");
        for role in ["role:dev", "role:dev2", "role:dev3"] {
            assert!(
                children.contains(&EntityId(role.into())),
                "{role} is a child of the bot: {children:?}",
            );
        }
    }

    /// **No caller writes a role object's holder or claim moment, by any verb.**
    /// A capture naming either, an edit setting or clearing either: all refused.
    /// The agent key beside them lands, which is what keeps the guard from being
    /// a refusal of everything on the object.
    #[tokio::test]
    async fn no_verb_writes_a_role_objects_holder_or_moment_and_the_agent_key_lands() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let claimed = booted(&jojobot, "gamma", Some("dev-dispatch")).await;
        let sid = sid_of(&claimed).expect("a handle");

        for key in ["holder", "claimed_at"] {
            let refused = blocked(
                &jojobot
                    .call(
                        "capture",
                        with_args(
                            capture_args("role:dev-dispatch", "taking the seat by hand"),
                            json!({"fields": {(key.to_string()): "anything"}}),
                        ),
                    )
                    .await
                    .expect("a refusal is an answer"),
            );
            assert_eq!(refused["wrote"], false, "{key}: {refused}");
        }

        let landed = capture_ok(
            &jojobot,
            with_args(
                capture_args("role:dev-dispatch", "the line records its agent"),
                json!({"sets": {"agent": "an-agent-id"}}),
            ),
        )
        .await;
        assert_ne!(landed["status"], "blocked", "{landed}");

        // And the claim record itself cannot be edited, set or cleared.
        let record = jojobot
            .reads
            .recall(&EntityId("role:dev-dispatch".into()))
            .expect("recall ok")
            .into_iter()
            .find(|f| f.fields.contains_key("holder"))
            .expect("the claim record")
            .address()
            .to_string();
        let edit = |set: Option<(&str, &str)>, clear: Option<&str>| {
            with_args(
                crate::memory::testing::update_args(&record),
                json!({"fields": set.map(|(k, v)| [(k.to_string(), v.to_string())].into_iter().collect::<std::collections::BTreeMap<String, String>>()),"clear_fields": clear.map(|k| vec![k.to_string()])}),
            )
        };
        for args in [
            edit(Some(("holder", "me")), None),
            edit(None, Some("claimed_at")),
        ] {
            let refused = blocked(
                &jojobot
                    .call("update_fact", args)
                    .await
                    .expect("a refusal is an answer"),
            );
            assert_eq!(refused["wrote"], false, "{refused}");
        }
        let fields = jojobot
            .reads
            .fields(&EntityId("role:dev-dispatch".into()))
            .expect("fields ok");
        assert_eq!(
            fields.get("holder"),
            Some(&run_name(&jojobot, &sid)),
            "{fields:?}"
        );
        assert_eq!(fields.get("agent").map(String::as_str), Some("an-agent-id"));
    }

    /// Stand a bot's `claims_role` up the way another identity would have
    /// written it, which this fixture cannot be.
    async fn carries(jojobot: &Jojobot, bot: &str, role: &str) {
        jojobot
            .writes
            .capture(
                build_new_fact(
                    EntityId(bot.into()),
                    format!("{bot} runs {role}"),
                    jiff::civil::date(2026, 10, 7),
                )
                .with_sets(
                    [jojobot_domain::memory::CLAIMS_ROLE.to_string()]
                        .into_iter()
                        .collect(),
                )
                .with_fields(
                    [(
                        jojobot_domain::memory::CLAIMS_ROLE.to_string(),
                        role.to_string(),
                    )]
                    .into_iter()
                    .collect(),
                ),
            )
            .await
            .expect("the key is written")
            .written()
            .expect("nothing blocks it");
    }

    /// A role's object under `bot`, as its first claim makes one.
    async fn made_under(
        jojobot: &Jojobot,
        bot: &EntityId,
        role: &EntityId,
    ) -> Result<(), jojobot_domain::memory::MemoryError> {
        let mut new = NewEntity::new(role.clone(), role.slug(), "jojobot");
        new.parent = Some(bot.clone());
        jojobot.writes.add_entity(new).await.map(drop)
    }

    /// **The spelling is judged first, then the owner, then the archived
    /// object**, and a name in `claims_role` is claimed as it is written.
    #[tokio::test]
    async fn a_misspelt_role_is_refused_before_its_owner_and_a_carried_role_keeps_its_prefix() {
        let jojobot = handler();
        for bot in ["gamma", "epsilon", "delta", "omega", "sigma", "alpha"] {
            make_bot(&jojobot, bot).await;
        }
        // One bot each: a second boot of a bot with a run is offered a choice.
        for (bot, role) in [("gamma", "dev-dispatch"), ("epsilon", "dev-review")] {
            let claimed = booted(&jojobot, bot, Some(role)).await;
            assert_eq!(claimed["session"]["claim"]["status"], "taken", "{claimed}");
        }

        jojobot
            .writes
            .archive_entity(
                &EntityId("role:dev-dispatch".into()),
                "the role is retired",
                None,
            )
            .await
            .expect("archived");
        carries(&jojobot, "bot:delta", "dev-dispatch").await;
        let archived = booted(&jojobot, "alpha", Some("dev-dispatch")).await;
        assert_eq!(
            archived["session"]["claim"]["owner"], "bot:delta",
            "{archived}"
        );

        carries(&jojobot, "bot:omega", "Bad Role").await;
        let misspelt = booted(&jojobot, "alpha", Some("Bad Role")).await;
        let claim = &misspelt["session"]["claim"];
        assert_eq!(claim["status"], "refused", "{misspelt}");
        assert_eq!(claim["refusal_code"], "HandleDeclined", "{misspelt}");
        assert!(claim["owner"].is_null(), "{misspelt}");

        carries(&jojobot, "bot:sigma", "role:dev-review").await;
        let carried = booted(&jojobot, "sigma", None).await;
        let claim = &carried["session"]["claim"];
        assert_eq!(claim["role"], "role:dev-review", "{carried}");
        assert_eq!(claim["status"], "refused", "{carried}");
    }

    /// **Who a role belongs to, case by case.** The carrier of the name owns
    /// it and outranks the parent of an object; with no carrier the parent
    /// owns it; the claimant that owns it, either way, is let through; and a
    /// name nobody holds is free. An archived object under the wrong bot owns
    /// nothing, which is how a stray one is cleared.
    #[tokio::test]
    async fn a_role_belongs_to_its_carrier_then_to_its_parent_and_a_free_name_to_nobody() {
        let jojobot = handler();
        make_bot(&jojobot, "alpha").await;
        make_bot(&jojobot, "beta").await;
        let alpha = EntityId("bot:alpha".into());
        let beta = EntityId("bot:beta".into());
        let owner = |claimant: &EntityId, role: &'static str| {
            let jojobot = &jojobot;
            let claimant = claimant.clone();
            async move {
                on_a_turn(jojobot, move |turn| turn.owner_of(&claimant, role))
                    .await
                    .expect("read ok")
            }
        };

        // A name nobody holds.
        assert_eq!(owner(&alpha, "sigma").await, None, "a free name");

        // An object with a parent and no carrier: the parent owns it.
        made_under(&jojobot, &beta, &EntityId("role:omega".into()))
            .await
            .expect("the object is made");
        assert_eq!(owner(&alpha, "omega").await, Some(beta.clone()));
        assert_eq!(owner(&beta, "omega").await, None, "its parent may claim it");

        // A carrier and no object.
        carries(&jojobot, "bot:alpha", "theta").await;
        assert_eq!(owner(&beta, "theta").await, Some(alpha.clone()));
        assert_eq!(
            owner(&alpha, "theta").await,
            None,
            "its carrier may claim it"
        );

        // A carrier outranks the parent of a stray object.
        carries(&jojobot, "bot:alpha", "kappa").await;
        made_under(&jojobot, &beta, &EntityId("role:kappa".into()))
            .await
            .expect("the stray is made");
        assert_eq!(
            owner(&alpha, "kappa").await,
            None,
            "the carrier is let through"
        );
        assert_eq!(owner(&beta, "kappa").await, Some(alpha.clone()));

        // An archived stray owns nothing.
        made_under(&jojobot, &beta, &EntityId("role:lambda".into()))
            .await
            .expect("the object is made");
        assert_eq!(owner(&alpha, "lambda").await, Some(beta.clone()));
        jojobot
            .writes
            .archive_entity(
                &EntityId("role:lambda".into()),
                "made under the wrong bot",
                None,
            )
            .await
            .expect("archived");
        assert_eq!(
            owner(&alpha, "lambda").await,
            None,
            "an archived stray is cleared"
        );

        // An archived carrier owns nothing either.
        make_bot(&jojobot, "gamma").await;
        carries(&jojobot, "bot:gamma", "rho").await;
        let gamma = EntityId("bot:gamma".into());
        assert_eq!(owner(&alpha, "rho").await, Some(gamma.clone()));
        jojobot
            .writes
            .archive_entity(&gamma, "no longer a seat", None)
            .await
            .expect("archived");
        assert_eq!(
            owner(&alpha, "rho").await,
            None,
            "an archived carrier is cleared"
        );
    }

    /// **A read that fails while a role object is being judged says to try
    /// again.** Nothing was decided and nothing was written, so the answer is a
    /// failure of the store and not a refusal of the caller: it wears the word
    /// for that, and the caller is told to send the same call again. Beside it
    /// the refusal of a stranger, which is the caller's to change.
    #[tokio::test]
    async fn a_read_that_fails_while_judging_a_role_object_says_to_retry() {
        use crate::memory::testing::healthy_and_blind_to_roles;
        let (healthy, blind) = healthy_and_blind_to_roles();
        make_bot(&healthy, "alpha").await;
        make_bot(&healthy, "beta").await;
        let alpha = EntityId("bot:alpha".into());
        let beta = EntityId("bot:beta".into());
        let object = EntityId("role:gamma".into());
        made_under(&healthy, &alpha, &object)
            .await
            .expect("the object is made");

        let unreadable = blind
            .refuse_a_stranger_the_role_object(&beta, &object, "archive or restore it")
            .await
            .expect("a read that failed is an answer");
        let unreadable = blocked(&unreadable);
        assert_eq!(unreadable["fix_by"], "retry", "{unreadable}");
        assert_eq!(unreadable["wrote"], false, "{unreadable}");

        let stranger = healthy
            .refuse_a_stranger_the_role_object(&beta, &object, "archive or restore it")
            .await
            .expect("a stranger is refused");
        let stranger = blocked(&stranger);
        assert_eq!(stranger["fix_by"], "change", "{stranger}");
    }

    /// **A role held over an object that sits under another bot is renewed and
    /// released like any other.** The claimant carries the role's name, the object
    /// is a child of a different bot (the stray the carrier outranks), and a claim
    /// writes it where it is. The renewal and the release look for the roles the
    /// bot holds, and used to look only at the bot's own children, so this lease
    /// was never renewed and never released. The lease moment moving on a renewal
    /// is the positive for the renewal, a rival refused before and the holder
    /// cleared after is the positive for the release.
    #[tokio::test]
    async fn a_carrier_over_a_stray_object_renews_and_releases_its_role() {
        let jojobot = handler();
        make_bot(&jojobot, "alpha").await;
        make_bot(&jojobot, "beta").await;
        make_bot(&jojobot, "gamma").await;
        let alpha = EntityId("bot:alpha".into());
        let beta = EntityId("bot:beta".into());
        carries(&jojobot, "bot:alpha", "kappa").await;
        made_under(&jojobot, &beta, &EntityId("role:kappa".into()))
            .await
            .expect("the stray is made");

        let first = booted(&jojobot, "alpha", Some("kappa")).await;
        assert_eq!(first["session"]["claim"]["status"], "taken", "{first}");
        let sid = sid_of(&first).expect("a handle");
        assert!(
            !jojobot
                .reads
                .children(&alpha)
                .expect("children")
                .contains(&EntityId("role:kappa".into())),
            "the case rests on the object sitting under another bot"
        );

        let object = EntityId("role:kappa".into());
        let run = run_name(&jojobot, &sid);
        let held = on_a_turn(&jojobot, move |turn| turn.roles_of(&run))
            .await
            .expect("read");
        assert_eq!(
            held.iter().map(|role| role.slug()).collect::<Vec<_>>(),
            vec!["kappa"],
            "the carrier holds the role over the stray object"
        );
        let before = jojobot.reads.fields(&object).expect("fields");
        let later = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(10);
        jojobot
            .renew_role_claims(&alpha, &run_name(&jojobot, &sid), later)
            .await;
        let after = jojobot.reads.fields(&object).expect("fields");
        assert_ne!(
            after.get("claimed_at"),
            before.get("claimed_at"),
            "the renewal did not reach the lease: {after:?}"
        );

        let rival = booted(&jojobot, "gamma", Some("kappa")).await;
        assert_eq!(rival["session"]["claim"]["status"], "refused", "{rival}");
        let (bot, run) = (alpha.clone(), run_name(&jojobot, &sid));
        let day = jiff::civil::date(2026, 10, 9);
        on_a_turn(&jojobot, move |turn| turn.release_roles(&bot, &run, day))
            .await
            .expect("released");
        let released = jojobot.reads.fields(&object).expect("fields");
        assert_eq!(released.get("holder"), None, "{released:?}");
    }

    /// **A refusal wears the word of whoever can fix it.** A role object with
    /// an owner is refused to a stranger who changes the call by asking the
    /// owner, so it says `change`. One with no parent, in a store with no chart
    /// head, has nobody to ask: the list of bots that may act is empty, so no
    /// change of the call helps and a person has to decide.
    #[tokio::test]
    async fn a_role_object_nobody_may_act_on_is_refused_to_a_person() {
        let jojobot = handler();
        make_bot(&jojobot, "alpha").await;
        make_bot(&jojobot, "beta").await;
        let beta = EntityId("bot:beta".into());
        let stranger = EntityId("bot:alpha".into());

        let owned = EntityId("role:omega".into());
        made_under(&jojobot, &beta, &owned)
            .await
            .expect("the owned object is made");
        let refused = jojobot
            .refuse_a_stranger_the_role_object(&stranger, &owned, "archive or restore it")
            .await
            .expect("a stranger is refused");
        assert_fix_by("a stranger to an owned role object", &refused, "change");

        let orphan = EntityId("role:sigma".into());
        jojobot
            .writes
            .add_entity(NewEntity::new(orphan.clone(), "sigma", "jojobot"))
            .await
            .expect("the parentless object is made");
        let refused = jojobot
            .refuse_a_stranger_the_role_object(&stranger, &orphan, "archive or restore it")
            .await
            .expect("nobody may act on it");
        assert_fix_by("a role object nobody may act on", &refused, "person");
        let body = json_of(&refused);
        let advice = body["how_to_proceed"].as_str().expect("a way forward");
        assert!(
            !advice.contains(": ."),
            "the refusal names nobody to ask: {body}"
        );
    }
}
