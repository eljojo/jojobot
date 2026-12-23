use super::*;
use crate::log::projection::{FamilyLender, FamilyPort, FamilyView, Member};
use crate::memory::testing::state_log::{StateLog, state_log};
use crate::memory::{FactStatus, review};
use std::sync::Mutex;

struct Port {
    inner: Arc<StateLog>,
    batches: Mutex<Vec<Vec<Member>>>,
    receipts: Mutex<Vec<String>>,
    ledger: Mutex<Arc<crate::request::events::State>>,
}

impl FamilyLender for Port {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        let ledger = self.ledger.lock().unwrap();
        self.inner.lend(&mut |view| {
            read(FamilyView {
                ledger: &ledger,
                ..view
            })
        })
    }
}

#[async_trait::async_trait]
impl FamilyPort for Port {
    async fn settle(&self) -> Result<(), crate::log::LogError> {
        Ok(())
    }
    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        members: Vec<Member>,
        at: jiff::Timestamp,
    ) -> Result<(), crate::log::LogError> {
        let spend = receipt.as_ref().map(|(reservation, landed)| {
            crate::request::events::spend(
                &self.ledger.lock().unwrap(),
                &self.inner.0.lock().unwrap(),
                reservation.request(),
                None,
                landed.clone(),
                at,
            )
            .unwrap()
        });
        self.inner.submit(None, members.clone(), at).await?;
        let mut members = members;
        if let Some((reservation, landed)) = receipt {
            let spend = spend.unwrap();
            Arc::make_mut(&mut self.ledger.lock().unwrap())
                .apply(&spend.event)
                .unwrap();
            members.push(Member::Ledger(spend.event));
            self.receipts.lock().unwrap().push(landed);
            reservation.spent_as(spend.key, spend.landed);
        }
        self.batches.lock().unwrap().push(members);
        Ok(())
    }
}

