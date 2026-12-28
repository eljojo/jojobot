//! What only the cases call.

use super::*;

fn owned(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

impl Filter {
    /// A leaf asking that the key is held and holds none of these values.
    pub fn not_in(key: &str, wanted: &[&str]) -> Filter {
        Filter::leaf(Some(key), Test::NotIn(owned(wanted)))
    }

    /// A leaf asking that the key is held and holds something else.
    pub fn not_equals(key: &str, wanted: &str) -> Filter {
        Filter::leaf(Some(key), Test::NotEquals(wanted.to_string()))
    }

    /// A leaf asking that the key holds one of these values.
    pub fn is_in(key: &str, wanted: &[&str]) -> Filter {
        Filter::leaf(Some(key), Test::In(owned(wanted)))
    }
}
