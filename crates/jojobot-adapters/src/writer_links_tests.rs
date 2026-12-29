//! What a find and replace does to the links of a claim. The find is words of what a recall
//! shows, and the State rewrites the span it covers and no other byte.

use std::sync::atomic::{AtomicUsize, Ordering};

use jojobot_domain::log::RecordId;
use jojobot_domain::log::claims::ClaimEvent;
use jojobot_domain::log::claims::import::live;
use jojobot_domain::memory::mention::MARK;
use jojobot_domain::memory::text_edit::{TextEdit, TextField};
use jojobot_domain::memory::{
    EntityId, Fact, FactAddress, FactId, Guarded, MemoryError, NewEntity,
};
use jojobot_domain::testing::*;

use crate::testing::log_harness::LogHarness;

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 10, 12)
}

fn id(handle: &str) -> EntityId {
    EntityId(handle.into())
}

/// A booted log holding the bot that edits, the thing the claims are about and the thing they
/// name, with the mark that names it in a stored text.
async fn world() -> (LogHarness, String) {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    for (handle, name) in [
        ("bot:sigma", "Sigma"),
        ("person:lisa", "Lisa"),
        ("person:nelson", "Nelson"),
    ] {
        let made = world
            .writes
            .add_entity(NewEntity::new(id(handle), name, "fixture"))
            .await
            .expect("the thing is added");
        assert!(made.written().is_some(), "{handle} is written");
    }
    let badge = world
        .reads
        .list_entities(None)
        .into_iter()
        .find(|thing| thing.id == id("person:nelson"))
        .and_then(|thing| thing.badge)
        .expect("a badge");
    (world, format!("{MARK}{badge}"))
}

/// A claim whose details the verbs made from `words`.
async fn captured(world: &LogHarness, words: &str) -> FactAddress {
    let mut fact = build_new_fact(id("person:lisa"), "a claim", day());
    fact.details = Some(words.into());
    let written = world.writes.capture(fact).await.expect("the claim answers");
    written.written().expect("the claim is written").address()
}

/// A claim whose details are exactly `stored`, put on the log as raw events: the text an
/// older build left, which the verbs resolve or refuse.
async fn planted(world: &LogHarness, stored: &str) -> FactAddress {
    static PLANTED: AtomicUsize = AtomicUsize::new(0);
    let number = PLANTED.fetch_add(1, Ordering::SeqCst);
    let home = world
        .read_claims(|state| state.resolve("person:lisa").cloned())
        .expect("the State holds the thing");
    let label = format!("planted-{number}");
    let claim = build_claim_body(label.clone(), home, "a claim", day())
        .with_details(Some(stored.to_string()));
    let created = ClaimEvent::RecordCreated {
        record: RecordId(format!("planted-record-{number}")),
        claim,
    };
    let at = jiff::Timestamp::now();
    world.submit_events(vec![live(created, at, None)]).await;
    FactAddress::new(id("person:lisa"), FactId(label))
}

/// The details as the State stores them, with their marks.
fn kept(world: &LogHarness, address: &FactAddress) -> String {
    let fact = world.read_claims(|state| {
        let located = state.claim_at(&address.to_string()).expect("the claim");
        state.fact(&located.record).expect("the claim is served")
    });
    fact.details.expect("details")
}

/// The details as a recall shows them.
fn shown(world: &LogHarness, address: &FactAddress) -> String {
    let facts = world.reads.recall(&address.home).expect("the State reads");
    let fact = facts.into_iter().find(|fact| fact.id == address.local);
    fact.expect("the claim is recalled")
        .details
        .expect("details")
}

async fn edit(
    world: &LogHarness,
    address: &FactAddress,
    find: &str,
    replace: &str,
) -> Result<Guarded<Fact>, MemoryError> {
    let patch = build_fact_patch().with_text_edit(Some(TextEdit {
        field: TextField::Details,
        find: find.into(),
        replace: replace.into(),
    }));
    world
        .writes
        .update_fact(address, patch, &id("bot:sigma"))
        .await
}

async fn landed(world: &LogHarness, address: &FactAddress, find: &str, replace: &str) {
    let answer = edit(world, address, find, replace).await;
    let answer = answer.unwrap_or_else(|why| panic!("{find:?}: {why:?}"));
    assert!(answer.written().is_some(), "{find:?} is written");
}

