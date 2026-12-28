//! `archive_entity` — Take an entity out of every default read, by handle, or
//! bring an archived one back with `restore: true`.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

pub(crate) mod descriptions;

use super::declined::TokenSlot;
use super::thing::{Unread, changing};
use super::*;
use jojobot_domain::log::claims::turn::Turn;
use jojobot_domain::memory::restore_history::RestoreHistory;

/// Arguments to `archive_entity`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct ArchiveEntityArgs {
    /// The entity's handle.
    pub(crate) handle: String,
    /// Why, in your own words. Required: an archived entity with no reason
    /// is a record nobody can interpret later, which defeats the point of
    /// leaving it reachable by digging. A mistaken write, one that should
    /// not have happened, somebody not relevant at all — examples, never a
    /// set to choose from.
    pub(crate) reason: String,
    /// **Send `true` to bring an archived entity back** into every default
    /// read instead of archiving it. `reason` is then why it comes back. The
    /// entity's claims, edges and children were never touched, so nothing else
    /// has to be restored. The act is recorded as a claim on the entity that
    /// names when it was archived and why.
    #[serde(default)]
    pub(crate) restore: Option<bool>,
    #[schemars(description = crate::arguments::clauses::sid_clause!())]
    #[serde(default)]
    pub(crate) sid: Option<String>,
    #[schemars(description = crate::arguments::clauses::request_id_clause!())]
    // Read by the dispatch from the raw arguments, before the verb runs; the field
    // is here so the verb publishes the argument.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) request_id: Option<String>,
}

/// Archive an entity: out of every default read, reachable by handle.
impl Jojobot {
    pub(crate) fn archive_entity_router() -> ToolRouter<Self> {
        ToolRouter::new().with_route((Self::archive_entity_tool_attr(), Self::archive_entity))
    }

    #[tool]
    #[doc = descriptions::description!()]
    pub(crate) async fn archive_entity(
        &self,
        Parameters(args): Parameters<ArchiveEntityArgs>,
    ) -> Result<Answer, McpError> {
        Halt::settle(self.archive_entity_call(args).await)
    }

    async fn archive_entity_call(&self, mut args: ArchiveEntityArgs) -> Result<Answer, Halt> {
        let sid = args.sid.take();
        let call = self.writing("archive_entity", sid.as_deref()).await?;
        let restore = match args.restore.unwrap_or(false) {
            false => None,
            true => {
                let day = call.day(None).await?;
                // **The same frame as `day`**: the run's zone, else the instance's. The
                // restore day and the archive day sit in one sentence of one claim.
                let zone = match call.caller.zone() {
                    Some(zone) => zone,
                    None => self.unzoned_frame().await,
                };
                Some(RestoreHistory {
                    reason: args.reason.clone(),
                    day,
                    zone,
                    clock: *self.clock(),
                })
            }
<<<<<<< aaac18b7bf
            return self.restore(call, &handle, args.reason).await;
        }
        call.watch(&handle).await;
        let job = self.capture_job(
            &jojobot_domain::actor::Actor::Bot(call.caller.bot.clone()),
            std::sync::Arc::clone(&call.reads),
        );
        let entity = jojobot_domain::log::claims::job::within(
            job,
            self.writes
                .archive_entity(&handle, &args.reason, Some(call.caller.sid.as_str())),
        )
        .await
        .map_err(|e| call.declined(e))?;
||||||| edb7deb7bf
            return self.restore(call, &handle, args.reason).await;
        }
        call.watch(&handle).await;
        let job = self.capture_job(
            &jojobot_domain::actor::Actor::Bot(call.caller.bot.clone()),
            std::sync::Arc::clone(&call.reads),
        );
        let entity = jojobot_domain::log::claims::job::within(
            job,
            jojobot_domain::request::armed(self.writes.archive_entity(
                &handle,
                &args.reason,
                Some(call.caller.sid.as_str()),
            )),
        )
        .await
        .map_err(|e| call.declined(e))?;
=======
        };
        let restored = restore.is_some();
        let (named, reason) = (EntityId::person(&args.handle), args.reason);
        let decide = move |turn: &mut Turn<'_>| {
            let change = changing(turn, &named, Unread::IsSaid, |turn, thing| {
                let (entity, was, fact) = match &restore {
                    None => (turn.archive(thing, &reason)?, None, None),
                    Some(history) => {
                        let (entity, was, fact) = turn.restore(thing, Some(history))?;
                        (entity, Some(was), fact)
                    }
                };
                Ok((entity.id.clone(), (entity, was, fact)))
            })?;
            let (entity, was, fact) = change.done;
            // What answers a resend whose receipt was lost: the row of a restore also holds
            // the claim that records it and the archive it cleared.
            let mut landed = serde_json::json!({"handle": entity.id.as_str()});
            if let Some(was) = was {
                if let Some(fact) = &fact {
                    landed["address"] = fact.address().to_string().into();
                }
                landed["archived_at"] = was.at.to_string().into();
                landed["archived_reason"] = was.reason.into();
            }
            Ok(((entity, fact, change.changed), landed.to_string()))
        };
        let done = self.in_a_turn(&call, decide).await;
        let (entity, fact, changed) =
            done.map_err(|refused| refused.halt(call.verb, &TokenSlot::default()))?;
        call.beat(entity.id.as_str()).await;