async fn fixture() -> (Writes, super::super::Reads, Arc<Port>, EntityId) {
    let (_, _, inner) = state_log();
    let port = Arc::new(Port {
        inner,
        batches: Mutex::new(Vec::new()),
        receipts: Mutex::new(Vec::new()),
        ledger: Mutex::new(Arc::new(Default::default())),
    });
    let writes = Writes::over_log(port.clone(), Clock::Real);
    let reads = super::super::Reads::new(port.clone(), Arc::new(|| Ok(())));
    for (handle, name) in [("thing:alpha", "Alpha"), ("bot:bart", "Bart")] {
        writes
            .add_entity(NewEntity::new(
                EntityId(handle.into()),
                name,
                "contract-fixture",
            ))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    (writes, reads, port, EntityId("thing:alpha".into()))
}

fn claim(subject: &EntityId, content: &str) -> NewFact {
    let mut fact = NewFact::about(subject.clone(), content, jiff::civil::date(2026, 12, 23));
    fact.written_by_bot = Some(EntityId("bot:bart".into()));
    fact
}

// This is the first-mark shape emitted by mcp's update_entity path: the mark
// and settings labels stay on the record; the stamp is a computed thing key.
fn mark(subject: &EntityId) -> NewFact {
    let mut fact = claim(subject, &format!("Reviewed @{}.", subject.as_str()));
    fact.fields = [
        (review::REVIEW_MARK.into(), "true".into()),
        (review::SETTINGS_RECORD.into(), "true".into()),
        (review::DEFRAGGED_AT.into(), "2026-12-23T12:00:00Z".into()),
    ]
    .into();
    fact.verb_labels = [review::REVIEW_MARK.into(), review::SETTINGS_RECORD.into()].into();
    fact.derived.insert(review::DEFRAGGED_AT.into());
    fact
}

fn written(outcome: &Option<CompanionOutcome>) -> &Fact {
    match outcome {
        Some(CompanionOutcome::Written(fact)) => fact,
        other => panic!("expected a written companion, got {other:?}"),
    }
}

#[tokio::test]
async fn first_review_mark_and_edit_share_one_append() {
    let (writes, reads, port, subject) = fixture().await;
    let primary = writes
        .capture(claim(&subject, "Alpha note"))
        .await
        .unwrap()
        .written()
        .unwrap();
    let before = port.batches.lock().unwrap().len();
    let answer = writes
        .update_fact_with_companions(
            &primary.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                ..Default::default()
            },
            &EntityId("bot:bart".into()),
            Companions {
                review_mark: Some(ReviewMark::First(mark(&subject))),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    let marked = written(&answer.companions.review_mark);
    assert_eq!(answer.primary.status, FactStatus::Archived);
    assert!(review::is_review_mark(&marked.fields));
    assert_eq!(port.batches.lock().unwrap().len(), before + 1);
    let held = reads.recall(&subject).await.unwrap();
    assert!(
        held.iter()
            .any(|fact| fact.id == marked.id && review::is_review_mark(&fact.fields))
    );
}

#[tokio::test]
async fn standing_review_mark_is_rewritten_in_the_edits_append() {
    let (writes, reads, port, subject) = fixture().await;
    let existing = writes
        .capture(mark(&subject))
        .await
        .unwrap()
        .written()
        .unwrap();
    let primary = writes
        .capture(claim(&subject, "Alpha note"))
        .await
        .unwrap()
        .written()
        .unwrap();
    let before = port.batches.lock().unwrap().len();
    let answer = writes
        .update_fact_with_companions(
            &primary.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                ..Default::default()
            },
            &EntityId("bot:bart".into()),
            Companions {
                review_mark: Some(ReviewMark::Patch {
                    address: existing.address(),
                    patch: FactPatch {
                        fields: [(review::DEFRAGGED_AT.into(), "2026-12-23T13:00:00Z".into())]
                            .into(),
                        derived: [review::DEFRAGGED_AT.into()].into(),
                        ..Default::default()
                    },
                    caller: EntityId("bot:bart".into()),
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    let marked = written(&answer.companions.review_mark);
    assert_eq!(marked.id, existing.id);
    assert_eq!(marked.fields[review::DEFRAGGED_AT], "2026-12-23T13:00:00Z");
    assert_eq!(port.batches.lock().unwrap().len(), before + 1);
    let held = reads.recall(&subject).await.unwrap();
    assert_eq!(
        held.iter()
            .filter(|fact| review::is_review_mark(&fact.fields))
            .count(),
        1
    );
    assert_eq!(
        held.iter()
            .find(|fact| fact.id == primary.id)
            .unwrap()
            .status,
        FactStatus::Archived
    );
}

#[tokio::test]
async fn capture_schedule_derives_from_primary_and_due_clear_reads_staged_carrier() {
    let (writes, reads, port, subject) = fixture().await;
    let mut primary = claim(&subject, "Alpha completed");
    primary
        .fields
        .insert(crate::attention::DUE_ON.into(), "2026-12-24".into());
    primary.derived.insert(crate::attention::DUE_ON.into());
    let mut schedule = claim(&subject, "The schedule computed from this check-in.");
    schedule.fields = [
        (
            crate::memory::capacity::ENGINE_RECORD.into(),
            "check_in_schedule".into(),
        ),
        ("due_on".into(), "2026-12-25".into()),
    ]
    .into();
    schedule.derived = schedule.fields.keys().cloned().collect();
    let before = port.batches.lock().unwrap().len();
    let answer = writes
        .capture_with_companions(
            primary,
            Companions {
                schedule: Some(schedule),
                clear_due: Some(ClearDue {
                    caller: EntityId("bot:bart".into()),
                    subject: subject.clone(),
                    session: None,
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    let scheduled = written(&answer.companions.schedule);
    assert_eq!(scheduled.derived_from, Some(answer.primary.address()));
    let cleared = written(&answer.companions.clear_due);
    assert_eq!(cleared.id, scheduled.id);
    assert!(!cleared.fields.contains_key(crate::attention::DUE_ON));
    assert_eq!(port.batches.lock().unwrap().len(), before + 1);
    assert!(
        !reads
            .fields(&subject)
            .await
            .unwrap()
            .contains_key(crate::attention::DUE_ON)
    );
}

#[tokio::test]
async fn entity_edit_reports_absent_due_carrier_as_no_op() {
    let (writes, reads, port, subject) = fixture().await;
    let before = port.batches.lock().unwrap().len();
    let answer = writes
        .update_entity_with_claim_and_companions(
            &subject,
            EntityPatch {
                name: Some("Beta".into()),
                ..Default::default()
            },
            claim(&subject, "Alpha label changed"),
            Companions {
                clear_due: Some(ClearDue {
                    caller: EntityId("bot:bart".into()),
                    subject: subject.clone(),
                    session: None,
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    assert!(matches!(
        answer.companions.clear_due,
        Some(CompanionOutcome::NoOp)
    ));
    assert_eq!(answer.primary.0.name, "Beta");
    assert_eq!(port.batches.lock().unwrap().len(), before + 1);
    assert_eq!(reads.recall(&subject).await.unwrap().len(), 1);
}

#[tokio::test]
async fn refused_companion_leaves_primary_and_other_companions_unwritten() {
    let (writes, reads, port, subject) = fixture().await;
    let primary = writes
        .capture(claim(&subject, "Alpha note"))
        .await
        .unwrap()
        .written()
        .unwrap();
    let before = port.batches.lock().unwrap().len();
    let mut refused = mark(&subject);
    refused.derived_from = Some(FactAddress {
        home: subject.clone(),
        local: memory::FactId("f999".into()),
    });
    let answer = writes
        .update_fact_with_companions(
            &primary.address(),
            FactPatch {
                content: Some("Beta note".into()),
                ..Default::default()
            },
            &EntityId("bot:bart".into()),
            Companions {
                schedule: Some(claim(&subject, "Alpha schedule")),
                review_mark: Some(ReviewMark::First(refused)),
                ..Default::default()
            },
        )
        .await;
    assert!(
        answer.is_err(),
        "a refused companion must refuse the whole write: {answer:?}"
    );
    assert_eq!(port.batches.lock().unwrap().len(), before);
    let held = reads.recall(&subject).await.unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].content, "Alpha note");
}

#[tokio::test]
async fn one_receipt_names_primary_and_each_requested_companion() {
    let (writes, _, port, subject) = fixture().await;
    let scope = crate::request::Scope::new(crate::request::Request {
        bot: EntityId("bot:bart".into()),
        id: crate::request::RequestId::parse("alpha").unwrap(),
        verb: "capture".into(),
        digest: "alpha".into(),
    });
    let answer = crate::request::within(
        scope,
        crate::request::armed(writes.capture_with_companions(
            claim(&subject, "Alpha note"),
            Companions {
                review_mark: Some(ReviewMark::First(mark(&subject))),
                clear_due: Some(ClearDue {
                    caller: EntityId("bot:bart".into()),
                    subject: subject.clone(),
                    session: None,
                }),
                ..Default::default()
            },
        )),
    )
    .await
    .unwrap()
    .written()
    .unwrap();
    let receipts = port.receipts.lock().unwrap();
    assert_eq!(receipts.len(), 1);
    let receipt: serde_json::Value = serde_json::from_str(&receipts[0]).unwrap();
    assert_eq!(receipt["address"], answer.primary.address().to_string());
    assert_eq!(receipt["companions"]["review_mark"]["status"], "written");
    assert_eq!(
        receipt["companions"]["review_mark"]["address"],
        written(&answer.companions.review_mark)
            .address()
            .to_string()
    );
    assert_eq!(receipt["companions"]["clear_due"]["status"], "no-op");
    assert!(receipt["companions"].get("schedule").is_none());
}

#[tokio::test]
async fn clear_due_keeps_its_callers_actor_outside_a_job() {
    let (writes, _, port, subject) = fixture().await;
    assert!(job::current().is_none());
    let mut due = claim(&subject, "Alpha due");
    due.fields
        .insert(crate::attention::DUE_ON.into(), "2026-12-24".into());
    due.derived.insert(crate::attention::DUE_ON.into());
    writes.capture(due).await.unwrap().written().unwrap();
    let caller = EntityId("bot:bart".into());
    writes
        .capture_with_companions(
            claim(&subject, "Alpha completed"),
            Companions {
                clear_due: Some(ClearDue {
                    subject,
                    caller: caller.clone(),
                    session: None,
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    let batches = port.batches.lock().unwrap();
    let clear = batches.last().unwrap().iter().find_map(|member| match member {
        Member::Claims(event) if matches!(&event.payload, ClaimEvent::FieldWritten { key, write: super::super::FieldValue::Clear, .. } if key.0 == crate::attention::DUE_ON) => Some(event),
        _ => None,
    }).expect("the batch clears the due key");
    assert_eq!(clear.actor, Some(crate::actor::Actor::Bot(caller)));
}

#[tokio::test]
async fn supplied_overlay_and_its_companions_share_one_append() {
    let (writes, reads, port, _) = fixture().await;
    let supplied = Entity {
        id: EntityId("thing:beta".into()),
        kind: memory::EntityKind::THING,
        name: "Beta".into(),
        source: "shipped".into(),
        aliases: vec![],
        folded_names: vec![],
        parent: None,
        boot: Default::default(),
        badge: None,
        archived: None,
        merged_into: None,
        crm: None,
    };
    let subject = supplied.id.clone();
    let provisions = memory::owned::Provisions::new(vec![memory::owned::Provision::record(
        supplied,
        BTreeMap::new(),
    )]);
    let events = {
        let state = port.inner.0.lock().unwrap();
        super::super::supplied::reconcile(&state, &provisions, jiff::civil::date(2026, 12, 23))
    };
    port.submit(
        None,
        events.into_iter().map(Member::Claims).collect(),
        jiff::Timestamp::now(),
    )
    .await
    .unwrap();
    for patch in [
        EntityPatch::default(),
        EntityPatch {
            name: Some("Gamma".into()),
            ..Default::default()
        },
    ] {
        let before = port.batches.lock().unwrap().len();
        let mut schedule = claim(&subject, "The schedule computed from this check-in.");
        schedule.fields.insert(
            memory::capacity::ENGINE_RECORD.into(),
            "check_in_schedule".into(),
        );
        schedule.derived = schedule.fields.keys().cloned().collect();
        let name = patch.name.clone();
        let answer = writes
            .update_entity_with_claim_and_companions(
                &subject,
                patch,
                claim(&subject, "Beta note"),
                Companions {
                    schedule: Some(schedule),
                    ..Default::default()
                },
            )
            .await
            .unwrap()
            .written()
            .unwrap();
        let companion = written(&answer.companions.schedule);
        assert_eq!(companion.derived_from, Some(answer.primary.1.address()));
        if let Some(name) = name {
            assert_eq!(answer.primary.0.name, name);
        }
        let held = reads.recall(&subject).await.unwrap();
        assert!(held.iter().any(|fact| fact.id == answer.primary.1.id));
        assert!(held.iter().any(|fact| fact.id == companion.id));
        assert_eq!(port.batches.lock().unwrap().len(), before + 1);
    }
}

#[tokio::test]
async fn resent_request_reads_landed_companions_without_another_append() {
    let (writes, _, port, subject) = fixture().await;
    let ledger = crate::request::Ledger::over_log(port.clone(), Clock::Real);
    let request = crate::request::Request {
        bot: EntityId("bot:bart".into()),
        id: crate::request::RequestId::parse("beta").unwrap(),
        verb: "capture".into(),
        digest: "beta".into(),
    };
    let answer = crate::request::within(
        crate::request::Scope::new(request.clone()),
        crate::request::armed(writes.capture_with_companions(
            claim(&subject, "Alpha note"),
            Companions {
                review_mark: Some(ReviewMark::First(mark(&subject))),
                ..Default::default()
            },
        )),
    )
    .await
    .unwrap()
    .written()
    .unwrap();
    let before = port.batches.lock().unwrap().len();
    let repeated = ledger
        .lookup(&request.bot, &request.id)
        .await
        .unwrap()
        .expect("the request id was spent with the write");
    assert!(
        repeated.receipt.is_none(),
        "the final answer was lost before its fill"
    );
    let landed: serde_json::Value = serde_json::from_str(&repeated.landed).unwrap();
    assert_eq!(landed["address"], answer.primary.address().to_string());
    assert_eq!(landed["companions"]["review_mark"]["status"], "written");
    assert_eq!(
        landed["companions"]["review_mark"]["address"],
        written(&answer.companions.review_mark)
            .address()
            .to_string()
    );
    assert_eq!(port.batches.lock().unwrap().len(), before);
}
