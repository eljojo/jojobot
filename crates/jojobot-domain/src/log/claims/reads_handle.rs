//! **The memory reads, served from the claims State through one handle.**
//!
//! A [`Reads`] holds the State's lender and a gate, and each read it offers is the
//! State branch the fold already answers from, with the render a reader is served
//! (a mention as the handle the thing wears now) done here, once, beside it. It
//! keeps the port's read names, argument types and [`MemoryError`] results, so a
//! caller changes its type and nothing else.
//!
//! **It reads the State and nothing else.** Where the State cannot answer (it is
//! behind its log) the read is an error, not a read of the store: there is no store
//! beneath. TEMPORARY(9.3.5): the State also declines a thing a merge touched, a
//! role, and a supplied record, and those reads are an error here until each
//! decline retires with its card.

use std::sync::Arc;

use super::{ClaimsLender, State};
use crate::log::ObjectId;
use std::collections::HashMap;

use crate::memory::{
    self as memory, ClaimWrite, Entity, EntityId, EntityVersion, Fact, FactAddress, FactId,
    FieldAges, FieldWrite, FormerHandle, KeyTrails, MemoryError, Names, mention, search::DocScan,
    types::DeclaredType,
};

/// What a read asks first: whether the rail the State follows can be read now.
pub type ReadGate = Arc<dyn Fn() -> Result<(), MemoryError> + Send + Sync>;

/// **A cheap handle on the claims State for reads.**
#[derive(Clone)]
pub struct Reads {
    lender: Arc<dyn ClaimsLender>,
    gate: ReadGate,
}

impl Reads {
    pub fn new(lender: Arc<dyn ClaimsLender>, gate: ReadGate) -> Reads {
        Reads { lender, gate }
    }

    /// **One lend of the State, for a read that needs one position.** The gate
    /// answers first; a State that cannot answer is an error.
    pub fn at<T>(&self, read: impl FnOnce(&State) -> T) -> Result<T, MemoryError> {
        (self.gate)()?;
        let mut read = Some(read);
        let mut out = None;
        let answered = self.lender.lend(&mut |state| {
            if let Some(read) = read.take() {
                out = Some(read(state));
            }
        });
        match (answered, out) {
            (true, Some(out)) => Ok(out),
            _ => Err(MemoryError::Store(
                "the claims State cannot answer: it is behind its log".into(),
            )),
        }
    }

    /// **A read of one thing**, the thing a spelling answers to. A spelling nothing
    /// answers to is the miss the port gives; a thing the State declines is an error.
    fn served<T>(
        &self,
        entity: &EntityId,
        read: impl FnOnce(&State, &ObjectId, &[DeclaredType]) -> Result<T, MemoryError>,
    ) -> Result<T, MemoryError> {
        self.at(|state| {
            let found = state
                .resolved_entity(entity)
                .ok_or_else(|| state.unknown_entity(entity))?;
            let object = state.resolve(&found.id.0).ok_or_else(|| declined(entity))?;
            if state.was_merged(object) || state.holds_a_lease(object) {
                return Err(declined(entity));
            }
            read(state, object, &state.declared_types_shared())
        })?
    }

    pub async fn built_on(&self, source: &FactAddress) -> Result<Vec<Fact>, MemoryError> {
        memory::validate_subject(&source.home)?;
        self.at(|state| rendered_facts(state, state.built_on(source)))?
    }

    pub async fn referring_to(&self, target: &EntityId) -> Result<Vec<Fact>, MemoryError> {
        memory::validate_subject(target)?;
        self.at(|state| rendered_facts(state, state.referring(target)))?
    }

    pub async fn children(&self, parent: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        memory::validate_subject(parent)?;
        self.at(|state| {
            let found = state
                .resolved_entity(parent)
                .ok_or_else(|| state.unknown_entity(parent))?;
            let all = state.stored_listing();
            let mut children: Vec<EntityId> = memory::children_in(&all, &found.id)
                .into_iter()
                .map(|child| child.id.clone())
                .collect();
            children.sort();
            Ok(children)
        })?
    }