fn writes_of(world: &LogHarness, address: &FactAddress) -> usize {
    let history = world.reads.claim_history(address);
    history.expect("the history reads").len()
}

/// **A find and replace changes the bytes of its span and no others** (rule 449). A mark inside
/// code stays a mark, a typed handle stays the words typed, and the note a recall puts after a
/// mention it cannot link is never written into the text.
#[tokio::test]
async fn a_find_and_replace_keeps_every_byte_outside_the_span_it_names() {
    let (world, mark) = world().await;
    for stored in [
        format!("see {mark} and `{mark}` here. TAIL"),
        "see @person:nelson now. TAIL".to_string(),
        format!("see {MARK}zzzzzz now. TAIL"),
        "see @person:maggie now. TAIL".to_string(),
    ] {
        let claim = planted(&world, &stored).await;
        assert_eq!(kept(&world, &claim), stored, "the setup holds its text");

        landed(&world, &claim, "TAIL", "TAIL2").await;

        assert_eq!(kept(&world, &claim), format!("{stored}2"));
    }
}

/// **A find that starts or ends inside a link is refused with nothing written.** One on the
/// edge of a link is an edit, and one that covers a link whole replaces it, which is how a
/// broken link is deleted.
#[tokio::test]
async fn a_find_that_cuts_a_link_is_refused_and_one_that_covers_it_replaces_it() {
    let (world, mark) = world().await;
    let claim = captured(&world, "see @person:nelson now. TAIL").await;
    let stored = format!("see {mark} now. TAIL");
    assert_eq!(kept(&world, &claim), stored);
    assert_eq!(shown(&world, &claim), "see @person:nelson now. TAIL");

    for find in ["nelson now", "see @person:"] {
        let cut = edit(&world, &claim, find, "x").await;
        assert!(
            matches!(cut, Err(MemoryError::InvalidFact(_))),
            "{find:?} cuts the link: {cut:?}"
        );
    }
    assert_eq!(kept(&world, &claim), stored);
    assert_eq!(writes_of(&world, &claim), 1, "a refusal writes nothing");

    landed(&world, &claim, " now.", " then.").await;
    landed(&world, &claim, "see ", "saw ").await;
    assert_eq!(kept(&world, &claim), format!("saw {mark} then. TAIL"));

    landed(&world, &claim, "saw @person:nelson then", "saw nobody then").await;
    assert_eq!(kept(&world, &claim), "saw nobody then. TAIL");

    let broken = planted(&world, &format!("keep {MARK}zzzzzz and TAIL")).await;
    let whole = shown(&world, &broken);
    let cut = whole.strip_prefix("keep ").expect("the start");
    let cut = cut.strip_suffix("TAIL").expect("the end");
    landed(&world, &broken, cut, "").await;
    assert_eq!(kept(&world, &broken), "keep TAIL");
}

/// **Only the words that replace a find are resolved, where they land** (rule 450). A handle
/// outside code becomes a link and one inside code stays the words typed. One that names
/// nothing writes nothing, a copied mark links what it names, and a mark nothing wears is
/// refused.
#[tokio::test]
async fn the_words_that_replace_a_find_are_resolved_where_they_land() {
    let (world, mark) = world().await;
    let stored = "before TAIL after";
    for (words, held) in [
        ("met @person:nelson", format!("before met {mark} after")),
        (
            "`@person:nelson`",
            "before `@person:nelson` after".to_string(),
        ),
        (mark.as_str(), format!("before {mark} after")),
    ] {
        let claim = captured(&world, stored).await;
        landed(&world, &claim, "TAIL", words).await;
        assert_eq!(kept(&world, &claim), held, "{words}");
    }

    let claim = captured(&world, stored).await;
    let nobody = edit(&world, &claim, "TAIL", "@person:maggie").await;
    assert!(
        !matches!(nobody, Ok(Guarded::Written(_))),
        "a handle that names nothing: {nobody:?}"
    );
    let forged = edit(&world, &claim, "TAIL", &format!("{MARK}dead1")).await;
    assert!(
        matches!(forged, Err(MemoryError::InvalidFact(_))),
        "a mark nothing wears: {forged:?}"
    );
    assert_eq!(kept(&world, &claim), stored);
    assert_eq!(writes_of(&world, &claim), 1);
}
