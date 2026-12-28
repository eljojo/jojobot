//! What only the cases call.

use super::*;

impl DeclaredType {
    /// The same declaration holding a rule its claims must meet. A blank rule is
    /// no rule.
    pub fn with_must(self, must: &str) -> DeclaredType {
        let must = must.trim();
        DeclaredType {
            must: (!must.is_empty()).then(|| must.to_string()),
            ..self
        }
    }
}

impl Field {
    /// **A counter.** It holds a number because a total of anything else is not
    /// a total, and [`validate_type`] holds a declaration to that.
    pub fn summing(key: &str) -> Field {
        Field {
            folds: Fold::Sum,
            ..Field::new(key, ValueType::Number)
        }
    }
}
