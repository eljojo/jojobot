//! List tick cells keep unreadable reads distinct from non-list rows.

use jojobot_ui::pages::testing::answer_table;

/// **A list whose records could not be read shows `unreadable` in both tick
/// cells, where a row that has no tick cells shows nothing.** The objects
/// come from a real walk of a store holding two lists, so the row is the shape
/// a page is handed. **Paired**: the row beside it is no list's, and its cells
/// stay empty, so the word is not written into every row.
// The fixture walks entities read from the log State.
#[tokio::test]
async fn the_table_of_a_view_marks_a_list_it_could_not_read() {
    use jojobot_adapters::testing::log_harness::LogHarness;
    use jojobot_domain::memory::{EntityId, EntityKind, NewEntity, graph};
    let store = LogHarness::boot(&Default::default(), &[]).await;
    for handle in ["list:errands", "list:packing"] {
        store
            .writes
            .add_entity(NewEntity::new(EntityId(handle.into()), handle, "a test"))
            .await
            .expect("the list is added");
    }
    let walked = graph::walk(
        &store.reads,
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                kind: Some(EntityKind::LIST),
                ..Default::default()
            },
            include: graph::Include::default(),
            follow: None,
            history: None,
            masked: Default::default(),
        },
    )
    .await
    .expect("the walk runs")
    .objects;
    assert_eq!(walked.len(), 2, "both lists are selected");
    let by_id: std::collections::HashMap<_, _> = walked
        .iter()
        .map(|object| (&object.entity.id, &object.entity))
        .collect();
    let table = answer_table(
        walked.clone(),
        walked
            .iter()
            .map(|object| match object.entity.id.as_str() {
                "list:errands" => jojobot_query_api::TickCell::Unreadable,
                _ => jojobot_query_api::TickCell::NotAList,
            })
            .collect(),
        &by_id,
    );
    let row = |handle: &str| -> String {
        table
            .split("<tr>")
            .find(|row| row.contains(&format!("{handle}/</a>")))
            .unwrap_or_else(|| panic!("a row for {handle}: {table}"))
            .to_string()
    };
    let errands = row("list:errands");
    assert_eq!(
        errands.matches("<td>unreadable").count(),
        2,
        "both tick cells say so: {table}"
    );
    assert_eq!(
        errands.matches("<td>unreadable</td>").count(),
        1,
        "the cell that says what to do is more than the bare word: {table}"
    );
    assert!(
        !row("list:packing").contains("unreadable"),
        "the row beside it does not: {table}"
    );
}
