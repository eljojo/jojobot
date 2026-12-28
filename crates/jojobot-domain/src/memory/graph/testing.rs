//! What only the cases call.

use super::*;

impl FieldFilter {
    /// A filter asking that the thing holds this key.
    pub fn key(key: &str) -> Self {
        FieldFilter::asked(Some(key), None, None, None).expect("a key is a filter")
    }

    /// A filter asking that the key holds this value.
    pub fn holding(key: &str, value: &str) -> Self {
        FieldFilter::asked(Some(key), Some(value), None, None).expect("a key and its value")
    }

    /// A filter asking that some key holds this value.
    pub fn anywhere(value: &str) -> Self {
        FieldFilter::asked(None, Some(value), None, None).expect("a value is a filter")
    }

    /// A filter comparing the key's value by one of the words a caller sends.
    pub fn comparing(key: &str, word: &str, value: &str) -> Self {
        FieldFilter::asked(Some(key), Some(value), Some(word), None).expect("a comparison")
    }

    /// A whole line, asked in one scope.
    pub fn expression(filter: Filter, scope: Scope) -> Self {
        FieldFilter::in_words(scope, filter)
    }

    /// The same filter asked of one record rather than of the thing.
    pub fn on_a_record(self) -> Self {
        FieldFilter {
            scope: Scope::Record,
            ..self
        }
    }
}
