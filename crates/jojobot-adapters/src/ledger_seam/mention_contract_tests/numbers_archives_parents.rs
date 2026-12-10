//! **A numbered address, an archive's reason and a child's parent pointer in the mention
//! step**: each is stored as the mark of what it names and served as the handle it wears now.

use jiff::civil::date;
use jojobot_domain::memory::mention::MARK;
use jojobot_domain::memory::{
    ARCHIVE_REASON, EntityId, FactPatch, FactStatus, Guarded, MemoryError, NewEntity, NewFact,
    Override,
};

use super::{add, capture, ensure, ordinances, other_caller, raw, served, world};

/// 🚨 **A mention written as a numbered member's address links the member, or is refused, and
/// never links the collection with `/N` left as text.** The slug ends at a slash, so a parser
/// that read the collection and left `/2` as words would link the wrong thing in a sentence
/// that looks right. Both halves: the member is linked and served as its own handle, and a
/// number nobody holds is refused naming the collection and the number. A mention of the
/// collection alone still links the collection.
#[tokio::test]
async fn a_mention_written_as_a_numbered_address_links_the_member() {
    let harness = world().await;
    let author = EntityId::person("person:contract-mention-numberer");
    ensure(&harness, &author).await;
    let o = ordinances(
        &harness,
        "Mention ordinances",
        [
            "topic:contract-ordinances-mention",
            "decision:contract-ordinance-mention-curfew",
            "decision:contract-ordinance-mention-parking",
            "decision:contract-ordinance-mention-leaves",
            "decision:contract-ordinance-mention-fireworks",
        ],
    )
    .await;

    let written = capture(
        &harness,
        NewFact::about(
            author.clone(),
            format!(
                "the rule is in @{}/2 and the list in @{}",
                o.collection, o.collection
            ),
            date(2026, 4, 18),
        ),
    )
    .await;
    assert!(
        written.content.contains(o.parking.as_str()),
        "the numbered address was not followed to the member: {}",
        written.content
    );
    assert!(
        !written.content.contains("/2"),
        "a '/2' stayed behind as text: {}",
        written.content
    );
    assert!(
        written.content.contains(o.collection.as_str()),
        "the collection mentioned alone no longer reads as itself: {}",
        written.content
    );
    let stored = raw(&harness, &written.address()).content;
    assert!(
        !stored.contains(o.parking.as_str()) && !stored.contains("/2"),
        "the State kept a handle or the number, not a link: {stored}"
    );

    let missing = harness
        .writes
        .capture(NewFact::about(
            author.clone(),
            format!("see @{}/999", o.collection),
            date(2026, 4, 18),
        ))
        .await;
    match missing {
        Ok(Guarded::Blocked { attempted, .. }) => {
            assert!(
                attempted.as_str().contains(o.collection.as_str())
                    && attempted.as_str().contains("999"),
                "the refusal does not name the collection and the number: {attempted}"
            );
        }
        Err(MemoryError::UnknownEntity { attempted, .. }) => {
            assert!(
                attempted.contains(o.collection.as_str()) && attempted.contains("999"),
                "the refusal does not name the collection and the number: {attempted}"
            );
        }
        other => panic!("a number nobody holds must be refused, got {other:?}"),
    }
}

