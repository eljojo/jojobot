//! **A find and replace changes the bytes of its span and no others**, a link that is dead or
//! was never a link reads differently, and a folded thing renders as its survivor. The texts a
//! claim held before a rule are planted as raw events, because the verbs refuse to make them.

use jiff::civil::{Date, date};
use jojobot_domain::memory::mention::MARK;
use jojobot_domain::memory::text_edit::{TextEdit, TextField};
use jojobot_domain::memory::{
    EntityId, Fact, FactAddress, FactPatch, Guarded, MemoryError, NewFact, Override,
};

use super::{capture, ensure, other_caller, plant, raw, served, world};
use crate::testing::log_harness::LogHarness;

/// **A thing to mention, and the badge it wears**, and an author for claims.
async fn mentionable(harness: &LogHarness, rider: &str) -> (EntityId, EntityId, String) {
    let author = EntityId::person("person:contract-splice-author");
    let rider = EntityId::person(rider);
    ensure(harness, &author).await;
    ensure(harness, &rider).await;
    let badge = harness
        .reads
        .list_entities(None)
        .await
        .expect("the State answers")
        .into_iter()
        .find(|e| e.id == rider)
        .and_then(|e| e.badge)
        .expect("the rider wears a badge");
    (author, rider, badge)
}

/// A claim whose details are exactly `stored`, as a claim that predates a rule is held.
async fn staged(harness: &LogHarness, author: &EntityId, stored: &str, day: Date) -> FactAddress {
    plant(harness, author, "a claim", stored, day).await
}

/// The edit every case here ends with: the tail marker becomes another one.
async fn tail(harness: &LogHarness, address: &FactAddress) {
    edit_by_find(harness, address, TextField::Details, "TAIL", "TAIL2")
        .await
        .expect("a unique find")
        .written()
        .expect("the edit lands");
}

