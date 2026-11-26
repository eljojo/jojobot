//! **The in-memory image (decision log 292), held to the store it mirrors.**
//!
//! The walk in [`crate::fold_battery`] writes every kind of write through the
//! fold and, after each, asks every read of the fold and of the store. These
//! cases run it over the fake; `tests/fold_image_dolt.rs` runs the same walk
//! over the real store.

use std::sync::Arc;

use jojobot_domain::memory::testing::InMemoryMemory;

use crate::counted::Counted;
use crate::fold::Folded;

/// A name no other fixture wears, so a case with hundreds of things meets neither a
/// duplicate name nor the near-miss screen.
fn spelled(n: usize) -> String {
    let mut state = (n as u64 + 1).wrapping_mul(6364136223846793005);
    (0..12)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (b'a' + ((state >> 33) % 26) as u8) as char
        })
        .collect()
}

/// **The history of a claim that holds no mention reads no roster.** Listing every
/// thing for each history makes an index rebuild repeat a whole-store scan for
/// every thing. Text with no at sign has nothing to render, so the history of
/// such a claim comes back as the store gave it; a claim with a mention asks the
/// State for its names without listing stored rows, which is the pair.
#[tokio::test]
async fn the_history_of_a_claim_with_no_mention_reads_no_roster() {
    use jojobot_domain::memory::mention::Mentioning;
    use jojobot_domain::memory::testing::contract::state;
    use jojobot_domain::memory::{EntityId, Memory, NewEntity, NewFact};

    let counted = Arc::new(Counted::new(Arc::new(InMemoryMemory::booted())));
    let layer = Mentioning::new(counted.clone());
    let handle = |n: usize| EntityId(format!("{}:{}", "person", spelled(n)));
    let (plain, mentioning, other) = (handle(1), handle(2), handle(3));
    let in_details = handle(4);
    for id in [&plain, &mentioning, &other, &in_details] {
        layer
            .add_entity(NewEntity::new(id.clone(), &id.0, "fold-image"))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
    }
    let claim = |about: &EntityId, words: String| {
        let mut fact = state(NewFact::about(
            about.clone(),
            words,
            jiff::civil::date(2026, 9, 2),
        ));
        fact.session = Some("fold-image".into());
        fact
    };
    let mut written = Vec::new();
    for (about, words, details) in [
        (&plain, "plays the saxophone".to_string(), None),
        (&mentioning, format!("saw @{}", other.0), None),
        (
            &in_details,
            "keeps bees".to_string(),
            Some(format!("met @{}", other.0)),
        ),
    ] {
        let mut fact = claim(about, words);
        fact.details = details;
        written.push(
            layer
                .capture(fact)
                .await
                .expect("captured")
                .written()
                .expect("not blocked"),
        );
    }

    counted.reset();
    let chains = layer.claim_histories(&plain).await.expect("histories");
    let seen = counted.seen();
    assert_eq!(
        seen.get("list_entities"),
        None,
        "a claim with no mention read the roster: {seen:?}"
    );
    assert_eq!(seen.get("names"), None, "no names are needed: {seen:?}");
    // The chain is what the store gave: the claim, its one write, words as written.
    assert_eq!(chains.len(), 1, "{chains:?}");
    let write = &chains[&written[0].id][0];
    assert_eq!(write.content, "plays the saxophone");

    for (about, fact) in [(&mentioning, &written[1]), (&in_details, &written[2])] {
        // A fresh layer resolves the stored marks through the State reader.
        let fresh = Mentioning::new(counted.clone());
        counted.reset();
        let chains = fresh.claim_histories(about).await.expect("histories");
        let seen = counted.seen();
        assert_eq!(
            seen.get("names"),
            Some(&1),
            "a claim with a mention asks the State reader once: {seen:?}"
        );
        assert_eq!(seen.get("list_entities"), None, "no row listing: {seen:?}");
        let rendered = &chains[&fact.id][0];
        let text = format!(
            "{} {}",
            rendered.content,
            rendered.details.clone().unwrap_or_default()
        );
        assert!(
            text.contains(&format!("@{}", other.0)),
            "the mention reads as its handle: {text}"
        );
    }
}

/// **A holder query serves every thing from the State.** A role's renewal is held in
/// the State and a merged thing is read from it too, so no thing is read from the store:
/// a store that cannot read the fields of one thing does not refuse the query. Only
/// filtered reads ask a holder query once no roster does.
#[tokio::test]
async fn a_holder_query_serves_every_thing_from_the_state() {
    use jojobot_domain::memory::filter::Test;
    use jojobot_domain::memory::testing::contract::state;
    use jojobot_domain::memory::{EntityId, Memory, NewEntity, NewFact};

    let counted = Arc::new(Counted::new(Arc::new(InMemoryMemory::booted())));
    let folded = Folded::new(counted.clone());
    folded.rebuild().await.expect("the fold loads");
    let handle = |kind: &str, n: usize| EntityId(format!("{kind}:{}", spelled(n)));
    let (role, survivor, folded_away, plain) = (
        EntityId("role:kappa".into()),
        handle("person", 1),
        handle("person", 2),
        handle("person", 3),
    );
    for id in [&role, &survivor, &folded_away, &plain] {
        folded
            .add_entity(NewEntity::new(id.clone(), &id.0, "fold-image"))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
    }
    for id in [&role, &survivor, &plain] {
        let mut fact = state(NewFact::about(
            id.clone(),
            "holds an agent",
            jiff::civil::date(2026, 9, 2),
        ));
        fact.session = Some("fold-image".into());
        fact.fields.insert("agent".into(), "a1".into());
        fact.sets.insert("agent".into());
        folded
            .capture(fact)
            .await
            .expect("captured")
            .written()
            .expect("not blocked");
    }
    folded
        .merge(
            &folded_away,
            &survivor,
            Some("filed twice"),
            jiff::civil::date(2026, 9, 3),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("merged");
    let test = Test::NotEquals(String::new());

    let held = folded
        .keys_holding("agent", &test, None)
        .await
        .expect("who holds");
    for id in [&role, &survivor, &plain] {
        assert!(held.contains(id), "{id:?} holds: {held:?}");
    }

    // A thing the State serves is not read from the store.
    for served in [&plain, &survivor, &role] {
        counted.fail_fields_of(Some(served.as_str()));
        let held = folded
            .keys_holding("agent", &test, None)
            .await
            .expect("a thing the State serves is not read from the store");
        for id in [&role, &survivor, &plain] {
            assert!(held.contains(id), "{id:?} holds: {held:?}");
        }
    }
}
