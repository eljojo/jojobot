use super::*;

impl Story {
    /// **A claim written past the guard**, as a store written before the guard held it:
    /// the claim of `handle` with `content`, and a write of each of `fields` as an own field of the claim,
    /// appended to the log as events and not through a verb, so no rule of the verbs refuses
    /// it. The server sees it at once. Answers the address of the claim.
    pub async fn claim_past_the_guard(
        &self,
        handle: &str,
        content: &str,
        fields: &[(&str, &str)],
    ) -> String {
        use jojobot_domain::log::RecordId;
        use jojobot_domain::log::claims::import::live;
        use jojobot_domain::log::claims::{ClaimBody, ClaimEvent, FieldValue, KeyId};
        use jojobot_domain::memory::{FactStatus, Provenance, Standing, WriteClass};

        let harness = &self
            .stack
            .as_ref()
            .expect("a story over the log stages its claims")
            .harness;
        let at = jiff::Timestamp::now();
        let (home, label, held) = harness.read_claims(|state| {
            let home = state
                .resolve(handle)
                .unwrap_or_else(|| panic!("the thing to stage a claim on is there: {handle}"))
                .clone();
            let held: Vec<usize> = fields
                .iter()
                .map(|(key, _)| {
                    state
                        .write_positions(&home, &KeyId((*key).to_string()))
                        .len()
                })
                .collect();
            let label = format!("f{}", state.active_records(&home).len() + 1);
            (home, label, held)
        });
        let record = RecordId(format!("staged-{handle}-{}", at.as_nanosecond()));
        let mut events = vec![live(
            ClaimEvent::RecordCreated {
                record: record.clone(),
                claim: ClaimBody {
                    label: label.clone(),
                    home: home.clone(),
                    content: content.to_string(),
                    details: None,
                    provenance: Provenance::Inference,
                    standing: Standing::Open,
                    status: FactStatus::Active,
                    recorded_at: jiff::civil::date(2026, 10, 20),
                    happened_at: None,
                    happened_through: None,
                    stale_after: None,
                    edge: None,
                    derived_from: None,
                    refs: Vec::new(),
                    stands_for: Vec::new(),
                    receipt: None,
                    app: None,
                    inserted_at: Some(at),
                },
            },
            at,
            None,
        )];
        for ((key, value), held) in fields.iter().zip(held) {
            events.push(live(
                ClaimEvent::FieldWritten {
                    record: record.clone(),
                    subject: home.clone(),
                    key: KeyId((*key).to_string()),
                    ordinal: held as u64 + 1,
                    class: WriteClass::Stays,
                    write: FieldValue::Set((*value).to_string()),
                    targets: Vec::new(),
                },
                at,
                None,
            ));
        }
        harness.submit_events(events).await;
        format!("{handle}#{label}")
    }

    /// **Read the stores again, as a restart would.** A story that wrote to the
    /// raw stores past the server (`memory_store`, `sessions_store`, `mail_store`) changed
    /// something this server holds in memory and did not see; this is the one
    /// way to say that happened.
    pub async fn the_store_changed_underneath(&self) {
        self.runs_image.rebuild().await.expect("the runs load");
        self.mail_image.rebuild().await.expect("the board loads");
        if let Some(folded) = &self.memory_fold {
            jojobot::wiring::fill_memory(folded, &self.memory_index).await;
        }
    }

    /// **A message in a box the store cannot read**, planted past the served
    /// surface and then seen by the server, as a restart would see it: the card
    /// is quarantined, so no verb lists it and a count reports it.
    pub async fn mail_is_unreadable_in(&self, mailbox: &str, id: &str) {
        self.mail.quarantine_by_damage(
            &jojobot_domain::mailbox::MailboxName(mailbox.to_string()),
            &jojobot_domain::mailbox::MessageId(id.to_string()),
            "its row on the page cannot be read",
        );
        self.the_store_changed_underneath().await;
    }

    /// Damage the fixture's run read, invalidating the image as a failed refresh
    /// does, or repair it and restore the image. No boot changes the run's state.
    pub async fn the_run_read_is_unreadable(&self, run: &str, unreadable: bool) {
        self.runs.set_unreadable_run(
            unreadable.then(|| jojobot_domain::session::SessionId(run.to_string())),
        );
        let loaded = self.runs_image.rebuild().await;
        if unreadable {
            assert!(
                matches!(
                    loaded,
                    Err(jojobot_domain::session::SessionError::Unreadable { .. })
                ),
                "the damaged run prevents a readable image: {loaded:?}"
            );
        } else {
            loaded.expect("the repaired runs load");
        }
    }
}
