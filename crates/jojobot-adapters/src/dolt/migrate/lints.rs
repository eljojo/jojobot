//! Only the named baseline may contain more than one schema statement.

use super::{BASELINE, Leaves, MIGRATIONS};

#[test]
fn every_migration_is_a_single_statement() {
    for migration in MIGRATIONS {
        let statements = crate::testing::split_sql_statements(migration.sql);
        assert_eq!(statements.len(), 1, "{}", migration.version);
        let words: Vec<_> = statements[0]
            .trim_end_matches(';')
            .split_whitespace()
            .collect();
        let Leaves::NoTable(table) = migration.leaves;
        assert_eq!(words, ["DROP", "TABLE", table], "{}", migration.version);
    }
}

/// **The legacy claim rows keep the columns they have.** Claims live in the log,
/// and these rows are only what the import reads, so a new value of a claim has no
/// column here: no writer would fill it and no reader would ask.
#[test]
fn no_migration_adds_a_column_to_the_legacy_claim_rows() {
    for migration in MIGRATIONS {
        let words: Vec<_> = migration.sql.split_whitespace().collect();
        let widens = words.windows(4).any(|w| {
            w[0].eq_ignore_ascii_case("ALTER")
                && w[1].eq_ignore_ascii_case("TABLE")
                && ["fact", "fact_write"].contains(&w[2].trim_matches('`'))
                && w[3].eq_ignore_ascii_case("ADD")
        });
        assert!(!widens, "{}", migration.version);
    }
}

#[test]
fn every_schema_file_is_the_baseline_or_an_active_migration() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut files: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "sql"))
        .collect();
    files.sort();
    let mut expected: Vec<_> = MIGRATIONS
        .iter()
        .map(|migration| format!("{}.sql", migration.version))
        .collect();
    expected.push("baseline-1.sql".into());
    expected.sort();
    let names: Vec<_> = files
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, expected);
    let baseline = files
        .iter()
        .find(|path| path.file_name().unwrap() == "baseline-1.sql")
        .unwrap();
    assert_eq!(std::fs::read_to_string(baseline).unwrap(), BASELINE.sql);
}
