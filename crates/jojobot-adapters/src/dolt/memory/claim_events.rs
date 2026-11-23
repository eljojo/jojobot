//! **The events of a merge added to its transaction's one batch.**
//!
//! A claim write is decided over the claims State and its events join the batch
//! as the decision admitted them. A merge adds the events its decision staged and
//! its own event here, in the transaction that makes it.

use jiff::Timestamp;
use jojobot_domain::log::claims::ClaimEvent;
use jojobot_domain::log::claims::emit::{self, Origin};
use jojobot_domain::log::{Event, ObjectId};

use jojobot_domain::actor::Actor;

use super::entity_events::Journal;
use super::*;

/// **Who was folded into whom, when, by which bot and in which run.**
pub(super) struct MergeMade<'a> {
    pub(super) folded: &'a EntityId,
    pub(super) survivor: &'a EntityId,
    pub(super) at: &'a str,
    pub(super) caller: &'a EntityId,
    pub(super) session: Option<&'a str>,
}

/// Add one event to the batch of the transaction now open, when the store takes
/// part in the log. A bare store emits nothing and the write goes on. A
/// journaled store reaching here with no writer job returns `emit`'s error, and
/// the caller drops the transaction, so the claim write leaves nothing behind.
fn emit_one(journal: Journal, event: Event<ClaimEvent>) -> Result<(), MemoryError> {
    if journal.takes_part()? {
        crate::writer::sql::emit(vec![event]).map_err(store)?;
    }
    Ok(())
}

impl DoltMemory {
    /// **The object the claims State binds an address to**, when `of_kind` says the
    /// object is the one wanted. The supplied and adopted branches of
    /// [`object_key`](Self::object_key) read this, because a record a build renamed
    /// keeps the identity its first handle gave it, which the handle's text cannot
    /// rebuild. None outside a writer, or while the State cannot answer.
    fn bound_in_the_state(stored: &str, of_kind: impl Fn(&ObjectId) -> bool) -> Option<ObjectId> {
        crate::writer::Writer::current()
            .and_then(|writer| writer.seam())
            .and_then(|seam| seam.read_claims(|state| state.resolve(stored).cloned()))
            .filter(of_kind)
    }

    /// **The permanent key a stored name stands for**, in the order the import's
    /// reader decodes it (`Keys::placed`): a badge or an entity's id (filed under its
    /// badge when it has one), a handle the build supplies, a handle some thing wore
    /// and left, a handle the build once supplied. **A row that wears the handle
    /// answers first** (rule 508). A name that stands for none keeps its stored
    /// spelling, as the import's reader keeps it.
    pub(super) async fn object_key(
        tx: &mut Transaction<'_, MySql>,
        stored: &str,
    ) -> Result<ObjectId, MemoryError> {
        let held: Option<String> = sqlx::query_scalar(
            "SELECT COALESCE(badge, id) FROM entity WHERE badge = ? OR id = ?
             ORDER BY badge = ? DESC LIMIT 1",
        )
        .bind(stored)
        .bind(stored)
        .bind(stored)
        .fetch_optional(&mut **tx)
        .await
        .map_err(store)?;
        if let Some(key) = held {
            return Ok(ObjectId(key));
        }
        if let Some(supplied) = Self::bound_in_the_state(stored, |object| {
            object
                .0
                .starts_with(jojobot_domain::log::claims::import::SUPPLY_PREFIX)
        }) {
            return Ok(supplied);
        }
        let former: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT badge FROM entity_former_handle WHERE former_handle = ?",
        )
        .bind(stored)
        .fetch_all(&mut **tx)
        .await
        .map_err(store)?;
        if let [only] = former.as_slice() {
            return Ok(ObjectId(only.clone()));
        }
        let adopted = jojobot_domain::log::claims::import::adopted_identity(stored);
        if former.is_empty()
            && let Some(object) = Self::bound_in_the_state(stored, |object| *object == adopted)
        {
            return Ok(object);
        }
        Ok(ObjectId(stored.to_string()))
    }

    /// **Add the event of a merge to the open transaction's batch**: who was
    /// folded into whom, which claims it gave new ids, and the place each key
    /// write takes among the survivor's. The places are the domain's one rule
    /// ([`interleave`]) over the writes as they are served before the merge.
    pub(super) async fn emit_merge(
        &self,
        tx: &mut Transaction<'_, MySql>,
        made: MergeMade<'_>,
        plan: &jojobot_domain::log::claims::MergePlan,
        staged: Vec<ClaimEvent>,
        date: Date,
    ) -> Result<Option<String>, MemoryError> {
        let MergeMade {
            folded,
            survivor,
            at,
            caller,
            session,
        } = made;
        // **The bot that made the fold is the event's actor**, filed under the id
        // it is stored by, as every claim write names its bot.
        let origin = Origin {
            actor: Some(Actor::Bot(self.stored_writer(tx, caller).await?)),
            run: session.map(str::to_string),
            written_at: parse_stamp(Some(at.to_string()), folded.as_str()),
        };
        // **What the merge writes before its own event is the decision's**: the
        // account and the places of the folded sections and ticks.
        for payload in staged {
            let mut event = jojobot_domain::log::claims::import::live(
                payload,
                origin.written_at.unwrap_or(Timestamp::UNIX_EPOCH),
                origin.run.clone(),
            );
            event.actor = origin.actor.clone();
            emit_one(self.journal(), event)?;
        }
        let event = emit::merge(
            Self::object_key(tx, folded.as_str()).await?,
            Self::object_key(tx, survivor.as_str()).await?,
            plan.records.clone(),
            plan.writes.clone(),
            &origin,
        );
        // **The number a merge into a bot request makes is the State's**: the batch
        // is asked what it would number before it is added, so the claim written
        // beside the merge carries the number the seam would have made.
        let number = Self::generation_a_merge_makes(&event.payload, date);
        emit_one(self.journal(), event)?;
        Ok(number)
    }

    /// **The generation the claims State makes for a merge**, or none when the spec
    /// of the survivor stays as it is, the survivor is no request, or the store takes
    /// no part in the log.
    fn generation_a_merge_makes(merge: &ClaimEvent, date: Date) -> Option<String> {
        let seam = crate::writer::Writer::current().and_then(|writer| writer.seam())?;
        seam.read_claims(|state| {
            let declared = state.declared_types();
            state
                .generation_events(
                    std::slice::from_ref(merge),
                    &declared,
                    date,
                    jojobot_domain::log::claims::job::fresh_record,
                )
                .into_iter()
                .find_map(|event| match event {
                    ClaimEvent::FieldWritten {
                        key,
                        write: jojobot_domain::log::claims::FieldValue::Set(number),
                        ..
                    } if key.0 == jojobot_domain::memory::bot_request::GENERATION => Some(number),
                    _ => None,
                })
        })
    }
}

#[cfg(test)]
mod tests;
