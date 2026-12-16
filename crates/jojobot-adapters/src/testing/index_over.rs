//! **An index over a State a case states by its documents**: the events those documents
//! stand for are replayed into a State, and the index is filled from it as the serving
//! index is.

use std::sync::Arc;

use jojobot_domain::log::claims::import::live;
use jojobot_domain::log::claims::{
    ClaimBody, ClaimEvent, FieldValue, KeyId, KindId, ObjectBody, Reads, State,
};
use jojobot_domain::log::{ObjectId, RecordId};
use jojobot_domain::memory::search::DocScan;
use jojobot_domain::memory::{Boot, Entity, EntityId, FactAddress, MemoryError, WriteClass};

use crate::search::{FullTextIndex, taken_of, taken_whole};

/// **The State a log of these things and claims replays to.** A document's id is the
/// permanent key of its thing. A handle a claim names and no document holds is a thing of
/// its own, with its slug for a name, because an event names what exists.
fn state_of(docs: &[DocScan]) -> State {
    let at = jiff::Timestamp::UNIX_EPOCH;
    let things: Vec<&Entity> = docs.iter().filter_map(|doc| doc.entity.as_ref()).collect();
    let key = |handle: &EntityId| {
        ObjectId(
            docs.iter()
                .find(|doc| doc.entity.as_ref().is_some_and(|held| held.id == *handle))
                .map_or_else(|| handle.to_string(), |doc| doc.doc_id.clone()),
        )
    };
    let record = |claim: &FactAddress| RecordId(claim.to_string());
    let mut events = Vec::new();
    let mut create = |thing: &Entity, prose: &str| {
        let mut metadata: std::collections::BTreeMap<String, String> =
            [("prose".to_string(), prose.to_string())].into();
        if let Some(archived) = &thing.archived {
            metadata.insert("archived_reason".into(), archived.reason.clone());
            metadata.insert("archived_at".into(), archived.at.to_string());
        }
        events.push(ClaimEvent::ObjectCreated {
            object: key(&thing.id),
            body: ObjectBody {
                kind: KindId(thing.kind.as_token().to_string()),
                parent: None,
                name: thing.name.clone(),
                source: thing.source.clone(),
                aliases: thing.aliases.clone(),
                boot: None,
                metadata,
                archived: thing.archived.is_some(),
                bound_to: None,
            },
        });
        events.push(ClaimEvent::AddressBound {
            object: key(&thing.id),
            address: thing.id.to_string(),
        });
    };
    for (doc, thing) in docs.iter().zip(&things) {
        create(thing, &doc.prose);
    }
    let claims = || docs.iter().flat_map(|doc| &doc.facts);
    let mut named: Vec<EntityId> = claims()
        .flat_map(|fact| {
            let links = fact.field_links.values().flatten();
            let edge = fact.edge.iter().map(|edge| &edge.object);
            fact.refs.iter().chain(links).chain(edge)
        })
        .filter(|handle| things.iter().all(|thing| thing.id != **handle))
        .cloned()
        .collect();
    named.sort();
    named.dedup();
    for handle in &named {
        let slug = handle.as_str().split(':').next_back().unwrap_or_default();
        create(
            &Entity {
                folded_names: Vec::new(),
                kind: handle.kind().expect("a claim names a well-formed handle"),
                id: handle.clone(),
                name: slug.to_string(),
                aliases: Vec::new(),
                source: "user-named".into(),
                crm: None,
                parent: None,
                boot: Boot::OnDemand,
                merged_into: None,
                badge: None,
                archived: None,
            },
            "",
        );
    }
    let mut ordinals: std::collections::BTreeMap<(ObjectId, String), u64> = Default::default();
    for fact in claims() {
        let home = key(&fact.home);
        events.push(ClaimEvent::RecordCreated {
            record: record(&fact.address()),
            claim: ClaimBody {
                label: fact.id.0.clone(),
                home: home.clone(),
                content: fact.content.clone(),
                details: fact.details.clone(),
                provenance: fact.provenance,
                standing: fact.standing,
                status: fact.status,
                recorded_at: fact.recorded_at,
                happened_at: fact.happened_at,
                happened_through: fact.happened_through,
                stale_after: fact.stale_after,
                edge: fact
                    .edge
                    .as_ref()
                    .map(|edge| (edge.shape.as_token().to_string(), key(&edge.object))),
                derived_from: fact.derived_from.as_ref().map(record),
                refs: fact.refs.iter().map(key).collect(),
                stands_for: fact.stands_for.iter().map(record).collect(),
                receipt: None,
                app: None,
                inserted_at: None,
            },
        });
        for (field, value) in &fact.fields {
            let ordinal = ordinals.entry((home.clone(), field.clone())).or_default();
            *ordinal += 1;
            events.push(ClaimEvent::FieldWritten {
                record: record(&fact.address()),
                subject: home.clone(),
                key: KeyId(field.clone()),
                ordinal: *ordinal,
                class: if fact.sets.contains(field) {
                    WriteClass::Sets
                } else {
                    WriteClass::Stays
                },
                write: FieldValue::Set(value.clone()),
                targets: fact
                    .field_links
                    .get(field)
                    .into_iter()
                    .flatten()
                    .map(key)
                    .collect(),
            });
        }
    }
    let events: Vec<_> = events
        .into_iter()
        .map(|event| live(event, at, None))
        .collect();
    State::replay(&events)
}

/// **An index over a State a case states by its documents.** It reads as the index.
pub struct IndexOver {
    state: Arc<std::sync::Mutex<State>>,
    index: Arc<FullTextIndex>,
}

impl std::ops::Deref for IndexOver {
    type Target = FullTextIndex;
    fn deref(&self) -> &FullTextIndex {
        &self.index
    }
}

impl IndexOver {
    pub fn new(docs: &[DocScan]) -> IndexOver {
        let state = Arc::new(std::sync::Mutex::new(State::default()));
        let reads = Reads::new(state.clone(), Arc::new(|| Ok(())));
        let index = FullTextIndex::over(reads, Default::default()).expect("index opens");
        let over = IndexOver {
            state,
            index: Arc::new(index),
        };
        over.hold(docs).expect("the State is taken in");
        over
    }

    /// The index, for a search port over it.
    pub fn index(&self) -> Arc<FullTextIndex> {
        self.index.clone()
    }

    /// The State moves on, and nothing tells the index.
    pub fn moves_to(&self, docs: &[DocScan]) {
        *self.state.lock().expect("the State") = state_of(docs);
    }

    /// The State holds these and nothing else, and the index reads the whole of it.
    pub fn hold(&self, docs: &[DocScan]) -> Result<(), MemoryError> {
        self.moves_to(docs);
        self.index
            .take(true, || self.index.reads().at(taken_whole)?)
            .map(drop)
    }

    /// The State holds these, and the index reads the one thing that was written.
    pub fn write(&self, docs: &[DocScan], touched: &str) -> Result<(), MemoryError> {
        self.moves_to(docs);
        let touched = [EntityId(touched.into())];
        self.index
            .take(false, || {
                self.index.reads().at(|state| taken_of(state, &touched))?
            })
            .map(drop)
    }
}
