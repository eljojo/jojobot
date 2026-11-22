//! **The one predicate for "finished"** (rule 498).
//!
//! A kind that holds columns (work, project) is finished by its status alone; an
//! ending word it also holds changes nothing. The ending word finishes only a
//! kind with no columns (promise, rhythm, thread).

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
    if kinds::holds_columns(kind) {
        if status_met(kind, fields, instance) {
            return Completion::Met;
        }
        return match fields.get(STATUS) {
            Some(word) if kinds::meaning_of(word, instance).is_none() => {
                Completion::UnmappedStatus(word.trim().to_string())
            }
            _ => Completion::Open,
        };
    }
    match attention::ending_held(carriers, fields) {
        Some(true) => Completion::Met,
        Some(false) => Completion::Open,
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
