//! **A container can number what it holds.** A thing whose fields carry
//! `numbers_by` names the key its members are numbered by: every descendant of
//! it, however deep, that carries that key holds a positive whole number, and
//! no two hold the same one. Archived members keep theirs, and a number a
//! retraction took back is remembered as issued, so a number is never reused.
//!
//! Nothing here knows what is being numbered. The engine reads a key a caller
//! named and a handle that ends in a number; it holds no word for rules,
//! episodes or issues.
//!
//! **The rules are pure and take what the store read.** A store reads the
//! entities and the folded fields of the things in question inside the
//! transaction that makes the write, hands them here, and refuses on the
//! answer, so the check and the write commit together. The fake does the same
//! over its own rows.

use std::collections::{BTreeMap, BTreeSet};

use super::guard::{EntityMatch, MatchReason};
use super::{Entity, EntityId, FormerHandle, MemoryError};

/// The key a collection carries to say what its members are numbered by.
pub const NUMBERS_BY: &str = "numbers_by";

/// **A positive whole number in its one spelling**: digits only, no sign, no
/// leading zero. Two spellings of one number would let `07` and `7` both be
/// held. **The largest number a machine holds is no number**: the next number is
/// the largest held plus one, so a member holding it would leave no next, and
/// nothing can hold what the arithmetic cannot step past.
pub fn whole_number(raw: &str) -> Option<u64> {
    let raw = raw.trim();
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if raw.len() > 1 && raw.starts_with('0') {
        return None;
    }
    raw.parse::<u64>().ok().filter(|n| *n > 0 && *n < u64::MAX)
}

/// **Resolve a handle through the names a store keeps**, [`resolve_handle`]'s
/// one body: a direct match wins, then the handle's own rename history and the
/// handles the held numbers make.
pub(super) fn resolve_through<'a>(
    id: &EntityId,
    known: &'a [Entity],
    former: &[FormerHandle],
) -> Option<&'a Entity> {
    resolve_walk(id, &|id| match known.iter().find(|e| &e.id == id) {
        Some(direct) => Some(direct),
        None => {
            let held = former.iter().find(|f| &f.former == id)?;
            known.iter().find(|e| e.badge.as_ref() == Some(&held.badge))
        }
    })
}

/// **A chain of numbers read through every collection it passes**, over a store's
/// own one-step lookup `flat` (a direct name, then a former handle or a held
/// number): `outer/2/5` is member 5 of the collection that member 2 of `outer`
/// is, so the prefix is resolved first and the number is read in its scope, the
/// way `recall` reads a subject. **The prefix is resolved by the same walk**, so
/// a collection that was renamed answers to its old handle and a number through
/// it still finds the member; a prefix that names nothing, or a handle that holds
/// no number, ends the walk. A store that keeps its names another way passes
/// its own `flat` and gets the same policy.
pub fn resolve_walk<'a>(
    id: &EntityId,
    flat: &dyn Fn(&EntityId) -> Option<&'a Entity>,
) -> Option<&'a Entity> {
    if let Some(found) = flat(id) {
        return Some(found);
    }
    let (outer, number) = numbered_handle(id)?;
    let inner = resolve_walk(&outer, flat)?;
    flat(&EntityId(format!("{}/{number}", inner.id)))
}

/// **`<collection>/<N>` taken apart**: the handle of the collection and the
/// number. `None` for a handle that does not end in a slash and a whole number,
/// so every ordinary handle passes through untouched.
pub fn numbered_handle(id: &EntityId) -> Option<(EntityId, u64)> {
    let (collection, number) = id.as_str().rsplit_once('/')?;
    if number.trim() != number || !collection.contains(':') {
        return None;
    }
    Some((EntityId(collection.to_string()), whole_number(number)?))
}

/// One descendant of a collection and what it holds under the collection's key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// The member's handle.
    pub handle: EntityId,
    /// The value it holds under the key, as written; `None` when it holds none.
    pub value: Option<String>,
}

/// A collection's live values and its own record of issued numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Numbered {
    pub collection: EntityId,
    pub key: String,
    pub members: Vec<Member>,
    /// All numbers issued by this collection under this key.
    pub issued: BTreeSet<u64>,
    /// Issued numbers with no holder in the State's number index.
    pub withdrawn: BTreeSet<u64>,
}

