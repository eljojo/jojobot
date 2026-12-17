//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

pub(crate) fn part_values(fields: &Map<String, Value>) -> crate::seen::PartValues {
    let mut out = crate::seen::PartValues::new();
    parts_of(fields, &mut |token, key, value| {
        // Narrowed reads serve individual fields, not the whole fields map.
        if key != "fields" {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            value.to_string().hash(&mut hasher);
            out.entry(token)
                .or_insert_with(|| (key.to_string(), Default::default()))
                .1
                .insert(hasher.finish());
        }
    });
    out
}

pub(crate) fn values_in(body: &Value) -> Vec<(Held, crate::seen::PartValues)> {
    fn walk(value: &Value, out: &mut Vec<(Held, crate::seen::PartValues)>) {
        match value {
            Value::Object(fields) => {
                if let Some((what, ..)) = thing_of(fields) {
                    out.push((what, part_values(fields)));
                }
                fields.values().for_each(|inner| walk(inner, out));
            }
            Value::Array(items) => items.iter().for_each(|item| walk(item, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(body, &mut out);
    out
}

/// Test the very objects the production predicate would hide, before hiding them.
pub(crate) fn assert_received(
    body: &Value,
    unchanged: &[Held],
    shapes: &HashMap<Held, Shape>,
    values: &HashMap<Held, crate::seen::PartValues>,
    verb: &str,
) {
    match body {
        Value::Object(fields) => {
            if stub_of(fields, unchanged, shapes).is_some() {
                let (what, _, name) = thing_of(fields).expect("a collapse names its thing");
                for (token, (part, now)) in part_values(fields) {
                    assert!(
                        values
                            .get(&what)
                            .and_then(|had| had.get(&token))
                            .is_some_and(|(_, was)| now.is_subset(was)),
                        "collapse withheld unseen text: thing={name}, part={part}, verb={verb}"
                    );
                }
                return;
            }
            for inner in fields.values() {
                assert_received(inner, unchanged, shapes, values, verb);
            }
        }
        Value::Array(items) => items.iter().for_each(|inner| {
            assert_received(inner, unchanged, shapes, values, verb);
        }),
        _ => {}
    }
}

pub(crate) fn received_values(
    unchanged: &[Held],
    held: &HashMap<Held, crate::seen::PartValues>,
    served: Vec<(Held, crate::seen::PartValues)>,
) -> Vec<(Held, crate::seen::PartValues)> {
    let mut out: HashMap<Held, crate::seen::PartValues> = HashMap::new();
    for (what, values) in served {
        let entry = out.entry(what.clone()).or_insert_with(|| {
            if unchanged.contains(&what) {
                held.get(&what).cloned().unwrap_or_default()
            } else {
                crate::seen::PartValues::new()
            }
        });
        for (token, (part, values)) in values {
            entry
                .entry(token)
                .or_insert_with(|| (part, Default::default()))
                .1
                .extend(values);
        }
    }
    out.into_iter().collect()
}
