//! How much the lines of a run's journal make a word look common.

use super::*;

/// Two pages: one says `quartz` twice and one says `basalt` once.
fn two_pages() -> IndexOver {
    index_of(vec![
        scan(
            "doc-1",
            entity("person:alpha", "Alpha"),
            "quartz quartz ledge",
            vec![],
        ),
        scan(
            "doc-2",
            entity("person:omega", "Omega"),
            "basalt ledge",
            vec![],
        ),
    ])
}

/// The hits of the two words in order: each page by its handle, each run line as `run`.
fn ranked(index: &IndexOver) -> Vec<String> {
    index
        .search(&SearchQuery {
            text: Some("quartz basalt".into()),
            asked_by: Some(EntityId("bot:gamma".into())),
            limit: 20,
            ..SearchQuery::default()
        })
        .expect("search ok")
        .iter()
        .map(|hit| match hit {
            Hit::Entity { entity, .. } => entity.id.to_string(),
            Hit::Prose {
                entity: Some(entity),
                ..
            } => entity.id.to_string(),
            Hit::Session { .. } => "run".into(),
            other => format!("{other:?}"),
        })
        .collect()
}

/// **Each equal line of one run counts as one more holder of its word.** The word that one run
/// repeats ranks below the word of the other page.
#[test]
fn equal_lines_of_one_run_each_make_their_word_more_common() {
    let index = two_pages();
    assert_eq!(ranked(&index), ["person:alpha", "person:omega"]);

    let lines = ["e1", "e2", "e3", "e4", "e5", "e6"].map(|id| (id, "quartz"));
    index
        .runs(&[
            run_of("s-alpha", "bot:gamma", &lines),
            run_of("s-omega", "bot:gamma", &[("e1", "basalt")]),
        ])
        .expect("the runs are ingested");
    assert_eq!(
        ranked(&index),
        ["person:omega", "person:alpha", "run", "run"]
    );
}

/// **Equal lines of different runs are separate holders of their word**, and each run is a hit.
#[test]
fn equal_lines_of_different_runs_each_count_and_each_answer() {
    let index = two_pages();
    let mut runs: Vec<_> = ["s-1", "s-2", "s-3", "s-4", "s-5", "s-6"]
        .map(|id| run_of(id, "bot:gamma", &[("e1", "quartz")]))
        .into();
    runs.push(run_of("s-omega", "bot:gamma", &[("e1", "basalt")]));
    index.runs(&runs).expect("the runs are ingested");

    let mut expected = vec!["person:omega", "person:alpha"];
    expected.extend(["run"; 7]);
    assert_eq!(ranked(&index), expected);
}