impl Numbered {
    /// The numbers held, those that are whole numbers.
    fn held(&self) -> impl Iterator<Item = u64> + '_ {
        self.members
            .iter()
            .filter_map(|m| m.value.as_deref().and_then(whole_number))
    }

    /// **The largest number issued, held or taken back, plus one.** There is no
    /// allocator: this is a read, and a race for it is caught by the guard. A
    /// number is below the largest a machine holds ([`whole_number`]), so the
    /// step cannot overflow.
    pub fn next(&self) -> u64 {
        self.held()
            .chain(self.issued.iter().copied())
            .max()
            .unwrap_or(0)
            + 1
    }

    /// The member holding `number`, if one does.
    pub fn holder_of(&self, number: u64) -> Option<&Member> {
        self.members
            .iter()
            .find(|m| m.value.as_deref().and_then(whole_number) == Some(number))
    }

    /// The handle a member holding `number` answers to through this collection.
    pub fn handle_for(&self, number: u64) -> EntityId {
        EntityId(format!("{}/{number}", self.collection))
    }

    /// **The handles of the members that hold a number**, in number order, as
    /// `<collection>/<N>` — what a miss offers instead of a guess.
    pub fn handles(&self) -> Vec<EntityId> {
        let mut numbers: Vec<u64> = self.held().collect();
        numbers.sort_unstable();
        numbers.dedup();
        numbers.into_iter().map(|n| self.handle_for(n)).collect()
    }
}

/// **Every descendant of `root`, however deep**, by the parent pointers. Merged
/// things are not members: a merge appends an event and moves no row, and the
/// survivor serves what the folded thing held, so the folded thing's own number
/// is held by the survivor or by nobody ([`refuses_numbering`] asks which). A
/// cycle in the pointers ends the walk rather than looping.
pub fn descendants<'a>(root: &EntityId, entities: &'a [Entity]) -> Vec<&'a Entity> {
    below(root, entities, false)
}