>>>>>>> 7fc296b069
        // **No reason given, and that is the honest answer.** Reading a bare
        // handle as a person is what the argument means; a sentence
        // restating the comparison would be a manufactured justification.
        let mut layers = match restored {
            true => Vec::new(),
            false => crate::answer::delta_layers(crate::answer::Difference::between(
                "handle",
                Some(&args.handle),
                entity.id.as_str(),
            )),
        };
<<<<<<< aaac18b7bf
        let history = jojobot_domain::memory::restore_history::RestoreHistory {
            reason,
            day,
            zone,
            clock: *self.clock(),
        };
        let run = Some(call.caller.sid.as_str());
        let restored = self.writes.restore_entity(handle, Some(&history), run);
        let (entity, _, fact) = restored.await.map_err(|e| call.declined(e))?;
        let recorded_as = fact.map(|fact| fact.address().to_string());
||||||| edb7deb7bf
        let history = jojobot_domain::memory::restore_history::RestoreHistory {
            reason,
            day,
            zone,
            clock: *self.clock(),
        };
        // **One part, written once under a `request_id`**: the restore and the claim
        // that records it are one act, so a resend finds both or neither.
        use jojobot_domain::request::{Part, part};
        let (entity, recorded_as) = match part(
            "restore",
            None,
            self.writes
                .restore_entity(handle, Some(&history), Some(call.caller.sid.as_str())),
        )
        .await
        {
            Part::Ran(Ok((entity, _, fact))) => (
                entity,
                fact.map_or_else(
                    || "the claim recording it".to_string(),
                    |fact| fact.address().to_string(),
                ),
            ),
            Part::Ran(Err(e)) => return Err(call.declined(e)),
            // The store wrote both and said what it wrote in `landed`; the thing
            // is read as it stands.
            Part::Recorded(recorded) => {
                match self.restored_before(handle, &recorded.landed).await {
                    Some((entity, _)) => (
                        entity,
                        landed_address(&recorded.landed)
                            .unwrap_or_else(|| "the claim recording it".to_string()),
                    ),
                    None => {
                        return Err(Halt::Refused(crate::caller::handle_declined(
                            "archive_entity",
                            crate::answer::WayForward::person(
                                "The restore was written under this request_id, but the entity \
                             cannot be read back. Read it with list_entities.",
                            ),
                        )));
                    }
                }
            }
        };
        jojobot_domain::request::finished();
=======
        layers.extend(changed.layers());
