//! Which damaged things an answer names (rule 130): the ones it would have carried,
//! each once, and no other.

use super::*;

/// What a reader names as unreadable: the things taken out of the answer, then the
/// ones the answer points at or the selection would have kept.
fn named(damaged: &[&str], query: &GraphQuery) -> Vec<String> {
    let under = |handle: &str| Entity {
        parent: Some(EntityId("project:atlas".into())),
        ..entity(handle, handle)
    };
    let scanned = vec![
        doc(entity("project:atlas", "atlas"), "", Vec::new()),
        doc(under("work:sigma"), "", Vec::new()),
        doc(under("work:omega"), "", Vec::new()),
    ];
    let scans: BTreeMap<EntityId, MemoryError> = damaged
        .iter()
        .map(|handle| {
            (
                EntityId((*handle).into()),
                MemoryError::Store("damaged".into()),
            )
        })
        .collect();
    let parents: BTreeMap<EntityId, EntityId> = scanned
        .iter()
        .filter_map(|doc| doc.entity.as_ref())
        .filter_map(|entity| Some((entity.id.clone(), entity.parent.clone()?)))
        .collect();
    let mut answer = resolved(&scanned, &[], query).expect("the selection resolves");

    let mut unreadable = take_unreadable(&mut answer, &scans);
    unreadable.extend(unreadable_left_over(
        &scans,
        &parents,
        &unreadable,
        &answer,
        query,
    ));
    unreadable.into_iter().map(|(id, _)| id.0).collect()
}

#[test]
fn an_answer_names_each_damaged_thing_it_would_have_carried_once_and_no_other() {
    let under_atlas = |kind| {
        selecting(Selection {
            parent: Some(EntityId("project:atlas".into())),
            kind,
            ..Selection::default()
        })
    };
    // A filter that keeps nothing leaves the child out of the objects, so only the
    // selected parent can name it.
    let filtered_out = under_atlas(None).filtering(vec![FieldFilter::holding("status", "next")]);
    let cases: [(&str, &str, GraphQuery, &[&str]); 7] = [
        (
            "a parent the answer points at",
            "project:atlas",
            about("work:sigma").walking(),
            &["project:atlas"],
        ),
        (
            "a sibling the answer never points at",
            "work:omega",
            about("work:sigma").walking(),
            &[],
        ),
        (
            "the subject itself",
            "project:atlas",
            about("project:atlas").walking(),
            &["project:atlas"],
        ),
        (
            "a tree child of a walk in, which cannot say what it points at",
            "work:sigma",
            about("project:atlas").walking().going(Direction::In),
            &["work:sigma"],
        ),
        (
            "a child of the selected parent",
            "work:sigma",
            under_atlas(None),
            &["work:sigma"],
        ),
        (
            "a child the selected parent's filter left out",
            "work:sigma",
            filtered_out,
            &["work:sigma"],
        ),
        (
            "a child of another kind than asked",
            "work:sigma",
            under_atlas(Some(EntityKind::PROJECT)),
            &[],
        ),
    ];
    for (case, damaged, query, expected) in cases {
        assert_eq!(named(&[damaged], &query), expected, "{case}");
    }
}
