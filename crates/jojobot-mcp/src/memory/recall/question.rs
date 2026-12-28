//! **The question a call asks**: its own words over the view it names, and what only a call can
//! ask beside them.

use super::*;
use graph::{Asked, AskedFollow, FieldFilter, Follow, GraphQuery, Scope, Trace};
use jojobot_domain::memory::FactStatus;
use jojobot_domain::memory::filter::Order;
use jojobot_domain::memory::view_inputs::Bound;

fn refused(words: impl Into<String>) -> MemoryError {
    MemoryError::InvalidQuery(words.into())
}

impl RecallArgs {
    pub(crate) fn question(
        &self,
        now: &Moment,
        today: jiff::civil::Date,
    ) -> Result<GraphQuery, MemoryError> {
        let parts = [("limit", self.limit), ("history_most", self.history_most)];
        if let Some((sent, _)) = parts.into_iter().find(|(_, most)| *most == Some(0)) {
            return Err(refused(format!(
                "{sent} must be at least 1: it is the size of a page, and a page of nothing \
                 reads nothing — leave it out to read whatever fits"
            )));
        }
        let day = |word: &Option<String>| {
            let named = jojobot_query_api::parse_date(word.as_deref()).map_err(refused);
            named.map(|day| day.unwrap_or(today))
        };
        let order = |order: &OrderArgs| Order::asked(&order.key, order.direction.as_deref());
        let line = |line: &String| now.line(line, &Bound::new(), today);
        let own = Asked {
            subject: self.subject.as_deref().map(EntityId::person),
            kind: self.kind.as_deref().map(|kind| now.kind_asked(kind)),
            parent: self.parent.clone(),
            answers_type: (self.answers_type.as_deref()).map(|name| now.type_named(name)),
            fields: self.fields.as_deref().map(key_filters),
            line: self.expression.as_ref().map(line),
            scope: (self.scope.as_deref()).map(|scope| Scope::asked(Some(scope))),
            order: self.order.as_ref().map(order),
            owed_on: self.overdue.as_ref().map(|overdue| day(&overdue.as_of)),
            unreviewed: self.unreviewed,
            follow: self.follow.as_ref().map(|walk| walk.asked(now, today)),
            keys: self.keys.clone(),
            // Naming the keys of each record asks for the records.
            facts: self.record_keys.is_some().then_some(true).or(self.facts),
            prose: self.prose,
            charter: self.charter,
            ..Asked::default()
        };
        let asked = match &self.view {
            Some(view) => own.over(self.of_view(view, now, today)?),
            None if self.inputs.is_some() => {
                return Err(refused(
                    "inputs fill the inputs of a view, so send `view` beside them: recall a \
                     view's handle (`subject: \"view:ready\"`) to read what it takes",
                ));
            }
            None => own,
        };
        let keeps = self.follow.as_ref().and_then(|walk| walk.keeping.as_ref());
        let keeps = matches!(keeps, Some(Keeping::Expression(_)));
        if keeps && matches!(asked.scope, Some(Ok(Scope::Record))) {
            return Err(refused(
                "a keeping expression is asked of what each reached thing holds now, and scope: \
                 record does not apply to it. To keep what a walk reaches by one record, send \
                 keeping as a list of key filters, each with scope: record",
            ));
        }
        // Beside no line it would be ignored without a word. An input nobody sent can leave none.
        let has_a_line = asked
            .line
            .as_ref()
            .is_some_and(|line| !matches!(line, Ok(None)));
        if self.scope.is_some() && !has_a_line && !keeps {
            return Err(refused(
                "scope says how a where is asked, and this call has no where: send one, or leave \
                 scope off. fields carry a scope of their own",
            ));
        }
        let mut query = asked.question()?;
        query.select.roots = self.roots == Some(true);
        query.select.near = match &self.near {
            None => None,
            Some(near) => Some(graph::Nearness {
                day: day(&near.day)?,
                within_days: near.within_days.unwrap_or(NEAR_WINDOW),
                clock: parse_clock(near.clock.as_deref())?,
            }),
        };
        query.include.stood_for = self.stood_for == Some(true);
        query.include.counted = self.counted == Some(true);
        query.include.status = match self.status.as_deref().map(str::trim) {
            None | Some("") => None,
            Some("active") => Some(FactStatus::Active),
            Some("archived") => Some(FactStatus::Archived),
            Some(other) => {
                return Err(refused(format!(
                    "status is active or archived, and '{other}' is neither — leave it out to \
                     read every record"
                )));
            }
        };
        query.history = match (self.history.as_deref(), self.history_record.as_deref()) {
            (Some(_), Some(_)) => {
                return Err(refused(
                    "history names a KEY and history_record names a RECORD, and they are the same \
                     axis: a call can trace one or the other. Name whichever you meant and drop \
                     the other",
                ));
            }
            (Some(key), None) => Some(Trace::Key(key.trim().to_string())),
            // A thing's own handle has no `#`, and names the thing and none of its records.
            (None, Some(handle)) if !handle.contains('#') => {
                Some(Trace::Entity(EntityId::person(handle.trim())))
            }
            (None, Some(address)) => Some(Trace::Record(FactAddress::parse(address)?)),
            (None, None) => None,
        };
        let built_on = self.built_on.as_deref().map(FactAddress::parse);
        query.built_on = built_on.transpose()?;
        name_the_subject(&mut query)?;
        Ok(query)
    }

