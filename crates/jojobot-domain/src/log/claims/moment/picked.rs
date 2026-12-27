//! **Which things a question keeps**, in the order it asks for, and how many that matched are
//! not among them and why.

use std::borrow::Cow;
use std::collections::BTreeSet;

use super::*;
use crate::log::claims::ObjectBody;
use crate::log::claims::reads_handle::points_at_sound_things;
use crate::memory::FactStatus;
use crate::memory::filter::{Filter, Ordered};
use crate::memory::graph::{Days, Follow, Scope, Selection};

/// Things left out because their kind does not declare a key as a test needs it, and what to
/// declare.
pub type Unlicensed = BTreeMap<EntityKind, (BTreeSet<ObjectId>, String)>;

/// The things a question keeps, and what it left out.
#[derive(Debug, Default)]
pub struct Picked {
    pub things: Vec<ObjectId>,
    pub archived: usize,
    pub merged: usize,
    /// Claims the clock of a neighbourhood read cannot place.
    pub unplaced: usize,
    /// Things that would match, had their kind declared the key as the test needs it.
    pub unlicensed: Unlicensed,
    pub unreadable: Damaged,
    pub ordered: Option<Ordered>,
}

impl Moment {
    /// **Asks every thing the question could keep**, once. The index names them where a value
    /// is asked for, and each is judged by the values it is served.
    pub fn pick(&self, select: &Selection) -> Result<Picked, MemoryError> {
        let under = select
            .parent
            .as_ref()
            .map(|parent| self.thing(parent))
            .transpose()?;
        let of_kind = |object, body| self.offered_to(select, under.as_ref(), object, body);
        let population = || {
            self.objects
                .iter()
                .filter_map(|(object, body)| of_kind(object, body))
        };
        self.know_the_question(select, &|| {
            self.keys_of(population().map(|(_, _, object, _)| object).collect())
        })?;

        let mut tests: Vec<Filter> = select
            .fields
            .iter()
            .filter(|f| f.scope == Scope::Thing)
            .map(|f| f.as_filter())
            .collect();
        if let Some(declared) = &select.answers_type {
            tests.push(Filter::Any(
                declared
                    .fields
                    .iter()
                    .map(|f| Filter::exists(&f.key))
                    .collect(),
            ));
        }
        let tree = Filter::All(tests);
        let mut asked: Vec<_> = match self.narrowed(&tree) {
            Some(named) => {
                let named: BTreeSet<_> =
                    named.into_iter().chain(self.merge_damage.keys()).collect();
                named
                    .into_iter()
                    .filter_map(|id| of_kind(id, self.objects.get(id)?))
                    .collect()
            }
            None => population().collect(),
        };
        asked.retain(|(.., body)| !select.roots || !self.has_a_parent(body));
        asked.sort_by_key(|(handle, ..)| *handle);

        let kinds = self.kind_set();
        let by_field = select.fields.iter().any(|f| f.scope == Scope::Record);
        let by_record = select.near.is_some() || by_field;
        let (mut picked, mut refusals) = (Picked::default(), BTreeMap::new());
        for (handle, kind, object, body) in asked {
            if let Err(damage) = self.sound(object, handle) {
                picked.unreadable.insert(EntityId(handle.into()), damage);
                continue;
            }
            let kept = match tree.decided_by(&|key| self.shown_value(object, key), &|_, _| true) {
                Some(kept) => kept,
                None => self
                    .standing(object)
                    .is_some_and(|thing| thing.fields().is_ok_and(|held| tree.holds(&held))),
            };
            if !kept {
                continue;
            }
            let merged = self.redirects.contains_key(object);
            if by_record {
                // The days are on the stored claim. A claim is built only when a filter
                // also asks what it holds, and only for a day the window lets in.
                let claims = || {
                    self.records_homed_on(object).into_iter().filter_map(|id| {
                        let held = self.records.get(id)?;
                        (held.claim.home == *object).then_some((id, &held.claim))
                    })
                };
                let near = select.near.filter(|_| !merged && !body.archived);
                picked.unplaced += claims()
                    .filter(|(_, claim)| {
                        claim.status == FactStatus::Active
                            && near.is_some_and(|near| !near.places(Days::stored(claim)))
                    })
                    .count();
                let kept = claims().any(|(id, claim)| {
                    select
                        .near
                        .is_none_or(|near| near.holds(Days::stored(claim)))
                        && (!by_field || self.fact(id).is_some_and(|fact| select.keeps(&fact)))
                });
                if !kept {
                    continue;
                }
            }
            let refusal = refusals.entry(kind).or_insert_with(|| {
                let kind = select.kind.is_none().then_some(kind.as_token())?;
                let mut asked = select.fields.iter().map(|field| field.as_filter());
                let refused =
                    |test: Filter| test.validate(&kinds, &self.declared, Some(kind)).err();
                asked.find_map(refused).map(|refused| match refused {
                    MemoryError::InvalidQuery(because) => because,
                    refused => refused.to_string(),
                })
            });
            if let Some(because) = refusal {
                if !merged && !body.archived {
                    let of_kind = picked.unlicensed.entry(kind).or_default();
                    of_kind.0.insert(object.clone());
                    of_kind.1.clone_from(because);
                }
            } else if merged {
                picked.merged += 1;
            } else if body.archived {
                picked.archived += 1;
            } else {
                picked.things.push(object.clone());
            }
        }
        if let Some(order) = &select.order {
            let held = |object: &ObjectId| {
                let value = self.shown_value(object, &order.key)?.into_owned();
                Some((order.key.clone(), value))
            };
            let mut keyed: Vec<(BTreeMap<_, _>, ObjectId)> = picked
                .things
                .drain(..)
                .map(|object| (held(&object).into_iter().collect(), object))
                .collect();
            let kind = select.kind.map(|kind| kind.as_token());
            picked.ordered = Some(order.sort(
                &mut keyed,
                |(held, _)| Some(held),
                &kinds,
                &self.declared,
                kind,
            ));
            picked
                .things
                .extend(keyed.into_iter().map(|(_, object)| object));
        }
        Ok(picked)
    }

