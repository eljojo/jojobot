use super::claims_log::World;
use jojobot_domain::log::claims::{FieldValue, KeyId, import};
use jojobot_domain::memory::{EntityId, WriteClass};
use jojobot_domain::testing::*;

/// The old field cells, including literal handles, enter through the row importer.
pub async fn fields(world: &World, holder: &EntityId, fields: &[(&str, &str)]) {
    let home = world
        .reads
        .at(|state| state.resolve(holder.as_str()).unwrap().clone())
        .unwrap();
    let day = jiff::civil::date(2026, 8, 1);
    let claim = build_claim_body("f99", home.clone(), "historical field cells", day);
    let mut rows = import::Rows::default();
    rows.facts.push(import::FactRow {
        home: home.clone(),
        local: claim.label.clone(),
        head: claim,
        writes: Vec::new(),
        event_kind: None,
    });
    for (key, value) in fields {
        let key = KeyId((*key).to_string());
        let ordinal = world
            .reads
            .at(|state| state.next_ordinal(&home, &key))
            .unwrap();
        rows.field_writes.push(import::FieldWriteRow {
            entity: home.clone(),
            key,
            ordinal,
            class: WriteClass::Sets,
            write: FieldValue::Set((*value).to_string()),
            fact_home: home.clone(),
            fact_local: "f99".into(),
            fact_write_ordinal: None,
            written_at: None,
            targets: value
                .split(',')
                .filter_map(jojobot_domain::memory::stored_handle_id)
                .map(|id| jojobot_domain::log::ObjectId(id.to_string()))
                .collect(),
        });
    }
    world
        .append(import::import(&rows).expect("the historical cells import"))
        .await;
}
