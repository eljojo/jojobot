use crate::log::claims::{ClaimsLender, Reads, State, Writes};
use crate::mailbox::{MailboxName, Mailboxes, NewMessage};
use crate::memory::testing::state_log::{StateLog, state_log};
use crate::memory::*;
use crate::session::{NewEntry, NewSession, Sessions, Sid};
use std::sync::Arc;

fn at() -> jiff::Timestamp {
    jiff::Timestamp::from_second(1_790_000_000).unwrap()
}
fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 11, 1)
}

async fn fixture() -> (Writes, Reads, Arc<StateLog>, Entity) {
    let (writes, reads, log) = state_log();
    let thing = writes
        .add_entity(NewEntity::new(
            EntityId("thing:alpha".into()),
            "Alpha",
            "contract-fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    writes
        .add_entity(NewEntity::new(
            EntityId("bot:bart".into()),
            "Bart",
            "contract-fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    (writes, reads, log, thing)
}

async fn rename(writes: &Writes, from: &str, to: &str) {
    writes
        .rename_entity(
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

/// A store whose State cannot be read: it lends nothing, as a declined read does.
struct Withheld;

impl ClaimsLender for Withheld {
    fn lend(&self, _read: &mut dyn FnMut(&State)) -> bool {
        false
    }
}

#[tokio::test]
async fn mentions_reader_resolves_from_state_without_listing_rows() {
    let (_, reads, _, entity) = fixture().await;
    let roster = mention::roster_for_reads(&reads, &["see @thing:alpha"])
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
    let (writes, reads, log, thing) = fixture().await;
    writes
        .set_prose(&thing.id, "see @thing:alpha", None)
        .await
        .unwrap();
    let raw = log.stored_scan(&thing.id);
    assert_eq!(
        raw.prose,
        format!("see {}{}", mention::MARK, thing.badge.unwrap())
    );
    rename(&writes, "thing:alpha", "thing:beta").await;
    let read = reads
        .scan_entity(&EntityId("thing:beta".into()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read.prose, "see @thing:beta");
    // **A handle a rename gave up, typed afterwards, stays the words it was**, as the whole
    // roster keeps it: the name is no link, and a reader is told so. The current handle is the
    // link, and reads back as itself.
    let reply = writes
        .set_prose(&EntityId("thing:beta".into()), "see @thing:alpha", None)
        .await
        .unwrap();
    assert_eq!(reply, "see @thing:alpha (no such handle)");
    let reply = writes
        .set_prose(&EntityId("thing:beta".into()), "see @thing:beta", None)
        .await
        .unwrap();
    assert_eq!(reply, "see @thing:beta");
    assert_eq!(
        reads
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
    let (writes, reads, _, thing) = fixture().await;
    let rows = Arc::new(crate::mailbox::testing::InMemoryMailboxes::new());
    let owner = EntityId("bot:bart".into());
    rows.know_owner(&owner);
    let mail = crate::mailbox::mention::Mentioning::new(rows.clone(), Arc::new(reads.clone()));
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
    rename(&writes, "thing:alpha", "thing:beta").await;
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
    let (writes, reads, _, thing) = fixture().await;
    let rows = Arc::new(crate::session::testing::InMemorySessions::new());
    let sessions = crate::session::mention::Mentioning::new(rows.clone(), Arc::new(reads.clone()));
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
    rename(&writes, "thing:alpha", "thing:beta").await;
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

#[tokio::test]
async fn mentions_reader_a_declined_state_never_falls_back_to_rows() {
    // The handle has one source of names, the State: a State that cannot be read leaves a roster
    // and a read of known names with an error and nothing to consult instead.
    let withheld = Reads::new(Arc::new(Withheld), Arc::new(|| Ok(())));
    assert!(
        mention::roster_for_reads(&withheld, &["see @thing:alpha"])
            .await
            .is_err()
    );
    assert!(
        mention::known_among_reads(&withheld, &["see @thing:alpha"])
            .await
            .is_err()
    );
}

#[tokio::test]
async fn mentions_reader_keeps_a_merged_collection_row_beside_its_survivor() {
    let (writes, reads, _, _) = fixture().await;
    for (id, parent, keys) in [
        ("topic:gamma", None, [("numbers_by", "number")]),
        ("topic:epsilon", None, [("numbers_by", "number")]),
        ("work:delta", Some("topic:epsilon"), [("number", "1")]),
    ] {
        writes
            .add_entity(NewEntity {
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
        writes.capture(fact).await.unwrap().written().unwrap();
    }
    writes
        .merge(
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
    let known = mention::known_among_reads(&reads, &[text]).await.unwrap();
    assert!(known.iter().any(|row| row.id.0 == "topic:gamma"));
    let kinds = kinds::KindSet::shipped();
    assert_eq!(mention::rendered(&kinds, text, &known), text);
    let roster = mention::roster_for_reads(&reads, &[text]).await.unwrap();
    let stored = mention::resolved(&kinds, text, &roster.known).unwrap();
    let known = mention::known_among_reads(&reads, &[&stored])
        .await
        .unwrap();
    // **A number through a merged collection stays the text that was typed**, as the whole
    // roster serves it: it is not turned into the mark of the member.
    assert_eq!(stored, text);
    assert_eq!(mention::rendered(&kinds, &stored, &known), text);
    let missing_text = "@topic:gamma/99";
    let known = mention::known_among_reads(&reads, &[missing_text])
        .await
        .unwrap();
    assert_eq!(
        mention::rendered(&kinds, missing_text, &known),
        missing_text
    );
}

#[tokio::test]
async fn mentions_reader_numbered_hits_misses_and_former_collections_use_state() {
    let (writes, reads, _, _) = fixture().await;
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
        writes.add_entity(entity).await.unwrap().written().unwrap();
        let mut fact = NewFact::about(EntityId(id.into()), "states its numbering", day());
        for (key, value) in keys {
            fact.sets.insert(key.into());
            fact.fields.insert(key.into(), value.into());
        }
        writes.capture(fact).await.unwrap().written().unwrap();
    }
    let found = mention::roster_for_reads(&reads, &["see @topic:gamma/2"])
        .await
        .unwrap();
    let stored = mention::resolved(&found.kinds, "see @topic:gamma/2", &found.known).unwrap();
    let read = mention::known_among_reads(&reads, &[&stored])
        .await
        .unwrap();
    assert_eq!(
        mention::rendered(&found.kinds, &stored, &read),
        "see @work:delta"
    );
    rename(&writes, "topic:gamma", "topic:epsilon").await;
    let read = mention::known_among_reads(&reads, &["see @topic:gamma/99"])
        .await
        .unwrap();
    assert!(!read.iter().any(|e| e.id.0 == "topic:gamma/#"));
    assert!(read.iter().any(|e| e.id.0 == "topic:epsilon/#"));
    let missing = mention::roster_for_reads(&reads, &["see @topic:gamma/99"])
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