    pub async fn keys_holding(
        &self,
        key: &str,
        test: &memory::filter::Test,
        kind: Option<memory::EntityKind>,
    ) -> Result<Vec<EntityId>, MemoryError> {
        self.at(|state| {
            if !state.declined_among(kind).is_empty() {
                return Err(MemoryError::Store(
                    "the State declines a thing in the key selection".into(),
                ));
            }
            Ok(state.keys_holding(key, test, kind))
        })?
    }

    /// **The claims on a thing, as a reader is served them.**
    pub async fn recall(&self, subject: &EntityId) -> Result<Vec<Fact>, MemoryError> {
        self.served(subject, |state, object, declared| {
            let facts = state
                .document_scan(object, declared)
                .ok_or_else(|| declined(subject))?
                .facts;
            rendered_facts(state, facts)
        })
    }

    /// **A thing's document, as a reader is served it.** `None` for a spelling that is
    /// not the thing's own handle.
    pub async fn scan_entity(&self, entity: &EntityId) -> Result<Option<DocScan>, MemoryError> {
        self.served(entity, |state, object, declared| {
            let found = state
                .resolved_entity(entity)
                .ok_or_else(|| state.unknown_entity(entity))?;
            if found.id != *entity {
                return Ok(None);
            }
            let mut doc = state
                .document_scan(object, declared)
                .ok_or_else(|| declined(entity))?;
            if doc.prose.is_empty() && doc.facts.is_empty() {
                return Ok(Some(doc));
            }
            let known = known_among(state, &mention::doc_texts(&doc, declared))?;
            mention::render_scan_for_reader(&mut doc, &known, declared);
            Ok(Some(doc))
        })
    }

    /// **A thing's fields, as `fields` serves them**: an expression unbound.
    pub async fn fields(
        &self,
        entity: &EntityId,
    ) -> Result<std::collections::BTreeMap<String, String>, MemoryError> {
        self.served(entity, |state, object, declared| {
            fields_in(state, object, declared)
        })
    }

    /// **The same answer as [`fields`](Reads::fields), with the State's count of the
    /// writes it reflects**, so a slower read of an earlier state cannot overwrite a
    /// later one.
    pub async fn fields_versioned(
        &self,
        entity: &EntityId,
    ) -> Result<(std::collections::BTreeMap<String, String>, u64), MemoryError> {
        self.served(entity, |state, object, declared| {
            Ok((
                fields_in(state, object, declared)?,
                state.write_marker(object),
            ))
        })
    }

    /// **When each key of a thing was last written.**
    pub async fn field_ages(&self, entity: &EntityId) -> Result<FieldAges, MemoryError> {
        self.served(entity, |state, object, declared| {
            Ok(state.field_ages_of(object, declared))
        })
    }

    /// **Whether a thing's page holds prose of its own.**
    pub async fn has_prose(&self, entity: &EntityId) -> Result<bool, MemoryError> {
        self.at(|state| {
            let Some(found) = state.resolved_entity(entity) else {
                return Err(state.unknown_entity(entity));
            };
            if found.id != *entity {
                return Ok(false);
            }
            let object = state.resolve(&found.id.0).ok_or_else(|| declined(entity))?;
            if state.was_merged(object) || state.holds_a_lease(object) {
                return Err(declined(entity));
            }
            Ok(state.has_prose(object))
        })?
    }

    /// **The keys a claim kept off the thing.**
    pub async fn keys_kept_off_the_thing(
        &self,
        address: &FactAddress,
    ) -> Result<std::collections::BTreeSet<String>, MemoryError> {
        self.served(&address.home, |state, object, _| {
            Ok(state.keys_kept_off(object, &address.local))
        })
    }

    /// **The declarations in force.**
    pub async fn declared_types(&self) -> Result<Vec<DeclaredType>, MemoryError> {
        self.at(|state| state.declared_types_shared().as_ref().clone())
    }

    /// **The declarations in force, as the State's one shared list.**
    pub async fn declared_types_shared(&self) -> Result<Arc<Vec<DeclaredType>>, MemoryError> {
        self.at(|state| state.declared_types_shared())
    }

