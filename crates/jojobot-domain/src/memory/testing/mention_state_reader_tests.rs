use crate::mailbox::{MailboxName, Mailboxes, NewMessage};
use crate::memory::testing::{InMemoryMemory, reads_of};
use crate::memory::*;
use crate::session::{NewEntry, NewSession, Sessions, Sid};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

struct NoMentionRows(Arc<dyn Memory>);

fn at() -> jiff::Timestamp {
    jiff::Timestamp::from_second(1_790_000_000).unwrap()
}
fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 11, 1)
}

async fn fixture() -> (Arc<InMemoryMemory>, Arc<dyn Memory>, Entity) {
    let bare = Arc::new(InMemoryMemory::booted());
    let thing = bare
        .add_entity(NewEntity::new(
            EntityId("thing:alpha".into()),
            "Alpha",
            "contract-fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    bare.add_entity(NewEntity::new(
        EntityId("bot:bart".into()),
        "Bart",
        "contract-fixture",
    ))
    .await
    .unwrap()
    .written()
    .unwrap();
    let memory = Arc::new(NoMentionRows(bare.clone()));
    (bare, memory, thing)
}

async fn rename(bare: &InMemoryMemory, from: &str, to: &str) {
    bare.rename_entity(
        &EntityId(from.into()),
        &EntityId(to.into()),
        None,
        day(),
        Override::none(),
        None,
    )
    .await
    .unwrap()
    .written()
    .unwrap();
}

#[crate::forward(forward_memory, via = 0, required_only)]
impl Memory for NoMentionRows {
    fn claims_lender(&self) -> Option<Arc<dyn crate::log::claims::ClaimsLender>> {
        self.0.claims_lender()
    }
    async fn list_entities(&self, _kind: Option<EntityKind>) -> Result<Vec<Entity>, MemoryError> {
        Err(MemoryError::Store(
            "mention resolution read the entity rows".into(),
        ))
    }
    async fn former_handles(&self) -> Result<Vec<FormerHandle>, MemoryError> {
        Err(MemoryError::Store(
            "mention resolution read former-handle rows".into(),
        ))
    }
}

