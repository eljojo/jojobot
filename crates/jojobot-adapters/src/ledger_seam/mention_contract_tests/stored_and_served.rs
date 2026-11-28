//! **A mention is stored as a mark and served as a handle**, on any line of a claim and its
//! details, and text inside code is stored and served as written.

use jiff::civil::date;
use jojobot_domain::memory::mention::MARK;
use jojobot_domain::memory::{EntityId, FactPatch, Guarded, NewEntity, NewFact, Provenance};

use super::{capture, ensure, other_caller, raw, raw_count, served, world};

/// 🚨 **A mention is stored as the mark and read back as the handle.** Both halves in one
/// read, because either alone passes on a build that does nothing: the stored form must not
/// carry the handle, and the read form must. Four mentions across four kinds in one claim,
/// and a correction resolves what it writes exactly as a capture does.
#[tokio::test]
async fn a_mention_is_stored_as_a_badge_and_read_back_as_a_handle() {
    let harness = world().await;
    let author = EntityId::person("person:contract-mention-author");
    let named = [
        ("person:contract-mention-rider", "The Rider"),
        ("thing:contract-mention-cart", "The Cart"),
        ("place:contract-mention-yard", "The Yard"),
        ("pet:contract-mention-dog", "The Dog"),
    ];
    ensure(&harness, &author).await;
    for (handle, name) in named {
        harness
            .writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "the roster"))
            .await
            .expect("the fixture is written")
            .written()
            .expect("nothing on this store collides with it");
    }
    let content = concat!(
        "@person:contract-mention-rider took @pet:contract-mention-dog to ",
        "@place:contract-mention-yard on @thing:contract-mention-cart",
    );
    let written = capture(
        &harness,
        NewFact::about(author.clone(), content, date(2026, 4, 18)),
    )
    .await;

    // ① What the State keeps carries no handle.
    let stored = raw(&harness, &written.address()).content;
    for (handle, _) in named {
        assert!(
            !stored.contains(handle),
            "the stored claim still carries the handle {handle}, so a rename breaks it: {stored}",
        );
    }
    assert_eq!(
        stored.matches(MARK).count(),
        named.len(),
        "every mention was stored resolved, not just the first: {stored}",
    );

    // ⭐ A correction is where a mention most often arrives, and the nuance is text too.
    harness
        .writes
        .update_fact(
            &written.address(),
            FactPatch {
                content: Some(
                    "@person:contract-mention-rider walked @pet:contract-mention-dog home".into(),
                ),
                details: Some("along @place:contract-mention-yard".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("the correction lands")
        .written()
        .expect("nothing blocks it");
    let corrected = raw(&harness, &written.address());
    let under = corrected.details.clone().expect("the nuance is stored");
    let corrected = corrected.content;
    assert!(
        !corrected.contains("person:contract-mention-rider")
            && corrected.matches(MARK).count() == 2,
        "the correction stored the handles it was written with: {corrected}",
    );
    assert!(
        !under.contains("place:contract-mention-yard") && under.matches(MARK).count() == 1,
        "the correction's nuance stored the handle it was written with: {under}",
    );

    // ② …and the read gives every one of them back as a handle.
    let read = served(&harness, &author, &written.address()).await.content;
    for handle in ["person:contract-mention-rider", "pet:contract-mention-dog"] {
        assert!(
            read.contains(handle),
            "the read left out the mention of {handle}: {read}",
        );
    }
}

/// **A mention on any line of a multi-line details is a link**, resolved on the way in and
/// rendered on the way out exactly as one in a single line is, and a mention naming nothing
/// on a later line is refused with nothing written.
#[tokio::test]
async fn a_mention_inside_a_multi_line_details_is_a_link() {
    let harness = world().await;
    let author = EntityId::person("person:contract-mention-paragraphs");
    ensure(&harness, &author).await;
    for (handle, name) in [
        ("place:contract-mention-cellar", "The Cellar"),
        ("thing:contract-mention-tractor", "The Tractor"),
        ("pet:contract-mention-goat", "The Goat"),
    ] {
        harness
            .writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "the roster"))
            .await
            .expect("the fixture is written")
            .written()
            .expect("nothing on this store collides with it");
    }
    let details = "Kept at @place:contract-mention-cellar\n\n@thing:contract-mention-tractor \
                   sits beside it,\nand @pet:contract-mention-goat eats from it.";
    let written = capture(
        &harness,
        NewFact {
            details: Some(details.into()),
            ..NewFact::about(
                author.clone(),
                "keeps the farm in paragraphs",
                date(2026, 10, 7),
            )
        },
    )
    .await;

    let stored = raw(&harness, &written.address())
        .details
        .expect("the details are stored");
    assert!(
        !stored.contains("contract-mention-"),
        "a handle written on some line stayed a spelling in storage: {stored}"
    );
    assert_eq!(
        stored.matches(MARK).count(),
        3,
        "every mention on every line was stored resolved: {stored}"
    );
    assert_eq!(
        stored.matches('\n').count(),
        details.matches('\n').count(),
        "the breaks around the mentions survived: {stored:?}"
    );

    let read = served(&harness, &author, &written.address())
        .await
        .details
        .expect("the details are served");
    assert_eq!(
        read, details,
        "the read gives back the words and the breaks as written"
    );

    let before = raw_count(&harness, &author).await;
    let refused = harness
        .writes
        .capture(NewFact {
            details: Some(
                "first line is fine\n\nbut @person:contract-mention-nobody is not".into(),
            ),
            ..NewFact::about(
                author.clone(),
                "names nobody on a later line",
                date(2026, 10, 7),
            )
        })
        .await;
    assert!(
        !matches!(refused, Ok(Guarded::Written(_))),
        "a mention naming nothing is refused on any line: {refused:?}"
    );
    assert_eq!(
        raw_count(&harness, &author).await,
        before,
        "the refused write left a record behind"
    );
}

