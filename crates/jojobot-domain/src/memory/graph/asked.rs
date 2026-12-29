//! **A question in the words it is asked in**: a call's own, a stored view's, or a call's over the
//! view it names. Each word is read by the one function that knows it, so a view asks the same
//! thing by name, on its page and beside a call's own words (rule 51).

use super::*;
use crate::log::claims::Thing;
use crate::memory::filter::expression::{self, Values};
use crate::memory::view_inputs::{self, Bound, filled};

/// **What a word came to, or why it cannot be asked.** The refusal waits until the word is used, so
/// a view's word that does not read stands in nobody's way once a call sent its own.
pub type Word<T> = Option<Result<T, MemoryError>>;

/// The words of a question. One left out asks nothing.
#[derive(Debug, Clone, Default)]
pub struct Asked {
    /// The view that asks it.
    pub view: Option<EntityId>,
    pub subject: Option<EntityId>,
    pub kind: Word<EntityKind>,
    pub parent: Option<String>,
    pub answers_type: Word<types::DeclaredType>,
    pub fields: Word<Vec<FieldFilter>>,
    /// One line over keys. Nothing is left of it when every term rests on an input nobody sent.
    pub line: Word<Option<Filter>>,
    /// What the line is asked of.
    pub scope: Word<Scope>,
    pub order: Word<Order>,
    /// The day something has to be owed on.
    pub owed_on: Word<Date>,
    /// See [`GraphQuery::late_from`].
    pub late_from: Option<Date>,
    pub ready: Option<readiness::Ask>,
    pub unreviewed: Option<bool>,
    pub follow: Word<Follow>,
    pub keys: Option<Vec<String>>,
    pub facts: Option<bool>,
    pub prose: Option<bool>,
    pub charter: Option<bool>,
}

/// The words of a walk, and what it keeps of what it reaches.
#[derive(Debug, Clone, Default)]
pub struct AskedFollow {
    pub shape: Option<String>,
    pub relation: Option<String>,
    pub direction: Option<String>,
    pub depth: Option<u32>,
    pub fits_type: Option<String>,
    pub keeping: Vec<FieldFilter>,
}

impl AskedFollow {
    pub fn walk(self, now: &Moment) -> Result<Follow, MemoryError> {
        let along = match (self.relation, self.shape) {
            (Some(_), Some(_)) => {
                return Err(MemoryError::InvalidQuery(
                    "follow a shape or a relation, not both: a shape is one of the five names for \
                     a link nobody typed, and a relation is a key some type declared to hold a \
                     reference"
                        .into(),
                ));
            }
            (Some(relation), None) => Along::Relation(relation.trim().to_string()),
            (None, Some(shape)) => {
                Along::Edge(EdgeShape::asked(&shape).map_err(MemoryError::InvalidQuery)?)
            }
            (None, None) => Along::AnyEdge,
        };
        let fits_type = self.fits_type.map(|name| now.type_named(&name));
        Ok(Follow {
            along,
            direction: Some(Direction::asked(self.direction.as_deref())?),
            depth: self.depth.map_or(1, |depth| depth as usize),
            keeping: self.keeping,
            fits_type: fits_type.transpose()?,
        })
    }
}

