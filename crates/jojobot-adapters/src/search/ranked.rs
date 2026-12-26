use super::*;
use std::cell::RefCell;
use tantivy::collector::{Count, TopDocs};
use tantivy::postings::Postings;
use tantivy::query::AllQuery;
use tantivy::{DocAddress, DocSet, SegmentReader};

type Score = relevance::Rank;
type RankedMatch = (Score, DocAddress, Payload);

/// A noise a test asks for: the score and the day of the claim in, the score out.
#[cfg(test)]
type Noise = fn(f32, u64) -> f32;

#[cfg(test)]
thread_local! {
    /// The float noise a test asks for on the text score of a document, by the day of
    /// its claim.
    static SCORE_NOISE: std::cell::Cell<Option<Noise>> = const { std::cell::Cell::new(None) };
}

/// **The text score, with the noise a test asked for.** The index scores two documents
/// with the same words alike, bit for bit, so no case can get float noise out of it; a
/// case states the noise it wants and the page must settle it. Without a test, the score
/// is read as it is.
#[cfg(test)]
fn noised(score: f32, day: u64) -> f32 {
    SCORE_NOISE.with(|noise| noise.get().map_or(score, |apply| apply(score, day)))
}

#[cfg(not(test))]
fn noised(score: f32, _day: u64) -> f32 {
    score
}

/// Applies `noise` to every text score on this thread until it is dropped.
#[cfg(test)]
pub(crate) struct ScoreNoise;

#[cfg(test)]
impl ScoreNoise {
    pub(crate) fn apply(noise: Noise) -> ScoreNoise {
        SCORE_NOISE.with(|held| held.set(Some(noise)));
        ScoreNoise
    }
}

#[cfg(test)]
impl Drop for ScoreNoise {
    fn drop(&mut self) {
        SCORE_NOISE.with(|held| held.set(None));
    }
}

/// **The order of two hits of one rank**, the same however the index was written: the
/// class, then the handle or address. Mail and beats go oldest first, and at one instant
/// in the order the index took them in.
fn inside_a_tie(a: &RankedMatch, b: &RankedMatch) -> std::cmp::Ordering {
    match (&a.2, &b.2) {
        (Payload::Message { at, .. }, Payload::Message { at: other, .. })
        | (Payload::Beat { at, .. }, Payload::Beat { at: other, .. }) => {
            at.cmp(other).then_with(|| a.1.cmp(&b.1))
        }
        (found, other) => found.cmp(other),
    }
}

impl FullTextIndex {
    /// Rank and count in the same index walk; only the bounded winners load payloads.
    pub(super) fn collect(
        &self,
        clauses: Vec<(Occur, Box<dyn Query>)>,
        limit: usize,
        asked: &SearchQuery,
        collapse_sessions: bool,
    ) -> Result<(Vec<RankedMatch>, usize), MemoryError> {
        let searcher = self.reader.searcher();
        // No clauses at all means "everything that matches the filters", and the
        // filters are the clauses — so this only happens for a bare kind-less
        // query, which validation refuses. AllQuery keeps it total anyway.
        let query: Box<dyn Query> = if clauses.is_empty() {
            Box::new(AllQuery)
        } else {
            Box::new(BooleanQuery::new(clauses))
        };
        let terms: Vec<_> = asked
            .terms()
            .map(|text| self.terms_of(text))
            .unwrap_or_default()
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let positions_needed = terms.len() > 1;
        let mut segments = std::collections::HashMap::new();
        for segment in searcher.segment_readers() {
            let mut postings = Vec::new();
            let fields = std::iter::once(self.fields.text)
                .chain(asked.include_history.then_some(self.fields.history_text));
            for (field_at, field) in fields.enumerate() {
                let index = segment.inverted_index(field).map_err(store_err)?;
                for (term_at, term) in terms.iter().enumerate() {
                    let posting = index
                        .read_postings(
                            &Term::from_field_text(field, term),
                            if positions_needed {
                                IndexRecordOption::WithFreqsAndPositions
                            } else {
                                IndexRecordOption::Basic
                            },
                        )
                        .map_err(store_err)?;
                    postings.push((term_at, (field_at as u64) << 40, posting));
                }
            }
            let priority = segment
                .fast_fields()
                .u64("rank_priority")
                .map_err(store_err)?
                .first_or_default_col(relevance::CURRENT);
            let day_field = match asked.rank_clock {
                RankClock::RecordedAt => "rank_recorded",
                RankClock::HappenedAt => "rank_happened",
            };
            let day = segment
                .fast_fields()
                .u64(day_field)
                .map_err(store_err)?
                .first_or_default_col(0);
            segments.insert(segment.segment_id(), (postings, priority, day));
        }
        let clock_chosen = asked.rank_clock_chosen;
        let score = move |segment: &SegmentReader| {
            let (postings, priority, day) = segments
                .get(&segment.segment_id())
                .expect("prepared search segment")
                .clone();
            let postings = RefCell::new(postings);
            move |doc, score| {
                let mut locations = Vec::new();
                for (term, field_offset, posting) in postings.borrow_mut().iter_mut() {
                    if let Some(posting) = posting
                        && posting.doc() <= doc
                        && posting.seek(doc) == doc
                    {
                        if positions_needed {
                            let mut offsets = Vec::new();
                            posting.positions(&mut offsets);
                            locations.extend(
                                offsets
                                    .into_iter()
                                    .map(|at| (*term, *field_offset + u64::from(at))),
                            );
                        } else {
                            locations.push((*term, 0));
                        }
                    }
                }
                locations.sort_unstable_by_key(|(_, at)| *at);
                let day_of_doc = day.get_val(doc);
                relevance::rank(
                    priority.get_val(doc),
                    &locations,
                    noised(score, day_of_doc),
                    day_of_doc,
                    clock_chosen,
                )
            }
        };
        let (top, total) = if collapse_sessions && asked.asked_by.is_some() {
            searcher
                .search(&query, &distinct::Page { limit, score })
                .map_err(store_err)?
        } else {
            searcher
                .search(
                    &query,
                    &(TopDocs::with_limit(limit).tweak_score(score), Count),
                )
                .map_err(store_err)?
        };

        let mut out = Vec::with_capacity(top.len());
        for (score, address) in top {
            let payload = self.payload_at(&searcher, address)?;
            out.push((score, address, payload));
        }
        Ok((out, total))
    }