fn below<'a>(root: &EntityId, entities: &'a [Entity], folded_too: bool) -> Vec<&'a Entity> {
    let mut found: Vec<&Entity> = Vec::new();
    let mut seen: BTreeSet<&EntityId> = BTreeSet::from([root]);
    let mut frontier: Vec<&EntityId> = vec![root];
    while let Some(parent) = frontier.pop() {
        for entity in entities.iter().filter(|e| {
            e.parent.as_ref() == Some(parent) && (folded_too || e.merged_into.is_none())
        }) {
            if seen.insert(&entity.id) {
                found.push(entity);
                frontier.push(&entity.id);
            }
        }
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

/// The numbered collection a thing is, if its fields name a numbering key.
pub fn collection_of(
    collection: &EntityId,
    entities: &[Entity],
    fields: &BTreeMap<EntityId, BTreeMap<String, String>>,
    issued: &BTreeSet<u64>,
) -> Option<Numbered> {
    let key = fields.get(collection)?.get(NUMBERS_BY)?.trim();
    if key.is_empty() {
        return None;
    }
    let members: Vec<Member> = descendants(collection, entities)
        .into_iter()
        .map(|entity| Member {
            handle: entity.id.clone(),
            value: fields
                .get(&entity.id)
                .and_then(|held| held.get(key))
                .cloned(),
        })
        .collect();
    let held: BTreeSet<u64> = members
        .iter()
        .filter_map(|member| member.value.as_deref().and_then(whole_number))
        .collect();
    Some(Numbered {
        collection: collection.clone(),
        key: key.to_string(),
        members,
        issued: issued.clone(),
        withdrawn: issued.difference(&held).copied().collect(),
    })
}

/// Judge a write by the collection before and after its actual events.
/// A new key tests every member. An unchanged key tests the touched members,
/// then requires every previously held number to have a holder after the write.
/// A retraction does not ask this question.
pub fn refuses_numbering(
    before: Option<&Numbered>,
    after: Option<&Numbered>,
    touched: &BTreeSet<EntityId>,
    blank: &BTreeSet<EntityId>,
) -> Option<MemoryError> {
    let same_key = before
        .zip(after)
        .is_some_and(|(old, new)| old.key == new.key);
    if !same_key {
        if let Some(old) = before
            && let Some((member, number)) = old
                .members
                .iter()
                .filter_map(|member| Some((member, whole_number(member.value.as_deref()?)?)))
                .min_by(|a, b| a.0.handle.cmp(&b.0.handle))
        {
            return Some(MemoryError::NumberFreed {
                collection: old.collection.to_string(),
                key: old.key.clone(),
                number,
                holder: member.handle.to_string(),
            });
        }
        let new = after?;
        let mut unfit: Vec<String> = new
            .members
            .iter()
            .filter_map(|member| {
                let raw = member.value.as_deref()?;
                let number = whole_number(raw);
                let twice = number.is_some_and(|number| {
                    new.members.iter().any(|other| {
                        other.handle != member.handle
                            && other.value.as_deref().and_then(whole_number) == Some(number)
                    })
                });
                (number.is_none() || twice).then(|| format!("{} ({raw})", member.handle))
            })
            .collect();
        unfit.sort();
        return (!unfit.is_empty()).then(|| MemoryError::MembersBreakNumbering {
            collection: new.collection.to_string(),
            key: new.key.clone(),
            members: unfit,
        });
    }
    let old = before?;
    let new = after?;
    let old_value = |handle: &EntityId| {
        old.members
            .iter()
            .find(|member| &member.handle == handle)
            .and_then(|member| member.value.as_deref())
    };
    for member in &new.members {
        if !touched.contains(&member.handle) {
            continue;
        }
        let raw = member
            .value
            .as_deref()
            .or_else(|| blank.contains(&member.handle).then_some(""));
        if let Some(raw) = raw
            && whole_number(raw).is_none()
            && old_value(&member.handle) != Some(raw)
        {
            return Some(MemoryError::NotANumber {
                collection: old.collection.to_string(),
                key: old.key.clone(),
                value: raw.to_string(),
            });
        }
    }
    for handle in touched {
        let Some(member) = new.members.iter().find(|member| &member.handle == handle) else {
            continue;
        };
        let Some(number) = member.value.as_deref().and_then(whole_number) else {
            continue;
        };
        let rivals: Vec<&Member> = new
            .members
            .iter()
            .filter(|other| {
                &other.handle != handle
                    && other.value.as_deref().and_then(whole_number) == Some(number)
            })
            .collect();
        if let Some(holder) = rivals
            .iter()
            .find(|other| !touched.contains(&other.handle))
            .or(rivals.first())
        {
            return Some(MemoryError::NumberTaken {
                collection: old.collection.to_string(),
                key: old.key.clone(),
                number,
                holder: holder.handle.to_string(),
                next: new.next(),
            });
        }
    }
    for handle in touched {
        let Some(number) = new
            .members
            .iter()
            .find(|member| &member.handle == handle)
            .and_then(|member| member.value.as_deref())
            .and_then(whole_number)
        else {
            continue;
        };
        if old.withdrawn.contains(&number)
            && old_value(handle).and_then(whole_number) != Some(number)
        {
            return Some(MemoryError::NumberRetired {
                collection: old.collection.to_string(),
                key: old.key.clone(),
                number,
                next: new.next(),
            });
        }
    }
    for member in &old.members {
        let Some(number) = member.value.as_deref().and_then(whole_number) else {
            continue;
        };
        if new.holder_of(number).is_none() {
            return Some(MemoryError::NumberFreed {
                collection: old.collection.to_string(),
                key: old.key.clone(),
                number,
                holder: member.handle.to_string(),
            });
        }
    }
    None
}

/// Compare the two records before a merge joins them, including an empty root.
pub fn refuses_issued_by_both(folded: &Numbered, survivor: &Numbered) -> Option<MemoryError> {
    folded.withdrawn.iter().copied().find_map(|number| {
        if let Some(holder) = survivor.holder_of(number) {
            return Some(MemoryError::NumberTaken {
                collection: survivor.collection.to_string(),
                key: survivor.key.clone(),
                number,
                holder: holder.handle.to_string(),
                next: survivor.next(),
            });
        }
        survivor
            .withdrawn
            .contains(&number)
            .then(|| MemoryError::NumberRetired {
                collection: survivor.collection.to_string(),
                key: survivor.key.clone(),
                number,
                next: survivor.next(),
            })
    })
}

/// A held number keeps its holder in the collection through every write.
pub fn freed_words(collection: &str, key: &str, number: &u64, holder: &str) -> String {
    format!(
        "'{collection}' numbers its members by '{key}', and this write would leave {holder} \
         without {number}"
    )
}

/// The day every derived former handle carries. **No rename happened**: the
/// entry exists because a member holds a number, and moves when the number does.
pub const NUMBERED_DAY: jiff::civil::Date = jiff::civil::date(1970, 1, 1);

/// **Every `<collection>/<N>` handle, as a former handle**: each numbered
/// member answers to the handle its number makes, through the same second tier
/// a renamed thing answers to its old name through, so every place that
/// resolves a handle resolves these with no code of its own (rule 498). They
/// are derived on every read and stored nowhere, so a number that moves takes
/// its handle with it, and a pointer, which holds a permanent id, never holds
/// one.
pub fn derived_formers(
    entities: &[Entity],
    fields: &BTreeMap<EntityId, BTreeMap<String, String>>,
) -> Vec<FormerHandle> {
    let mut derived = Vec::new();
    for collection in entities {
        let Some(scope) = collection_of(&collection.id, entities, fields, &BTreeSet::new()) else {
            continue;
        };
        for handle in scope.handles() {
            let Some((_, number)) = numbered_handle(&handle) else {
                continue;
            };
            let Some(holder) = scope.holder_of(number) else {
                continue;
            };
            let Some(badge) = entities
                .iter()
                .find(|e| e.id == holder.handle)
                .and_then(|e| e.badge.clone())
            else {
                continue;
            };
            derived.push(FormerHandle {
                former: handle,
                badge,
                changed_at: NUMBERED_DAY,
            });
        }
    }
    derived
}

/// **What a miss on `<collection>/<N>` offers**: the numbers the collection
/// holds, as handles, each with the member's name. `None` when the handle is not
/// a numbered one or its collection is not a numbered collection, so the
/// ordinary near-miss screen answers instead.
pub fn nearest_numbers(
    asked: &EntityId,
    entities: &[Entity],
    fields: &BTreeMap<EntityId, BTreeMap<String, String>>,
) -> Option<Vec<EntityMatch>> {
    let (collection, _) = numbered_handle(asked)?;
    let scope = collection_of(&collection, entities, fields, &BTreeSet::new())?;
    Some(
        scope
            .handles()
            .into_iter()
            .filter_map(|handle| {
                let (_, number) = numbered_handle(&handle)?;
                let holder = scope.holder_of(number)?;
                let member = entities.iter().find(|e| e.id == holder.handle)?;
                Some(EntityMatch {
                    handle,
                    kind: member.kind,
                    name: member.name.clone(),
                    source: member.source.clone(),
                    reason: MatchReason::HeldNumber,
                    told_apart_by: None,
                })
            })
            .collect(),
    )
}

/// What a read of a numbered collection adds: the key and the number the next
/// member takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Numbering {
    /// The key the members are numbered by.
    pub key: String,
    /// The largest number held, archived included, plus one.
    pub next_number: u64,
}

