//! Historical declarations through the log, with current writes through Writes.
use super::log_harness::LogHarness;
use jiff::civil::date;
use jojobot_domain::memory::types::{self, DeclaredType, Field, Fold, ValueType};
use jojobot_domain::memory::{EntityId, NewEntity, NewFact};

/// Imported declarations bypass today's declaration guard, as an old store does.
async fn stored_type(memory: &LogHarness, declared: DeclaredType) {
    let events = jojobot_domain::log::claims::type_change::type_declaration_events(
        None,
        &declared,
        jiff::Timestamp::UNIX_EPOCH,
        None,
    );
    memory.submit_events(events).await;
}

fn stored_pantry(key: &str, fold: Fold) -> DeclaredType {
    DeclaredType::new(
        "legacy-pantry",
        vec![
            Field {
                folds: fold,
                holds: if fold == Fold::Sum {
                    ValueType::Number
                } else {
                    ValueType::Text
                },
                ..Field::new(key, ValueType::Text)
            },
            Field::new("donuts", ValueType::Number),
        ],
    )
}

/// The build's own declaration of the six, as every startup keeps it.
fn record_labels() -> DeclaredType {
    DeclaredType::shipped(
        "record-labels",
        types::DESCRIBING_KEYS
            .into_iter()
            .map(Field::describing)
            .collect(),
    )
}

async fn bake(memory: &LogHarness, handle: &str, said: &str, fields: &[(&str, &str)]) {
    let id = EntityId(handle.into());
    if !memory
        .reads
        .list_entities(None)
        .await
        .expect("listing")
        .iter()
        .any(|e| e.id == id)
    {
        memory
            .writes
            .add_entity(NewEntity::new(id.clone(), handle, "test"))
            .await
            .expect("add ok")
            .written()
            .expect("nothing collides");
    }
    let mut fact = NewFact::about(id, said, date(2026, 8, 1));
    fact.fields = fields
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    fact.sets = fact
        .fields
        .keys()
        .filter(|k| !types::DESCRIBING_KEYS.contains(&k.as_str()))
        .cloned()
        .collect();
    memory
        .writes
        .capture(fact)
        .await
        .expect("capture ok")
        .written()
        .expect("nothing collides");
}

/// **A describing key never folds onto a thing, whatever a stored type says**,
/// and a counter declared on another key still sums, in the same case.
/// Judge PORT: a_stored_counter_on_a_describing_key_does_not_fold_onto_the_thing.
/// Sabotage: let a stored counter declaration override the describing-key fold.
#[tokio::test]
async fn a_stored_counter_on_a_describing_key_does_not_fold_onto_the_thing() {
    for key in types::DESCRIBING_KEYS {
        let memory = LogHarness::boot(&Default::default(), &[]).await;
        stored_type(&memory, record_labels()).await;
        stored_type(&memory, stored_pantry(key, Fold::Sum)).await;
        stored_type(
            &memory,
            DeclaredType::new("legacy-donuts", vec![Field::summing("donuts")]),
        )
        .await;
        let handle = "thing:tau".to_string();
        for _ in 0..3 {
            bake(&memory, &handle, "ate some", &[(key, "1"), ("donuts", "1")]).await;
        }
        // A write that sets the key on the thing is refused, as it is for the key
        // under no stored type at all.
        let mut sets = NewFact::about(EntityId(handle.clone()), "set it", date(2026, 8, 2));
        sets.fields = [(key.to_string(), "1".to_string())].into_iter().collect();
        sets.sets = [key.to_string()].into_iter().collect();
        assert!(
            memory.writes.capture(sets).await.is_err(),
            "{key} cannot be set"
        );
        let fields = memory
            .reads
            .fields(&EntityId(handle.clone()))
            .await
            .expect("fields reads");
        assert!(
            !fields.contains_key(key),
            "{key} stays on its record: {fields:?}"
        );
        assert_eq!(fields["donuts"], "3", "{key}: {fields:?}");
    }
}

/// **A declaration of a describing key is still refused, naming all six**, and
/// the re-declaration of a stored type without the key lands.
/// Judge PORT: declaring_a_describing_key_is_refused_and_a_stored_type_redeclared_without_it_lands.
/// Sabotage: skip the describing-key declaration guard.
#[tokio::test]
async fn declaring_a_describing_key_is_refused_and_a_stored_type_redeclared_without_it_lands() {
    let memory = LogHarness::boot(&Default::default(), &[]).await;
    for key in types::DESCRIBING_KEYS {
        for fold in [Fold::Newest, Fold::Sum] {
            let refused = memory
                .writes
                .declare_type(stored_pantry(key, fold), None)
                .await
                .expect_err("a describing key keeps its fold");
            let said = refused.to_string();
            assert!(
                types::DESCRIBING_KEYS.iter().all(|k| said.contains(k)),
                "{key} as {fold:?} is refused without naming all six: {said}"
            );
        }
    }
    stored_type(&memory, stored_pantry("subject", Fold::Newest)).await;
    let redeclared = DeclaredType::new(
        "legacy-pantry",
        vec![Field::new("donuts", ValueType::Number)],
    );
    memory
        .writes
        .declare_type(redeclared, None)
        .await
        .expect("the stored type is re-declared without the key");
    let held = memory.reads.declared_types().await.expect("types read");
    let pantry = held
        .iter()
        .find(|t| t.name == "legacy-pantry")
        .expect("kept");
    assert!(pantry.field("subject").is_none(), "{pantry:?}");
    memory
        .writes
        .declare_type(
            DeclaredType::new("donut-count", vec![Field::summing("donuts")]),
            None,
        )
        .await
        .expect("a counter on donuts lands");
}
