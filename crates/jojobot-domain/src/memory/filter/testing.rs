//! What only the cases call.

use super::*;

impl Filter {
    /// A leaf asking that the key holds this value.
    pub fn equals(key: &str, wanted: &str) -> Filter {
        Filter::leaf(Some(key), Test::Equals(wanted.to_string()))
    }

    /// A leaf asking that the key is held and holds something else.
    pub fn not_equals(key: &str, wanted: &str) -> Filter {
        Filter::leaf(Some(key), Test::NotEquals(wanted.to_string()))
    }

    /// A leaf asking that the key holds one of these values.
    pub fn is_in(key: &str, wanted: &[&str]) -> Filter {
        let wanted = wanted.iter().map(|value| value.to_string()).collect();
        Filter::leaf(Some(key), Test::In(wanted))
    }

    /// A leaf asking that the key's list holds this item.
    pub fn contains(key: &str, item: &str) -> Filter {
        Filter::leaf(Some(key), Test::Contains(item.to_string()))
    }

    /// A leaf asking that the key's value stands in this order to a date or a number.
    pub fn ordering(key: &str, op: Op, holds: ValueType, against: &str) -> Filter {
        let against = Orderable::read(holds, against).expect("a value of that type");
        Filter::leaf(Some(key), Test::Order(op, against))
    }

    /// A leaf asking about the value under any key at all.
    pub fn anywhere(test: Test) -> Filter {
        Filter::leaf(None, test)
    }
}