    fn of_view(
        &self,
        view: &str,
        now: &Moment,
        today: jiff::civil::Date,
    ) -> Result<Asked, MemoryError> {
        let record = now.view_named(view)?;
        let mut sent = std::collections::BTreeMap::new();
        for (name, value) in self.inputs.iter().flatten() {
            let word = match value {
                Value::String(word) => word.clone(),
                Value::Number(_) | Value::Bool(_) => value.to_string(),
                _ => {
                    let say = format!(
                        "the input '{name}' was sent as something other than text or a number. \
                         Send each input as a single value: `inputs: {{\"{name}\": \"...\"}}`"
                    );
                    let view = &record.row.id;
                    return Err(jojobot_domain::memory::decline("AskedByName", view, say).into());
                }
            };
            sent.insert(name.clone(), word);
        }
        Asked::of_view(&record, &sent, today)
    }

    /// **A line a view saved is refused as the view's own**, because the caller never wrote it.
    pub(super) fn whose(&self, has_a_line: bool, error: MemoryError) -> MemoryError {
        match (&self.view, error) {
            (Some(view), MemoryError::InvalidQuery(words))
                if has_a_line && self.expression.is_none() =>
            {
                refused(format!(
                    "the view '{view}' asks a question that cannot run: {words}. Send a where or a \
                     scope of your own beside the view, and it takes the place of the view's"
                ))
            }
            (_, error) => error,
        }
    }
}

impl FollowArgs {
    fn asked(&self, now: &Moment, today: jiff::civil::Date) -> Result<Follow, MemoryError> {
        let keeping = match &self.keeping {
            Some(Keeping::Filters(filters)) => key_filters(filters)?,
            Some(Keeping::Expression(line)) => {
                let line = now.line(line, &Bound::new(), today)?.into_iter();
                line.map(|kept| FieldFilter::in_words(Scope::Thing, kept))
                    .collect()
            }
            None => Vec::new(),
        };
        let walk = AskedFollow {
            shape: self.shape.clone(),
            relation: self.relation.clone(),
            direction: self.direction.clone(),
            depth: self.depth,
            fits_type: self.fits_type.clone(),
            keeping,
        };
        walk.walk(now)
    }
}

pub(crate) fn key_filters(filters: &[KeyFilterArgs]) -> Result<Vec<FieldFilter>, MemoryError> {
    let asked = |filter: &KeyFilterArgs| {
        let words = [&filter.key, &filter.value, &filter.compare, &filter.scope];
        let [key, value, compare, scope] = words.map(Option::as_deref);
        FieldFilter::asked(key, value, compare, scope)
    };
    filters.iter().map(asked).collect()
}

/// Which clock a neighbourhood read compares.
fn parse_clock(word: Option<&str>) -> Result<graph::Clock, MemoryError> {
    Ok(match word.map_or("", str::trim) {
        "" => graph::Clock::default(),
        "recorded_on" => graph::Clock::RecordedOn,
        "taken_in" => graph::Clock::TakenIn,
        "happened_at" => graph::Clock::HappenedAt,
        other => {
            return Err(refused(format!(
                "clock must be recorded_on, taken_in or happened_at, got '{other}'"
            )));
        }
    })
}

/// **What a call names to read its writes, or what was built on it, is a selection** (rule 236):
/// a record's address contains its subject, so a call that chose nothing else is about that
/// thing. Two names of two different things are refused, and never one of them picked.
fn name_the_subject(query: &mut GraphQuery) -> Result<(), MemoryError> {
    let mut record = None;
    match &query.history {
        Some(Trace::Record(address)) => record = Some(address.clone()),
        Some(Trace::Entity(named)) => match query.select.subject.replace(named.clone()) {
            Some(asked) if asked != *named => {
                return Err(refused(format!(
                    "history_record names {named}, a thing, and asks for {asked}. Drop the \
                     subject — the handle names its own — or name the thing you meant"
                )));
            }
            _ => {}
        },
        _ => {}
    }
    let mut filled_by: Option<(&str, FactAddress)> = None;
    for (sent, address) in [
        ("history_record", record),
        ("built_on", query.built_on.clone()),
    ] {
        let Some(address) = address else { continue };
        let narrows = query.narrows();
        let Some(named) = &query.select.subject else {
            if !narrows {
                query.select.subject = Some(address.home.clone());
                filled_by = Some((sent, address));
            }
            continue;
        };
        if *named == address.home {
            continue;
        }
        let home = &address.home;
        return Err(refused(match filled_by {
            Some((earlier, first)) => format!(
                "{earlier} names {first}, a record on {}, and {sent} names {address}, a record on \
                 {home} — two different things. Narrow to whichever record you meant, or send a \
                 subject naming the one you want",
                first.home
            ),
            None => format!(
                "{sent} names {address}, which is a record on {home}, and asks for {named}. Drop \
                 the subject — the address names its own — or name the record you meant on {named}"
            ),
        }));
    }
    Ok(())
}
