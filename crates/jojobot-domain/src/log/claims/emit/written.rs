//! **The claims events of a claim as it was written**, for a test that builds the
//! State a row-era write would have left.

use super::super::{ClaimBody, ClaimEvent, FieldValue, KeyId};
use super::{Origin, event};
use crate::log::{Event, ObjectId, RecordId};
use crate::memory::{Fact, WriteClass};

/// **Where a claim is served and what it points at**, every name turned into the
/// key it stands for. A pointer to a claim names the record that claim is stored
/// in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    pub home: ObjectId,
    pub label: String,
    pub edge: Option<(String, ObjectId)>,
    pub derived_from: Option<RecordId>,
    pub refs: Vec<ObjectId>,
    pub stands_for: Vec<RecordId>,
}

/// **A claim as the State holds it**, from the claim as it was written and the
/// keys the store resolved for it.
pub fn claim_body(fact: &Fact, served: Served) -> ClaimBody {
    ClaimBody {
        label: served.label,
        home: served.home,
        content: fact.content.clone(),
        details: fact.details.clone(),
        provenance: fact.provenance,
        standing: fact.standing,
        status: fact.status,
        recorded_at: fact.recorded_at,
        happened_at: fact.happened_at,
        happened_through: fact.happened_through,
        stale_after: fact.stale_after,
        edge: served.edge,
        derived_from: served.derived_from,
        refs: served.refs,
        stands_for: served.stands_for,
        receipt: fact.receipt.clone(),
        app: fact.app_stamp.clone(),
        inserted_at: fact.inserted_at,
    }
}

/// **The event of one claim write**: the first write of a claim creates its
/// record and every later one revises it. `ordinal` is the place of the write
/// among the claim's writes, from one.
pub fn claim_write(
    record: RecordId,
    ordinal: i64,
    claim: ClaimBody,
    origin: &Origin,
) -> Event<ClaimEvent> {
    event(
        origin,
        if ordinal == 1 {
            ClaimEvent::RecordCreated { record, claim }
        } else {
            ClaimEvent::RecordRevised { record, claim }
        },
    )
}

/// **The event of one key write**: a value, or a clear when there is none.
/// `targets` are the keys of the things the value points at.
#[allow(clippy::too_many_arguments)]
pub fn key_write(
    record: RecordId,
    subject: ObjectId,
    key: &str,
    ordinal: u64,
    class: WriteClass,
    value: &Option<String>,
    targets: Vec<ObjectId>,
    origin: &Origin,
) -> Event<ClaimEvent> {
    event(
        origin,
        ClaimEvent::FieldWritten {
            record,
            subject,
            key: KeyId(key.to_string()),
            ordinal,
            class,
            write: match value {
                Some(value) => FieldValue::Set(value.clone()),
                None => FieldValue::Clear,
            },
            targets,
        },
    )
}