    /// **The names these texts and handles wear**, or `None` when the State cannot
    /// say (a numbered address through a merged or archived collection).
    pub async fn names(
        &self,
        wanted: &crate::memory::Wanted,
    ) -> Result<Option<Names>, MemoryError> {
        self.at(|state| state.names_read(wanted))
    }

    /// **The handles things wore once, and the handles their numbers make.** A number
    /// that moves takes its handle with it, so the derived ones are read from the
    /// State when asked and stored nowhere.
    pub async fn former_handles(&self) -> Result<Vec<FormerHandle>, MemoryError> {
        self.at(|state| {
            let mut former: Vec<FormerHandle> = state
                .former_handles()
                .into_iter()
                .filter(|f| memory::numbered::numbered_handle(&f.former).is_none())
                .collect();
            let listing = state.stored_listing();
            let declared = state.declared_types_shared();
            let fields: std::collections::BTreeMap<_, _> = listing
                .iter()
                .filter_map(|entity| {
                    let object = state.resolve(&entity.id.0)?;
                    Some((entity.id.clone(), state.fields(object, &declared)))
                })
                .collect();
            if fields
                .values()
                .any(|held| held.contains_key(memory::numbered::NUMBERS_BY))
            {
                former.extend(memory::numbered::derived_formers(&listing, &fields));
            }
            former
        })
    }

    /// **Every stored thing, optionally of one kind.** The reason an archived thing
    /// was archived for is served rendered.
    pub async fn list_entities(
        &self,
        kind: Option<crate::memory::EntityKind>,
    ) -> Result<Vec<Entity>, MemoryError> {
        self.at(|state| {
            let mut listed: Vec<Entity> = state
                .stored_listing()
                .into_iter()
                .filter(|entity| kind.is_none_or(|kind| entity.kind == kind))
                .collect();
            let marked = |e: &Entity| {
                e.archived
                    .as_ref()
                    .is_some_and(|a| a.reason.contains(mention::MARK))
            };
            if listed.iter().any(marked) {
                let reasons: Vec<&str> = listed
                    .iter()
                    .filter_map(|e| e.archived.as_ref().map(|a| a.reason.as_str()))
                    .collect();
                let known = known_among(state, &reasons)?;
                for entity in &mut listed {
                    mention::render_archive_reason(entity, &known);
                }
            }
            Ok(listed)
        })?
    }

    /// **The writes of one key of a thing**, each note served rendered.
    pub async fn history(
        &self,
        entity: &EntityId,
        key: &str,
    ) -> Result<Vec<FieldWrite>, MemoryError> {
        self.served(entity, |state, object, _| {
            let mut writes = state.key_history(object, key);
            if writes.iter().all(|w| w.note.is_none()) {
                return Ok(writes);
            }
            let notes: Vec<&str> = writes.iter().filter_map(|w| w.note.as_deref()).collect();
            let known = known_among(state, &notes)?;
            for write in &mut writes {
                mention::render_write_note(write, &known);
            }
            Ok(writes)
        })
    }

    /// **The trails of every key a thing holds**, each note served rendered.
    pub async fn key_trails(&self, entity: &EntityId) -> Result<KeyTrails, MemoryError> {
        self.served(entity, |state, object, _| {
            let mut trails = state.key_trails_served(object);
            let notes: Vec<&str> = trails
                .history
                .values()
                .flatten()
                .filter_map(|w| w.note.as_deref())
                .collect();
            if notes.is_empty() {
                return Ok(trails);
            }
            let known = known_among(state, &notes)?;
            for write in trails.history.values_mut().flatten() {
                mention::render_write_note(write, &known);
            }
            Ok(trails)
        })
    }

    /// **Every wording of every claim of a thing**, served rendered.
    pub async fn claim_histories(
        &self,
        entity: &EntityId,
    ) -> Result<HashMap<FactId, Vec<ClaimWrite>>, MemoryError> {
        self.served(entity, |state, object, _| {
            let mut chains = state.claim_chains_of(object);
            let texts: Vec<&str> = chains
                .values()
                .flatten()
                .flat_map(|w| std::iter::once(w.content.as_str()).chain(w.details.as_deref()))
                .collect();
            let known = known_among(state, &texts)?;
            for write in chains.values_mut().flatten() {
                mention::render_claim_write(write, &known);
            }
            Ok(chains)
        })
    }

