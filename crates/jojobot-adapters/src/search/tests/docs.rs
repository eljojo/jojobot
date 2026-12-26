use super::*;

/// One thing as a fixture states it: its row, its page and its claims. Each key a claim
/// holds is set on the thing.
pub(super) fn scan(doc_id: &str, entity: Entity, prose: &str, facts: Vec<Fact>) -> DocScan {
    DocScan {
        doc_id: doc_id.into(),
        title: entity.name.clone(),
        prose: prose.into(),
        entity: Some(entity),
        facts: facts
            .into_iter()
            .map(|fact| {
                fact.clone()
                    .with_sets(fact.fields.keys().cloned().collect())
            })
            .collect(),
        fields: Default::default(),
        owner: None,
        field_links: Default::default(),
        unmapped: Vec::new(),
    }
}

mod clock_rank;
