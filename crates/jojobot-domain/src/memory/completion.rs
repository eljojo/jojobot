//! **The one predicate for "finished"** (rule 498).
//!
//! Either a status that means done on a kind that holds columns, or an ending
//! word on a carrier that can end the thing, finishes it. Holding both is met by
//! whichever is true.

use super::kinds::{self, STATUS};
use crate::attention::{self, Carrier};
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Completion {
    Met,
    Open,
    /// The status word maps to no shipped word, so it is not finished.
    UnmappedStatus(String),
    /// No status and no carrier can ever finish it.
    Never,
}

/// The status alone. A due-move reads this: an ended promise keeps its day.
pub fn status_met(
    kind: &str,
    fields: &BTreeMap<String, String>,
    instance: &BTreeMap<String, String>,
) -> bool {
    kinds::holds_columns(kind)
        && fields
            .get(STATUS)
            .is_some_and(|held| kinds::meaning_of(held, instance) == Some(kinds::FINISHED))
}

pub fn completion(
    kind: &str,
    fields: &BTreeMap<String, String>,
    instance: &BTreeMap<String, String>,
) -> Completion {
    static SHIPPED: OnceLock<Vec<Box<dyn Carrier>>> = OnceLock::new();
    let shipped = SHIPPED.get_or_init(attention::shipped);
    let asked: Vec<&dyn Carrier> = shipped.iter().map(AsRef::as_ref).collect();
    completion_with(kind, fields, instance, &asked)
}

/// Over a caller's own carriers.
pub fn completion_with(
    kind: &str,
    fields: &BTreeMap<String, String>,
    instance: &BTreeMap<String, String>,
    carriers: &[&dyn Carrier],
) -> Completion {
    let ending = attention::ending_held(carriers, fields);
    if status_met(kind, fields, instance) || ending == Some(true) {
        return Completion::Met;
    }
    if kinds::holds_columns(kind) {
        return match fields.get(STATUS) {
            Some(word) if kinds::meaning_of(word, instance).is_none() => {
                Completion::UnmappedStatus(word.trim().to_string())
            }
            _ => Completion::Open,
        };
    }
    match ending {
        Some(_) => Completion::Open,
        None => Completion::Never,
    }
}

pub fn is_met(
    kind: &str,
    fields: &BTreeMap<String, String>,
    instance: &BTreeMap<String, String>,
) -> bool {
    completion(kind, fields, instance) == Completion::Met
}

#[cfg(test)]
mod tests;
