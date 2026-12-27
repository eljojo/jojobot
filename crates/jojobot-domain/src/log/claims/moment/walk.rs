//! **What a thing leads to**, one hop at a time.

use std::sync::OnceLock;

use super::*;
use crate::log::claims::reads_handle::readable_facts;
use crate::log::claims::{ClaimBody, RecordId};
use crate::memory::graph::{Along, Direction, Follow, Link, Via, relation_field};
use crate::memory::{FactStatus, mention::served_names};

/// The claims that name each thing outside a key.
pub(super) type Naming = OnceLock<HashMap<ObjectId, Vec<RecordId>>>;

/// What a walk makes of a thing it reached.
pub enum Reached {
    Kept,
    /// Its own filters leave the thing out.
    Dropped,
    /// It would be kept, had its kind declared a key as the filter needs it.
    Unlicensed(MemoryError),
}

impl Moment {
    /// **The claims that name a thing by their edge, their refs or their words.** No index of the
    /// memory holds those, so the first walk that asks looks through every claim once, reading no
    /// claim whole, and the answer keeps what it found. What it finds may name the thing only
    /// inside code, which [`Thing::drawn`] knows and this does not.
    fn naming(&self, object: &ObjectId) -> &[RecordId] {
        let found = self.naming.get_or_init(|| {
            let mut naming: HashMap<_, Vec<_>> = HashMap::new();
            for (record, held) in &self.records {
                for object in self.named_outside_keys(&held.claim) {
                    naming.entry(object).or_default().push(record.clone());
                }
            }
            naming
        });
        found.get(object).map_or(&[], Vec::as_slice)
    }

    fn named_outside_keys(&self, claim: &ClaimBody) -> BTreeSet<ObjectId> {
        let mut named: BTreeSet<_> = claim.refs.iter().cloned().collect();
        named.extend(claim.edge.iter().map(|(_, object)| object.clone()));
        for text in [Some(&claim.content), claim.details.as_ref()]
            .into_iter()
            .flatten()
        {
            for after in text.split('@').skip(1) {
                let (typed, marked) = (after, after.strip_prefix('#'));
                let in_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':');
                let name = marked
                    .unwrap_or(typed)
                    .split(|c| !in_name(c))
                    .next()
                    .unwrap_or_default();
                match marked {
                    Some(_) => drop(named.insert(ObjectId(name.trim_end_matches(':').into()))),
                    None => named.extend(
                        self.resolve(name.trim_end_matches(['-', '_', ':']))
                            .cloned(),
                    ),
                }
            }
        }
        named
            .iter()
            .map(|object| self.survivor(object).clone())
            .collect()
    }
}

impl<'m> Thing<'m> {
    /// **The things one hop away**, by handle, each with the link that leads there. A link
    /// that only archived claims draw is marked. One that leads to nothing is left out: a
    /// value may name a handle nobody has made. A thing that cannot be read goes to `damaged`.
    pub fn neighbours(
        &self,
        claims: &[&Fact],
        follow: &Follow,
        damaged: &mut Damaged,
    ) -> Vec<(Via, Thing<'m>)> {
        let (id, inward) = (&self.row.id, follow.direction() == Direction::In);
        let pointing = match (&follow.along, inward) {
            (_, false) => Vec::new(),
            (Along::Relation(_), _) => self.pointing(damaged),
            _ => {
                let mut named = self.now.records_naming(&self.object);
                named.extend(self.now.naming(&self.object));
                readable_facts(self.now, self.now.served(named), damaged)
            }
        };
        let asked: Vec<&Fact> = if inward {
            pointing.iter().collect()
        } else {
            claims.to_vec()
        };
        let mut steps: Vec<(Via, EntityId)> = Vec::new();
        for claim in asked {
            let drawn = match &follow.along {
                Along::Relation(name) => self.drawn_by_key(claim, name),
                along => self.drawn(claim, along),
            };
            for (link, target) in drawn {
                let retracted = claim.status == FactStatus::Archived;
                let via = Via {
                    link,
                    direction: follow.direction(),
                    retracted,
                };
                match inward {
                    true if target == *id => steps.push((via, claim.subject.clone())),
                    true => {}
                    false => steps.push((via, target)),
                }
            }
        }
        steps.sort_by(|(a, to), (b, other)| {
            (to, a.link.token(), a.retracted).cmp(&(other, b.link.token(), b.retracted))
        });
        steps.dedup_by(|(a, to), (b, other)| to == other && a.link == b.link);
        let mut reached = Vec::with_capacity(steps.len());
        for (via, target) in steps {
            match self.now.found(&target) {
                Ok(found) => reached.extend(found.map(|thing| (via, thing))),
                Err(damage) => damaged.extend(damage.named_from(target)),
            }
        }
        reached
    }