/// **A find and replace, made the way a caller makes it**: the find is words of what recall
/// shows, so it is matched in the served text.
async fn edit_by_find(
    harness: &LogHarness,
    address: &FactAddress,
    field: TextField,
    find: &str,
    replace: &str,
) -> Result<Guarded<Fact>, MemoryError> {
    harness
        .writes
        .update_fact(
            address,
            FactPatch {
                text_edit: Some(TextEdit {
                    field,
                    find: find.into(),
                    replace: replace.into(),
                }),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
}

async fn kept_details(harness: &LogHarness, address: &FactAddress) -> String {
    raw(harness, address)
        .details
        .expect("the claim has details")
}

async fn served_details(harness: &LogHarness, address: &FactAddress) -> String {
    served(harness, &address.home, address)
        .await
        .details
        .expect("the claim has details")
}

/// 🚨 **A link that leads nowhere and text that was never a link render differently, and
/// neither renders bare.** They are told apart because they are stored differently: one is a
/// badge nothing wears, the other is a handle nobody answers to. Both in one read, because a
/// build that marked everything the same way would satisfy either half alone.
#[tokio::test]
async fn a_dead_link_and_text_that_was_never_a_link_read_differently() {
    let harness = world().await;
    let author = EntityId::person("person:contract-mention-broken");
    ensure(&harness, &author).await;
    let dead = format!("{MARK}zzzzzz");
    let never = "@person:contract-mention-nobody";
    let address = plant(
        &harness,
        &author,
        &format!("the note pointed at {dead} and at {never}"),
        "",
        date(2026, 4, 18),
    )
    .await;

    let read = served(&harness, &author, &address).await.content;
    assert!(
        read.contains("zzzzzz"),
        "the dead link keeps its badge, so a person has something to look for: {read}",
    );
    assert!(
        read.contains(never),
        "the text that was never a link is still the words the author wrote: {read}",
    );
    // Neither is served as it was stored, which is what *never bare* means.
    assert!(
        !read.contains(&format!("{dead} and")),
        "the dead link was served bare: {read}",
    );
    assert!(
        !read.contains(&format!("{never}\"")) && read != raw(&harness, &address).content,
        "the never-a-link text was served bare: {read}",
    );
    // And the two are marked differently, which is the whole claim.
    let after_dead = read
        .split_once("zzzzzz")
        .expect("the dead link is in the answer")
        .1;
    let after_never = read
        .split_once(never)
        .expect("the never-a-link text is in the answer")
        .1;
    assert_ne!(
        mark_at(after_dead),
        mark_at(after_never),
        "the two render identically, so nothing tells them apart: {read}",
    );
}

/// The bracketed note a render leaves after a mention it could not make a link, or the empty
/// string where it left none.
fn mark_at(rest: &str) -> &str {
    let rest = rest.trim_start();
    match rest.starts_with('(') {
        true => rest.split_once(')').map_or("", |(mark, _)| mark),
        false => "",
    }
}

/// 🚨 **A find and replace changes the bytes of its span and no others.** The find means what
/// recall shows, and the words that replace it are the only words the State rewrites. A claim
/// written before code was literal holds a mark inside a code span; a claim from before
/// mentions existed holds a typed handle that names a thing; a mark that nothing wears and a
/// handle that names nothing are served with a note after them. Editing the tail of any of
/// these leaves every byte before it as stored, so a mention keeps following its thing and the
/// notes are never written into the text.
#[tokio::test]
async fn a_find_and_replace_keeps_every_byte_outside_the_span_it_names() {
    let harness = world().await;
    let mark = |badge: &str| format!("{MARK}{badge}");
    // ① A mark inside a code span stays a mark.
    let (author, rider, badge) = mentionable(&harness, "person:contract-splice-rider").await;
    let stored = format!("see {m} and `{m}` here. TAIL", m = mark(&badge));
    let claim = staged(&harness, &author, &stored, date(2026, 10, 12)).await;
    tail(&harness, &claim).await;
    assert_eq!(
        kept_details(&harness, &claim).await,
        format!("see {m} and `{m}` here. TAIL2", m = mark(&badge)),
        "the mark inside the code span is no longer a mark",
    );
    assert_eq!(
        served_details(&harness, &claim).await,
        format!("see @{r} and `@{r}` here. TAIL2", r = rider.as_str()),
    );

    // ② A typed handle that names a thing stays the words that were typed.
    let stored = format!("see @{} now. TAIL", rider.as_str());
    let claim = staged(&harness, &author, &stored, date(2026, 10, 12)).await;
    tail(&harness, &claim).await;
    assert_eq!(
        kept_details(&harness, &claim).await,
        format!("see @{} now. TAIL2", rider.as_str()),
        "a handle outside the span was rewritten into a mark",
    );

    // ③ A mark nothing wears: the claim can be edited, and the note after it is not written
    // into the text.
    let stored = format!("see {MARK}zzzzzz now. TAIL");
    let claim = staged(&harness, &author, &stored, date(2026, 10, 12)).await;
    assert!(
        served_details(&harness, &claim).await.contains("(gone)"),
        "the gone mark is served with its note",
    );
    tail(&harness, &claim).await;
    assert_eq!(
        kept_details(&harness, &claim).await,
        format!("see {MARK}zzzzzz now. TAIL2"),
    );

    // ④ A typed handle that names nothing: the same.
    let stored = "see @person:contract-mention-nobody now. TAIL";
    let claim = staged(&harness, &author, stored, date(2026, 10, 12)).await;
    assert!(
        served_details(&harness, &claim)
            .await
            .contains("(no such handle)"),
        "the dangling handle is served with its note",
    );
    tail(&harness, &claim).await;
    assert_eq!(
        kept_details(&harness, &claim).await,
        "see @person:contract-mention-nobody now. TAIL2",
    );

    // ⑤ A handle renamed since it was written: the mark stays, and the edit is made over the
    // new handle.
    let (author, rider, _) = mentionable(&harness, "person:contract-splice-pilot").await;
    let written = capture(
        &harness,
        NewFact {
            details: Some(format!("see @{} now. TAIL", rider.as_str())),
            ..NewFact::about(author.clone(), "a claim", date(2026, 10, 12))
        },
    )
    .await;
    let claim = written.address();
    let before = kept_details(&harness, &claim).await;
    assert!(before.contains(MARK), "the mention was stored as a mark");
    let renamed = EntityId::person("person:contract-splice-moved");
    harness
        .writes
        .rename_entity(
            &rider,
            &renamed,
            None,
            date(2026, 10, 13),
            Override::none(),
            None,
        )
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing collides with the destination");
    tail(&harness, &claim).await;
    assert_eq!(
        kept_details(&harness, &claim).await,
        before.replace("TAIL", "TAIL2"),
    );
    assert!(
        served_details(&harness, &claim)
            .await
            .contains(renamed.as_str()),
        "the mention follows the rename",
    );

    // ⑥ Control: a typed handle inside code, written after code was literal, stays typed.
    let (author, _, _) = mentionable(&harness, "person:contract-splice-rider").await;
    let written = capture(
        &harness,
        NewFact {
            details: Some("`@person:contract-mention-nobody` stays code. TAIL".into()),
            ..NewFact::about(author.clone(), "a claim", date(2026, 10, 12))
        },
    )
    .await;
    let claim = written.address();
    tail(&harness, &claim).await;
    assert_eq!(
        kept_details(&harness, &claim).await,
        "`@person:contract-mention-nobody` stays code. TAIL2",
    );
}

/// 🚨 **A find that cuts a link in half is refused, and one that covers a link whole replaces
/// it.** A link is one thing to a reader and two kinds of bytes in the State, so a find that
/// starts or ends inside the handle names no place in the stored text. It is refused with
/// nothing written. A find that covers the handle whole replaces the link, which is how a
/// caller deletes a broken one.
#[tokio::test]
async fn a_find_that_cuts_a_link_is_refused_and_one_that_covers_it_replaces_it() {
    let harness = world().await;
    let (author, rider, badge) = mentionable(&harness, "person:contract-splice-rider").await;
    let handle = format!("@{}", rider.as_str());
    let stored = format!("see {MARK}{badge} now. TAIL");
    let claim = staged(&harness, &author, &stored, date(2026, 10, 12)).await;

    // Starts inside the handle.
    let inside = &handle[handle.len() - 8..];
    let cut_start = edit_by_find(
        &harness,
        &claim,
        TextField::Details,
        &format!("{inside} now"),
        "x",
    )
    .await;
    assert!(
        !matches!(cut_start, Ok(Guarded::Written(_))),
        "a find starting inside a link was taken: {cut_start:?}",
    );
    // Ends inside the handle.
    let cut_end = edit_by_find(
        &harness,
        &claim,
        TextField::Details,
        &format!("see {}", &handle[..handle.len() - 8]),
        "x",
    )
    .await;
    assert!(
        !matches!(cut_end, Ok(Guarded::Written(_))),
        "a find ending inside a link was taken: {cut_end:?}",
    );
    assert_eq!(
        kept_details(&harness, &claim).await,
        stored,
        "a refused edit wrote something",
    );
    assert_eq!(
        harness
            .reads
            .claim_history(&claim)
            .await
            .expect("history")
            .len(),
        1,
        "a refused edit left a write behind",
    );

    // A find that starts where a link ends, and one that ends where it starts, are on the edge
    // and not inside it: both are edits, and the stored bytes either side of the link stay.
    let beside = staged(
        &harness,
        &author,
        &format!("see {MARK}{badge} now. TAIL"),
        date(2026, 10, 12),
    )
    .await;
    edit_by_find(&harness, &beside, TextField::Details, " now.", " then.")
        .await
        .expect("a unique find")
        .written()
        .expect("a find starting where a link ends is an edit");
    edit_by_find(&harness, &beside, TextField::Details, "see ", "saw ")
        .await
        .expect("a unique find")
        .written()
        .expect("a find ending where a link starts is an edit");
    assert_eq!(
        kept_details(&harness, &beside).await,
        format!("saw {MARK}{badge} then. TAIL"),
    );

    // Covers the handle whole: the link is replaced by the words.
    edit_by_find(
        &harness,
        &claim,
        TextField::Details,
        &format!("see {handle} now"),
        "see nobody now",
    )
    .await
    .expect("a unique find")
    .written()
    .expect("a find covering the whole link is an edit");
    assert_eq!(kept_details(&harness, &claim).await, "see nobody now. TAIL");

    // A broken link is deleted by covering it whole, note and all.
    let stored = format!("keep {MARK}zzzzzz and TAIL");
    let broken = staged(&harness, &author, &stored, date(2026, 10, 12)).await;
    edit_by_find(
        &harness,
        &broken,
        TextField::Details,
        &format!("{MARK}zzzzzz (gone) and "),
        "",
    )
    .await
    .expect("a unique find")
    .written()
    .expect("a find covering a broken link whole is an edit");
    assert_eq!(kept_details(&harness, &broken).await, "keep TAIL");
}

/// 🚨 **Only the words that replace a find are resolved, in the text they now sit in.** A
/// handle in the replacement outside code becomes a link, a handle inside code stays the words
/// typed (rule 450), one that names nothing is blocked with nothing written, and a copied
/// stored mark links the same known target. An unknown badge is refused. Bytes before and
/// after are as stored.
#[tokio::test]
async fn the_words_that_replace_a_find_are_resolved_where_they_land() {
    let harness = world().await;
    let (author, rider, badge) = mentionable(&harness, "person:contract-splice-rider").await;
    let handle = format!("@{}", rider.as_str());
    let stored = "before TAIL after".to_string();
    let claim = staged(&harness, &author, &stored, date(2026, 10, 12)).await;

    // A handle outside code becomes a link.
    edit_by_find(
        &harness,
        &claim,
        TextField::Details,
        "TAIL",
        &format!("met {handle}"),
    )
    .await
    .expect("a unique find")
    .written()
    .expect("the edit lands");
    assert_eq!(
        kept_details(&harness, &claim).await,
        format!("before met {MARK}{badge} after"),
    );

    // A handle inside code stays literal, even for a thing that exists.
    let claim = staged(&harness, &author, &stored, date(2026, 10, 12)).await;
    edit_by_find(
        &harness,
        &claim,
        TextField::Details,
        "TAIL",
        &format!("`{handle}`"),
    )
    .await
    .expect("a unique find")
    .written()
    .expect("the edit lands");
    assert_eq!(
        kept_details(&harness, &claim).await,
        format!("before `{handle}` after"),
    );

    // A handle naming nothing, outside code, is refused and nothing is written.
    let claim = staged(&harness, &author, &stored, date(2026, 10, 12)).await;
    let nobody = edit_by_find(
        &harness,
        &claim,
        TextField::Details,
        "TAIL",
        "@person:contract-mention-nobody",
    )
    .await;
    assert!(
        !matches!(nobody, Ok(Guarded::Written(_))),
        "a mention naming nothing was written: {nobody:?}",
    );
    assert_eq!(kept_details(&harness, &claim).await, stored);

    // A copied stored mark names the same existing thing as its public handle.
    edit_by_find(
        &harness,
        &claim,
        TextField::Details,
        "TAIL",
        &format!("{MARK}{badge}"),
    )
    .await
    .expect("known stored link")
    .written()
    .expect("the edit lands");
    assert_eq!(
        kept_details(&harness, &claim).await,
        format!("before {MARK}{badge} after")
    );

    // A badge nobody wears remains refused, so a copied mark is no authority.
    let claim = staged(&harness, &author, &stored, date(2026, 10, 12)).await;
    let forged = edit_by_find(&harness, &claim, TextField::Details, "TAIL", "@#dead1").await;
    assert!(
        matches!(forged, Err(MemoryError::InvalidFact(_))),
        "an unknown stored link was accepted: {forged:?}"
    );
    assert_eq!(kept_details(&harness, &claim).await, stored);
}

/// 🚨 **A mention of a thing that was folded into another renders as the survivor**, never as
/// the handle of the row that was folded away. The claim was written before the merge and no
/// stored byte of it changes. Paired with a mention of a thing nobody merged, which still
/// renders as itself, and with the stored form, which names neither handle.
#[tokio::test]
async fn a_mention_of_a_folded_thing_renders_as_its_survivor() {
    let harness = world().await;
    let handle = |slug: &str| EntityId::person(format!("person:{slug}"));
    let author = handle("contract-mention-scribe-writing");
    let survivor = handle("contract-mention-scribe-surviving");
    let folded = handle("contract-mention-scribe-vanishing");
    let bystander = handle("contract-mention-scribe-untouched");
    for id in [&author, &survivor, &folded, &bystander] {
        ensure(&harness, id).await;
    }
    let written = capture(
        &harness,
        NewFact::about(
            author.clone(),
            format!("the survey went out on @{folded} and on @{bystander}"),
            date(2026, 4, 18),
        ),
    )
    .await;
    let before = served(&harness, &author, &written.address()).await.content;
    assert!(
        before.contains(folded.as_str()) && before.contains(bystander.as_str()),
        "both mentions read as the handles they were written with: {before}",
    );

    harness
        .writes
        .merge(
            &folded,
            &survivor,
            Some("one person, filed twice"),
            date(2026, 4, 19),
            &other_caller(),
            None,
        )
        .await
        .expect("the fold lands");

    let after = served(&harness, &author, &written.address()).await.content;
    assert!(
        after.contains(survivor.as_str()),
        "the mention of the folded thing does not read as its survivor: {after}",
    );
    assert!(
        !after.contains(folded.as_str()),
        "the mention still reads as the handle that was folded away: {after}",
    );
    assert!(
        after.contains(bystander.as_str()),
        "a mention of a thing nobody merged reads as itself: {after}",
    );
    let stored = raw(&harness, &written.address()).content;
    assert!(
        !stored.contains(survivor.as_str()) && !stored.contains(folded.as_str()),
        "the stored claim was rewritten, so this is find-and-replace rather than a pointer: \
         {stored}",
    );
}
