//! What only the cases call.

use super::*;

/// **The values an expression compares keys against**, in the order written, or
/// the refusal the expression earns. A relative date is a value like any other
/// word: it names no thing.
pub fn value_words(text: &str) -> Result<Vec<ValueWord>, MemoryError> {
    // Whether it reads does not depend on the day, so a fixed one is read.
    read(text, &Values::on(Date::constant(2000, 1, 1))).map(|line| line.values)
}

/// Read an expression into a filter tree. `today` is the asker's day, which a
/// relative date is resolved against.
pub fn parse(text: &str, today: Date) -> Result<Filter, MemoryError> {
    let read = read(text, &Values::on(today))?;
    Ok(read.filter.expect("a line with no inputs drops no term"))
}
