//! **The claims events one declaration of a type makes.** The Dolt adapter reads
//! the declaration the State holds, and the fake reads its own State; both hand
//! it here with the new declaration, so the choice of events is made in one
//! place and the log cannot hold two readings of one declaration.

use jiff::Timestamp;

use super::import::live;
use super::{ClaimEvent, State};
use crate::log::{Event, ObjectId};
use crate::memory::kinds::KindSet;
use crate::memory::numbered::{Change, Reach};
use crate::memory::types::{DeclaredType, Field, KindKeysPlan, Kinds, Origin};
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
        .listing()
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
    if let Err(MemoryError::ShippedType { name, .. }) =
        types::guard_replacement(&declared, held.as_ref().map(|held| held.origin))
    {
        let displaced = state.displaced_type(&name);
        return Err(MemoryError::ShippedType { name, displaced });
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
    let all = state.listing();
    let mut before = Vec::new();
    for collection in state.collections_numbering_by(&named) {
        if let Some(scope) =
            state.numbered_scope_under(&collection, &all, &state.declared_types())?
        {
            before.push(scope);
        }
    }
    for scope in before {
        let mut under = state.declared_types();
        under.retain(|held| held.name != declared.name);
        under.push(declared.clone());
        let Some(after) = state.numbered_scope_under(&scope.collection, &all, &under)? else {
            continue;
        };
        let change = Change {
            holds: after
                .members
                .iter()
                .map(|member| {
                    let held = member
                        .value
                        .iter()
                        .map(|value| (scope.key.clone(), value.clone()))
                        .collect();
                    (member.handle.clone(), held)
                })
                .collect(),
            ..Default::default()
        };
        let reach = Reach {
            scopes: vec![scope],
            ..Default::default()
        };
        if let Some(refusal) = reach.refuses(&change) {
            return Err(refusal);
        }
    }
    let events = type_declaration_events(held.as_ref(), &declared, at, run);
    Ok((declared, events))
}

/// **The declaration a kind holds once a declaration of its keys has landed**, as the
/// store's rows hold it: the keys the plan writes, then the keys it keeps, each with
/// the origin that owns it. `held` is every key the kind holds before, with its
/// field; the plan's kept keys take their field from it. With no plan the kind is
/// as it was. A kind with no key holds no declaration, which is none here.
/// The type takes the origin of its first key, as the rows read back.
pub fn effective_kind_declaration(
    token: &str,
    plan: Option<&KindKeysPlan>,
    held: &[(Field, Origin)],
) -> Option<DeclaredType> {
    let rows: Vec<(Field, Origin)> = match plan {
        None => held.to_vec(),
        Some(plan) => plan
            .rows
            .iter()
            .filter_map(|row| match &row.written {
                Some(field) => Some((field.clone(), row.origin)),
                None => held.iter().find(|(field, _)| field.key == row.key).cloned(),
            })
            .collect(),
    };
    let origin = rows.first()?.1;
    Some(DeclaredType {
        name: token.to_string(),
        fields: rows.into_iter().map(|(field, _)| field).collect(),
        origin,
        must: None,
    })
}

/// **The events of withdrawing the declaration of `kind`**, when the rows hold
/// none: one `TypeWithdrawn` if the State holds a declaration for the kind, and
/// none if it holds nothing, so a repeat of a reclaim leaves the log as it was.
pub fn type_withdrawal_events(
    kind: &ObjectId,
    held: Option<&DeclaredType>,
    at: Timestamp,
    run: Option<String>,
) -> Vec<Event<ClaimEvent>> {
    if held.is_none() {
        return Vec::new();
    }
    vec![live(
        ClaimEvent::TypeWithdrawn { kind: kind.clone() },
        at,
        run,
    )]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::types::{Field, ValueType};

    /// **A kind's declaration is the keys the plan leaves it, kept ones included**,
    /// in the plan's order and with the origin of the first.
    #[test]
    fn a_kind_declaration_holds_the_written_and_the_kept_keys() {
        use crate::memory::types::{HeldKindKey, PlannedKindKey, plan_kind_keys};

        let witness = Field::new("witness", ValueType::Text);
        let date = Field::new("date", ValueType::Text);
        let held = vec![(witness.clone(), Origin::Shipped)];
        let plan = plan_kind_keys(
            "pledge",
            Origin::Declared,
            std::slice::from_ref(&date),
            &[HeldKindKey {
                key: "witness".into(),
                origin: Origin::Shipped,
            }],
        )
        .expect("a caller may add a key");
        let _: &[PlannedKindKey] = &plan.rows;
        let effective =
            effective_kind_declaration("pledge", Some(&plan), &held).expect("the kind holds keys");
        let keys: Vec<&str> = effective.fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, ["witness", "date"]);
        assert_eq!(effective.origin, Origin::Shipped);
        assert!(effective_kind_declaration("pledge", None, &[]).is_none());
        assert_eq!(
            effective_kind_declaration("pledge", None, &held).map(|d| d.fields),
            Some(vec![witness])
        );
    }

    /// **A declaration that names no keys holds no declaration**: the rows keep no
    /// key for such a kind, so the State is to keep none, whether the plan has no
    /// rows or there is no plan and nothing is held.
    #[test]
    fn a_declaration_naming_no_keys_holds_no_declaration() {
        use crate::memory::types::plan_kind_keys;

        let plan = plan_kind_keys("pledge", Origin::Declared, &[], &[])
            .expect("a kind may be declared with no key");
        assert!(plan.rows.is_empty());
        assert!(effective_kind_declaration("pledge", Some(&plan), &[]).is_none());
        assert!(effective_kind_declaration("pledge", None, &[]).is_none());
    }

    /// A withdrawal is made only when the State holds a declaration, and it names
    /// the kind.
    #[test]
    fn a_withdrawal_is_made_only_when_the_state_holds_a_declaration() {
        let (kind, at) = (ObjectId("pledge".into()), Timestamp::UNIX_EPOCH);
        assert!(type_withdrawal_events(&kind, None, at, None).is_empty());
        let held = declared(&["witness"]);
        let events = type_withdrawal_events(&kind, Some(&held), at, None);
        let [event] = events.as_slice() else {
            panic!("a withdrawal makes one event: {events:?}");
        };
        assert_eq!(
            event.payload,
            ClaimEvent::TypeWithdrawn { kind: kind.clone() }
        );
    }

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
}
