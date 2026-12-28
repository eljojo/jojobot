//! Search order: preserve the kind of answer, then prefer more and closer words.

use std::cmp::Reverse;

use jiff::civil::Date;

use super::{FactStatus, RankClock};

/// Answer kind, term coverage/proximity, chosen clock, BM25, then recency ties.
pub type Rank = (u64, Relevance, u64, f32, u64);

/// The complete key is available before the index cuts its bounded page.
pub fn rank(
    priority: u64,
    positions: &[(usize, u64)],
    text: f32,
    day: u64,
    clock_chosen: bool,
) -> Rank {
    let chosen_day = if clock_chosen { day } else { 0 };
    (priority, at(positions), chosen_day, text, day)
}

/// The caller's recency clock, encoded in calendar order; zero is no claim date.
pub fn day(recorded_at: Date, happened_at: Option<Date>, clock: RankClock) -> u64 {
    let date = match clock {
        RankClock::RecordedAt => recorded_at,
        RankClock::HappenedAt => happened_at.unwrap_or(recorded_at),
    };
    (i32::from(date.year()) + 10_000) as u64 * 10_000
        + date.month() as u64 * 100
        + date.day() as u64
}

/// The same order the bounded collector uses, with a total float comparison.
pub fn compare(a: &Rank, b: &Rank) -> std::cmp::Ordering {
    a.0.cmp(&b.0)
        .then_with(|| a.1.cmp(&b.1))
        .then_with(|| a.2.cmp(&b.2))
        .then_with(|| a.3.total_cmp(&b.3))
        .then_with(|| a.4.cmp(&b.4))
}

/// Current source claims, entities, prose and mail lead archived and derived claims.
pub const CURRENT: u64 = 3;
/// A run supplies context after the matching memory and mail.
pub const SESSION: u64 = 0;

/// Archived claims and derivations keep their place below current source claims.
pub fn claim_priority(status: FactStatus, derived: bool) -> u64 {
    if status == FactStatus::Archived {
        1
    } else if derived {
        2
    } else {
        CURRENT
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
/// The distinct query words found, followed by the width of their tightest passage.
pub struct Relevance {
    terms: usize,
    span: Reverse<u64>,
}

/// Original query-term identities and token positions, sorted by position.
/// More distinct terms win; a shorter window covering them breaks the tie.
pub fn at(positions: &[(usize, u64)]) -> Relevance {
    let most = positions.iter().map(|(term, _)| term + 1).max();
    let mut held = vec![0_usize; most.unwrap_or(0)];
    for (term, _) in positions {
        held[*term] = 1;
    }
    let terms = held.iter().sum();
    if terms <= 1 {
        return Relevance {
            terms,
            span: Reverse(0),
        };
    }
    held.fill(0);
    let (mut left, mut inside, mut span) = (0, 0, u64::MAX);
    for &(term, end) in positions {
        inside += usize::from(held[term] == 0);
        held[term] += 1;
        while inside == terms {
            let (first, start) = positions[left];
            span = span.min(end - start);
            held[first] -= 1;
            inside -= usize::from(held[first] == 0);
            left += 1;
        }
    }
    Relevance {
        terms,
        span: Reverse(span),
    }
}
