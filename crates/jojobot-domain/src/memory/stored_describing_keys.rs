//! **A type stored before the keys that describe a record were fixed still
//! answers** (rules 342 and 466). The declaration guard judges what a caller
//! declares; a read never refuses a type already kept.

use super::graph::{GraphQuery, Selection};
use super::search::SearchQuery;
use super::types::{self, DeclaredType, Field, Fold, ValueType};
use crate::log::claims::{Moment, State};

/// A pantry type as an older build kept it: `key` with a fold of its own, and a
/// plain key beside it.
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
        super::written_by(super::Writer::Label)
            .map(Field::describing)
            .collect(),
    )
}

/// **A query carrying a stored type is never refused for the type**, for each of
/// the six describing keys under each fold a caller could once declare. The
/// pair beside it, a clean stored type, stays valid in the same case.
#[test]
fn a_query_carrying_a_stored_type_with_a_describing_key_is_not_refused() {
    let clean = DeclaredType::new(
        "legacy-clean",
        vec![Field::new("donuts", ValueType::Number)],
    );
    let valid = |declared: &DeclaredType| {
        let search = SearchQuery {
            typed: Some((declared.clone(), false)),
            ..Default::default()
        }
        .validate();
        let fits = SearchQuery {
            typed: Some((declared.clone(), true)),
            ..Default::default()
        }
        .validate();
        let recall = GraphQuery {
            select: Selection {
                answers_type: Some(declared.clone()),
                ..Selection::default()
            },
            ..GraphQuery::default()
        }
        .sound(&Moment::of_state(State::default()));
        (search, fits, recall)
    };
    let (a, b, c) = valid(&clean);
    assert!(a.is_ok() && b.is_ok() && c.is_ok(), "{a:?} {b:?} {c:?}");
    for key in super::written_by(super::Writer::Label) {
        for fold in [Fold::Newest, Fold::Sum] {
            let (a, b, c) = valid(&stored_pantry(key, fold));
            assert!(a.is_ok(), "search answers_type, {key} as {fold:?}: {a:?}");
            assert!(b.is_ok(), "search fits_type, {key} as {fold:?}: {b:?}");
            assert!(c.is_ok(), "recall answers_type, {key} as {fold:?}: {c:?}");
        }
    }
}

/// **The fold is the key's own before any declaration is asked.**
#[test]
fn a_describing_key_folds_as_describing_over_any_stored_declaration() {
    for key in super::written_by(super::Writer::Label) {
        let stored = [record_labels(), stored_pantry(key, Fold::Sum)];
        assert_eq!(types::fold_of(key, &stored), Fold::Describes, "{key}");
    }
    let counted = [DeclaredType::new(
        "legacy-donuts",
        vec![Field::summing("donuts")],
    )];
    assert_eq!(types::fold_of("donuts", &counted), Fold::Sum);
}
