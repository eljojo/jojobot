//! **Plant the rows of a claim on a bare store, as a deployed build wrote them.**
//! For the cases whose subject is the rows themselves (the claims import, the
//! row readers): they need rows and no log, and no store route writes rows any
//! more. This is the one place that does. It decides nothing: the subject, an
//! edge's object, the refs and the source are stored as the key their thing is
//! filed under, and the claim, its first write and one write for each key it
//! carries are appended. A store with a writer opened emits events for them; a
//! bare store emits none.

use super::*;

impl DoltMemory {
    /// The key a thing is filed under, or the handle itself for a name no row holds.
    async fn filed_as(
        &self,
        tx: &mut Transaction<'_, MySql>,
        handle: &EntityId,
    ) -> Result<EntityId, MemoryError> {
        Ok(match self.resolve(tx, handle).await? {
            Some((key, _)) => key,
            None => handle.clone(),
        })
    }

    /// **One claim, as rows**, answered as a capture answers.
    pub async fn seed_capture(&self, fact: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        let mut tx = self.pool.begin().await.map_err(store)?;
        let (home, _) = self.resolve(&mut tx, &fact.subject).await?.ok_or_else(|| {
            MemoryError::UnknownEntity {
                attempted: fact.subject.to_string(),
                nearest: Vec::new(),
            }
        })?;
        let edge = match &fact.edge {
            Some(edge) => Some(Edge {
                shape: edge.shape,
                object: self.filed_as(&mut tx, &edge.object).await?,
            }),
            None => None,
        };
        let mut refs = Vec::with_capacity(fact.refs.len());
        for object in &fact.refs {
            refs.push(self.filed_as(&mut tx, object).await?);
        }
        let derived_from = match &fact.derived_from {
            Some(source) => Some(FactAddress::new(
                self.filed_as(&mut tx, &source.home).await?,
                source.local.clone(),
            )),
            None => None,
        };
        let standing = standing_of(&fact);
        let stored = Fact {
            app_stamp: fact.app_stamp.clone(),
            written_by_another: false,
            sets: Default::default(),
            reaching: Default::default(),
            field_links: Default::default(),
            id: Self::mint(&mut tx, &home).await?,
            home: home.clone(),
            subject: home,
            content: jojobot_domain::memory::normalize_content(&fact.content),
            details: jojobot_domain::memory::normalize_details(fact.details.as_deref()),
            provenance: fact.provenance,
            standing,
            status: fact.status,
            recorded_at: fact.recorded_at,
            happened_at: fact.happened_at,
            happened_through: fact.happened_through,
            edge,
            fields: fact.fields.clone(),
            refs,
            derived_from,
            stands_for: Vec::new(),
            inserted_at: Some(self.clock.now()),
            stale_after: fact.stale_after,
            receipt: fact.receipt.clone(),
        };
        let declared = Self::types_in(&mut tx).await?;
        let classes = jojobot_domain::memory::classes_for_write(
            &Default::default(),
            &stored.fields,
            &fact.sets,
            &fact.derived,
            &[],
            &declared,
            true,
        )?;
        let writer = match &fact.written_by_bot {
            Some(bot) => Some(self.stored_writer(&mut tx, bot).await?),
            None => None,
        };
        let claim_write = self
            .write_fact(
                &mut tx,
                &stored,
                &self.clock,
                fact.session.as_deref(),
                writer.as_ref(),
            )
            .await?;
        let lowered = self.lower_writes(&mut tx, written_keys(&stored)).await?;
        self.append_writes(
            &mut tx,
            &stored.home,
            &stored.id,
            lowered,
            &classes,
            claim_write,
        )
        .await?;
        let address = FactAddress::new(fact.subject.clone(), stored.id.clone());
        crate::writer::requests::commit(tx, &self.clock, || {
            serde_json::json!({ "address": address.to_string() }).to_string()
        })
        .await
        .map_err(store)?;
        Ok(Guarded::Written(Fact {
            home: fact.subject.clone(),
            subject: fact.subject,
            ..stored
        }))
    }
}
