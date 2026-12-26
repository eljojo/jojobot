//! **What a read of one piece of a thing's history builds**, counted and not timed.
//! A thing of 2,000 claims answers a read of one claim with one chain, a read of one
//! key with that key's writes, and a read of its ages or versions with no scan of
//! the thing: no read of one piece builds the whole document (the architect's
//! ruling on read cost). Each narrow read also answers what the whole-document
//! read answers for the same piece.

use super::super::tests::{body, claim, created, object, stamped, write};
use super::super::{ClaimEvent, State};
use crate::memory::{FactId, FactStatus};

const CLAIMS: usize = 2000;

/// **A thing of 2,000 claims**, each setting the key `k`, and one more that sets
/// `other` and is kept off the thing.
fn a_thing_of_two_thousand_claims() -> State {
    let mut state = State::default();
    let mut events = vec![
        ClaimEvent::ObjectCreated {
            object: object("work:alpha"),
            body: body("work", "Alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("work:alpha"),
            address: "work:alpha".to_string(),
        },
    ];
    for n in 1..=CLAIMS {
        let record = format!("r{n}");
        events.push(created(
            &record,
            claim(
                &format!("f{n}"),
                "work:alpha",
                &format!("claim number {n}"),
                3,
            ),
        ));
        events.push(write(&record, "work:alpha", "k", n as u64, &n.to_string()));
    }
    events.push(created(
        "rx",
        claim("fx", "work:alpha", "the odd one out", 3),
    ));
    events.push(write("rx", "work:alpha", "other", 1, "x"));
    for event in events {
        state.apply(&stamped(None, None, event));
    }
    state
}

fn label(text: &str) -> FactId {
    FactId(text.to_string())
}

/// **One claim's chain is one chain, and no scan of the thing.**
#[test]
fn a_claim_read_builds_one_chain_and_no_scan() {
    let state = a_thing_of_two_thousand_claims();
    State::reset_folds_counted();

    let chain = state
        .claim_chain_of(&object("work:alpha"), &label("f1000"))
        .expect("the claim is held");

    assert_eq!(chain.len(), 1);
    assert_eq!(chain[0].status, FactStatus::Active);
    assert_eq!(State::chains_counted(), 1);
    assert_eq!(State::scans_counted(), 0);
    assert_eq!(chain[0].content, "claim number 1000", "the claim asked for");
}

/// **The writes of one key are that key's writes**: reading `other` builds one
/// write of the 2,001 the thing holds, and the answer is the whole read's piece.
#[test]
fn a_key_read_builds_that_keys_writes_only() {
    let state = a_thing_of_two_thousand_claims();
    State::reset_folds_counted();

    let writes = state.key_history(&object("work:alpha"), "other");

    assert_eq!(writes.len(), 1);
    assert_eq!(State::trail_writes_counted(), 1);
    assert_eq!(State::scans_counted(), 0);
    assert_eq!(
        Some(&writes),
        state.key_trails(&object("work:alpha")).history.get("other"),
        "the same writes"
    );
}

/// **The keys one claim keeps off its thing are read from that claim's writes**,
/// and agree with the trails of the whole thing.
#[test]
fn the_keys_a_claim_keeps_off_its_thing_are_read_from_that_claim() {
    let state = a_thing_of_two_thousand_claims();
    State::reset_folds_counted();

    let kept = state.keys_kept_off(&object("work:alpha"), &label("fx"));

    assert_eq!(State::scans_counted(), 0);
    assert_eq!(State::trail_writes_counted(), 0);
    assert_eq!(
        kept,
        state
            .key_trails(&object("work:alpha"))
            .kept_off
            .get(&label("fx"))
            .cloned()
            .unwrap_or_default(),
        "the same keys"
    );
}

/// A write of `key` by `record`, under `class`.
fn written_under(
    record: &str,
    key: &str,
    ordinal: u64,
    class: crate::memory::WriteClass,
    value: crate::log::claims::FieldValue,
) -> ClaimEvent {
    ClaimEvent::FieldWritten {
        record: super::super::tests::record(record),
        subject: object("work:alpha"),
        key: super::super::tests::key(key),
        ordinal,
        class,
        write: value,
        targets: Vec::new(),
    }
}

/// **Each way a key can be kept off the thing, and each way it is not**, read from
/// the one claim and compared with the trails of the whole thing: a key a claim
/// only sets on its own record is kept off; one it then cleared holds nothing and
/// is not; one a later write reaches the thing with is not; one a later write
/// takes off the thing is.
#[test]
fn the_kept_off_keys_of_a_claim_follow_its_newest_write_of_each_key() {
    use crate::log::claims::FieldValue::{Clear, Set};
    use crate::memory::WriteClass::{Sets, Stays};
    let mut state = State::default();
    let mut events = vec![
        ClaimEvent::ObjectCreated {
            object: object("work:alpha"),
            body: body("work", "Alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("work:alpha"),
            address: "work:alpha".to_string(),
        },
    ];
    for (n, record) in ["ra", "rb", "rc", "rd"].into_iter().enumerate() {
        events.push(created(
            record,
            claim(&format!("f{}", n + 1), "work:alpha", "a claim", 3),
        ));
    }
    events.extend([
        written_under("ra", "a", 1, Stays, Set("1".into())),
        written_under("rb", "b", 2, Stays, Set("1".into())),
        written_under("rb", "b", 3, Stays, Clear),
        written_under("rc", "c", 4, Stays, Set("1".into())),
        written_under("rc", "c", 5, Sets, Set("2".into())),
        written_under("rd", "d", 6, Sets, Set("1".into())),
        written_under("rd", "d", 7, Stays, Set("2".into())),
    ]);
    for event in events {
        state.apply(&stamped(None, None, event));
    }
    let whole = state.key_trails(&object("work:alpha")).kept_off;

    let label_of = label;
    let narrow = |name: &str| state.keys_kept_off(&object("work:alpha"), &label_of(name));

    let kept_set = |keys: &[&str]| keys.iter().map(|key| key.to_string()).collect();
    assert_eq!(narrow("f1"), kept_set(&["a"]), "only set on the record");
    assert_eq!(narrow("f2"), kept_set(&[]), "set and then cleared");
    assert_eq!(
        narrow("f3"),
        kept_set(&[]),
        "a later write reaches the thing"
    );
    assert_eq!(narrow("f4"), kept_set(&["d"]), "a later write takes it off");
    for label in ["f1", "f2", "f3", "f4"] {
        assert_eq!(
            narrow(label),
            whole.get(&label_of(label)).cloned().unwrap_or_default(),
            "{label}: the same keys as the whole thing's trails"
        );
    }
}

/// **A thing's ages and versions are read with no scan of the thing.**
#[test]
fn the_ages_and_versions_of_a_thing_build_no_scan() {
    let state = a_thing_of_two_thousand_claims();
    State::reset_folds_counted();

    let declared = state.declared_types_shared();
    super::super::counters::STREAMS_EXAMINED.with(|n| n.set(0));
    let ages = state.field_ages_of(&object("work:alpha"), &declared);
    let versions = state.entity_versions_of(&object("work:alpha"));

    assert_eq!(State::scans_counted(), 0);
    assert_eq!(State::chains_counted(), 0);
    assert_eq!(
        super::super::counters::STREAMS_EXAMINED.with(|n| n.get()),
        0,
        "the ages are looked up, and no write is visited"
    );
    assert_eq!(ages.newest, state.newest_change(&object("work:alpha")));
    assert!(versions.iter().all(|version| version.ordinal > 0));
    assert_eq!(state.held_fields_are_what_a_fold_makes(), Ok(()));
}

/// **Every claim's chain costs in proportion to the thing's claims**, one chain
/// each and no scan, and is the whole read's piece.
#[test]
fn every_claims_chains_build_one_chain_each_and_no_scan() {
    let state = a_thing_of_two_thousand_claims();
    State::reset_folds_counted();

    let histories = state.claim_chains_of(&object("work:alpha"));

    assert_eq!(histories.len(), CLAIMS + 1);
    assert_eq!(State::chains_counted(), CLAIMS + 1);
    assert_eq!(State::scans_counted(), 0);
    assert_eq!(histories[&label("f7")][0].content, "claim number 7");
}

#[tokio::test]
async fn one_position_counted_rows_are_built_once() {
    use crate::memory::{EntityId, EntityKind, graph};
    use std::sync::{Arc, Mutex};
    let slugs = [
        "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta",
    ];
    let mut state = State::default();
    let mut parent = None;
    for slug in slugs {
        let handle = format!("work:{slug}");
        state.apply(&stamped(
            None,
            None,
            ClaimEvent::ObjectCreated {
                object: object(&handle),
                body: super::super::ObjectBody {
                    parent: parent.clone(),
                    ..body("work", slug)
                },
            },
        ));
        state.apply(&stamped(
            None,
            None,
            ClaimEvent::AddressBound {
                object: object(&handle),
                address: handle.clone(),
            },
        ));
        parent = Some(object(&handle));
    }
    for event in
        crate::log::claims::import::reconcile_kinds(&state, &crate::memory::kinds::SHIPPED, &[])
    {
        state.apply(&event);
    }
    let reads = crate::log::claims::Reads::new(Arc::new(Mutex::new(state)), Arc::new(|| Ok(())));
    let mut query = graph::GraphQuery::default();
    query.select.kind = Some(EntityKind::WORK);
    State::reset_folds_counted();
    State::reset_listings_examined();
    let plain = graph::walk(&reads, &[], &query).await.unwrap();
    assert_eq!(plain.objects.len(), slugs.len());
    let plain_builds = State::builds_counted();
    let plain_listings = State::listings_examined();
    query.include.counted = true;
    State::reset_folds_counted();
    State::reset_listings_examined();
    let counted = graph::walk(&reads, &[], &query).await.unwrap();
    let extra_builds = State::builds_counted().saturating_sub(plain_builds);
    let extra_listings = State::listings_examined().saturating_sub(plain_listings);
    assert!(
        extra_builds <= slugs.len(),
        "counting rebuilds at most one row per selected thing, not every subtree: {extra_builds}"
    );
    assert!(
        extra_listings <= 1,
        "at most one fresh count inventory: {extra_listings}"
    );
    assert_eq!(counted.objects.len(), slugs.len());
    for (index, slug) in slugs.iter().enumerate() {
        let id = EntityId(format!("work:{slug}"));
        let object = counted
            .objects
            .iter()
            .find(|object| object.entity.id == id)
            .unwrap();
        assert_eq!(
            object
                .children
                .as_ref()
                .map(|counts| (counts.live, counts.archived, counts.subtree)),
            (index + 1 < slugs.len()).then_some((1, 0, slugs.len() - index - 1)),
            "{id}"
        );
    }
}

/// **The counts of named things build no document**: the newest write and the child
/// counts a counted walk gives the same things, where the walk scans each one.
#[tokio::test]
async fn the_counts_of_named_things_scan_none_and_match_the_counted_walk() {
    use crate::memory::{EntityId, graph};
    use std::sync::{Arc, Mutex};
    let mut state = a_thing_of_two_thousand_claims();
    // One write that carries a moment, so the newest write is one both read.
    let moment = "2026-04-02T00:00:00Z".parse().ok();
    state.apply(&stamped(
        moment,
        None,
        write("r1", "work:alpha", "k", CLAIMS as u64 + 1, "last"),
    ));
    for event in [
        ClaimEvent::ObjectCreated {
            object: object("work:beta"),
            body: super::super::ObjectBody {
                parent: Some(object("work:alpha")),
                ..body("work", "Beta")
            },
        },
        ClaimEvent::AddressBound {
            object: object("work:beta"),
            address: "work:beta".to_string(),
        },
    ] {
        state.apply(&stamped(None, None, event));
    }
    for event in
        crate::log::claims::import::reconcile_kinds(&state, &crate::memory::kinds::SHIPPED, &[])
    {
        state.apply(&event);
    }
    let reads = crate::log::claims::Reads::new(Arc::new(Mutex::new(state)), Arc::new(|| Ok(())));
    let things: Vec<EntityId> = ["work:alpha", "work:beta"]
        .iter()
        .map(|handle| EntityId(handle.to_string()))
        .collect();
    let mut query = graph::GraphQuery::default();
    query.select.candidates = Some(things.clone());
    query.include.counted = true;

    State::reset_folds_counted();
    let walked = graph::walk(&reads, &[], &query).await.unwrap();
    assert_eq!(walked.objects.len(), things.len());
    assert!(
        State::scans_counted() >= things.len(),
        "the walk scans every thing it answers: {}",
        State::scans_counted()
    );

    State::reset_folds_counted();
    let counted = reads.counted(&things);
    assert_eq!(State::scans_counted(), 0, "no document is scanned");
    assert_eq!(counted.len(), things.len());
    assert_eq!(
        counted[&things[0]].0, moment,
        "the write that carries a moment is the newest"
    );
    for object in walked.objects {
        let (newest, children) = &counted[&object.entity.id];
        assert_eq!(
            *newest,
            object.ages.and_then(|ages| ages.newest),
            "{}",
            object.entity.id
        );
        assert_eq!(*children, object.children, "{}", object.entity.id);
    }
    assert_eq!(
        counted[&things[0]]
            .1
            .as_ref()
            .map(|counts| (counts.live, counts.subtree)),
        Some((1, 1))
    );
}

/// Graph answers retain their fields and requested claims while building one document.
#[tokio::test]
async fn a_graph_read_builds_one_document_and_keeps_its_answer() {
    use crate::memory::{EntityId, graph};
    use std::sync::{Arc, Mutex};
    let mut state = a_thing_of_two_thousand_claims();
    for event in
        crate::log::claims::import::reconcile_kinds(&state, &crate::memory::kinds::SHIPPED, &[])
    {
        state.apply(&event);
    }
    let reads = crate::log::claims::Reads::new(Arc::new(Mutex::new(state)), Arc::new(|| Ok(())));
    for facts in [false, true] {
        State::reset_folds_counted();
        let answer = graph::walk(
            &reads,
            &[],
            &graph::GraphQuery {
                select: graph::Selection {
                    subject: Some(EntityId("work:alpha".into())),
                    ..Default::default()
                },
                include: graph::Include {
                    facts,
                    prose: false,
                    stood_for: false,
                    counted: false,
                    status: None,
                },
                follow: None,
                history: None,
                masked: Default::default(),
            },
        )
        .await
        .expect("the graph reads");
        assert_eq!(answer.objects.len(), 1);
        assert_eq!(answer.objects[0].entity.id.as_str(), "work:alpha");
        assert_eq!(answer.objects[0].fields["k"], "2000");
        assert_eq!(answer.objects[0].facts.len(), if facts { 2001 } else { 0 });
        assert_eq!(answer.objects[0].facts_held, 2001);
        if !facts {
            assert_eq!(State::facts_counted(), 0, "facts were not requested");
        }
        assert_eq!(State::scans_counted(), 1, "one document, facts={facts}");

        State::reset_folds_counted();
        reads
            .entity_held(&EntityId("work:alpha".into()))
            .expect("a held version");
        assert_eq!(
            State::facts_counted(),
            0,
            "held dependencies do not project claims"
        );
        assert_eq!(
            State::scans_counted(),
            0,
            "held dependencies do not build documents"
        );
    }
}

/// **A read of a thing's claims counts their writes and renders none**: the
/// revision count beside each claim is a length, and no wording is built for it.
#[tokio::test]
async fn a_graph_read_of_claims_builds_no_claim_chain() {
    use crate::memory::{EntityId, graph};
    use std::sync::{Arc, Mutex};
    let mut state = a_thing_of_two_thousand_claims();
    for event in
        crate::log::claims::import::reconcile_kinds(&state, &crate::memory::kinds::SHIPPED, &[])
    {
        state.apply(&event);
    }
    let reads = crate::log::claims::Reads::new(Arc::new(Mutex::new(state)), Arc::new(|| Ok(())));
    State::reset_folds_counted();
    let answer = graph::walk(
        &reads,
        &[],
        &graph::GraphQuery::subject(EntityId("work:alpha".into())),
    )
    .await
    .expect("the graph reads");
    let revisions = &answer.objects[0].fact_revisions;
    assert_eq!(revisions.len(), CLAIMS + 1);
    assert!(revisions.values().all(|written| *written == 1));
    assert_eq!(State::chains_counted(), 0);
}

/// **A walk into a thing renders only the words that can name something**: a
/// name starts with an at sign, so words without one are never rendered.
#[test]
fn a_link_lookup_renders_only_words_that_can_name_a_thing() {
    let mut state = a_thing_of_two_thousand_claims();
    for event in
        crate::log::claims::import::reconcile_kinds(&state, &crate::memory::kinds::SHIPPED, &[])
    {
        state.apply(&event);
    }
    for event in [
        ClaimEvent::ObjectCreated {
            object: object("work:beta"),
            body: body("work", "Beta"),
        },
        ClaimEvent::AddressBound {
            object: object("work:beta"),
            address: "work:beta".to_string(),
        },
        created("rb", claim("fb", "work:beta", "see @work:alpha", 3)),
    ] {
        state.apply(&stamped(None, None, event));
    }
    State::reset_folds_counted();

    let found = state.linked(
        &object("work:alpha"),
        1,
        crate::memory::graph::Direction::In,
    );

    assert!(found.contains(&object("work:beta")), "the mention links");
    assert_eq!(State::words_counted(), 1);
}