    /// **Every wording of one claim**, served rendered. A claim the thing holds none
    /// of is the miss the port gives, naming the claims it does hold.
    pub async fn claim_history(
        &self,
        address: &FactAddress,
    ) -> Result<Vec<ClaimWrite>, MemoryError> {
        self.served(&address.home, |state, object, declared| {
            let mut chain = match state.claim_chain_of(object, &address.local) {
                Some(chain) if !chain.is_empty() => chain,
                _ => {
                    let scan = state
                        .document_scan(object, declared)
                        .ok_or_else(|| declined(&address.home))?;
                    return Err(MemoryError::UnknownFact {
                        attempted: address.to_string(),
                        nearest: scan.facts.iter().map(|f| f.address().to_string()).collect(),
                    });
                }
            };
            let texts: Vec<&str> = chain
                .iter()
                .flat_map(|w| std::iter::once(w.content.as_str()).chain(w.details.as_deref()))
                .collect();
            let known = known_among(state, &texts)?;
            for write in &mut chain {
                mention::render_claim_write(write, &known);
            }
            Ok(chain)
        })
    }

    /// **The versions of one thing's own row**, each page served rendered.
    pub async fn entity_history(
        &self,
        entity: &EntityId,
    ) -> Result<Vec<EntityVersion>, MemoryError> {
        self.served(entity, |state, object, _| {
            let mut versions = state.entity_versions_of(object);
            let prose: Vec<&str> = versions
                .iter()
                .filter_map(|v| v.snapshot.as_ref().map(|s| s.prose.as_str()))
                .collect();
            if prose.is_empty() {
                return Ok(versions);
            }
            let known = known_among(state, &prose)?;
            for version in &mut versions {
                mention::render_version_prose(version, &known);
            }
            Ok(versions)
        })
    }
}

fn rendered_facts(state: &State, mut facts: Vec<Fact>) -> Result<Vec<Fact>, MemoryError> {
    if facts.is_empty() {
        return Ok(facts);
    }
    let declared = state.declared_types_shared();
    let texts: Vec<&str> = facts
        .iter()
        .flat_map(|fact| mention::fact_texts(fact, &declared))
        .collect();
    let known = known_among(state, &texts)?;
    for fact in &mut facts {
        mention::render_fact_for_reader(fact, &known, &declared);
    }
    Ok(facts)
}

/// **A thing's fields as `fields` serves them**: an expression unbound.
fn fields_in(
    state: &State,
    object: &ObjectId,
    declared: &[DeclaredType],
) -> Result<std::collections::BTreeMap<String, String>, MemoryError> {
    let mut fields = state.fields_served(object, declared);
    if !fields
        .keys()
        .any(|key| mention::holds_an_expression(key, declared))
    {
        return Ok(fields);
    }
    let texts: Vec<String> = mention::field_texts(&fields, declared)
        .into_iter()
        .map(str::to_string)
        .collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let known = known_among(state, &texts)?;
    mention::unbind_fields_for_reader(&mut fields, &known, declared);
    Ok(fields)
}

/// **The entities these texts name**, from the State: the things the stored marks
/// they hold read as, and the things their handles wear. A text with no mention
/// asks nothing.
fn known_among(state: &State, texts: &[&str]) -> Result<Vec<Entity>, MemoryError> {
    let wanted = mention::wanted_by(texts);
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    state
        .names_read(&wanted)
        .map(|names| names.known)
        .ok_or_else(|| {
            MemoryError::Store(
                "the State declines a numbered address through a merged or archived collection"
                    .into(),
            )
        })
}

fn declined(entity: &EntityId) -> MemoryError {
    MemoryError::Store(format!(
        "the claims State does not serve {entity} yet (a merged thing, a role, or a supplied record)"
    ))
}
