//! **One edited claim, read from two editions of the State.** An edition is the State as it
//! stood at one moment. The claim holds a link beside letters of several bytes, a mark
//! stored inside code and a mark nothing wears, and its fence opens on the content line and
//! closes in the details. The earlier edition stays pinned while the thing is renamed and
//! the claim is edited, so a render that takes a name from anywhere but its own edition
//! shows here.

use jiff::civil::date;
use jojobot_domain::log::claims::State;
use jojobot_domain::log::{LogStore, Position};
use jojobot_domain::memory::mention::{MARK, followable_words, rendered_facts_in};
use jojobot_domain::memory::search::{Hit, Search, SearchQuery};
use jojobot_domain::memory::text_edit::{TextEdit, TextField};
use jojobot_domain::memory::{EntityId, FactAddress, Guarded, MemoryError, Override};
use jojobot_domain::testing::*;

use super::{ensure, other_caller, plant, raw, served, world};
use crate::claims_log::codec::decode_own;
use crate::testing::log_harness::LogHarness;

const OLD: &str = "person:otto";
const NEW: &str = "person:milhouse";

/// The details as they are stored: a mark in code, then the fence closes, then a link
/// between letters of several bytes, a mark nothing wears and the words an edit changes.
fn stored_details(badge: &str, verb: &str) -> String {
    format!("{MARK}{badge} in code\n```\né{MARK}{badge}界 {verb} {MARK}zzzzzz and words")
}

/// What a reader of one edition is served for those details.
fn display(handle: &str, verb: &str) -> String {
    format!("@{handle} in code\n```\né@{handle}界 {verb} {MARK}zzzzzz (gone) and words")
}

/// The content and details of the claim, rendered from one edition alone.
fn words_in(edition: &State, address: &FactAddress) -> (String, String) {
    let located = edition
        .claim_at(&address.to_string())
        .expect("the edition holds the claim");
    let mut facts = [edition.fact(&located.record).expect("the claim is served")];
    rendered_facts_in(edition, &mut facts).expect("the edition renders");
    let [fact] = facts;
    (fact.content, fact.details.expect("the claim has details"))
}

/// The links a reader can click in the served words, each as the bytes its range covers.
fn clickable(edition: &State, content: &str, details: &str) -> Vec<String> {
    let (in_content, in_details) = followable_words(&edition.kind_set(), content, Some(details));
    assert!(in_content.is_empty(), "the fence line holds no link");
    in_details
        .into_iter()
        .map(|(range, handle)| {
            assert_eq!(&details[range.clone()], format!("@{}", handle.as_str()));
            details[range].to_string()
        })
        .collect()
}

/// The one edition, checked whole: its words and the link a reader can click.
fn reads_as(edition: &State, address: &FactAddress, handle: &str, verb: &str) {
    let (content, details) = words_in(edition, address);
    assert_eq!(
        (content.as_str(), details.as_str()),
        ("```text", display(handle, verb).as_str())
    );
    assert_eq!(
        clickable(edition, &content, &details),
        [format!("@{handle}")],
        "one link outside the code, and none for the mark nothing wears",
    );
}

/// The details of the claim as search serves them for the word only the new handle holds.
async fn found(harness: &LogHarness, address: &FactAddress) -> Option<String> {
    let indexed = harness.indexed().await;
    let retrieval = crate::search::Retrieval::new(indexed.index(), Vec::new());
    retrieval
        .search(&SearchQuery::text("milhouse"))
        .await
        .expect("search answers")
        .into_iter()
        .find_map(|hit| match hit {
            Hit::Fact { fact, .. } if fact.address() == *address => fact.details,
            _ => None,
        })
}

/// The claim events the log holds, each as the text it is held as.
async fn logged(harness: &LogHarness) -> Vec<String> {
    harness
        .log()
        .read_from(Position(0), 10_000)
        .await
        .expect("the log reads")
        .iter()
        .flat_map(|batch| batch.members())
        .filter(|bytes| decode_own(bytes).expect("a logged event decodes").is_some())
        .map(|bytes| String::from_utf8(bytes.clone()).expect("an event is text"))
        .collect()
}

/// The events an edit added after the first `before` hold its word, and take in no handle
/// and no note.
async fn logs_stored_words_only(harness: &LogHarness, before: usize, verb: &str) {
    let edit = logged(harness).await[before..].concat();
    assert!(
        edit.contains(&format!("界 {verb}")),
        "the edit is in the log: {edit}"
    );
    for served_only in ["(gone)", "person:milhouse", "person:otto"] {
        assert!(
            !edit.contains(served_only),
            "{served_only} entered the log: {edit}"
        );
    }
}