    pub fn search(&self, query: &SearchQuery) -> Result<Vec<Hit>, MemoryError> {
        Ok(self.search_page(query)?.hits)
    }

    pub fn search_page(&self, query: &SearchQuery) -> Result<RankedPage, MemoryError> {
        query.validate()?;
        // **A process that loaded no kinds reads no handle** (rule 68), so every hit would
        // be dropped as a thing the State does not hold; the refusal names the fault.
        if kinds::all().is_empty() {
            return Err(MemoryError::KindsNeverLoaded { attempted: None });
        }
        self.reload_if_owed()?;
        // **The strict type question reads every thing its clause selects.**
        // The clause selects on the keys a thing carries and cannot see what a
        // key holds, so a mistyped thing passes it and takes a place in the cut
        // before the whole-match filter drops it. A depth cut over that set can
        // be filled by things that do not fit, and the answer is empty while a
        // well-typed thing exists. What the clause selects is bounded by the
        // things carrying every key, so there is no cut to be had.
        // The exact count must also follow conformance, which the index cannot see.
        let depth = if query.fits_type.is_some() {
            (self.reader.searcher().num_docs() as usize).max(1)
        } else {
            candidate_depth(query.limit)
        };

        // **A type query has no fact half.** The question is which THINGS
        // carry the keys, and a row is not a thing: returning its rows beside
        // the answer would crowd the things it asked about out of the limit.
        let (mut scored, mut total) = if query.is_thing_scoped() {
            (Vec::new(), 0)
        } else {
            self.collect(self.fact_clauses(query), depth, query, false)?
        };
        if !query.is_fact_scoped() {
            let (other, count) = self.collect(self.other_clauses(query), depth, query, true)?;
            scored.extend(other);
            total += count;
        }

        let terms = query.terms().map(|t| self.terms_of(t)).unwrap_or_default();
        // **The order of what the walk cut, not of the cut itself:** TopDocs parts equal
        // ranks by place in the index, so a tie larger than the depth still can.
        scored.sort_by(|a, b| relevance::compare(&b.0, &a.0).then_with(|| inside_a_tie(a, b)));
        // **Scores within the tolerance of each other are served by the day.** The key
        // holds the raw score, which the collector cuts the page by; the tie is
        // settled here on the page that was cut.
        relevance::settle_ties(&mut scored, |hit| &hit.0, inside_a_tie);

        // **Pinned first, and filtered like anything else.** An exact naming still leads
        // the answer when it survives the question. A pin is selected by the text alone,
        // so a type filter has to reach it too.
        let bearers = self.bearing_the_name(query)?;
        let (mut hits, pins) = self.reads.over(|view| -> Result<_, MemoryError> {
            let state = view.claims;
            let mut hits = Vec::new();
            for handle in named_outright(state, query, &bearers) {
                hits.extend(entity_hit(state, &handle, query)?);
            }
            let pins = hits.len();
            let mut seen: HashSet<_> = hits.iter().map(identity).collect();
            for (_, _, payload) in scored {
                // The strict question counts what fits, so it fills every candidate.
                if query.fits_type.is_none() && hits.len() >= query.limit {
                    break;
                }
                if let Some(hit) = self.hit(view, payload, query, &terms)?
                    && seen.insert(identity(&hit))
                {
                    hits.push(hit);
                }
            }
            Ok((hits, pins))
        })??;
        if query.fits_type.is_some() {
            total = hits.len();
        } else {
            total += self.pins_outside_the_clause(query, &hits[..pins])?;
        }
        hits.truncate(query.limit);
        Ok(RankedPage { hits, total })
    }
    /// A naming guard can pin a name the text clause did not match. Count that
    /// small set separately, without fetching the rest of the matching payloads.
    fn pins_outside_the_clause(
        &self,
        query: &SearchQuery,
        pins: &[Hit],
    ) -> Result<usize, MemoryError> {
        if pins.is_empty() {
            return Ok(0);
        }
        let docs: Vec<_> = pins
            .iter()
            .filter_map(|hit| match hit {
                Hit::Entity { doc_id, .. } => Some((
                    Occur::Should,
                    Box::new(TermQuery::new(
                        Term::from_field_text(self.fields.doc_id, doc_id),
                        IndexRecordOption::Basic,
                    )) as Box<dyn Query>,
                )),
                _ => None,
            })
            .collect();
        let mut clauses = self.other_clauses(query);
        clauses.push(self.must_term(self.fields.class, CLASS_ENTITY));
        clauses.push((Occur::Must, Box::new(BooleanQuery::new(docs))));
        let matched = self
            .reader
            .searcher()
            .search(&BooleanQuery::new(clauses), &Count)
            .map_err(store_err)?;
        Ok(pins.len().saturating_sub(matched))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::tests::{entity, fact, index_of, scan};
    use jojobot_domain::memory::types::{Field as Key, ValueType};
    use jojobot_domain::testing::*;

    #[tokio::test]
    async fn strict_type_count_checks_every_key_present_candidate() {
        // The kinds this process parses handles against arrive as a boot delivers them.
        let _booted = crate::testing::log_harness::LogHarness::boot(
            &jojobot_domain::memory::owned::Provisions::default(),
            &jojobot_domain::memory::kinds::shipped_declarations(),
        )
        .await;
        let handles: std::collections::BTreeSet<_> = jojobot_roster::ORDINARY
            .iter()
            .copied()
            .filter(|handle| handle.starts_with("person:"))
            .collect();
        assert!(handles.len() > 100, "a large kind from the roster");
        let candidates = handles.len();
        let index = index_of(
            handles
                .into_iter()
                .enumerate()
                .map(|(at, handle)| {
                    let crates = if at % 2 == 0 { "1" } else { "many" };
                    let counted = fact(handle, "f1", "counted", jiff::civil::date(2026, 1, 1))
                        .with_fields([("crates".to_string(), crates.to_string())].into());
                    scan(handle, entity(handle, handle), "", vec![counted])
                })
                .collect(),
        );
        let query = SearchQuery {
            kind: Some(EntityKind::PERSON),
            fits_type: Some(DeclaredType::new(
                "counted",
                vec![Key::required("crates", ValueType::Number)],
            )),
            ..SearchQuery::default()
        };
        let began = std::time::Instant::now();
        let page = index.search_page(&query).expect("strict type search");
        let elapsed = began.elapsed();
        assert_eq!(page.total, candidates.div_ceil(2));
        assert_eq!(
            page.hits.len(),
            jojobot_domain::memory::search::DEFAULT_LIMIT
        );
        assert!(page.hits.iter().all(|hit| matches!(
            hit,
            Hit::Entity { answers: Some(fit), .. } if fit.complete()
        )));
        println!(
            "SEARCH_LEAN_STRICT_MEASURE kind=person candidates={candidates} valid={} served={} elapsed_us={}",
            page.total,
            page.hits.len(),
            elapsed.as_micros()
        );
    }
}