/// **Text inside code is stored and served exactly as written**: an inline span in the claim
/// and a fenced block in the details each hold a handle that names nothing, and the write
/// lands. Paired with the same handle outside code, refused with nothing written, and with a
/// real mention beside the code, which is still a link.
#[tokio::test]
async fn text_inside_code_is_stored_and_served_as_written() {
    let harness = world().await;
    let author = EntityId::person("person:contract-mention-author");
    ensure(&harness, &author).await;
    let content = "the sample wrote `@person:contract-mention-nobody` and stopped";
    let details = "Sample:\n\n```\nlink(@person:contract-mention-nobody)\n```\n\n\
                   and the author is @person:contract-mention-author.";
    let before = raw_count(&harness, &author).await;
    let written = capture(
        &harness,
        NewFact {
            details: Some(details.into()),
            ..NewFact::about(author.clone(), content, date(2026, 10, 11))
        },
    )
    .await;

    let read = served(&harness, &author, &written.address()).await;
    assert_eq!(read.content, content, "the span is served as written");
    assert_eq!(
        read.details.as_deref(),
        Some(details),
        "the fence is served as written, and the real mention reads as its handle",
    );
    let stored = raw(&harness, &written.address());
    assert_eq!(stored.content, content, "the span is stored as written");
    let stored_details = stored.details.expect("the details are stored");
    assert!(
        stored_details.contains("link(@person:contract-mention-nobody)"),
        "the fence is stored as written: {stored_details}",
    );
    assert!(
        stored_details.contains(MARK)
            && !stored_details.contains("and the author is @person:contract-mention-author"),
        "the mention beside the code was stored as a link: {stored_details}",
    );

    let outside = harness
        .writes
        .capture(NewFact {
            details: Some(
                "```\n@person:contract-mention-nobody\n```\n\nbut @person:contract-mention-nobody \
                 is not code"
                    .into(),
            ),
            ..NewFact::about(
                author.clone(),
                "names nobody beside a fence",
                date(2026, 10, 11),
            )
        })
        .await
        .expect("a refusal is an answer rather than an error");
    assert!(
        matches!(&outside, Guarded::Blocked { attempted, .. }
            if attempted.as_str() == "person:contract-mention-nobody"),
        "a handle outside code that names nothing is still refused: {outside:?}",
    );
    assert_eq!(
        raw_count(&harness, &author).await,
        before + 1,
        "the refused write left a record behind",
    );
}