async fn replace(
    harness: &LogHarness,
    address: &FactAddress,
    find: &str,
    with: &str,
) -> Result<Guarded<jojobot_domain::memory::Fact>, MemoryError> {
    harness
        .writes
        .update_fact(
            address,
            build_fact_patch().with_text_edit(Some(TextEdit {
                field: TextField::Details,
                find: find.into(),
                replace: with.into(),
            })),
            &other_caller(),
        )
        .await
}

#[tokio::test]
async fn one_edited_claim_reads_from_two_editions_and_from_a_cold_replay() {
    let harness = world().await;
    let author = EntityId::person("person:lisa");
    let (old, new) = (EntityId::person(OLD), EntityId::person(NEW));
    ensure(&harness, &author).await;
    ensure(&harness, &old).await;
    let badge = harness
        .reads
        .list_entities(None)
        .expect("the State answers")
        .into_iter()
        .find(|e| e.id == old)
        .and_then(|e| e.badge)
        .expect("the thing wears a badge");
    let address = plant(
        &harness,
        &author,
        "```text",
        &stored_details(&badge, "lost"),
        date(2026, 10, 12),
    )
    .await;

    let earlier = harness.read_claims(State::clone);
    reads_as(&earlier, &address, OLD, "lost");
    assert_eq!(
        found(&harness, &address).await,
        None,
        "nothing wears the new word yet"
    );

    harness
        .writes
        .rename_entity(&old, &new, None, date(2026, 10, 13), Override::none(), None)
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing collides with the destination");

    // A find that starts inside the link names no place in the stored text.
    let before = logged(&harness).await.len();
    let cut = replace(&harness, &address, "milhouse界 lost", "x").await;
    assert!(
        matches!(cut, Err(MemoryError::InvalidFact(_))),
        "a find that cuts the link: {cut:?}",
    );
    assert_eq!(
        logged(&harness).await.len(),
        before,
        "a refused edit was logged"
    );
    assert_eq!(
        raw(&harness, &address).details,
        Some(stored_details(&badge, "lost"))
    );

    replace(&harness, &address, "界 lost", "界 misplaced")
        .await
        .expect("a unique find")
        .written()
        .expect("the edit lands");

    // The stored text changes by the edited word alone, and takes in no handle and no note.
    assert_eq!(
        raw(&harness, &address).details,
        Some(stored_details(&badge, "misplaced")),
    );
    logs_stored_words_only(&harness, before, "misplaced").await;

    let now = harness.read_claims(State::clone);
    reads_as(&now, &address, NEW, "misplaced");
    reads_as(&earlier, &address, OLD, "lost");
    assert_eq!(
        served(&harness, &author, &address).await.details,
        Some(display(NEW, "misplaced")),
    );
    assert_eq!(
        found(&harness, &address).await,
        Some(display(NEW, "misplaced"))
    );
    // The served length moves by the two handles and the edited word, and by nothing else.
    assert_eq!(
        words_in(&now, &address).1.len(),
        words_in(&earlier, &address).1.len()
            + 2 * (NEW.len() - OLD.len())
            + ("misplaced".len() - "lost".len()),
    );

    // Each edit is encoded straight after a render of one edition or the other, and takes
    // no name from it.
    for (from, to) in [("misplaced", "mislaid"), ("mislaid", "misplaced")] {
        reads_as(&earlier, &address, OLD, "lost");
        let before = logged(&harness).await.len();
        replace(
            &harness,
            &address,
            &format!("界 {from}"),
            &format!("界 {to}"),
        )
        .await
        .expect("a unique find")
        .written()
        .expect("the edit lands");
        logs_stored_words_only(&harness, before, to).await;
        reads_as(&harness.read_claims(State::clone), &address, NEW, to);
    }
    // The last encode leaves nothing behind for the earlier edition either.
    reads_as(&earlier, &address, OLD, "lost");

    let replayed = LogHarness::boot_over(harness.log().clone(), &Default::default(), &[]).await;
    let cold = replayed.read_claims(State::clone);
    reads_as(&cold, &address, NEW, "misplaced");
    assert_eq!(
        raw(&replayed, &address).details,
        Some(stored_details(&badge, "misplaced")),
    );
    assert_eq!(
        found(&replayed, &address).await,
        Some(display(NEW, "misplaced"))
    );
}