#[tokio::test]
async fn mentions_reader_resolves_from_state_without_listing_rows() {
    let bare = Arc::new(InMemoryMemory::booted());
    let entity = bare
        .add_entity(NewEntity::new(
            EntityId("thing:alpha".into()),
            "Alpha",
            "contract-fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    let memory = NoMentionRows(bare);
    let roster = mention::roster_for(&memory, &["see @thing:alpha"])
        .await
        .expect("the State resolves the mention without old rows");
    let stored = mention::resolved(&roster.kinds, "see @thing:alpha", &roster.known).unwrap();
    assert_eq!(
        stored,
        format!("see {}{}", mention::MARK, entity.badge.unwrap())
    );
}

#[tokio::test]
async fn mentions_reader_memory_keeps_the_id_and_reads_the_current_name() {
    let (bare, memory, thing) = fixture().await;
    let wrapped = mention::Mentioning::new(memory);
    wrapped
        .set_prose(&thing.id, "see @thing:alpha", None)
        .await
        .unwrap();
    let raw = bare.scan_entity(&thing.id).await.unwrap().unwrap();
    assert_eq!(
        raw.prose,
        format!("see {}{}", mention::MARK, thing.badge.unwrap())
    );
    rename(&bare, "thing:alpha", "thing:beta").await;
    let read = wrapped
        .scan_entity(&EntityId("thing:beta".into()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read.prose, "see @thing:beta");
    // **A handle a rename gave up, typed afterwards, stays the words it was**, as the whole
    // roster keeps it: the name is no link, and a reader is told so. The current handle is the
    // link, and reads back as itself.
    let reply = wrapped
        .set_prose(&EntityId("thing:beta".into()), "see @thing:alpha", None)
        .await
        .unwrap();
    assert_eq!(reply, "see @thing:alpha (no such handle)");
    let reply = wrapped
        .set_prose(&EntityId("thing:beta".into()), "see @thing:beta", None)
        .await
        .unwrap();
    assert_eq!(reply, "see @thing:beta");
    assert_eq!(
        wrapped
            .scan_entity(&EntityId("thing:beta".into()))
            .await
            .unwrap()
            .unwrap()
            .prose,
        "see @thing:beta"
    );
}

#[tokio::test]
async fn mentions_reader_mail_uses_the_same_state_binding_before_and_after_rename() {
    let (bare, memory, thing) = fixture().await;
    let rows = Arc::new(crate::mailbox::testing::InMemoryMailboxes::new());
    let owner = EntityId("bot:bart".into());
    rows.know_owner(&owner);
    let mail = crate::mailbox::mention::Mentioning::new(rows.clone(), Arc::new(reads_of(&*memory)));
    let mailbox = MailboxName("bart".into());
    mail.create_mailbox(&mailbox, &owner, None)
        .await
        .unwrap()
        .written()
        .unwrap();
    let message = || NewMessage {
        mailbox: mailbox.clone(),
        body: "see @thing:alpha".into(),
        subject: None,
        sender: owner.0.clone(),
        sent_at: at(),
        in_reply_to: None,
        sender_mail_waiting_at_send: None,
        posted_by_session: None,
        supersedes: None,
    };
    let posted = mail
        .post_message(message())
        .await
        .unwrap()
        .written()
        .unwrap();
    let expected = format!("see {}{}", mention::MARK, thing.badge.unwrap());
    assert_eq!(
        rows.message_by_id(&posted.id).await.unwrap().unwrap().body,
        expected
    );
    rename(&bare, "thing:alpha", "thing:beta").await;
    assert_eq!(
        mail.message_by_id(&posted.id).await.unwrap().unwrap().body,
        "see @thing:beta"
    );
    // A handle a rename gave up, typed afterwards, stays the words it was; the current handle
    // is stored as the mark it was before the rename.
    let typed_old = mail
        .post_message(message())
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(typed_old.body, "see @thing:alpha (no such handle)");
    let after = mail
        .post_message(NewMessage {
            body: "see @thing:beta".into(),
            ..message()
        })
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(after.body, "see @thing:beta");
    assert_eq!(
        rows.message_by_id(&after.id).await.unwrap().unwrap().body,
        expected
    );
}

#[tokio::test]
async fn mentions_reader_sessions_use_the_same_state_binding_before_and_after_rename() {
    let (bare, memory, thing) = fixture().await;
    let rows = Arc::new(crate::session::testing::InMemorySessions::new());
    let sessions =
        crate::session::mention::Mentioning::new(rows.clone(), Arc::new(reads_of(&*memory)));
    let run = sessions
        .begin(NewSession {
            bot: EntityId("bot:bart".into()),
            sid: Sid("abc123".into()),
            focus: "see @thing:alpha".into(),
            started_at: at(),
            timezone: None,
            started_on: Some(day()),
            id: None,
            key_hash: None,
        })
        .await
        .unwrap();
    let reply = sessions
        .append(
            &run.id,
            NewEntry::manual("see @thing:alpha", at(), Some(day())),
        )
        .await
        .unwrap();
    assert_eq!(reply.text, "see @thing:alpha");
    let raw = rows.read_session(&run.id).await.unwrap();
    let expected = format!("see {}{}", mention::MARK, thing.badge.unwrap());
    assert_eq!(raw.focus, expected);
    assert_eq!(raw.entries[0].text, expected);
    rename(&bare, "thing:alpha", "thing:beta").await;
    let read = sessions.read_session(&run.id).await.unwrap();
    assert_eq!(read.focus, "see @thing:beta");
    assert_eq!(read.entries[0].text, "see @thing:beta");
    // A handle a rename gave up, typed afterwards, stays the words it was; the current handle
    // is stored as the mark it was before the rename.
    let reply = sessions
        .append(
            &run.id,
            NewEntry::manual("see @thing:alpha", at(), Some(day())),
        )
        .await
        .unwrap();
    assert_eq!(reply.text, "see @thing:alpha (no such handle)");
    let reply = sessions
        .append(
            &run.id,
            NewEntry::manual("see @thing:beta", at(), Some(day())),
        )
        .await
        .unwrap();
    assert_eq!(reply.text, "see @thing:beta");
    assert_eq!(
        rows.read_session(&run.id).await.unwrap().entries[2].text,
        expected
    );
}

struct NoScopedNames {
    inner: Arc<dyn Memory>,
    listings: Arc<AtomicUsize>,
}

#[crate::forward(forward_memory, via = inner, required_only)]
impl Memory for NoScopedNames {
    async fn names(&self, _wanted: &Wanted) -> Result<Option<Names>, MemoryError> {
        Ok(None)
    }
    async fn list_entities(&self, _kind: Option<EntityKind>) -> Result<Vec<Entity>, MemoryError> {
        self.listings.fetch_add(1, Ordering::SeqCst);
        Err(MemoryError::Store(
            "a declined State read reached old rows".into(),
        ))
    }
}

#[tokio::test]
async fn mentions_reader_a_declined_state_never_falls_back_to_rows() {
    let (_, memory, _) = fixture().await;
    let listings = Arc::new(AtomicUsize::new(0));
    let missing = NoScopedNames {
        inner: memory,
        listings: listings.clone(),
    };
    assert!(
        mention::roster_for(&missing, &["see @thing:alpha"])
            .await
            .is_err()
    );
    assert!(
        mention::known_among(&missing, &["see @thing:alpha"])
            .await
            .is_err()
    );
    assert_eq!(listings.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn mentions_reader_keeps_a_merged_collection_row_beside_its_survivor() {
    let (bare, memory, _) = fixture().await;
    for (id, parent, keys) in [
        ("topic:gamma", None, [("numbers_by", "number")]),
        ("topic:epsilon", None, [("numbers_by", "number")]),
        ("work:delta", Some("topic:epsilon"), [("number", "1")]),
    ] {
        bare.add_entity(NewEntity {
            parent: parent.map(|p| EntityId(p.into())),
            ..NewEntity::new(
                EntityId(id.into()),
                EntityId(id.into()).slug(),
                "contract-fixture",
            )
        })
        .await
        .unwrap()
        .written()
        .unwrap();
        let mut fact = NewFact::about(EntityId(id.into()), "states its numbering", day());
        for (key, value) in keys {
            fact.sets.insert(key.into());
            fact.fields.insert(key.into(), value.into());
        }
        bare.capture(fact).await.unwrap().written().unwrap();
    }
    bare.merge(
        &EntityId("topic:gamma".into()),
        &EntityId("topic:epsilon".into()),
        Some("filed twice"),
        day(),
        &EntityId("bot:bart".into()),
        None,
    )
    .await
    .unwrap();
    let text = "@topic:gamma/1";
    let known = mention::known_among(&*memory, &[text]).await.unwrap();
    assert!(known.iter().any(|row| row.id.0 == "topic:gamma"));
    let kinds = kinds::KindSet::shipped();
    assert_eq!(mention::rendered(&kinds, text, &known), text);
    let roster = mention::roster_for(&*memory, &[text]).await.unwrap();
    let stored = mention::resolved(&kinds, text, &roster.known).unwrap();
    let known = mention::known_among(&*memory, &[&stored]).await.unwrap();
    // **A number through a merged collection stays the text that was typed**, as the whole
    // roster serves it: it is not turned into the mark of the member.
    assert_eq!(stored, text);
    assert_eq!(mention::rendered(&kinds, &stored, &known), text);
    let missing_text = "@topic:gamma/99";
    let known = mention::known_among(&*memory, &[missing_text])
        .await
        .unwrap();
    assert_eq!(
        mention::rendered(&kinds, missing_text, &known),
        missing_text
    );
}

#[tokio::test]
async fn mentions_reader_numbered_hits_misses_and_former_collections_use_state() {
    let (bare, memory, _) = fixture().await;
    for (id, parent, keys) in [
        ("topic:gamma", None, [("numbers_by", "number")]),
        ("work:delta", Some("topic:gamma"), [("number", "2")]),
    ] {
        let entity = NewEntity {
            parent: parent.map(|p| EntityId(p.into())),
            ..NewEntity::new(
                EntityId(id.into()),
                EntityId(id.into()).slug(),
                "contract-fixture",
            )
        };
        bare.add_entity(entity).await.unwrap().written().unwrap();
        let mut fact = NewFact::about(EntityId(id.into()), "states its numbering", day());
        for (key, value) in keys {
            fact.sets.insert(key.into());
            fact.fields.insert(key.into(), value.into());
        }
        bare.capture(fact).await.unwrap().written().unwrap();
    }
    let found = mention::roster_for(&*memory, &["see @topic:gamma/2"])
        .await
        .unwrap();
    let stored = mention::resolved(&found.kinds, "see @topic:gamma/2", &found.known).unwrap();
    let read = mention::known_among(&*memory, &[&stored]).await.unwrap();
    assert_eq!(
        mention::rendered(&found.kinds, &stored, &read),
        "see @work:delta"
    );
    rename(&bare, "topic:gamma", "topic:epsilon").await;
    let read = mention::known_among(&*memory, &["see @topic:gamma/99"])
        .await
        .unwrap();
    assert!(!read.iter().any(|e| e.id.0 == "topic:gamma/#"));
    assert!(read.iter().any(|e| e.id.0 == "topic:epsilon/#"));
    let missing = mention::roster_for(&*memory, &["see @topic:gamma/99"])
        .await
        .unwrap();
    assert!(missing.known.iter().any(|e| e.id.0 == "topic:gamma/#"));
    let MemoryError::UnknownEntity { attempted, nearest } =
        mention::refusal_for_text(&["see @topic:gamma/99"], &missing).unwrap()
    else {
        panic!("the whole numbered address is refused")
    };
    assert_eq!(attempted, "topic:gamma/99");
    assert!(
        nearest
            .iter()
            .any(|candidate| candidate.handle.0 == "topic:gamma/2")
    );
}
