//! **The result of a write carries the links the State holds for the claim.** A capture
//! or an edit answers the same `field_links` that a later read of the claim serves, over
//! the seam's port.

use jojobot_domain::memory::{EntityId, Fact, Guarded, Override};
use jojobot_domain::testing::*;

use super::mention_step_tests::two_people;

fn stated(fields: &[(&str, String)]) -> std::collections::BTreeMap<String, String> {
    fields
        .iter()
        .map(|(key, value)| (key.to_string(), value.clone()))
        .collect()
}

fn written(answer: Guarded<Fact>) -> Fact {
    match answer {
        Guarded::Written(fact) => fact,
        other => panic!("the write is admitted: {other:?}"),
    }
}

/// **A capture answers the links its claim persists, and a read agrees.**
#[tokio::test]
async fn a_capture_answers_the_links_a_later_read_serves() {
    let (world, homer, marge) = two_people().await;
    let writes = &world.writes;
    let fields = stated(&[("mixed", format!("kitchen, {marge}"))]);
    let answered = written(
        writes
            .capture(
                build_new_fact(
                    homer.clone(),
                    "capture result",
                    jiff::civil::date(2026, 8, 1),
                )
                .with_sets(fields.keys().cloned().collect())
                .with_fields(fields),
            )
            .await
            .expect("the claim commits"),
    );

    let read = world
        .reads
        .recall(&homer)
        .expect("the State reads")
        .into_iter()
        .find(|fact| fact.id == answered.id)
        .expect("the claim is held");
    assert_eq!(read.field_links["mixed"], vec![marge.clone()]);
    assert_eq!(answered.field_links, read.field_links, "{answered:?}");
    assert_eq!(answered.field_handles(), vec![marge]);
    assert_eq!(answered.fields, read.fields);
}

/// **An edit replaces the links of a key it changes, clears the links of a key it takes
/// off, and leaves the links of a key it does not name.** The answer and a read agree.
#[tokio::test]
async fn an_edit_answers_replaced_and_cleared_links_as_a_read_serves_them() {
    let (world, homer, marge) = two_people().await;
    let writes = &world.writes;
    let fields = stated(&[
        ("mixed", format!("kitchen, {marge}")),
        ("cleared", marge.to_string()),
        ("unchanged", marge.to_string()),
    ]);
    let first = written(
        writes
            .capture(
                build_new_fact(homer.clone(), "edit result", jiff::civil::date(2026, 8, 1))
                    .with_sets(fields.keys().cloned().collect())
                    .with_fields(fields),
            )
            .await
            .expect("the claim commits"),
    );
    let fields = stated(&[("mixed", format!("kitchen, {homer}"))]);
    let answered = written(
        writes
            .update_fact(
                &first.address(),
                build_fact_patch()
                    .with_sets(fields.keys().cloned().collect())
                    .with_fields(fields)
                    .with_clear_fields(vec!["cleared".into()]),
                &EntityId("bot:homer".into()),
            )
            .await
            .expect("the edit answers"),
    );

    let read = world
        .reads
        .recall(&homer)
        .expect("the State reads")
        .into_iter()
        .find(|fact| fact.id == first.id)
        .expect("the claim is held");
    assert_eq!(read.field_links["mixed"], vec![homer]);
    assert_eq!(read.field_links["unchanged"], vec![marge]);
    assert!(!read.field_links.contains_key("cleared"));
    assert_eq!(answered.field_links, read.field_links, "{answered:?}");
    assert_eq!(answered.fields, read.fields);
}

/// **A link to a target that has been renamed is answered under the handle the target
/// wears now**, in the result of the write and in a later read.
#[tokio::test]
async fn a_capture_naming_a_renamed_target_answers_the_current_handle() {
    let (world, homer, marge) = two_people().await;
    let writes = &world.writes;
    let now = EntityId("person:lisa".into());
    writes
        .rename_entity(
            &marge,
            &now,
            None,
            jiff::civil::date(2026, 8, 2),
            Override::none(),
            None,
        )
        .await
        .expect("the rename answers")
        .written()
        .expect("the rename lands");
    let fields = stated(&[("mixed", format!("kitchen, {now}"))]);
    let answered = written(
        writes
            .capture(
                build_new_fact(
                    homer.clone(),
                    "renamed target",
                    jiff::civil::date(2026, 8, 3),
                )
                .with_sets(fields.keys().cloned().collect())
                .with_fields(fields),
            )
            .await
            .expect("the claim commits"),
    );

    let read = world
        .reads
        .recall(&homer)
        .expect("the State reads")
        .into_iter()
        .find(|fact| fact.id == answered.id)
        .expect("the claim is held");
    assert_eq!(read.field_links["mixed"], vec![now.clone()], "{read:?}");
    assert_eq!(answered.field_links, read.field_links, "{answered:?}");
}

/// **One handle listed twice in a field is one link**, in the result and in a read.
#[tokio::test]
async fn a_handle_listed_twice_in_a_field_is_one_link() {
    let (world, homer, marge) = two_people().await;
    let writes = &world.writes;
    let fields = stated(&[("mixed", format!("{marge}, {homer}, {marge}"))]);
    let answered = written(
        writes
            .capture(
                build_new_fact(
                    homer.clone(),
                    "duplicate items",
                    jiff::civil::date(2026, 8, 1),
                )
                .with_sets(fields.keys().cloned().collect())
                .with_fields(fields),
            )
            .await
            .expect("the claim commits"),
    );

    let read = world
        .reads
        .recall(&homer)
        .expect("the State reads")
        .into_iter()
        .find(|fact| fact.id == answered.id)
        .expect("the claim is held");
    assert_eq!(read.field_links["mixed"], vec![marge, homer], "{read:?}");
    assert_eq!(answered.field_links, read.field_links, "{answered:?}");
}

/// Field writes retain exactly their handle links; loose text adds none.
#[tokio::test]
async fn field_writes_hold_exactly_the_named_links_and_no_loose_text_link() {
    let (world, homer, _) = two_people().await;
    let writes = &world.writes;
    for (content, fields, expected) in [
        (
            "named links",
            stated(&[
                ("mixed", "kitchen, person:marge".into()),
                ("peers", "person:homer, person:marge".into()),
                ("loose", "kitchen".into()),
            ]),
            std::collections::BTreeMap::from([
                ("mixed".to_string(), vec![EntityId("person:marge".into())]),
                (
                    "peers".to_string(),
                    vec![
                        EntityId("person:homer".into()),
                        EntityId("person:marge".into()),
                    ],
                ),
            ]),
        ),
        (
            "loose text only",
            stated(&[("loose", "kitchen, garden".into())]),
            std::collections::BTreeMap::new(),
        ),
    ] {
        let captured = written(
            writes
                .capture(
                    build_new_fact(homer.clone(), content, jiff::civil::date(2026, 8, 1))
                        .with_sets(fields.keys().cloned().collect())
                        .with_fields(fields),
                )
                .await
                .expect("the claim commits"),
        );
        let read = world
            .reads
            .recall(&homer)
            .expect("the State reads")
            .into_iter()
            .find(|fact| fact.id == captured.id)
            .expect("the claim is held");
        assert_eq!(read.content, content);
        assert_eq!(read.field_links, expected, "{read:?}");
    }
}
