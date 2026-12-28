//! The type replacement guard refuses a caller over a shipped declaration.
//! Tables pin variants and names, never refusal prose.

use super::*;
use crate::testing::SaysNo;

fn declared(name: &str, origin: Origin) -> DeclaredType {
    let mut declared = DeclaredType::new(name, vec![Field::new("note", ValueType::Text)]);
    declared.origin = origin;
    declared
}

/// **A caller's declaration may not land on a type the software ships**; every
/// other pairing lands. The name is reported trimmed, and a caller whose own
/// declaration was taken over is handed its keys back.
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
        let outcome = guard_replacement(&declared("snacking", incoming), held, |_| None);
        assert_eq!(
            outcome.says_no("ShippedType", &[]),
            refused,
            "{incoming:?} over {held:?}: {outcome:?}"
        );
        assert!(outcome.is_ok() || refused, "{outcome:?}");
    }
    let named = guard_replacement(
        &declared("  snacking  ", Origin::Declared),
        Some(Origin::Shipped),
        |_| None,
    );
    assert!(named.says_no("ShippedType", &["snacking"]), "{named:?}");
    let taken_over = guard_replacement(
        &declared("snacking", Origin::Declared),
        Some(Origin::Shipped),
        |name| {
            Some(Displaced {
                name: name.into(),
                fields: vec![Field::new("donuts", ValueType::Number)],
                replaced_on: jiff::civil::date(2026, 4, 10),
            })
        },
    );
    let back = ["donuts", "2026-04-10", "gone from 'snacking'"];
    assert!(taken_over.says_no("ShippedType", &back), "{taken_over:?}");
}
