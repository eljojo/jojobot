//! **Things that say something alike and are not joined yet**: they share a word that few hold.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use super::{Key, Words, stems};
use crate::log::ObjectId;
use crate::log::claims::{Reads, State as Claims};
use crate::log::projection::FamilyView;
use crate::memory::search::{EntityRef, RankClock, relevance};
use crate::memory::{EntityId, FactStatus, MemoryError, mention};

/// How few texts a word may be in to say that two of them are alike. One is the subject's own.
const HOLDERS: RangeInclusive<usize> = 2..=3;
/// How many of the rarest words are asked for.
const ASKED: usize = 9;
const OFFERED: usize = 3;

impl Words {
    pub(crate) fn related(
        &mut self,
        view: FamilyView<'_>,
        subject: &EntityId,
    ) -> Result<Vec<EntityRef>, MemoryError> {
        self.level(view);
        let claims = view.claims;
        let Some(scan) = Reads::scan_entity_from(claims, subject)? else {
            return Ok(Vec::new());
        };
        let Some(own) = claims.resolve(subject.as_str()) else {
            return Ok(Vec::new());
        };
        let facts = || scan.facts.iter().filter(|fact| &fact.subject == subject);
        // A link is a link from either end, and so is a name in the text.
        let kinds = claims.kind_set();
        let mut linked: Vec<EntityId> = facts()
            .flat_map(|fact| {
                let mut linked = fact.linked();
                linked.extend(fact.edge.iter().map(|edge| edge.object.clone()));
                linked.extend(mention::served_names(
                    &kinds,
                    &fact.content,
                    fact.details.as_deref(),
                ));
                linked
            })
            .collect();
        linked.extend(mention::served_names(&kinds, &scan.prose, None));
        let linked = linked
            .iter()
            .filter_map(|name| claims.resolve(name.as_str()));
        let mut joined: BTreeSet<ObjectId> = linked.cloned().collect();
        joined.extend(self.naming(claims, own).iter().filter_map(|number| {
            match &self.texts[number].0 {
                Key::Claim(record) => {
                    let claim = &claims.record(record)?.claim;
                    self.stands(record, claim.status)
                        .then(|| claims.survivor(&claim.home).clone())
                }
                Key::Page(object) => Some(object.clone()),
                _ => None,
            }
        }));
        joined.extend(claims.object(own).and_then(|body| body.parent.clone()));
        joined.extend(claims.children_filed_under(own));
        joined.insert(own.clone());

        let says = facts().filter(|fact| fact.status == FactStatus::Active);
        let says = says.flat_map(|fact| [Some(&fact.content), fact.details.as_ref()]);
        let mut text: Vec<&str> = says.flatten().map(String::as_str).collect();
        let written = written_half(claims, own);
        text.push(written.as_deref().unwrap_or(&scan.prose));
        let mut times: BTreeMap<String, usize> = BTreeMap::new();
        for (word, _) in stems::of(&text.join(" ")) {
            *times.entry(word).or_default() += 1;
        }
        let mut rare: Vec<(f32, String)> = times
            .into_iter()
            .filter_map(|(word, times)| {
                // Everyone's word is known by the first text too many.
                let most = HOLDERS.end() + 1;
                let held = self
                    .holders(&word, false)
                    .filter(|holder| {
                        !matches!(self.texts[holder].0, Key::Letter(_) | Key::Beat(..))
                    })
                    .take(most)
                    .count();
                HOLDERS
                    .contains(&held)
                    .then(|| (times as f32 * self.rarity(held), word))
            })
            .collect();
        rare.sort_by(|a, b| b.0.total_cmp(&a.0));
        rare.truncate(ASKED);
        let asked: Vec<_> = rare
            .iter()
            .map(|(weight, word)| (word.as_str(), *weight))
            .collect();
        let is_rare = |word: &String| rare.iter().any(|(_, rare)| rare == word);
        let mut alike = Vec::new();
        self.holding(&asked, 1, false, |number, _, score| {
            let claim = match &self.texts[&number].0 {
                Key::Claim(record) => claims.record(record).map(|held| &held.claim),
                _ => None,
            };
            let priority = claim.map_or(relevance::CURRENT, |claim| {
                relevance::claim_priority(claim.status, claim.derived_from.is_some())
            });
            // Of two that are alike in the same degree the newer claim leads.
            let day = claim.map_or(0, |claim| {
                let happened = claim.attributes.happened_at;
                relevance::day(claim.recorded_at, happened, RankClock::default())
            });
            alike.push((relevance::rank(priority, &[], score, day, false), number));
        });
        alike.sort_by(|a, b| self.best_first(view, a, b));
        let mut offered = Vec::new();
        for (_, number) in alike {
            let home = match &self.texts[&number].0 {
                Key::Claim(record) => claims
                    .record(record)
                    .filter(|held| held.claim.status == FactStatus::Active)
                    .map(|held| claims.survivor(&held.claim.home)),
                // A page with shipped text is alike by the words the instance wrote.
                Key::Page(object) => written_half(claims, object)
                    .is_none_or(|text| stems::of(&text).any(|(word, _)| is_rare(&word)))
                    .then_some(object),
                _ => None,
            };
            let entity = home.and_then(|home| claims.entity(&claims.called(home)));
            if let Some((home, entity)) = home.zip(entity.filter(|thing| thing.browsable()))
                && joined.insert(home.clone())
            {
                offered.push(EntityRef::resolved(&entity));
            }
            if offered.len() == OFFERED {
                break;
            }
        }
        Ok(offered)
    }
}

/// What the instance itself wrote on a page that the build ships a text for.
fn written_half(claims: &Claims, object: &ObjectId) -> Option<String> {
    if claims.supplied_prose(object).trim().is_empty() {
        return None;
    }
    let body = claims.object(object)?;
    Some(body.metadata.get("prose").cloned().unwrap_or_default())
}