impl Asked {
    /// **What a view's keys say to ask**, with the inputs a call sent read into them. A view is a
    /// record and its keys are its question; each of its records that carries a `key` or a `value`
    /// is one more key filter.
    pub fn of_view(
        view: &Thing<'_>,
        sent: &BTreeMap<String, String>,
        today: Date,
    ) -> Result<Asked, MemoryError> {
        let (holds, claims, id, now) = (view.fields(), view.claims(), &view.row.id, view.now);
        // A caller never wrote a view's words, so one that cannot be asked is refused as the view's.
        let refused = |say: String| MemoryError::from(decline("AskedByName", id, say));
        let own = |error: MemoryError| match error {
            MemoryError::InvalidQuery(why) => {
                refused(format!("'{id}' says a word that cannot be asked: {why}"))
            }
            error => error,
        };
        // What a view is written to select or walk by is refused blank, as any other word that
        // names nothing is. A blank under the other keys says nothing.
        let kept = |key: &str| holds.get(key).cloned();
        let said = |key: &str| kept(key).filter(|word| !word.trim().is_empty());
        let items = |key: &str| {
            let list = said(key).unwrap_or_default();
            let items = types::list_items(&list).into_iter().map(str::to_string);
            items.collect::<Vec<_>>()
        };
        let declared = view_inputs::parse(&said("inputs").unwrap_or_default()).map_err(refused)?;
        let inputs = view_inputs::bind(id, &declared, sent, now, today)?;
        let line = said("where").map(|line| {
            let saved = expression::saved(&line);
            let read = saved.and_then(|_| now.line(&line, &inputs, today));
            read.map_err(|why| {
                refused(format!(
                    "'{id}' has a stored `where` that does not read: {why}. Rewrite the view's \
                     `where` (capture on the view with `sets`, or update_fact on the record that \
                     holds it), or ask with a `where` of your own, which runs in its place"
                ))
            })
        });
        let asks = kept("asks").unwrap_or_default();
        let owed_on = (asks == "overdue").then(|| {
            let day = said("as_of").and_then(|day| filled(&day, &inputs));
            day.map_or(Ok(today), |day| expression::day_named(&day, today))
        });
        let filters = claims.iter().filter_map(|claim| {
            let own = |key: &str| claim.fields.get(key).map(String::as_str);
            let (key, value) = (own("key"), own("value"));
            let asks = claim.status == FactStatus::Active && key.or(value).is_some();
            asks.then(|| FieldFilter::asked(key, value, own("compare"), own("scope")))
        });
        let filters: Result<_, _> = filters.collect();
        let walk = AskedFollow {
            shape: kept("follow_shape"),
            relation: kept("follow_relation"),
            direction: kept("follow_direction"),
            depth: said("follow_depth").and_then(|depth| depth.trim().parse().ok()),
            fits_type: kept("follow_fits_type"),
            ..AskedFollow::default()
        };
        let walks = walk.depth.is_some()
            || [
                &walk.shape,
                &walk.relation,
                &walk.direction,
                &walk.fits_type,
            ]
            .iter()
            .any(|word| word.is_some());
        let shows = items("shows");
        let shows = |what: &str| shows.iter().any(|shown| shown == what).then_some(true);
        let keys = items("shows_keys");
        Ok(Asked {
            view: Some(id.clone()),
            subject: None,
            kind: kept("selects").map(|kind| now.kind_asked(&kind).map_err(own)),
            parent: said("parent").and_then(|parent| filled(&parent, &inputs)),
            answers_type: (kept("answers_type").and_then(|name| filled(&name, &inputs)))
                .map(|name| now.type_named(&name)),
            fields: Some(filters.map_err(own)),
            line,
            scope: said("scope").map(|scope| Scope::asked(Some(&scope)).map_err(own)),
            order: said("order").map(|order| Order::in_words(&order).map_err(own)),
            owed_on: owed_on.map(|day| day.map_err(own)),
            late_from: (asks == "overdue").then_some(today),
            ready: readiness::Ask::named(&asks),
            unreviewed: (asks == "unreviewed").then_some(true),
            follow: walks.then(|| walk.walk(now).map_err(own)),
            keys: (!keys.is_empty()).then_some(keys),
            facts: shows("facts"),
            prose: shows("prose"),
            charter: shows("charter"),
        })
    }

    /// **A call's own words over the view it names.** What the call says wins whole, and the view
    /// says the rest.
    pub fn over(self, view: Asked) -> Asked {
        Asked {
            view: view.view,
            subject: self.subject,
            kind: self.kind.or(view.kind),
            parent: self.parent.or(view.parent),
            answers_type: self.answers_type.or(view.answers_type),
            fields: self.fields.or(view.fields),
            line: self.line.or(view.line),
            scope: self.scope.or(view.scope),
            order: self.order.or(view.order),
            owed_on: self.owed_on.or(view.owed_on),
            late_from: view.late_from,
            ready: view.ready,
            unreviewed: self.unreviewed.or(view.unreviewed),
            follow: self.follow.or(view.follow),
            keys: self.keys.or(view.keys),
            facts: self.facts.or(view.facts),
            prose: self.prose.or(view.prose),
            charter: self.charter.or(view.charter),
        }
    }

