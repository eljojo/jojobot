//! **The claims events one declaration of a type makes.** The caller
//! hands the declaration the State holds and the new one, so the choice of events
//! is made in one place and the log cannot hold two readings of one declaration.

use jiff::Timestamp;

use super::import::live;
use super::prepare::numbering::compare;
use super::{ClaimEvent, State};
use crate::log::{Event, ObjectId};
use crate::memory::kinds::KindSet;
use crate::memory::numbered::{EDITED, NUMBERS_BY};
use crate::memory::types::{DeclaredType, Kinds};
use crate::memory::{MemoryError, types};

/// The written declaration and the fold changes admitted by its queued decision.
pub struct TypeDeclaration {
    pub declared: DeclaredType,
    pub moved: Vec<(types::FoldMove, usize)>,
}

pub(super) struct FoldOverride {
    pub token: Option<String>,
    pub reason: Option<String>,
}

/// **The keys `incoming` would fold differently, with how many things hold
/// each**, leaving out any key nothing holds (rule 498: whether a fold moves is
/// [`types::folds_moved_by`]'s answer; this adds only who is affected). A thing holds
/// a key when its fields carry it; a thing folded into another is read through
/// the survivor, and an archived thing still reads back what it holds.
pub fn fold_moves_on_held_keys(
    state: &State,
    incoming: &DeclaredType,
) -> Vec<(types::FoldMove, usize)> {
    let held = state.declared_types();
    let moves = types::folds_moved_by(incoming, &held);
    if moves.is_empty() {
        return Vec::new();
    }
    let mut counts = vec![0usize; moves.len()];
    for thing in state
        .listing(None)
        .iter()
        .filter(|thing| thing.merged_into.is_none())
    {
        let Some(object) = state.resolve(&thing.id.0) else {
            continue;
        };
        let fields = state.fields(object, &held);
        for (at, change) in moves.iter().enumerate() {
            if fields.keys().any(|key| key.trim() == change.key) {
                counts[at] += 1;
            }
        }
    }
    moves
        .into_iter()
        .zip(counts)
        .filter(|(_, things)| *things > 0)
        .collect()
}

