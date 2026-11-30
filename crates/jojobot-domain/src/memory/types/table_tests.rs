//! The type replacement guard refuses a caller over a shipped declaration.
//! Tables pin variants and names, never refusal prose.

use super::*;

fn declared(name: &str, origin: Origin) -> DeclaredType {
    let mut declared = DeclaredType::new(name, vec![Field::new("note", ValueType::Text)]);
    declared.origin = origin;
    declared
}

/// **A caller's declaration may not land on a type the software ships**; every
/// other pairing lands. The name is reported trimmed, and no displaced record
/// is attached here: the store that meets the refusal attaches it.
#[test]
fn only_a_callers_declaration_over_a_shipped_type_is_refused() {
    //   (incoming, held, refused)
    let table = [
        (Origin::Declared, Some(Origin::Shipped), true),
        (Origin::Declared, Some(Origin::Declared), false),
        (Origin::Declared, None, false),
        (Origin::Shipped, Some(Origin::Shipped), false),
        (Origin::Shipped, Some(Origin::Declared), false),
        (Origin::Shipped, None, false),
    ];
    for (incoming, held, refused) in table {
        let outcome = guard_replacement(&declared("snacking", incoming), held);
        assert_eq!(
            matches!(outcome, Err(MemoryError::ShippedType { .. })),
            refused,
            "{incoming:?} over {held:?}: {outcome:?}"
        );
        assert!(outcome.is_ok() || refused, "{outcome:?}");
    }
    let named = guard_replacement(
        &declared("  snacking  ", Origin::Declared),
        Some(Origin::Shipped),
    );
    assert!(
        matches!(
            &named,
            Err(MemoryError::ShippedType { name, displaced: None }) if name == "snacking"
        ),
        "{named:?}"
    );
}