    /// **The question the words ask.** A word that cannot be asked is refused here, where it is used.
    pub fn question(self) -> Result<GraphQuery, MemoryError> {
        // **Readiness with no kind named is asked of work**: a walk over every kind would count a
        // person as ready. A named subject keeps its own kind.
        let of_work = self.ready.is_some() && self.subject.is_none();
        let scope = self.scope.transpose()?.unwrap_or_default();
        let mut fields = self.fields.transpose()?.unwrap_or_default();
        let line = self.line.transpose()?.flatten();
        fields.extend(line.map(|filter| FieldFilter::in_words(scope, filter)));
        let kind = self.kind.transpose()?;
        Ok(GraphQuery {
            select: Selection {
                subject: self.subject,
                kind: kind.or(of_work.then_some(EntityKind::WORK)),
                parent: self.parent.map(EntityId::person),
                answers_type: self.answers_type.transpose()?,
                fields,
                order: self.order.transpose()?,
                ..Selection::default()
            },
            include: Include {
                facts: self.facts == Some(true),
                prose: self.prose == Some(true),
                charter: self.charter == Some(true),
                keys: self.keys,
                ..Include::default()
            },
            follow: self.follow.transpose()?,
            passes: Passes {
                owed_on: self.owed_on.transpose()?,
                ready: self.ready,
                unreviewed: self.unreviewed == Some(true),
            },
            late_from: self.late_from,
            view: self.view,
            ..GraphQuery::default()
        })
    }
}

impl Moment {
    /// **One line over keys**, with the inputs of the view that says it: `$name` is an input in
    /// those words and in no other. Nothing is left when every term rests on an input nobody sent.
    pub fn line(
        &self,
        line: &str,
        inputs: &Bound,
        today: Date,
    ) -> Result<Option<Filter>, MemoryError> {
        let values = Values {
            today,
            inputs: Some(inputs),
            handle: &|word| self.member_named(word),
        };
        Ok(expression::read(line, &values)?.filter)
    }

    pub fn kind_asked(&self, kind: &str) -> Result<EntityKind, MemoryError> {
        let kind = self.kind_set().named(kind);
        kind.map_err(MemoryError::InvalidQuery)
    }

    /// **The type a name stands for**, by the keys it declares. Nothing past this point needs the
    /// name.
    pub fn type_named(&self, name: &str) -> Result<types::DeclaredType, MemoryError> {
        if let Some(found) = types::DeclaredType::named(self.declared(), name) {
            return Ok(found.clone());
        }
        let say = format!(
            "no type is called '{name}'. Declaring a type is write-time help and never a \
             precondition — a record is found by the keys it carries — so if you know the keys, \
             ask for them another way rather than declaring a type to reach them. {}",
            self.types_there_are()
        );
        Err(decline("Declared", "", say).into())
    }

    /// The names a call can ask a type by, for a refusal of one.
    pub fn types_there_are(&self) -> String {
        let known: Vec<_> = self.declared().iter().map(|t| t.name.as_str()).collect();
        let known = match known.is_empty() {
            true => "none yet".to_string(),
            false => known.join(", "),
        };
        format!("Types that do exist: {known}")
    }

    /// **The view a call names**, by its handle or its bare slug. Every view there is rides in the
    /// refusal: a screen for likeness answers a wild guess with nothing, which reads as "there are
    /// no views".
    pub fn view_named(&self, name: &str) -> Result<Thing<'_>, MemoryError> {
        let name = name.trim();
        let slug = name.strip_prefix("view:").unwrap_or(name);
        let handle = EntityId::new(EntityKind::VIEW, slug);
        // What a view that was folded into another asks is what the other one asks.
        let view = self.found(&handle);
        if let Some(view) = view.and_then(|view| self.standing(self.survivor(&view.object))) {
            return Ok(view);
        }
        let known = self.listed(Some(EntityKind::VIEW));
        let known: Vec<_> = known.iter().map(|view| view.id.as_str()).collect();
        let known = match known.is_empty() {
            true => "there are no views here yet. Declare one with add_entity of kind view".into(),
            false => format!(
                "the views here are: {}. Ask for one of those, or declare your own with \
                 add_entity of kind view",
                known.join(", ")
            ),
        };
        let say = format!("no view is named '{handle}', and {known}");
        Err(decline("NoSuchView", &handle, say).into())
    }
}