/// **The token that lifts the refusal of one declaration's fold moves, and no
/// other**: a function of the type's name, of each key with how it would fold and
/// of the keys the declaration names.
pub fn fold_move_token(incoming: &DeclaredType, moved: &[(types::FoldMove, usize)]) -> String {
    let what = moved
        .iter()
        .map(|(change, _)| {
            format!(
                "{}:{}>{}",
                change.key,
                change.from.as_token(),
                change.to.as_token()
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    // **The declaration's keys are part of what the token answers for**, so a token
    // from the refusal of one declaration lifts no other of the same name.
    let declared = format!("{:?}", incoming.fields);
    crate::memory::guard::override_token(
        &crate::memory::EntityId(format!("type:{}#{what}#{declared}", incoming.name)),
        &[],
    )
}

/// The events of declaring `declared` when the State holds `held` for its name:
/// none when the State already holds exactly this declaration, so a seed run
/// over a log that holds the shipped types leaves the log as it was, and one
/// `TypeDeclared` otherwise.
pub fn type_declaration_events(
    held: Option<&DeclaredType>,
    declared: &DeclaredType,
    at: Timestamp,
    run: Option<String>,
) -> Vec<Event<ClaimEvent>> {
    if held == Some(declared) {
        return Vec::new();
    }
    vec![live(
        ClaimEvent::TypeDeclared {
            kind: ObjectId(declared.name.clone()),
            declaration: declared.clone(),
        },
        at,
        run,
    )]
}

/// **A declaration of a type, decided over the State**: the declaration normalized, and the
/// event that makes it, or none when the State already holds exactly it.
///
/// A caller's declaration over a shipped one is refused with what a caller's own had held,
/// when the State remembers one. A declaration that would leave a member of a numbered
/// collection with a number it did not hold is refused, each collection judged under the
/// declaration being made (a key it leaves out is no longer declared).
///
/// **What the State cannot tell is whose keys a declaration holds.** The kind-owned keys a
/// caller added to a shipped kind sit in the same declaration as the type's own, and no verb
/// declares a kind any more, so a declaration over a name that is a kind is not refused here
/// for owning the other half's keys.
pub fn prepare_declare_type(
    state: &State,
    declared: &DeclaredType,
    kinds: &KindSet,
    at: Timestamp,
    run: Option<String>,
) -> Result<(DeclaredType, Vec<Event<ClaimEvent>>), MemoryError> {
    types::validate_type(declared)?;
    let declared = declared.normalized();
    // **A reference names only a kind this store declares.** The process serves more than one
    // store and its own list of kinds holds what any of them declared, so the kinds the State
    // declares are asked, and a reference to one only another store declared is refused.
    for field in &declared.fields {
        let Some(points_at) = &field.points_at else {
            continue;
        };
        for token in points_at.as_token().split(Kinds::SEPARATOR) {
            if kinds.standing(token).is_err() {
                return Err(MemoryError::InvalidType(format!(
                    "the key '{}' points at the kind '{token}', which this store does not declare",
                    field.key
                )));
            }
        }
    }
    let kind = ObjectId(declared.name.clone());
    let held = state.declared(&kind).cloned();
    let origin = held.as_ref().map(|held| held.origin);
    types::guard_replacement(&declared, origin, |name| state.displaced_type(name))?;
    // **A counter that would not count is refused**: the build names the key, so
    // [`types::fold_of`] gives a caller's type no say, and no token lifts this.
    let mut standing = state.declared_types();
    standing.retain(|held| held.name != declared.name);
    standing.push(declared.clone());
    if let Some(field) = declared.fields.iter().find(|field| {
        field.folds == types::Fold::Sum && types::fold_of(&field.key, &standing) != types::Fold::Sum
    }) {
        return Err(MemoryError::InvalidType(format!(
            "type '{}' declares '{}' as a counter, and '{}' is a key of jojobot, which jojobot \
             alone adds up or does not. Name a key of your own for a counter",
            declared.name, field.key, field.key
        )));
    }
    // **A declaration over a name a kind holds keys under may not drop them.** The State keeps
    // one declaration for a name and a declaration replaces it whole, so one that leaves out a
    // key the name holds would take the kind's key away without a word. The State cannot say
    // whose a key is, so a key the declaration leaves out is refused whoever it was.
    if state
        .kind_objects()
        .any(|(token, _)| token == declared.name)
        && let Some(held) = &held
        && let Some(dropped) = held
            .fields
            .iter()
            .find(|field| !declared.fields.iter().any(|kept| kept.key == field.key))
    {
        return Err(MemoryError::InvalidEntity(format!(
            "'{}' already names a kind, and its key '{}' is not this declaration's to replace",
            declared.name, dropped.key
        )));
    }
    // **The collections that number by a key this declaration names or the one it replaces
    // named, as they stand before it.** A key's fold is part of what its writes come to, so
    // declaring it a counter changes what every member holds without a write to any member.
    let named: std::collections::BTreeSet<&str> = declared
        .fields
        .iter()
        .map(|field| field.key.as_str())
        .chain(
            held.iter()
                .flat_map(|held| held.fields.iter().map(|field| field.key.as_str())),
        )
        .collect();
    let numbering = state.values_from(NUMBERS_BY, "");
    let numbering = numbering.filter(|(key, _)| named.contains(key.trim()));
    let scopes: Vec<(ObjectId, String)> = numbering
        .flat_map(|(key, things)| {
            things
                .iter()
                .map(|thing| (thing.clone(), key.trim().into()))
        })
        .collect();
    let events = type_declaration_events(held.as_ref(), &declared, at, run);
    if !scopes.is_empty() {
        let after = (!events.is_empty())
            .then(|| crate::log::projection::stage_claims(state, events.iter().cloned()));
        let after = after.as_ref().unwrap_or(state);
        for scope in &scopes {
            let members = state.members_below(&scope.0);
            let read = std::iter::once(&scope.0).chain(&members);
            read.into_iter()
                .try_for_each(|thing| state.writable(thing))?;
            let refused = compare(state, after, scope, &members, &Default::default(), EDITED);
            refused.map_or(Ok(()), Err)?;
        }
    }
    Ok((declared, events))
}

/// **A declaration that changes how a key already held reads back** (rule 472): each key, how it
/// reads now and would read, how many things would change, and what lifts the refusal.
pub(in crate::log::claims) fn moves_a_fold(
    name: &str,
    moved: &[(types::FoldMove, usize)],
    token: &str,
    reason_owed: bool,
) -> MemoryError {
    let words = |fold| match fold {
        types::Fold::Sum => "a total of its writes",
        _ => "its newest write",
    };
    let keys = moved.iter().map(|(change, things)| {
        let things = match things {
            1 => "1 thing".to_string(),
            _ => format!("{things} things"),
        };
        format!(
            "`{}` reads {} now and would read {}: {things} would change",
            change.key,
            words(change.from),
            words(change.to)
        )
    });
    let keys = keys.collect::<Vec<_>>().join("; ");
    let why = match reason_owed {
        true => "The override_token was not enough: lifting this takes a reason".to_string(),
        false => format!(
            "A key folds one way for the whole instance, whichever type names it, so declaring \
             '{name}' would change what things that already hold a key read back: {keys}. That \
             token belongs to THIS refusal and lifts no other"
        ),
    };
    let say = format!(
        "{why}. If that is what you mean, re-call declare_type with override_token: \"{token}\" and \
         override_reason: \"<why these things should read differently>\""
    );
    crate::memory::decline("RefusalForFoldMoves", format!("type:{name}"), say).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::types::{Field, ValueType};
    use crate::testing::SaysNo;

    fn declared(keys: &[&str]) -> DeclaredType {
        DeclaredType::new(
            "pledge",
            keys.iter()
                .map(|key| Field::new(key, ValueType::Text))
                .collect(),
        )
    }

    /// **A declaration read before its kinds loaded is the declaration written
    /// after they did.** The State holds the field as the log decoded it, with the
    /// kinds unloaded; the kinds load; the same declaration is made again from the
    /// loaded kinds. It adds no event, whichever way each set was made.
    ///
    /// The kind set is the process's and a test elsewhere replaces it, so the load
    /// and the redeclaration are tried together a few times. The two reads of the
    /// set in one try are not atomic.
    #[test]
    fn a_declaration_read_before_its_kinds_loaded_equals_the_one_made_after() {
        use crate::memory::{EntityKind, kinds, types::Kinds};
        let pledge = |points_at: Kinds| {
            let mut field = Field::new("witness", ValueType::Reference);
            field.points_at = Some(points_at);
            DeclaredType::new("pledge", vec![field])
        };
        let read_unloaded = pledge(
            Kinds::of_logged_token("retired-lemur|retired-stoat").expect("a set names kinds"),
        );
        let mut events = None;
        for _ in 0..20 {
            kinds::intern_declared(["retired-lemur", "retired-stoat"]);
            let made = ["retired-lemur", "retired-stoat"]
                .map(EntityKind::from_token)
                .into_iter()
                .collect::<Option<Vec<_>>>()
                .and_then(|named| Kinds::any_of(&named));
            if let Some(made) = made {
                let found = type_declaration_events(
                    Some(&read_unloaded),
                    &pledge(made),
                    Timestamp::UNIX_EPOCH,
                    None,
                );
                events = Some(found);
                break;
            }
        }
        let events = events.expect("the kinds loaded in one of the tries");
        assert!(
            events.is_empty(),
            "the same declaration adds an event: {events:?}"
        );
    }

    /// **A declaration the State holds adds no event, and any other adds one**
    /// naming the type and carrying the declaration whole.
    #[test]
    fn a_declaration_makes_an_event_only_when_it_differs_from_the_one_held() {
        let at = Timestamp::UNIX_EPOCH;
        let first = declared(&["witness"]);
        let changed = declared(&["witness", "date"]);
        assert_eq!(type_declaration_events(None, &first, at, None).len(), 1);
        assert!(type_declaration_events(Some(&first), &first, at, None).is_empty());
        let events = type_declaration_events(Some(&first), &changed, at, Some("run-a".into()));
        let [event] = events.as_slice() else {
            panic!("a changed declaration makes one event: {events:?}");
        };
        assert_eq!(event.run.as_ref().map(|run| run.0.as_str()), Some("run-a"));
        assert_eq!(
            event.payload,
            ClaimEvent::TypeDeclared {
                kind: ObjectId("pledge".into()),
                declaration: changed,
            }
        );
    }

    /// **What a declaration leaves is what is served**: its keys whole, in their
    /// order and with the kinds they point at; the types in the order of their
    /// names whenever each was declared; and a name declared again once, holding
    /// the new keys only. Two types naming one key each keep what they declared.
    #[test]
    fn a_declaration_is_served_whole_by_name_and_replaces_the_one_before() {
        use crate::memory::EntityKind;
        let of = |name: &str, fields: Vec<Field>| DeclaredType::new(name, fields);
        let sent = [
            of("zebra", vec![Field::required("seats", ValueType::Text)]),
            of(
                "apple",
                vec![
                    Field::required("seats", ValueType::Number),
                    Field::pointing_at("venue", EntityKind::PLACE).needed(),
                    Field::pointing_at("part_of", EntityKind::PROJECT).needed(),
                    Field::required("booked_by", ValueType::Reference),
                ],
            ),
            of(
                "mango",
                vec![
                    Field::required("weight", ValueType::Number),
                    Field::required("sender", ValueType::Reference),
                ],
            ),
            of(
                "mango",
                vec![
                    Field::required("weight", ValueType::Number),
                    Field::required("arrives", ValueType::Date),
                ],
            ),
        ];
        let mut state = State::default();
        for declared in &sent {
            let (written, events) = prepare_declare_type(
                &state,
                declared,
                &KindSet::shipped(),
                Timestamp::UNIX_EPOCH,
                None,
            )
            .expect("a caller's own type is taken");
            assert_eq!(&written, declared, "the answer is what was declared");
            for event in &events {
                state.apply(event);
            }
        }
        let [zebra, apple, _, mango] = sent;
        assert_eq!(state.declared_types(), vec![apple, mango, zebra]);
    }

    /// **A declaration is held to the numbers it changes without a write.** A
    /// counter reads as the total of its writes, so declaring or dropping one
    /// changes what every member holds under the key. Each row is a declaration
    /// asked of a collection and what it says: refused for the number two
    /// members would share, for the number a member would no longer hold, or
    /// landed when the totals and the newest writes agree.
    #[test]
    fn a_declaration_that_changes_what_members_hold_is_held_to_the_numbers() {
        use super::super::tests::{Thing, apply, claim, created, state_of, write};
        fn member<'a>(
            handle: &'a str,
            under: &'a str,
            sets: &'a [(&'a str, &'a str)],
        ) -> Thing<'a> {
            Thing {
                handle,
                under: Some(under),
                sets,
                ..Default::default()
            }
        }
        let mut state = state_of(&[
            Thing {
                handle: "thing:alpha",
                sets: &[(crate::memory::numbered::NUMBERS_BY, "slot")],
                ..Default::default()
            },
            member("thing:beta", "thing:alpha", &[("slot", "1")]),
            member("thing:gamma", "thing:alpha", &[("slot", "2")]),
            Thing {
                handle: "thing:omega",
                sets: &[(crate::memory::numbered::NUMBERS_BY, "rack")],
                ..Default::default()
            },
            member("thing:chi", "thing:omega", &[("rack", "1")]),
            member("thing:psi", "thing:omega", &[("rack", "2")]),
            Thing {
                handle: "thing:sigma",
                sets: &[(crate::memory::numbered::NUMBERS_BY, "aisle")],
                ..Default::default()
            },
            member("thing:tau", "thing:sigma", &[("aisle", "1")]),
            member("thing:upsilon", "thing:sigma", &[("aisle", "2")]),
        ]);
        // Beta confirmed its slot once more: as a counter it holds 1 + 1.
        apply(
            &mut state,
            &created("again", claim("f2", "thing:beta", "again", 1)),
        );
        apply(&mut state, &write("again", "thing:beta", "slot", 1, "1"));
        let declare = |state: &State, declared: DeclaredType| {
            prepare_declare_type(
                state,
                &declared,
                &KindSet::shipped(),
                Timestamp::UNIX_EPOCH,
                None,
            )
        };
        let counter = |name: &str, key: &str| DeclaredType::new(name, vec![Field::summing(key)]);
        assert!(
            declare(&state, counter("visits", "visits")).is_ok(),
            "a counter on a key nothing numbers by"
        );
        let refused =
            declare(&state, counter("slots", "slot")).expect_err("two members would hold 2");
        assert!(
            refused.says_no("NumberTaken", &["already holds 2. "]),
            "the counter is refused for the number two members would share: {refused:?}"
        );
        let (declared, events) =
            declare(&state, counter("aisles", "aisle")).expect("totals of 1 and 2 are numbers");
        assert_eq!(declared.name, "aisles");
        for event in &events {
            state.apply(event);
        }
        // Tau and upsilon wrote 0 after their numbers: as counters they still hold them.
        for (record, home) in [("zero-tau", "thing:tau"), ("zero-upsilon", "thing:upsilon")] {
            apply(
                &mut state,
                &created(record, claim("f2", home, "cleared", 1)),
            );
            apply(&mut state, &write(record, home, "aisle", 1, "0"));
        }
        let (racks, events) =
            declare(&state, counter("racks", "rack")).expect("single writes sum to themselves");
        assert_eq!(racks.name, "racks");
        for event in &events {
            state.apply(event);
        }
        declare(
            &state,
            DeclaredType::new("racks", vec![Field::new("visits", ValueType::Number)]),
        )
        .expect("members whose totals and newest writes agree keep their numbers");
        let dropped = declare(
            &state,
            DeclaredType::new("aisles", vec![Field::new("visits", ValueType::Number)]),
        )
        .expect_err("without the counter both would hold 0");
        assert!(
            matches!(&dropped, MemoryError::NotANumber { key, value, .. } if key == "aisle" && value == "0"),
            "dropping the counter is refused for the number a member would hold: {dropped:?}"
        );
    }
}
