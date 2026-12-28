//! **What the gate reads and writes in a store that keeps its runs and mail in the
//! event log**, as release 9.3.6 does. A store an older release filled keeps them in
//! tables, and the gate reads those where they hold the row.
use super::*;
use jojobot_adapters::family_codec::{self, FamilyEvent};
use jojobot_adapters::{dolt_log::DoltLog, writer::Writer};
use jojobot_domain::log::mail::MailEvent;
use jojobot_domain::log::sessions as family;
use jojobot_domain::log::{BatchId, Event, LogStore, Position, SealedBatch};
use jojobot_domain::session::{RetiredBy, SessionState};

async fn batches(pool: &sqlx::MySqlPool) -> (DoltLog, Vec<SealedBatch>) {
    let log = DoltLog::open(pool.clone(), Writer::default())
        .await
        .expect("the event log opens");
    let batches = log
        .read_from(Position(0), 100_000)
        .await
        .expect("the event log reads");
    (log, batches)
}

fn session_state(batches: &[SealedBatch]) -> family::State {
    let events: Vec<family::SessionEvent> = batches
        .iter()
        .flat_map(|batch| batch.members())
        .filter_map(|member| {
            family_codec::decode_own::<family::SessionEvent>(member)
                .expect("a sessions event of the log decodes")
                .map(|event| event.payload)
        })
        .collect();
    replayed(&events)
}

/// The runs that `events` tell of.
pub(super) fn replayed(events: &[family::SessionEvent]) -> family::State {
    let mut state = family::State::default();
    for event in events {
        state
            .apply(event)
            .expect("the log's sessions events replay");
    }
    state
}

/// **The holder's run is given a key the gate holds, through the log.** The run is
/// picked up by the product's own rule for a new key, ten minutes ago: that moment is
/// its newest beat, so the run reads as live whatever day the gate runs on. The events
/// are appended after the recording's own, so its snapshot still holds.
pub(super) async fn rekey_the_holder(pool: &sqlx::MySqlPool, name: &str) -> String {
    let (log, held) = batches(pool).await;
    let state = session_state(&held);
    let run = state.written(name).unwrap_or_else(|_| {
        panic!("neither a session row nor the log holds the holder run {name}")
    });
    let key = jojobot_domain::session::mint_key();
    let verifier = family::Verifier::try_from(jojobot_domain::session::hash_key(&key))
        .expect("a key's hash is a verifier");
    let now = jiff::Timestamp::now();
    let at = now - jiff::SignedDuration::from_mins(10);
    let mut events = Vec::new();
    if let Some(held) = run.key.clone() {
        events.push(family::SessionEvent::SessionKeyRetired {
            run: run.run.clone(),
            verifier: held,
            by: RetiredBy::Resumed,
            at,
            replaced_by: Some(verifier),
        });
    } else {
        events.push(family::SessionEvent::SessionKeyIssued {
            run: run.run.clone(),
            bot: run.bot.clone(),
            verifier,
            minted_at: at,
        });
    }
    let members: Vec<Vec<u8>> = events
        .into_iter()
        .map(|payload| {
            family_codec::encode(&Event {
                event_kind: String::new(),
                meaning_version: 0,
                actor: None,
                run: Some(run.run.clone()),
                session_card: None,
                request: None,
                occurred_at: Some(at),
                written_at: Some(at),
                imported_source_time: None,
                payload,
            })
            .expect("a sessions event encodes")
        })
        .collect();
    let last = held.last().expect("the log holds the recording's batches");
    let head = last.range().last;
    let batch = SealedBatch::seal(
        BatchId(format!("upgrade-gate-holder:{}", head.0)),
        head,
        at,
        last.header().representation_version,
        members,
    )
    .expect("the holder's batch seals");
    let landed = log.append(head, &batch).await.expect("the batch appends");
    assert!(
        matches!(landed, jojobot_domain::log::Append::Committed(_)),
        "the holder's batch did not commit: {landed:?}"
    );
    // Read through the same log: its writer holds the store's lock until it drops.
    let held = log
        .read_from(Position(0), 100_000)
        .await
        .expect("the event log reads");
    let state = session_state(&held);
    let run = state.written(name).expect("the holder run is still held");
    assert_eq!(
        run.read_state(now, None),
        SessionState::Active,
        "the holder run {name} reads as gone quiet after its pick-up"
    );
    key
}

/// The most changes the log records for one run.
pub(super) async fn longest_run_history(pool: &sqlx::MySqlPool) -> usize {
    let (_, held) = batches(pool).await;
    let state = session_state(&held);
    let changes = state.all().into_iter().map(|run| run.changes.len());
    changes.max().unwrap_or(0)
}

fn aged_member<P: FamilyEvent>(member: &[u8], earlier: jiff::SignedDuration) -> Option<Vec<u8>> {
    let decode = |bytes: &[u8]| {
        family_codec::decode_own::<P>(bytes).unwrap_or_else(|e| {
            panic!(
                "the ageing cannot read a {} event of the log: {e}",
                P::FAMILY
            )
        })
    };
    decode(member)?;
    let mut value: serde_json::Value =
        serde_json::from_slice(member).expect("an event is plain JSON");
    move_moments(&mut value, earlier);
    let aged = serde_json::to_vec(&value).expect("an event is plain data");
    decode(&aged).expect("the aged event is still of its family");
    Some(aged)
}

/// **One sessions or mail event, every moment in it moved back by `earlier`**, or
/// `None` for an event of another family.
pub(super) fn aged_run_or_mail_member(
    member: &[u8],
    earlier: jiff::SignedDuration,
) -> Option<Vec<u8>> {
    aged_member::<family::SessionEvent>(member, earlier)
        .or_else(|| aged_member::<MailEvent>(member, earlier))
}

#[test]
fn aging_a_sessions_or_mail_event_moves_each_moment_it_carries() {
    let at = |text: &str| text.parse::<jiff::Timestamp>().expect("a moment");
    fn event<P>(payload: P, moment: jiff::Timestamp) -> Event<P> {
        Event {
            event_kind: String::new(),
            meaning_version: 0,
            actor: None,
            run: None,
            session_card: None,
            request: None,
            occurred_at: Some(moment),
            written_at: Some(moment),
            imported_source_time: None,
            payload,
        }
    }
    let six_hours = jiff::SignedDuration::from_hours(6);
    let (then, earlier) = (at("2026-11-12T06:00:00Z"), at("2026-11-12T00:00:00Z"));

    let reset = |moment| family::SessionEvent::ServedReset {
        run: jojobot_domain::log::RunId("r000001".into()),
        previous_total: 7,
        at: moment,
    };
    let stored = family_codec::encode(&event(reset(then), then)).expect("it encodes");
    let aged = aged_run_or_mail_member(&stored, six_hours).expect("a sessions event is aged");
    let read = family_codec::decode_own::<family::SessionEvent>(&aged)
        .expect("it decodes")
        .expect("it is a sessions event");
    assert_eq!(read.written_at, Some(earlier));
    assert_eq!(read.payload, reset(earlier));

    let queued = |moment| MailEvent::PushQueued {
        message: jojobot_domain::mailbox::MessageId("alpha".into()),
        due_at: moment,
    };
    let stored = family_codec::encode(&event(queued(then), then)).expect("it encodes");
    let aged = aged_run_or_mail_member(&stored, six_hours).expect("a mail event is aged");
    let read = family_codec::decode_own::<MailEvent>(&aged)
        .expect("it decodes")
        .expect("it is a mail event");
    assert_eq!(read.written_at, Some(earlier));
    assert_eq!(read.payload, queued(earlier));
}
