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
        self.claim_planted(
            None,
            jojobot_domain::memory::WriteClass::Stays,
            handle,
            content,
            fields,
        )
        .await
    }

    /// **A claim as an old store holds it**: the write that made it names `run`,
    /// each field write names none and was made before the store kept what class
    /// of write it was, so the fields reach the thing.
    pub async fn old_claim_of_run(
        &self,
        run: &str,
        handle: &str,
        content: &str,
        fields: &[(&str, &str)],
    ) -> String {
        self.claim_planted(
            Some(run),
            jojobot_domain::memory::WriteClass::Legacy,
            handle,
            content,
            fields,
        )
        .await
    }

    async fn claim_planted(
        &self,
        run: Option<&str>,
        class: jojobot_domain::memory::WriteClass,
        handle: &str,
        content: &str,
        fields: &[(&str, &str)],
    ) -> String {
        use jojobot_domain::log::RecordId;
        use jojobot_domain::log::claims::import::live;
        use jojobot_domain::log::claims::{ClaimEvent, FieldValue, KeyId};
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
                claim: build_claim_body(
                    label.clone(),
                    home.clone(),
                    content,
                    jiff::civil::date(2026, 10, 20),
                )
                .with_inserted_at(Some(at)),
            },
            at,
            run.map(str::to_string),
        )];
        for ((key, value), held) in fields.iter().zip(held) {
            events.push(live(
                ClaimEvent::FieldWritten {
                    record: record.clone(),
                    subject: home.clone(),
                    key: KeyId((*key).to_string()),
                    ordinal: held as u64 + 1,
                    class,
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

    /// **Two things the log folds into each other**, planted past the verbs: the
    /// first fold is made, and the second leads back to where it began. No verb
    /// can make this.
    pub async fn merge_loop(&self, first: &str, second: &str) {
        use jojobot_domain::log::claims::ClaimEvent;
        use jojobot_domain::log::claims::import::live;

        let harness = &self
            .stack
            .as_ref()
            .expect("a story over the log stages its claims")
            .harness;
        let (first, second) = harness.read_claims(|state| {
            let of = |handle: &str| {
                state
                    .resolve(handle)
                    .unwrap_or_else(|| panic!("the thing to fold is there: {handle}"))
                    .clone()
            };
            (of(first), of(second))
        });
        let fold = |folded, survivor| {
            live(
                ClaimEvent::ObjectsMerged {
                    folded,
                    survivor,
                    records: Vec::new(),
                    writes: Vec::new(),
                },
                jiff::Timestamp::now(),
                None,
            )
        };
        harness
            .submit_events(vec![
                fold(first.clone(), second.clone()),
                fold(second, first),
            ])
            .await;
    }

    /// **A merge that lists none of the claims of the thing it folds**: `folded`
    /// now leads to `survivor`, and no event says where its claims went.
    pub async fn merge_listing_no_claims(&self, folded: &str, survivor: &str) {
        use jojobot_domain::log::claims::ClaimEvent;
        use jojobot_domain::log::claims::import::live;

        let harness = &self
            .stack
            .as_ref()
            .expect("a story over the log stages its claims")
            .harness;
        let (folded, survivor) = harness.read_claims(|state| {
            let of = |handle: &str| {
                state
                    .resolve(handle)
                    .unwrap_or_else(|| panic!("the thing to fold is there: {handle}"))
                    .clone()
            };
            (of(folded), of(survivor))
        });
        harness
            .submit_events(vec![live(
                ClaimEvent::ObjectsMerged {
                    folded,
                    survivor,
                    records: Vec::new(),
                    writes: Vec::new(),
                },
                jiff::Timestamp::now(),
                None,
            )])
            .await;
    }

    /// **A claim of `handle` filed under `run`, as an old store holds it**, with
    /// the bot the write recorded beside the run, or none where it recorded none.
    pub async fn claim_filed_under_run(
        &self,
        handle: &str,
        content: &str,
        run: &str,
        bot: Option<&str>,
    ) {
        use jojobot_domain::actor::Actor;
        use jojobot_domain::log::RecordId;
        use jojobot_domain::log::claims::ClaimEvent;
        use jojobot_domain::log::claims::import::live;
        use jojobot_domain::memory::EntityId;

        let harness = &self
            .stack
            .as_ref()
            .expect("a story over the log stages its claims")
            .harness;
        let at = jiff::Timestamp::now();
        let (home, label, actor) = harness.read_claims(|state| {
            let of = |handle: &str| {
                state
                    .resolve(handle)
                    .unwrap_or_else(|| panic!("the thing is there: {handle}"))
                    .clone()
            };
            let home = of(handle);
            let label = format!("f{}", state.active_records(&home).len() + 1);
            // A writer is filed under the id of the bot's own thing.
            let actor = bot.map(|bot| Actor::Bot(EntityId(of(bot).0)));
            (home, label, actor)
        });
        let mut event = live(
            ClaimEvent::RecordCreated {
                record: RecordId(format!("filed-{handle}-{}", at.as_nanosecond())),
                claim: build_claim_body(label, home, content, jiff::civil::date(2026, 10, 20))
                    .with_inserted_at(Some(at)),
            },
            at,
            Some(run.to_string()),
        );
        event.actor = actor;
        harness.submit_events(vec![event]).await;
    }

    /// **The newest live run of `bot` holds counts that do not add up**: two
    /// resets that together pass the largest total. Every read of the run meets it.
    pub async fn damage_the_counts_of_the_run_of(&self, bot: &str) {
        use jojobot_domain::log::sessions::Counted;
        use jojobot_domain::memory::EntityId;

        let log = self.session_log();
        let now = jiff::Timestamp::now();
        let run = log
            .board(&EntityId(bot.to_string()), now, None)
            .expect("the runs of the bot read")
            .live
            .first()
            .expect("the bot has a live run")
            .run
            .clone();
        for day in [20, 21] {
            let refused = log
                .count(
                    vec![Counted::Served {
                        run: run.0.clone(),
                        chars: u64::MAX,
                        day: jiff::civil::date(2026, 10, day),
                    }],
                    now,
                )
                .await
                .expect("the count lands");
            assert!(refused.is_empty(), "{refused:?}");
            log.reset_served(&run, now).await.expect("the reset lands");
        }
    }

    /// **A message in a box the store cannot read**, planted past the served
    /// surface and then seen by the server, as a restart would see it: the card
    /// is quarantined, so no verb lists it and a count reports it.
    pub async fn mail_is_unreadable_in(&self, mailbox: &str, id: &str) {
        self.stack
            .as_ref()
            .expect("the shared log stack")
            .harness
            .unreadable_mail(
                &jojobot_domain::mailbox::MailboxName(mailbox.to_string()),
                &jojobot_domain::mailbox::MessageId(id.to_string()),
                "its row on the page cannot be read",
            )
            .await;
    }
}