>>>>>>> 7fc296b069
        let mut body = entity_json(&entity);
        if let (Some(fact), Some(object)) = (fact, body.as_object_mut()) {
            object.insert("restored".into(), true.into());
            object.insert("recorded_as".into(), fact.address().to_string().into());
        }
        Ok(call.receipt(body, layers))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use crate::harness::*;
    use crate::memory::testing::*;
    use jojobot_domain::testing::*;
    use serde_json::json;

    fn archive(handle: &str, reason: &str, sid: &str) -> serde_json::Value {
        json!({"handle": handle,"reason": reason,"sid": sid})
    }

    /// 🚨 **The pair that proves archiving through the verb reaches the same
    /// state the domain method does.** The receipt names the entity and its
    /// reason, and the same entity then drops out of `list_entities`.
    #[tokio::test]
    async fn archiving_by_handle_lands_and_is_excluded_from_the_default_listing() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        ensure(&jojobot, "person:bart").await;

        let body = json_of(
            &jojobot
                .call("archive_entity", archive("bart", "a mistaken write", &sid))
                .await
                .expect("archive_entity ok"),
        );
        assert_eq!(body["id"], "person:bart", "{body}");
        assert_eq!(body["archived"]["reason"], "a mistaken write", "{body}");
        assert!(body["archived"]["at"].as_str().is_some(), "{body}");

        let listed = json_of(
            &jojobot
                .call("list_entities", json!({}))
                .await
                .expect("list_entities ok"),
        );
        let ids: Vec<&str> = listed["entities"]
            .as_array()
            .expect("entities is a list")
            .iter()
            .map(|e| e["id"].as_str().expect("an id"))
            .collect();
        assert!(
            !ids.contains(&"person:bart"),
            "the entity this call archived still crossed the default listing: {listed}",
        );
    }

    /// **The restore claim names both days in one frame.** It says on what day
    /// the entity came back and on what day it was archived, and the archive day
    /// used to be read in UTC while the restore day was the run's own, in the
    /// instance's zone. The two acts happen a moment apart here, so one frame
    /// gives one day twice. The instance's zone is picked so that its date is not
    /// UTC's at this moment: one of two zones 25 hours apart always differs, which
    /// makes the case about the frame rather than about the time of day. The days
    /// are read as the dates the claim holds, not as its prose.
    #[tokio::test]
    async fn the_restore_claim_names_both_days_in_one_frame() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        let utc_today = jiff::Timestamp::now()
            .to_zoned(jiff::tz::TimeZone::UTC)
            .date();
        let zone = ["Pacific/Kiritimati", "Pacific/Pago_Pago"]
            .into_iter()
            .find(|name| {
                let zone = jiff::tz::TimeZone::get(name).expect("a zone");
                jiff::Timestamp::now().to_zoned(zone).date() != utc_today
            })
            .expect("one of the two zones is on another date than UTC");
        ensure(&jojobot, "topic:instance").await;
        jojobot
            .writes
            .capture(
                build_new_fact(
                    EntityId("topic:instance".into()),
                    "the instance works in one zone",
                    utc_today,
                )
                .with_fields(
                    [("timezone".to_string(), zone.to_string())]
                        .into_iter()
                        .collect(),
                ),
            )
            .await
            .expect("capture ok");
        ensure(&jojobot, "person:bart").await;
        jojobot
            .call("archive_entity", archive("bart", "a mistaken write", &sid))
            .await
            .expect("archive ok");

        let restored = json_of(
            &jojobot
                .call(
                    "archive_entity",
                    with_args(
                        archive("bart", "it was real after all", &sid),
                        json!({"restore": true}),
                    ),
                )
                .await
                .expect("restore ok"),
        );
        let address = restored["recorded_as"]
            .as_str()
            .expect("the restore records itself")
            .to_string();
        let record = json_of(
            &jojobot
                .call(
                    "recall",
                    with_args(recall_args("person:bart"), json!({"facts": true})),
                )
                .await
                .expect("recall ok"),
        );
        let content = record["objects"][0]["facts"]
            .as_array()
            .and_then(|facts| {
                facts
                    .iter()
                    .find(|fact| fact["address"] == address.as_str())
            })
            .and_then(|fact| fact["content"].as_str())
            .unwrap_or_else(|| panic!("the restore claim reads back: {record}"))
            .to_string();
        let days: Vec<&str> = content
            .split(|c: char| !(c.is_ascii_digit() || c == '-'))
            .filter(|word| {
                word.len() == 10 && word.as_bytes()[4] == b'-' && word.as_bytes()[7] == b'-'
            })
            .collect();
        assert_eq!(days.len(), 2, "the claim names two days: {content}");
        assert_eq!(
            days[0], days[1],
            "the restore day and the archive day are in two frames: {content}"
        );
    }

    /// **Archiving something already archived is blocked, not a silent
    /// second write** — the caller is told the state jojobot holds is the
    /// one they asked for.
    #[tokio::test]
    async fn a_second_archive_is_blocked_and_names_the_state_jojobot_holds() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        ensure(&jojobot, "person:milhouse").await;
        jojobot
            .call(
                "archive_entity",
                archive("milhouse", "a mistaken write", &sid),
            )
            .await
            .expect("the first archive should succeed");

        let body = json_of(
            &jojobot
                .call(
                    "archive_entity",
                    archive("milhouse", "somebody not relevant at all", &sid),
                )
                .await
                .expect("archive_entity ok"),
        );
        assert_eq!(body["status"], "blocked", "{body}");
        assert_eq!(body["wrote"], false, "{body}");
        assert!(
            body["how_to_proceed"]
                .as_str()
                .is_some_and(|s| s.contains("already archived")),
            "the refusal must say the entity is already in the state asked for: {body}",
        );
    }

    /// A handle nothing answers to is blocked with the nearest handles,
    /// never a bare miss and never a write.
    #[tokio::test]
    async fn an_unknown_handle_is_blocked_with_candidates() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        ensure(&jojobot, "person:gene").await;

        let body = json_of(
            &jojobot
                .call(
                    "archive_entity",
                    archive("person:contract-no-such", "a mistaken write", &sid),
                )
                .await
                .expect("archive_entity ok"),
        );
        assert_eq!(body["status"], "blocked", "{body}");
        assert_eq!(body["wrote"], false, "{body}");
    }

    /// **The reason is required, never an enumeration.** An empty reason is
    /// refused the same way any other blank field is — it is not a fixed set
    /// of causes to validate against, only the ordinary "say something" bar
    /// every other free-text field on this surface holds to.
    #[tokio::test]
    async fn a_blank_reason_is_refused() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        ensure(&jojobot, "person:otto").await;

        let body = json_of(
            &jojobot
                .call("archive_entity", archive("otto", "", &sid))
                .await
                .expect("archive_entity ok"),
        );
        assert_eq!(body["status"], "blocked", "{body}");
        assert_eq!(body["wrote"], false, "{body}");
    }

    /// **An archive names the status it moved, and a restore names the status
    /// it moved back and the claim it wrote.** Neither lists the thing's
    /// claims, which stand as recorded.
    #[tokio::test]
    async fn an_archive_and_a_restore_list_the_status_and_the_restore_claim() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        capture_ok(&jojobot, capture_args("person:bart", "skates")).await;

        let archived = json_of(
            &jojobot
                .call(
                    "archive_entity",
                    archive("person:bart", "not relevant", &sid),
                )
                .await
                .expect("archive ok"),
        );
        let changed = archived["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {archived}"));
        assert_eq!(changed.len(), 1, "{archived}");
        assert_eq!(changed[0]["on"], "person:bart", "{archived}");
        assert_eq!(changed[0]["what"], "status", "{archived}");
        assert_eq!(changed[0]["from"], "active", "{archived}");
        assert_eq!(changed[0]["to"], "archived", "{archived}");

        let restored = json_of(
            &jojobot
                .call(
                    "archive_entity",
                    with_args(
                        archive("person:bart", "it was real", &sid),
                        json!({"restore": true}),
                    ),
                )
                .await
                .expect("restore ok"),
        );
        let recorded = restored["recorded_as"]
            .as_str()
            .unwrap_or_else(|| panic!("the restore records itself: {restored}"));
        let changed = restored["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {restored}"));
        assert_eq!(changed.len(), 2, "{restored}");
        let status = changed
            .iter()
            .find(|c| c["what"] == "status")
            .unwrap_or_else(|| panic!("the status is named: {restored}"));
        assert_eq!(status["on"], "person:bart", "{restored}");
        assert_eq!(status["from"], "archived", "{restored}");
        assert_eq!(status["to"], "active", "{restored}");
        assert!(
            changed
                .iter()
                .any(|c| c["what"] == "created" && c["on"] == recorded),
            "the restore claim is named by its address: {restored}"
        );
    }
    /// **A thing that cannot be read for the receipt is still put away**, and the receipt says
    /// what changed was not read. Bringing it back writes a claim on it, so that call says the
    /// damage.
    #[tokio::test]
    async fn a_thing_that_cannot_be_read_is_archived_and_its_restore_says_the_damage() {
        let (jojobot, world) = crate::harness::handler_staged();
        let sid = writing_as(&jojobot);
        ensure(&jojobot, "thing:alpha").await;
        world.damage_the_merge_chain_of("thing:alpha");
        let call = archive("thing:alpha", "a mistaken write", &sid);

        let answered = jojobot.call("archive_entity", call.clone()).await;
        let answer = json_of(&answered.expect("the archive lands"));
        assert_eq!(answer["changed"], "not_read", "{answer}");

        let restore = with_args(call, json!({"restore": true}));
        let refused = jojobot.call("archive_entity", restore).await;
        let refused = refused.expect_err("the restore says the damage");
        let data = refused.data.expect("a refusal carries its code");
        assert_eq!(data["refusal_code"], "StoredDamage", "{data}");
    }

    #[tokio::test]
    async fn a_role_archive_reads_chart_heads_after_a_queued_change() {
        use crate::memory::testing::ensure;
        for racing in [false, true] {
            let (jojobot, world) = crate::harness::handler_staged();
            for handle in ["bot:otto", "bot:marge", "bot:lisa", "thing:beta"] {
                ensure(&jojobot, handle).await;
            }
            let mut role = jojobot_domain::memory::NewEntity::new(
                EntityId("role:alpha".into()),
                "Alpha",
                "contract-fixture",
            );
            role.parent = Some(EntityId("bot:marge".into()));
            jojobot
                .writes
                .add_entity(role)
                .await
                .unwrap()
                .written()
                .unwrap();
            jojobot
                .writes
                .capture(
                    build_new_fact(
                        EntityId("bot:marge".into()),
                        "manager",
                        jiff::civil::date(2026, 10, 1),
                    )
                    .with_fields([("reports_to".into(), "bot:otto".into())].into())
                    .with_sets(["reports_to".into()].into()),
                )
                .await
                .unwrap()
                .written()
                .unwrap();
            let served = if racing {
                world.racing_a_write_ahead_in_the_queue("bot:marge", &[("reports_to", "bot:lisa")])
            } else {
                world.clone()
            };
            let caller = crate::harness::handler_on(&served);
            let answer = json_of(
                &caller
                    .call(
                        "archive_entity",
                        archive("role:alpha", "retired", &writing_as(&caller)),
                    )
                    .await
                    .unwrap(),
            );
            if racing {
                assert_eq!(answer["wrote"], false, "{answer}");
                assert_eq!(
                    world.reads.fields(&EntityId("bot:marge".into())).unwrap()["reports_to"],
                    "bot:lisa"
                );
            } else {
                assert_eq!(answer["id"], "role:alpha", "{answer}");
            }
            let roles = world
                .reads
                .list_entities(Some(jojobot_domain::memory::EntityKind::ROLE))
                .unwrap();
            let role = roles
                .iter()
                .find(|entity| entity.id.as_str() == "role:alpha")
                .unwrap();
            assert_eq!(role.archived.is_some(), !racing);
        }
    }
}

#[cfg(test)]
mod surface_tests;
