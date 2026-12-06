//! `archive_entity` — Take an entity out of every default read, by handle, or
//! bring an archived one back with `restore: true`.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

mod descriptions;

#[cfg(test)]
pub(crate) use descriptions::ROLE_GATE;

use super::*;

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
    /// **Your session id**, exactly as the boot door returned it. Pass it on
    /// every call — it is what tells jojobot which bot is asking. Reads are
    /// attributed, never journalled.
    #[serde(default)]
    pub(crate) sid: Option<String>,
    /// **A name of your choosing for this write**, up to 128 bytes.
    /// **Send it on the first call of the write**, because a call sent without
    /// one cannot be repeated safely. If an answer is lost, send the
    /// same call again with the same `request_id`: if
    /// the first call wrote, you get its receipt back marked `repeat` and nothing
    /// is written a second time, so the entity is archived or restored once. It needs a `sid`, and a call that
    /// wrote nothing spends no id.
    // Read by the dispatch from the raw arguments, before the verb runs; the field
    // is here so the verb publishes the argument.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) request_id: Option<String>,
}

/// Archive an entity: out of every default read, reachable by handle.
#[tool_router(router = archive_entity_router, vis = "pub(crate)")]
impl Jojobot {
    #[tool]
    #[doc = descriptions::description!()]
    pub(crate) async fn archive_entity(
        &self,
        Parameters(args): Parameters<ArchiveEntityArgs>,
    ) -> Result<CallToolResult, McpError> {
        // Refused here, before anything is written — see
        // [`Jojobot::attributable`].
        let caller = match self.identified_for_write(args.sid.as_deref()).await {
            Ok(caller) => caller,
            Err(refused) => return Ok(refused),
        };
        let handle = match self.row_handle(&EntityId::person(&args.handle)).await {
            Ok(handle) => handle,
            Err(e) => return memory_declined("archive_entity", e),
        };
        // **A voucher is voided by the engine**, never archived or restored by a
        // caller. Judged on the handle's kind, ahead of the restore branch.
        if let Some(refused) = jojobot_domain::voucher::refuses_engine_only_write(&handle) {
            return memory_declined("archive_entity", refused);
        }
        if args.restore.unwrap_or(false) {
            if let Some(refused) = self
                .refuse_a_stranger_the_role_object(&caller.bot, &handle, "archive or restore it")
                .await
            {
                return Ok(refused);
            }
            return self.restore(&handle, &args, caller.sid.as_str()).await;
        }
        // **The thing as it stands before the write**, for the receipt's account
        // of what the write changed.
        let before = self.as_it_stands(&handle).await;
        let job = self.capture_job(
            &jojobot_domain::actor::Actor::Bot(caller.bot.clone()),
            std::sync::Arc::new(super::reads_left::ReadsLeft::default()),
        );
        let entity = match jojobot_domain::log::claims::job::within(
            job,
            jojobot_domain::request::armed(self.writes.archive_entity(
                &handle,
                &args.reason,
                Some(caller.sid.as_str()),
            )),
        )
        .await
        {
            Ok(entity) => entity,
            Err(e) => return memory_declined("archive_entity", e),
        };
        self.beat("archive_entity", entity.id.as_str(), args.sid.as_deref())
            .await;
        let mut body = entity_json(&entity);
        // **No reason given, and that is the honest answer.** Reading a bare
        // handle as a person is what the argument means; a sentence
        // restating the comparison would be a manufactured justification.
        crate::answer::write_legacy_layers(
            &mut body,
            crate::answer::delta_layers(
                crate::answer::Difference::between(
                    "handle",
                    Some(&args.handle),
                    entity.id.as_str(),
                )
                .into_iter()
                .collect(),
                crate::answer::compose::Tier::Medium,
                "recall",
            ),
        );
        crate::changed::note_changed(&mut body, self.changed_on(&before, &entity.id).await);
        crate::memory::wire::elide_aliases_past_the_ceiling(&mut body);
        json_result(&super::receipt::composed_receipt(body))
    }
}

impl Jojobot {
    /// **Bring an archived entity back, and leave the record of it on the entity.**
    ///
    /// The store clears the archive and hands back what it cleared, because the
    /// row no longer says it. The record is an ordinary claim on the entity,
    /// worked out by the restorer rather than said by the operator, that names
    /// both acts. The restore and the claim are one write: a claim the store
    /// refuses takes the restore back with it, and the entity stays archived.
    async fn restore(
        &self,
        handle: &EntityId,
        args: &ArchiveEntityArgs,
        session: &str,
    ) -> Result<CallToolResult, McpError> {
        // **The thing as it stands before the write**, for the receipt's account
        // of what the write changed.
        let before = self.as_it_stands(handle).await;
        let day = self.dated(None, args.sid.as_deref()).await?;
        // **The same frame as `day`**: the run's zone, else the instance's. The
        // restore day and the archive day sit in one sentence of one claim.
        let zone = match self
            .caller(args.sid.as_deref())
            .ok()
            .flatten()
            .and_then(|caller| caller.zone())
        {
            Some(zone) => zone,
            None => self.unzoned_frame().await,
        };
        let history = jojobot_domain::memory::restore_history::RestoreHistory {
            reason: args.reason.clone(),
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
                .restore_entity(handle, Some(&history), Some(session)),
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
            Part::Ran(Err(e)) => return memory_declined("archive_entity", e),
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
                        return Ok(crate::caller::handle_declined(
                            "archive_entity",
                            crate::answer::WayForward::person(
                                "The restore was written under this request_id, but the entity \
                             cannot be read back. Read it with list_entities.",
                            ),
                        ));
                    }
                }
            }
        };
        jojobot_domain::request::finished();
        self.beat("archive_entity", entity.id.as_str(), args.sid.as_deref())
            .await;
        let mut body = entity_json(&entity);
        if let Some(object) = body.as_object_mut() {
            object.insert("restored".into(), true.into());
            object.insert("recorded_as".into(), recorded_as.into());
        }
        let resumed = crate::request::note_resumed(&mut body);
        let changed = match resumed {
            true => crate::changed::Changed::not_read(),
            false => self.changed_on(&before, &entity.id).await,
        };
        crate::changed::note_changed(&mut body, changed);
        crate::memory::wire::elide_aliases_past_the_ceiling(&mut body);
        json_result(&super::receipt::composed_receipt(body))
    }
}