impl From<&Numbered> for Numbering {
    fn from(scope: &Numbered) -> Self {
        Numbering {
            key: scope.key.clone(),
            next_number: scope.next(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Archived;

    fn handle(raw: &str) -> EntityId {
        EntityId(raw.to_string())
    }

    #[test]
    fn a_number_has_one_spelling() {
        assert_eq!(whole_number("7"), Some(7));
        assert_eq!(whole_number(" 12 "), Some(12));
        assert_eq!(whole_number("18446744073709551614"), Some(u64::MAX - 1));
        for refused in [
            "",
            "0",
            "07",
            "-3",
            "+3",
            "2.5",
            "1e3",
            "seven",
            "1 2",
            "18446744073709551615",
            "18446744073709551616",
        ] {
            assert_eq!(whole_number(refused), None, "{refused:?}");
        }
    }

    /// **A numbered handle is a handle to read, write to and point at, and it
    /// is never a handle to make.** A thing created or renamed to one would
    /// shadow the member the number names, because a direct match wins.
    #[test]
    fn a_numbered_handle_is_a_handle_to_take_and_never_one_to_make() {
        use crate::memory::tests::validate_subject;
        use crate::memory::{validate_entity, validate_new_handle};
        // A booted store is what loads the kinds a handle's kind is asked of.
        for taken in [
            "topic:contract-ordinances/2",
            "topic:contract-ordinances/2/3",
            "topic:contract-ordinances/12",
        ] {
            assert!(validate_subject(&handle(taken)).is_ok(), "{taken}");
            assert!(validate_new_handle(&handle(taken)).is_err(), "{taken}");
            assert!(
                validate_entity(
                    &crate::memory::kinds::KindSet::shipped(),
                    &handle(taken),
                    "Name",
                    &[],
                    "test",
                    None,
                    None
                )
                .is_err(),
                "{taken} is not a handle to make"
            );
        }
        for refused in [
            "topic:contract-ordinances/0",
            "topic:contract-ordinances/07",
            "topic:contract-ordinances/",
            "topic:contract-ordinances//2",
            "topic:contract-ordinances/two",
            "topic:/2",
            "topic:contract-ordinances/2/",
        ] {
            assert!(validate_subject(&handle(refused)).is_err(), "{refused}");
        }
        assert!(validate_new_handle(&handle("topic:contract-ordinances")).is_ok());
        assert!(
            validate_entity(
                &crate::memory::kinds::KindSet::shipped(),
                &handle("topic:contract-ordinances"),
                "Name",
                &[],
                "test",
                None,
                Some(&handle("topic:contract-ordinances/2")),
            )
            .is_ok(),
            "a numbered handle may be a parent"
        );
    }

    #[test]
    fn a_handle_ending_in_a_number_is_taken_apart_and_no_other_is() {
        assert_eq!(
            numbered_handle(&handle("topic:contract-ordinances/32")),
            Some((handle("topic:contract-ordinances"), 32))
        );
        for plain in [
            "topic:contract-ordinances",
            "topic:contract-ordinances/",
            "topic:contract-ordinances/0",
            "topic:contract-ordinances/07",
            "topic:contract-ordinances/two",
            "topic:contract-ordinances/ 2",
            "/2",
        ] {
            assert_eq!(numbered_handle(&handle(plain)), None, "{plain}");
        }
    }

    /// A scope with held values and the numbers its record reserves.
    fn scope(members: &[(&str, Option<&str>, &[u64])]) -> Numbered {
        let issued: BTreeSet<u64> = members
            .iter()
            .flat_map(|(_, _, issued)| issued.iter().copied())
            .collect();
        Numbered {
            collection: handle("topic:alpha"),
            key: "number".into(),
            members: members
                .iter()
                .map(|(member, value, _)| Member {
                    handle: handle(member),
                    value: value.map(str::to_string),
                })
                .collect(),
            withdrawn: issued.clone(),
            issued,
        }
    }

    enum Edit {
        Set {
            handle: EntityId,
            value: Option<String>,
        },
        Leave(EntityId),
    }

    fn refuses_numbering(before: &Numbered, edits: &[Edit]) -> Option<MemoryError> {
        let mut after = before.clone();
        let mut touched = BTreeSet::new();
        let mut blank = BTreeSet::new();
        for edit in edits {
            match edit {
                Edit::Leave(handle) => after.members.retain(|member| &member.handle != handle),
                Edit::Set { handle, value } => {
                    touched.insert(handle.clone());
                    if value.as_deref() == Some("") {
                        blank.insert(handle.clone());
                    }
                    if let Some(member) = after
                        .members
                        .iter_mut()
                        .find(|member| &member.handle == handle)
                    {
                        member.value = value.clone();
                    } else {
                        after.members.push(Member {
                            handle: handle.clone(),
                            value: value.clone(),
                        });
                    }
                }
            }
        }
        super::refuses_numbering(Some(before), Some(&after), &touched, &blank)
    }

    #[derive(Default)]
    struct Change {
        holds: Vec<(EntityId, BTreeMap<String, String>)>,
        leaves: Vec<EntityId>,
        moved: Vec<(EntityId, BTreeMap<String, String>)>,
    }

    struct Founding {
        old: Option<Numbered>,
        new: Option<Numbered>,
    }
    impl Founding {
        fn refuses(&self) -> Option<MemoryError> {
            super::refuses_numbering(
                self.old.as_ref(),
                self.new.as_ref(),
                &BTreeSet::new(),
                &BTreeSet::new(),
            )
        }
    }

    struct Reach {
        scopes: Vec<Numbered>,
        chain: BTreeSet<EntityId>,
        founded: Vec<Founding>,
    }
    impl Reach {
        fn refuses(&self, change: &Change) -> Option<MemoryError> {
            for founding in &self.founded {
                if let Some(refused) = founding.refuses() {
                    return Some(refused);
                }
            }
            for scope in &self.scopes {
                let inside =
                    |handle: &EntityId| scope.members.iter().any(|member| &member.handle == handle);
                let mut edits: Vec<Edit> = change
                    .leaves
                    .iter()
                    .filter(|handle| inside(handle))
                    .map(|handle| Edit::Leave(handle.clone()))
                    .collect();
                edits.extend(
                    change
                        .holds
                        .iter()
                        .filter(|(handle, _)| inside(handle))
                        .map(|(handle, fields)| Edit::Set {
                            handle: handle.clone(),
                            value: fields.get(&scope.key).cloned(),
                        }),
                );
                for (handle, fields) in &change.moved {
                    if self.chain.contains(&scope.collection) {
                        edits.push(Edit::Set {
                            handle: handle.clone(),
                            value: fields.get(&scope.key).cloned(),
                        });
                    } else if inside(handle) {
                        edits.push(Edit::Leave(handle.clone()));
                    }
                }
                if let Some(refused) = refuses_numbering(scope, &edits) {
                    return Some(refused);
                }
            }
            None
        }
    }

    /// One thing as the roster lists it, under `parent`.
    fn row(id: &str, parent: Option<&str>) -> Entity {
        let id = handle(id);
        Entity {
            folded_names: Vec::new(),
            kind: id.kind().expect("the fixtures use well-formed handles"),
            id,
            name: "Row".into(),
            aliases: Vec::new(),
            source: "user-named".into(),
            crm: None,
            parent: parent.map(handle),
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        }
    }

    /// A row the roster lists as archived: a repealed member still sits in its
    /// collection.
    fn repealed(row: Entity) -> Entity {
        Entity {
            archived: Some(Archived {
                reason: "repealed".into(),
                at: jiff::Timestamp::UNIX_EPOCH,
            }),
            ..row
        }
    }

    fn fields_of(rows: &[(&str, &str, &str)]) -> BTreeMap<EntityId, BTreeMap<String, String>> {
        let mut held: BTreeMap<EntityId, BTreeMap<String, String>> = BTreeMap::new();
        for (id, key, value) in rows {
            held.entry(handle(id))
                .or_default()
                .insert(key.to_string(), value.to_string());
        }
        held
    }

    /// One line that names the refusal's variant, its holder and its number, so a
    /// row pins which refusal it is and not only whom it names.
    fn refusal_line(answer: Option<&MemoryError>) -> Option<String> {
        answer.map(|refusal| match refusal {
            MemoryError::NumberTaken { holder, number, .. } => format!("taken {holder} {number}"),
            MemoryError::NumberFreed { holder, number, .. } => format!("freed {holder} {number}"),
            other => panic!("not a numbering refusal: {other:?}"),
        })
    }

    /// **Where a thing sits decides which numbers hold it, and a number moves
    /// with what carries it.** Alpha holds 2 in beta and 3 in a retired member,
    /// and a retraction took 9 back. Each row is a write path's change: a move in
    /// (a reparent), a move out, a fold out and a fold into a member that stays.
    #[test]
    fn a_write_that_moves_things_is_judged_by_the_numbers_it_carries() {
        let numbers = |value: &str| BTreeMap::from([("number".to_string(), value.to_string())]);
        let reach = |chain: &[&str]| Reach {
            scopes: vec![scope(&[
                ("thing:beta", Some("2"), &[]),
                ("thing:gamma", Some("3"), &[]),
                ("thing:delta", None, &[9]),
                ("thing:epsilon", None, &[]),
            ])],
            chain: chain.iter().map(|c| handle(c)).collect(),
            founded: Vec::new(),
        };
        let holds =
            |id: &str, value: Option<&str>| (handle(id), value.map(numbers).unwrap_or_default());
        // (row, chain the thing lands in, the change, the refusal as one line, or None)
        type Row<'a> = (&'a str, &'a [&'a str], Change, Option<&'a str>);
        let rows: Vec<Row> = vec![
            (
                "a move in of a thing holding a number the collection holds",
                &["topic:alpha"],
                Change {
                    moved: vec![holds("thing:zeta", Some("2"))],
                    ..Default::default()
                },
                Some("taken thing:beta 2"),
            ),
            (
                "a move in of a thing holding a free number",
                &["topic:alpha"],
                Change {
                    moved: vec![holds("thing:zeta", Some("12"))],
                    ..Default::default()
                },
                None,
            ),
            (
                "a move of a member out of the collection",
                &[],
                Change {
                    moved: vec![holds("thing:beta", Some("2"))],
                    ..Default::default()
                },
                Some("freed thing:beta 2"),
            ),
            (
                "a move of a member inside the collection",
                &["topic:alpha"],
                Change {
                    moved: vec![holds("thing:beta", Some("2"))],
                    ..Default::default()
                },
                None,
            ),
            (
                "a fold of a number's member into a thing outside",
                &[],
                Change {
                    leaves: vec![handle("thing:beta")],
                    holds: vec![holds("thing:eta", None)],
                    ..Default::default()
                },
                Some("freed thing:beta 2"),
            ),
            (
                "a fold of a number's member into a member that serves it",
                &[],
                Change {
                    leaves: vec![handle("thing:beta")],
                    holds: vec![holds("thing:epsilon", Some("2"))],
                    ..Default::default()
                },
                None,
            ),
            (
                "a fold of a member that holds none",
                &[],
                Change {
                    leaves: vec![handle("thing:epsilon")],
                    holds: vec![holds("thing:beta", Some("2"))],
                    ..Default::default()
                },
                None,
            ),
            (
                "a fold of a thing holding a held number into a member that holds none",
                &[],
                Change {
                    leaves: vec![handle("thing:eta")],
                    holds: vec![holds("thing:epsilon", Some("2"))],
                    ..Default::default()
                },
                Some("taken thing:beta 2"),
            ),
        ];
        for (rule, chain, change, expected) in rows {
            let answer = reach(chain).refuses(&change);
            assert_eq!(refusal_line(answer.as_ref()).as_deref(), expected, "{rule}");
        }
    }

    /// A member can leave after its number was withdrawn. The collection keeps
    /// the issued record, including when a merge leaves a sibling to serve it.
    #[test]
    fn a_member_whose_number_was_taken_back_can_leave_without_releasing_it() {
        let before = scope(&[("thing:delta", None, &[9]), ("thing:epsilon", None, &[])]);
        let out = [Edit::Leave(handle("thing:delta"))];
        assert_eq!(refuses_numbering(&before, &out), None);
        let folded = [
            Edit::Leave(handle("thing:delta")),
            Edit::Set {
                handle: handle("thing:epsilon"),
                value: None,
            },
        ];
        assert_eq!(
            refuses_numbering(&before, &folded),
            None,
            "a sibling serves it"
        );
        let after = scope(&[("thing:epsilon", None, &[9])]);
        let again = [Edit::Set {
            handle: handle("thing:epsilon"),
            value: Some("9".into()),
        }];
        assert!(
            matches!(
                refuses_numbering(&after, &again),
                Some(MemoryError::NumberRetired {
                    number: 9,
                    next: 10,
                    ..
                })
            ),
            "9 stays issued after the fold"
        );
    }

    /// **A collection is founded only over members that already keep its
    /// promise**, and a key change or removal frees the numbers held under the
    /// old key. Each row is a founding: the collection as it numbers now, if it
    /// does, and as the write would have it.
    #[test]
    fn a_founding_is_refused_for_what_the_members_hold_and_for_what_it_frees() {
        let founded = |old: Option<Numbered>, new: Option<Numbered>| Founding { old, new };
        let under_ordinal = |members: &[(&str, Option<&str>, &[u64])]| Numbered {
            key: "ordinal".into(),
            ..scope(members)
        };
        // (row, founding, expected members named by a MembersBreakNumbering, or the
        // holder a NumberFreed names)
        enum Said<'a> {
            Lands,
            Breaks(&'a [&'a str]),
            Frees(&'a str),
        }
        let rows: Vec<(&str, Founding, Said)> = vec![
            (
                "two members hold one number: both are named",
                founded(
                    None,
                    Some(scope(&[
                        ("thing:beta", Some("5"), &[]),
                        ("thing:gamma", Some("5"), &[]),
                    ])),
                ),
                Said::Breaks(&["thing:beta", "thing:gamma"]),
            ),
            (
                "a value that is no number: its holder is named",
                founded(None, Some(scope(&[("thing:beta", Some("five"), &[])]))),
                Said::Breaks(&["thing:beta"]),
            ),
            (
                "distinct numbers and a member with none",
                founded(
                    None,
                    Some(scope(&[
                        ("thing:beta", Some("1"), &[]),
                        ("thing:gamma", None, &[]),
                        ("thing:delta", Some("3"), &[]),
                    ])),
                ),
                Said::Lands,
            ),
            (
                "another key frees what the old key held",
                founded(
                    Some(scope(&[("thing:beta", Some("1"), &[])])),
                    Some(under_ordinal(&[("thing:beta", None, &[])])),
                ),
                Said::Frees("thing:beta"),
            ),
            (
                "the key taken off frees what it held",
                founded(Some(scope(&[("thing:beta", Some("1"), &[])])), None),
                Said::Frees("thing:beta"),
            ),
            (
                "another key over members that hold no number",
                founded(
                    Some(scope(&[("thing:beta", None, &[])])),
                    Some(under_ordinal(&[("thing:beta", None, &[])])),
                ),
                Said::Lands,
            ),
            (
                "the key taken off with no number held",
                founded(Some(scope(&[("thing:beta", None, &[])])), None),
                Said::Lands,
            ),
        ];
        for (rule, founding, said) in rows {
            match (said, founding.refuses()) {
                (Said::Lands, None) => {}
                (Said::Breaks(named), Some(MemoryError::MembersBreakNumbering { members, .. })) => {
                    for member in named {
                        assert!(
                            members.iter().any(|m| m.starts_with(member)),
                            "{rule}: {members:?}"
                        );
                    }
                }
                (Said::Frees(holder), Some(MemoryError::NumberFreed { holder: named, .. })) => {
                    assert_eq!(named, holder, "{rule}");
                }
                (_, answer) => panic!("{rule}: {answer:?}"),
            }
        }
    }

    /// **Archiving a member that carries a taken-back number keeps the number
    /// issued.** Delta carries 9 and is then listed as archived: the next number
    /// stays 10, 9 is refused as retired when a sibling asks for it, and 10 is
    /// free.
    #[test]
    fn archiving_a_member_that_carries_a_taken_back_number_keeps_it_issued() {
        let rows = [
            row("topic:alpha", None),
            repealed(row("thing:delta", Some("topic:alpha"))),
            row("thing:epsilon", Some("topic:alpha")),
        ];
        let fields = fields_of(&[("topic:alpha", NUMBERS_BY, "number")]);
        let retired = BTreeSet::from([9]);
        let collection =
            collection_of(&handle("topic:alpha"), &rows, &fields, &retired).expect("it numbers");
        assert_eq!(collection.next(), 10, "the archived member's 9 counts");
        let asking = |number: &str| {
            refuses_numbering(
                &collection,
                &[Edit::Set {
                    handle: handle("thing:epsilon"),
                    value: Some(number.into()),
                }],
            )
        };
        assert!(
            matches!(
                asking("9"),
                Some(MemoryError::NumberRetired {
                    number: 9,
                    next: 10,
                    ..
                })
            ),
            "9 stays issued: {:?}",
            asking("9")
        );
        assert_eq!(asking("10"), None, "the next number is free");
    }

    /// **The whole subtree is the scope, and a thing outside it is not.** A
    /// grandchild's number belongs to the collection, an archived member's number
    /// still counts toward the next, and a thing outside holds any number.
    #[test]
    fn a_collection_reads_its_whole_subtree_and_counts_what_was_issued() {
        let rows = [
            row("topic:alpha", None),
            row("thing:beta", Some("topic:alpha")),
            row("thing:gamma", Some("thing:beta")),
            repealed(row("thing:delta", Some("topic:alpha"))),
            row("thing:omega", None),
        ];
        let fields = fields_of(&[
            ("topic:alpha", NUMBERS_BY, "number"),
            ("thing:beta", "number", "1"),
            ("thing:gamma", "number", "6"),
            ("thing:delta", "number", "3"),
            ("thing:omega", "number", "2"),
        ]);
        let retired = BTreeSet::new();
        let collection =
            collection_of(&handle("topic:alpha"), &rows, &fields, &retired).expect("it numbers");
        assert_eq!(
            collection.holder_of(6).map(|m| m.handle.as_str()),
            Some("thing:gamma"),
            "a grandchild's number is held in the collection"
        );
        assert_eq!(
            collection.holder_of(2),
            None,
            "a thing outside holds its own 2"
        );
        assert_eq!(
            collection.next(),
            7,
            "the largest held, archived included, plus one"
        );
        assert_eq!(
            collection.handles(),
            ["topic:alpha/1", "topic:alpha/3", "topic:alpha/6"].map(handle),
            "each held number is a handle, in number order"
        );
        assert!(
            collection_of(&handle("thing:beta"), &rows, &fields, &retired).is_none(),
            "a member that numbers nothing says nothing"
        );
        let taken_back = BTreeSet::from([9]);
        assert_eq!(
            collection_of(&handle("topic:alpha"), &rows, &fields, &taken_back)
                .expect("it numbers")
                .next(),
            10,
            "a number a retraction took back counts"
        );
    }
}
