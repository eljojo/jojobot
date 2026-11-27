use super::claims_log::World;
use jojobot_domain::log::claims::{ClaimBody, FieldValue, KeyId, import};
use jojobot_domain::memory::{EntityId, FactStatus, Provenance, Standing, WriteClass};

/// The old field cells, including literal handles, enter through the row importer.
pub async fn fields(world: &World, holder: &EntityId, fields: &[(&str, &str)]) {
    let home = world
        .reads
        .at(|state| state.resolve(holder.as_str()).unwrap().clone())
        .unwrap();
    let day = jiff::civil::date(2026, 8, 1);
    let claim = ClaimBody {
        label: "f99".into(),
        home: home.clone(),
        content: "historical field cells".into(),
        details: None,
        provenance: Provenance::Inference,
        standing: Standing::Open,
        status: FactStatus::Active,
        recorded_at: day,
        happened_at: None,
        happened_through: None,
        stale_after: None,
        edge: None,
        derived_from: None,
        refs: Vec::new(),
        stands_for: Vec::new(),
        receipt: None,
        app: None,
        inserted_at: None,
    };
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