    /// The links a claim draws: its edge, and in a walk that names no shape the things its
    /// words mention, its refs and the handles its fields hold.
    fn drawn(&self, claim: &Fact, along: &Along) -> Vec<(Link, EntityId)> {
        let edge = claim
            .edge
            .iter()
            .map(|edge| (Link::Edge(edge.shape), edge.object.clone()));
        if let Along::Edge(shape) = along {
            return edge
                .filter(|(link, _)| *link == Link::Edge(*shape))
                .collect();
        }
        let words = served_names(
            &self.now.kind_set(),
            &claim.content,
            claim.details.as_deref(),
        );
        edge.chain(words.into_iter().map(|target| (Link::Mention, target)))
            .chain(claim.refs.iter().map(|target| (Link::Ref, target.clone())))
            .chain(
                claim
                    .field_handles()
                    .into_iter()
                    .map(|target| (Link::Field, target)),
            )
            .collect()
    }

    /// **The links a declared key draws.** A claim that stands and puts the key on its thing
    /// draws what the thing holds now, so an item a later write took off is no link. Any other
    /// claim draws what it holds itself.
    fn drawn_by_key(&self, claim: &Fact, name: &str) -> Vec<(Link, EntityId)> {
        let Some(field) = relation_field(name, self.now.declared()) else {
            return Vec::new();
        };
        let key = field.key.as_str();
        let own = claim.field_links.get(key).cloned().unwrap_or_default();
        let folds = claim.status != FactStatus::Archived && claim.reaching.contains(key);
        let targets = match self.now.resolve(claim.subject.as_str()).filter(|_| folds) {
            Some(subject) => {
                let held = self.now.links_from_key(subject, &KeyId(key.into()));
                held.iter()
                    .filter_map(|target| self.now.handle_of(target))
                    .collect()
            }
            None => own,
        };
        let link = Link::Relation(key.to_string());
        targets
            .into_iter()
            .map(|target| (link.clone(), target))
            .collect()
    }

    /// Whether a walk keeps this thing, by what the thing holds and what one claim of it says.
    pub fn kept_by(&self, follow: &Follow) -> Result<Reached, MemoryError> {
        let holds = self.fields()?;
        let fits = follow.fits_type.as_ref().is_none_or(|declared| {
            declared
                .matched_by(&holds)
                .is_some_and(|found| found.complete())
        });
        if !fits || !follow.holds(&holds) {
            return Ok(Reached::Dropped);
        }
        let (kinds, kind) = (self.now.kind_set(), Some(self.row.kind.as_token()));
        let mut tests = follow.keeping.iter().map(|field| field.as_filter());
        let refused = tests.find_map(|test| test.validate(&kinds, self.now.declared(), kind).err());
        if let Some(because) = refused {
            return Ok(Reached::Unlicensed(because));
        }
        let claims = if follow.filters_records() {
            self.claims()?
        } else {
            Vec::new()
        };
        Ok(
            match !follow.filters_records() || claims.iter().any(|claim| follow.keeps(claim)) {
                true => Reached::Kept,
                false => Reached::Dropped,
            },
        )
    }
}