impl Jojobot {
    /// **A restore an earlier call wrote, read back**: the thing as it stands
    /// and what the restore cleared, which the store kept in the part's
    /// `landed`.
    async fn restored_before(
        &self,
        handle: &EntityId,
        landed: &str,
    ) -> Option<(Entity, jojobot_domain::memory::Archived)> {
        let landed: serde_json::Value = serde_json::from_str(landed).ok()?;
        let was = jojobot_domain::memory::Archived {
            reason: landed.get("archived_reason")?.as_str()?.to_string(),
            at: landed.get("archived_at")?.as_str()?.parse().ok()?,
        };
        let entity = self
            .reads
            .list_entities(None)
            .await
            .ok()?
            .into_iter()
            .find(|entity| &entity.id == handle)?;
        Some((entity, was))
    }
}

/// The address a part's `landed` names, when it names one.
fn landed_address(landed: &str) -> Option<String> {
    let landed: serde_json::Value = serde_json::from_str(landed).ok()?;
    Some(landed.get("address")?.as_str()?.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use crate::memory::testing::*;

    fn archive(handle: &str, reason: &str, sid: &str) -> ArchiveEntityArgs {
        ArchiveEntityArgs {
            request_id: None,
            handle: handle.into(),
            reason: reason.into(),
            restore: None,
            sid: Some(sid.into()),
        }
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
                .archive_entity(Parameters(archive("bart", "a mistaken write", &sid)))
                .await
                .expect("archive_entity ok"),
        );
        assert_eq!(body["id"], "person:bart", "{body}");
        assert_eq!(body["archived"]["reason"], "a mistaken write", "{body}");
        assert!(body["archived"]["at"].as_str().is_some(), "{body}");

        let listed = json_of(
            &jojobot
                .list_entities(Parameters(ListEntitiesArgs {
                    kind: None,
                    parent: None,
                    offset: None,
                    sid: None,
                    reship: None,
                }))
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
            .capture(jojobot_domain::memory::NewFact {
                fields: [("timezone".to_string(), zone.to_string())]
                    .into_iter()
                    .collect(),
                ..jojobot_domain::memory::NewFact::about(
                    EntityId("topic:instance".into()),
                    "the instance works in one zone",
                    utc_today,
                )
            })
            .await
            .expect("capture ok");
        ensure(&jojobot, "person:bart").await;
        jojobot
            .archive_entity(Parameters(archive("bart", "a mistaken write", &sid)))
            .await
            .expect("archive ok");

        let restored = json_of(
            &jojobot
                .archive_entity(Parameters(ArchiveEntityArgs {
                    restore: Some(true),
                    ..archive("bart", "it was real after all", &sid)
                }))
                .await
                .expect("restore ok"),
        );
        let address = restored["recorded_as"]
            .as_str()
            .expect("the restore records itself")
            .to_string();
        let record = json_of(
            &jojobot
                .recall(Parameters(RecallArgs {
                    facts: Some(true),
                    ..recall_args("person:bart")
                }))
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
            .archive_entity(Parameters(archive("milhouse", "a mistaken write", &sid)))
            .await
            .expect("the first archive should succeed");

        let body = json_of(
            &jojobot
                .archive_entity(Parameters(archive(
                    "milhouse",
                    "somebody not relevant at all",
                    &sid,
                )))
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
                .archive_entity(Parameters(archive(
                    "person:contract-no-such",
                    "a mistaken write",
                    &sid,
                )))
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
                .archive_entity(Parameters(archive("otto", "", &sid)))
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
                .archive_entity(Parameters(archive("person:bart", "not relevant", &sid)))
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
                .archive_entity(Parameters(ArchiveEntityArgs {
                    restore: Some(true),
                    ..archive("person:bart", "it was real", &sid)
                }))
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
                .capture(jojobot_domain::memory::NewFact {
                    fields: [("reports_to".into(), "bot:otto".into())].into(),
                    sets: ["reports_to".into()].into(),
                    ..jojobot_domain::memory::NewFact::about(
                        EntityId("bot:marge".into()),
                        "manager",
                        jiff::civil::date(2026, 10, 1),
                    )
                })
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
                    .archive_entity(Parameters(archive(
                        "role:alpha",
                        "retired",
                        &writing_as(&caller),
                    )))
                    .await
                    .unwrap(),
            );
            if racing {
                assert_eq!(answer["wrote"], false, "{answer}");
                assert_eq!(
                    world
                        .reads
                        .fields(&EntityId("bot:marge".into()))
                        .await
                        .unwrap()["reports_to"],
                    "bot:lisa"
                );
            } else {
                assert_eq!(answer["id"], "role:alpha", "{answer}");
            }
            let roles = world
                .reads
                .list_entities(Some(jojobot_domain::memory::EntityKind::ROLE))
                .await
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
