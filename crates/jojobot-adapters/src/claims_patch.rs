//! **The edit job's admission**, run inside a writer job over the claims State the
//! writer's seam holds, as [`crate::claims_capture`] runs a capture. The decision is
//! the domain's ([`jojobot_domain::log::claims::patch_write`]); this adds the seam's
//! settle before it and, after it, the staging of what it admitted in the open
//! transaction's batch and the report of what the rules found. Nothing is read from
//! the store before or after.

/// **What the rules of the declared types found besides a refusal.** A rule that
/// cannot be read does not refuse a write, and the type is named in the log so the
/// damage is seen. A claim a written reason lifted is named too, so the override
/// outlives the answer (rule 545).
pub fn report_must(verdict: jojobot_domain::memory::must::MustVerdict) {
    for name in verdict.unreadable {
        tracing::warn!(
            r#type = %name,
            "the `must` stored for this type does not read, so it was not applied"
        );
    }
    for name in verdict.overridden {
        tracing::warn!(
            r#type = %name,
            "a claim that did not meet the `must` of this type was written under a written reason"
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use jiff::Timestamp;
    use jojobot_domain::log::claims::patch_write::request_of;

    use jojobot_domain::actor::Actor;
    use jojobot_domain::log::RunId;
    use jojobot_domain::log::claims::ClaimEvent;
    use jojobot_domain::log::claims::job::{self, within};
    use jojobot_domain::memory::{EntityId, FactAddress, FactId, NewEntity, NewFact};
    use jojobot_domain::session::role_write::RoleWrite;

    #[tokio::test]
    async fn a_bookkeeping_patch_keeps_the_actor_of_its_prepared_job() {
        let caller = EntityId("bot:marge".into());
        let address = FactAddress::new(EntityId("role:alpha".into()), FactId("f1".into()));
        let make = || {
            request_of(
                &address,
                RoleWrite::Release { claimant: "alpha" }.patch("alpha"),
                &caller,
                BTreeMap::new(),
                None,
                jiff::civil::date(2026, 10, 9),
            )
        };
        assert_eq!(make().door.actor, Actor::Bot(caller.clone()));
        let engine = Actor::System("jojobot".into());
        let request = within(job::test_job(&engine), async { make() }).await;
        assert_eq!(request.door.actor, engine);
        assert_eq!(request.door.run, Some(RunId("alpha".into())));
    }

    #[tokio::test]
    async fn a_bookkeeping_patch_records_the_engine_actor_in_the_log() {
        use crate::dolt::migrate;
        let pool = crate::testing::shared_database("bookkeepingactor")
            .await
            .expect("a database");
        migrate::run(&pool).await.expect("the schema");
        let memory = crate::testing::TestStore::open(&pool).await.into_folded();
        let writer = memory.writer();
        let writes = jojobot_domain::log::claims::Writes::over_log(
            writer.write_port(),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(writer.serial());
        let caller = EntityId("bot:marge".into());
        let role = EntityId("role:alpha".into());
        writes
            .add_entity(NewEntity::new(caller.clone(), "Marge", "fixture"))
            .await
            .expect("created")
            .written()
            .expect("admitted");
        let mut object = NewEntity::new(role.clone(), "Alpha", "fixture");
        object.parent = Some(caller.clone());
        writes
            .add_entity(object)
            .await
            .expect("created")
            .written()
            .expect("admitted");
        let now = Timestamp::now();
        let patch = RoleWrite::Claim {
            claimant: "alpha",
            now,
            agent: None,
            runs_agent: None,
        }
        .patch("alpha");
        let mut first = NewFact::about(
            role.clone(),
            jojobot_domain::session::role_keys::role_claim_content("alpha"),
            now.to_zoned(jiff::tz::TimeZone::UTC).date(),
        );
        first.fields = patch.fields;
        first.derived = patch.derived;
        first.session = patch.session;
        let engine = Actor::System("jojobot".into());
        let fact = within(job::test_job(&engine), writes.capture(first))
            .await
            .expect("captured")
            .written()
            .expect("admitted");
        within(
            job::test_job(&engine),
            writes.update_fact(
                &fact.address(),
                RoleWrite::Release { claimant: "alpha" }.patch("alpha"),
                &caller,
            ),
        )
        .await
        .expect("released")
        .written()
        .expect("admitted");
        let events = memory
            .writer()
            .shared_log(&pool)
            .read_from(jojobot_domain::log::Position(0), 1000)
            .await
            .expect("the log");
        let actors: Vec<_> = events
            .iter()
            .flat_map(|batch| batch.members().to_vec())
            .filter_map(|member| crate::claims_log::codec::decode_own(&member).ok().flatten())
            .filter(|event| matches!(event.payload, ClaimEvent::RecordRevised { .. }))
            .map(|event| event.actor)
            .collect();
        assert_eq!(actors, vec![Some(engine)]);
        assert_eq!(
            memory
                .reads()
                .fields(&role)
                .await
                .expect("fields")
                .get("holder"),
            None
        );
    }
}
