//! **A work item or project is not finished while a list hung on it has an open
//! entry.** The one read of those entries, shared by every store: a store
//! gathers the lists under the thing inside its own write and hands them here,
//! and [`super::guard_fit_resolved`] refuses with what this names.

use super::{Fact, MemoryError, entries, kinds};
use std::collections::BTreeMap;

/// **Whether a write moves a thing to done**: a work item or project whose
/// status says the shipped word after the write and did not before. Only this
/// write gathers lists, so every other write pays nothing. An instance word
/// mapped to done is not the shipped word and is not checked.
pub fn moves_to_done(
    kind: &str,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> bool {
    let says_done = |fields: &BTreeMap<String, String>| {
        fields
            .get(kinds::STATUS)
            .is_some_and(|word| word.trim() == kinds::FINISHED)
    };
    kinds::holds_columns(kind) && says_done(after) && !says_done(before)
}

/// **What a caller who insists sends**: the token a refusal minted and the
/// written reason, checked by the verb for a reason that counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Override {
    pub token: String,
    pub reason: String,
}

/// **The token the refusal of an unmet need mints**, by the one mint every refusal
/// uses (rule 766). It answers for the thing and the needs as they stand, so it
/// lifts no other refusal and no other thing's.
pub fn unmet_needs_token(subject: &str, needs: &[String]) -> String {
    super::guard::override_token(
        &super::EntityId(format!("needs:{subject}#{}", needs.join("\n"))),
        &[],
    )
}

/// **Whether this override lifts the refusal of these unmet needs**: it carries the
/// token that refusal mints and a reason that is not blank.
pub fn lifts_unmet_needs(subject: &str, needs: &[String], overriding: Option<&Override>) -> bool {
    overriding.is_some_and(|insisting| {
        !insisting.reason.trim().is_empty() && insisting.token == unmet_needs_token(subject, needs)
    })
}

/// **Whether a write finishes the thing**, by the predicate the rest of the system reads
/// ([`super::completion`]): a work item or project whose status means done after the
/// write and did not before, a word the instance maps to done included, or a promise that
/// holds an ending after it and held none before. `instance` reads the instance's own
/// fields, and is asked only when the status changed.
pub fn finishes(
    kind: &str,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    instance: &dyn Fn() -> BTreeMap<String, String>,
) -> bool {
    if kinds::holds_columns(kind) {
        if after.get(kinds::STATUS) == before.get(kinds::STATUS) {
            return false;
        }
        let instance = instance();
        return super::completion::status_met(kind, after, &instance)
            && !super::completion::status_met(kind, before, &instance);
    }
    let instance = BTreeMap::new();
    kind == "promise"
        && super::completion::is_met(kind, after, &instance)
        && !super::completion::is_met(kind, before, &instance)
}

/// **What the needs of a thing read through**: each handle's kind, fields and whether it
/// is archived, and the instance's status words. A store gathers them for the handles a
/// write names and hands them here.
#[derive(Default)]
pub struct NeedsRead {
    /// Each handle named, with its kind token, folded fields and archived flag.
    pub named: BTreeMap<String, (String, BTreeMap<String, String>, bool)>,
    /// The instance's own fields: what its status words mean.
    pub instance: BTreeMap<String, String>,
}

impl super::readiness::Lookup for NeedsRead {
    fn thing(&self, handle: &str) -> Option<super::readiness::Subject<'_>> {
        self.named
            .get(handle)
            .map(|(kind, fields, archived)| super::readiness::Subject {
                kind,
                fields,
                archived: *archived,
            })
    }

    fn instance(&self) -> &BTreeMap<String, String> {
        &self.instance
    }
}

/// **The needs that are not met**, each as `handle (why)`, read off the `depends_on`
/// value a write leaves. A need that nothing can ever finish does not count: waiting on a
/// person is `waiting_on`.
pub fn unmet_needs(held: &str, read: &NeedsRead) -> Vec<String> {
    use super::readiness::{Blocker, DEPENDS_ON, Why};
    let needs = BTreeMap::from([(DEPENDS_ON.to_string(), held.to_string())]);
    let subject = super::readiness::Subject {
        kind: "work",
        fields: &needs,
        archived: false,
    };
    super::readiness::blocked_by(&subject, read)
        .into_iter()
        .filter_map(|blocker| match blocker {
            Blocker::Dependency { handle, why } => {
                let words = match why {
                    Why::Unfinished => "not finished",
                    Why::Archived => "archived",
                    Why::Dangling => "names nothing",
                    Why::UnmappedStatus => "holds a status word that is not finished",
                    Why::Never => return None,
                };
                Some(format!("{handle} ({words})"))
            }
            _ => None,
        })
        .collect()
}

/// **The refusal of a write that finishes a thing while a need is unmet**, or none: no
/// need is unmet, or the override carries the token this refusal mints and a reason.
pub fn refusal_of_unmet_needs(
    subject: &str,
    held: &str,
    read: &NeedsRead,
    overriding: Option<&Override>,
) -> Option<MemoryError> {
    let unmet = unmet_needs(held, read);
    if unmet.is_empty() || lifts_unmet_needs(subject, &unmet, overriding) {
        return None;
    }
    Some(MemoryError::UnmetNeeds {
        subject: subject.to_string(),
        needs: unmet.into(),
    })
}

/// One list hung on a thing: the fields it holds and every claim on it.
pub struct HungList<'a> {
    pub fields: &'a BTreeMap<String, String>,
    pub facts: &'a [Fact],
}

/// **The addresses of the open entries across these lists.** A checklist and a
/// queue count their open entries; a rotation never completes and counts none.
pub fn open_entries_of(lists: &[HungList<'_>]) -> Vec<String> {
    let mut open = Vec::new();
    for list in lists {
        let setting = entries::Setting::of(list.fields);
        if setting == entries::Setting::Back {
            continue;
        }
        let seen = entries::view(list.facts, setting);
        open.extend(seen.slots.into_iter().map(|slot| slot.address));
    }
    open
}

/// The refusal for a write that would finish a thing with these entries open.
pub fn refusal(open: &[String]) -> MemoryError {
    MemoryError::InvalidFact(format!(
        "this cannot be set done while a list on it has open entries: {}. Clear each with capture \
         on its list: tick {{entry: the address, act: done}}, or act: dropped with the reason as \
         content; then set done again",
        open.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::refusal;

    #[test]
    fn the_done_refusal_names_capture_with_tick_and_each_entry() {
        let entries = ["list:alpha#f1".to_owned(), "list:beta#f2".to_owned()];
        let message = refusal(&entries).to_string();
        for entry in &entries {
            assert!(message.contains(entry), "missing entry {entry}: {message}");
        }
        for argument in ["capture", "tick", "act"] {
            assert!(message.contains(argument), "missing {argument}: {message}");
        }
    }
}