/// 🚨 **The reason an archive records is served with its mentions as handles.** An archive
/// sends its reason as the claim's details; the mention step stores them with each mention as
/// the badge it wears, and the claim keeps them in its own `archive_reason`. That field is text
/// a reader is served, so the receipt of the archive and a later read both show the handle, and
/// the State keeps the badge and not the handle.
#[tokio::test]
async fn the_reason_an_archive_records_is_served_with_its_mentions_as_handles() {
    let harness = world().await;
    let author = EntityId::person("person:contract-mention-author");
    ensure(&harness, &author).await;
    let thread = EntityId("thread:contract-archive-reason".into());
    add(
        &harness,
        NewEntity::new(thread.clone(), "Archive reason thread", "contract-fixture"),
    )
    .await;
    let claim = capture(
        &harness,
        NewFact::about(author.clone(), "a claim to archive", date(2026, 4, 18)),
    )
    .await;

    let archived = harness
        .writes
        .update_fact(
            &claim.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                details: Some(format!("moved to @{thread}")),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("the archive lands")
        .written()
        .expect("nothing blocks it");
    let receipt = archived
        .fields
        .get(ARCHIVE_REASON)
        .cloned()
        .unwrap_or_default();
    assert!(
        receipt.contains(thread.as_str()) && !receipt.contains(MARK),
        "the receipt of the archive serves {receipt:?}, not the handle"
    );

    let later = served(&harness, &author, &claim.address())
        .await
        .fields
        .get(ARCHIVE_REASON)
        .cloned()
        .unwrap_or_default();
    assert!(
        later.contains(thread.as_str()) && !later.contains(MARK),
        "a later read serves {later:?}, not the handle"
    );

    let kept = raw(&harness, &claim.address())
        .fields
        .get(ARCHIVE_REASON)
        .cloned()
        .unwrap_or_default();
    assert!(
        kept.contains(MARK) && !kept.contains(thread.as_str()),
        "the State keeps {kept:?}: a link is a badge there, never the handle"
    );
}

/// 🚨 **A child's parent pointer follows a rename, resolved on the way out**: the same shape
/// an edge and a ref get. `children` itself is the proof that matters, not only the field: a
/// fix that patched the field and left the reverse lookup reading the stored value would still
/// lose a session asking what is under a thing now.
#[tokio::test]
async fn a_childs_parent_pointer_follows_a_rename() {
    let harness = world().await;
    let was = EntityId("person:contract-parent-was".into());
    let now = EntityId("work:contract-parent-now".into());
    add(
        &harness,
        NewEntity::new(was.clone(), "Contract Parent Was", "the roster"),
    )
    .await;
    let child = EntityId("person:contract-parent-child".into());
    add(
        &harness,
        NewEntity {
            parent: Some(was.clone()),
            ..NewEntity::new(child.clone(), "Contract Parent Child", "the roster")
        },
    )
    .await;

    harness
        .writes
        .rename_entity(&was, &now, None, date(2026, 4, 19), Override::none(), None)
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing collides with the destination");

    let held = harness
        .reads
        .list_entities(None)
        .await
        .expect("the State answers")
        .into_iter()
        .find(|e| e.id == child)
        .expect("the child is there");
    assert_eq!(
        held.parent.as_ref(),
        Some(&now),
        "the child's parent did not follow the rename: {held:?}",
    );
    let kids = harness
        .reads
        .children(&now)
        .await
        .expect("children reads under the current handle");
    assert_eq!(
        kids,
        vec![child.clone()],
        "the reverse lookup did not find the child through the renamed parent: {kids:?}",
    );

    // **A new thing at the vacated handle does not adopt the child.**
    // The renamed thing keeps its name, "Contract Parent Was", which slugs to the
    // vacated handle's own slug under another kind. The name screen blocks the
    // newcomer for that, and the writer insists with a reason.
    let wanted = NewEntity::new(was.clone(), "Wiggum", "the roster");
    let jojobot_domain::memory::Guarded::Blocked {
        attempted,
        candidates,
    } = harness
        .writes
        .add_entity(wanted.clone())
        .await
        .expect("the newcomer is answered")
    else {
        panic!("a name that slugs to this handle under another kind is screened");
    };
    harness
        .writes
        .add_entity(NewEntity {
            override_token: Some(jojobot_domain::memory::guard::override_token(
                &attempted,
                &candidates,
            )),
            override_reason: Some("another thing under the vacated handle".into()),
            ..wanted
        })
        .await
        .expect("the newcomer is answered")
        .written()
        .expect("the insisted write lands");
    let beside = harness
        .reads
        .list_entities(None)
        .await
        .expect("the State answers")
        .into_iter()
        .find(|e| e.id == child)
        .expect("the child is there");
    assert_eq!(
        beside.parent.as_ref(),
        Some(&now),
        "the newcomer took the parent: {beside:?}",
    );
}
