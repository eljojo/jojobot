//! **A declaration through `Writes` is what the next read judges a filter by.** A recall that
//! follows a relation and keeps by an ordering needs the declared types; the read takes them
//! from the State the declaration just landed in.

use jojobot_domain::log::claims::Writes;
use jojobot_domain::memory::graph::{Along, Direction, FieldFilter, Follow, GraphQuery};
use jojobot_domain::memory::testing::walked::walk;
use jojobot_domain::memory::types::{Compare, DeclaredType, Field, Origin, ValueType};
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::testing::*;

use super::logstore_tests::{reads_of, writes_with_a_bot_and_homer};

async fn written(writes: &Writes, subject: &EntityId, born: &str, owner: &EntityId) {
    let mut fact = build_new_fact(subject.clone(), "a fixture", jiff::civil::date(2026, 11, 1));
    for (key, value) in [("born", born), ("owner", owner.0.as_str())] {
        fact.fields.insert(key.into(), value.into());
        fact.sets.insert(key.into());
    }
    writes.capture(fact).await.expect("the write commits");
}

/// **Declaring a type that holds a date and a reference lets the next recall follow the
/// reference and keep by the date.**
#[tokio::test]
async fn a_recall_keeping_by_a_date_is_licensed_by_a_declaration_just_made() {
    let (writes, seam, _log, owner) = writes_with_a_bot_and_homer().await;
    let mut kept = Vec::new();
    for (handle, born) in [("pet:alpha", "2018-01-01"), ("pet:beta", "2024-01-01")] {
        let id = EntityId(handle.into());
        writes
            .add_entity(NewEntity::new(id.clone(), handle, "fixture"))
            .await
            .expect("the entity commits");
        written(&writes, &id, born, &owner).await;
        kept.push(id);
    }
    writes
        .declare_type(
            DeclaredType {
                name: "pet".into(),
                fields: vec![
                    Field::new("born", ValueType::Date),
                    Field::new("owner", ValueType::Reference),
                ],
                origin: Origin::Declared,
                must: None,
            },
            None,
        )
        .await
        .expect("the declaration commits");

    let mut query = GraphQuery::subject(owner);
    query.follow = Some(Follow {
        along: Along::Relation("owner".into()),
        direction: Some(Direction::In),
        depth: 1,
        keeping: vec![FieldFilter::comparing(
            "born",
            Compare::Before,
            "2020-01-01",
        )],
        fits_type: None,
    });
    let selected = walk(&reads_of(&seam), &query)
        .await
        .expect("the declaration licenses the comparison");

    let connected: Vec<String> = selected
        .objects
        .iter()
        .flat_map(|object| object.connected.iter())
        .map(|reached| reached.entity.id.to_string())
        .collect();
    assert_eq!(connected, vec!["pet:alpha".to_string()], "{selected:?}");
}