    /// Whether a thing can be read, its claims included. While nothing at all is damaged no
    /// claim is looked at.
    fn sound(&self, object: &ObjectId, handle: &str) -> Result<(), MemoryError> {
        served_object(self, object, &EntityId(handle.into()))?;
        if self.merge_damage.is_empty() {
            return Ok(());
        }
        self.facts_homed_on(object)
            .iter()
            .try_for_each(|claim| points_at_sound_things(self, claim))
    }

    /// One thing as a question over its kind and its parent meets it, archived or not.
    fn offered_to<'m>(
        &'m self,
        select: &Selection,
        under: Option<&Thing<'_>>,
        object: &'m ObjectId,
        body: &'m ObjectBody,
    ) -> Option<(&'m str, EntityKind, &'m ObjectId, &'m ObjectBody)> {
        let handle = self.own_handle_str(object)?;
        let kind = EntityKind::from_token(handle.split_once(':')?.0)?;
        let filed = body.parent.as_ref().map(|parent| self.survivor(parent));
        let asked = select.kind.is_none_or(|wanted| wanted == kind)
            && under.is_none_or(|under| filed == Some(&under.object));
        asked.then_some((handle, kind, object, body))
    }

    /// Whether a thing is filed under one that stands.
    fn has_a_parent(&self, body: &ObjectBody) -> bool {
        body.parent
            .as_ref()
            .map(|parent| self.survivor(parent))
            .is_some_and(|parent| {
                self.objects.get(parent).is_some_and(|body| !body.archived)
                    && self.handle_of(parent).is_some()
            })
    }

    /// The value of one key as [`Thing::fields`] serves it.
    pub fn shown_value(&self, object: &ObjectId, key: &str) -> Option<Cow<'_, str>> {
        let hidden = [
            memory::kinds::WORKING_ON,
            ROLE_HOLDER,
            ROLE_CLAIMED_AT,
            ROLE_AGENT,
        ];
        if hidden.contains(&key) {
            return self
                .standing(object)?
                .fields()
                .ok()?
                .remove(key)
                .map(Cow::Owned);
        }
        self.served_value(object, key)
    }

    /// Refuses a walk that keeps by a key nothing holds.
    pub fn know_the_walk(&self, follow: &Follow) -> Result<(), MemoryError> {
        let all = || self.keys_of(self.objects.keys().collect());
        self.know_the_keys(
            terms(&follow.keeping),
            &all,
            "keeping by it could only drop everything",
        )
    }

    /// Refuses a question that filters or orders by a key nothing it asks holds.
    pub fn know_the_question<'m>(
        &self,
        select: &Selection,
        among: &dyn Fn() -> Among<'m>,
    ) -> Result<(), MemoryError> {
        let of_order = select
            .order
            .iter()
            .map(|order| (order.key.trim().to_string(), None));
        self.know_the_keys(
            terms(&select.fields),
            among,
            "asking about it could only answer empty",
        )?;
        self.know_the_keys(
            of_order.collect(),
            among,
            "ordering by it would leave them in handle order",
        )
    }

    fn keys_of<'m>(&'m self, things: Vec<&'m ObjectId>) -> Among<'m> {
        let count = things.len();
        let asked = things.clone();
        Among {
            count,
            holds: Box::new(move |key, scope| {
                asked.iter().any(|object| match scope {
                    Scope::Thing => self.shown_value(object, key).is_some(),
                    Scope::Record => self
                        .facts_homed_on(object)
                        .iter()
                        .any(|claim| claim.fields.contains_key(key)),
                })
            }),
            keys: Box::new(move || {
                let held = things
                    .iter()
                    .filter_map(|object| self.standing(object)?.fields().ok());
                held.flat_map(BTreeMap::into_keys).collect()
            }),
        }
    }

    /// **A key that nothing asked about holds, and no type declares, is refused**, with the keys
    /// that are held: the empty answer would read as there being none. A key held in the other
    /// scope is a mistake of scope and not of spelling, and is told so.
    fn know_the_keys<'m>(
        &self,
        mut asked: Vec<(String, Option<Scope>)>,
        among: &dyn Fn() -> Among<'m>,
        so: &str,
    ) -> Result<(), MemoryError> {
        asked.retain(|(key, _)| {
            !self
                .declared
                .iter()
                .any(|declared| declared.field(key).is_some())
        });
        if asked.is_empty() {
            return Ok(());
        }
        let Among {
            count: among,
            holds,
            keys,
        } = among();
        for (key, asked_in) in asked {
            let scope = asked_in.unwrap_or(Scope::Thing);
            if among == 0 || holds(&key, scope) {
                continue;
            }
            let other = if scope == Scope::Thing {
                Scope::Record
            } else {
                Scope::Thing
            };
            if asked_in.is_some() && holds(&key, other) {
                let advice = match scope {
                    Scope::Thing => {
                        "the records of these things hold it, so ask the question of the \
                                     records with scope: \"record\", or put the key on the thing with sets"
                    }
                    Scope::Record => {
                        "the things hold it, so ask the question of what each thing holds, \
                                      which is the default scope: leave scope: \"record\" off"
                    }
                };
                return Err(MemoryError::InvalidQuery(format!(
                    "no {} among the {among} this call selected holds a key named '{key}' in the \
                     scope the question is asked in, but {advice}",
                    scope.as_token(),
                )));
            }
            let keys = keys();
            let in_use = match keys.is_empty() {
                true => "none of the things this call selected holds any key".to_string(),
                false => format!(
                    "the keys held among them are: {}",
                    keys.into_iter().collect::<Vec<_>>().join(", ")
                ),
            };
            return Err(MemoryError::InvalidQuery(format!(
                "no thing among the {among} this call selected holds a key named '{key}', and no \
                 type declares one, so {so}. Check the spelling: {in_use}"
            )));
        }
        Ok(())
    }

    /// How many things a browse of this kind goes through.
    pub fn offered_of(&self, kind: Option<EntityKind>) -> usize {
        self.browse(kind).count()
    }

    /// A question about one thing, which its name has already picked.
    pub fn just(&self, thing: &Thing<'_>) -> Picked {
        Picked {
            things: vec![thing.object.clone()],
            ..Picked::default()
        }
    }

    /// One of the things a question kept.
    pub fn one_of(&self, object: &ObjectId) -> Result<Thing<'_>, MemoryError> {
        self.standing(object)
            .ok_or_else(|| super::super::reads_handle::contradicted(&EntityId(object.0.clone())))
    }
}

/// Whether any of the things asked about holds a key in a scope.
type Holds<'m> = Box<dyn Fn(&str, Scope) -> bool + 'm>;

/// **What a question is asked among**: how many things, whether any holds a key in a scope, and
/// the keys they hold.
pub struct Among<'m> {
    pub count: usize,
    pub holds: Holds<'m>,
    pub keys: Box<dyn Fn() -> BTreeSet<String> + 'm>,
}

/// The keys an expression names, each with the scope it is asked in.
fn terms(fields: &[memory::graph::FieldFilter]) -> Vec<(String, Option<Scope>)> {
    let trees = fields
        .iter()
        .filter_map(|field| Some((field.tree.as_ref()?, field.scope)));
    trees
        .flat_map(|(tree, scope)| {
            tree.keys()
                .into_iter()
                .map(move |key| (key.to_string(), Some(scope)))
        })
        .collect()
}
