use std::sync::mpsc;
use std::time::Duration;

use super::{Index, Words};
use crate::log::claims::tests::{Thing, state_of};
use crate::log::projection::FamilyImage;
use crate::memory::search::{Hit, SearchQuery};

fn holding(handles: &[&'static str]) -> FamilyImage {
    let things = handles.iter().map(|handle| Thing {
        handle,
        ..Thing::default()
    });
    FamilyImage::of_claims(state_of(&things.collect::<Vec<_>>()))
}

/// The claims that say "holds", as many as `limit`, and how many there are.
fn found(words: &Words, held: &FamilyImage, limit: usize) -> (Vec<String>, usize) {
    let query = SearchQuery {
        limit,
        ..SearchQuery::text("holds")
    };
    let page = words.page(held.view(), &query).expect("the search answers");
    let address = |hit: &Hit| match hit {
        Hit::Fact { fact, .. } => fact.address().to_string(),
        other => panic!("only claims say it: {other:?}"),
    };
    (page.hits.iter().map(address).collect(), page.total)
}

#[test]
fn a_question_does_not_wait_for_one_that_still_reads() {
    let held = holding(&["work:alpha"]);
    let index = Index::default();
    let (reading, texts) = index.at(held.view());
    assert!(texts > 0, "the first question reads every text");
    std::thread::scope(|scope| {
        let (answered, waits) = mpsc::channel();
        let (index, held) = (&index, &held);
        scope.spawn(move || {
            let (words, texts) = index.at(held.view());
            answered.send((found(&words, held, 5).1, texts))
        });
        let beside = waits.recv_timeout(Duration::from_secs(20));
        drop(reading);
        assert_eq!(beside, Ok((1, 0)), "it waited, or read the texts again");
    });
}

#[test]
fn each_moment_is_answered_from_its_own_words() {
    let (before, after) = (
        holding(&["work:alpha"]),
        holding(&["work:alpha", "work:beta"]),
    );
    let index = Index::default();
    for (held, total) in [(&before, 1), (&after, 2), (&before, 1)] {
        let (words, _) = index.at(held.view());
        assert_eq!(found(&words, held, 5).1, total);
    }
}

#[test]
fn an_index_left_half_read_is_begun_again() {
    let held = holding(&["work:alpha"]);
    let index = Index::default();
    drop(index.at(held.view()));
    std::thread::scope(|scope| {
        let failed = scope.spawn(|| {
            let _words = index.words.write();
            panic!("a question fails while it reads");
        });
        assert!(failed.join().is_err());
    });
    let (words, texts) = index.at(held.view());
    assert!(texts > 0, "every text is read again");
    assert_eq!(found(&words, &held, 5).1, 1);
}

#[test]
fn of_hits_that_rank_alike_the_first_addresses_are_kept() {
    // The first by address is the last that was read.
    let index = Index::default();
    drop(index.at(holding(&["work:delta", "work:beta", "work:gamma"]).view()));
    let held = holding(&["work:delta", "work:beta", "work:gamma", "work:alpha"]);
    let (words, _) = index.at(held.view());
    let first = ["work:alpha#f1", "work:beta#f1"].map(String::from);
    assert_eq!(found(&words, &held, 2), (first.to_vec(), 4));
}
