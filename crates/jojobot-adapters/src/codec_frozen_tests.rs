//! **The frozen bytes of the log.** `codec_frozen.json` holds one line for each variant of each
//! family, and one for each stored token the claims spell their own way. A line is what a log
//! already holds, so a change to any byte of it is a change of the saved form.

use jiff::civil::date;
use jojobot_domain::actor::Actor;
use jojobot_domain::app::AppId;
use jojobot_domain::log::claims::{
    ClaimBody, ClaimEvent, FieldValue, KeyId, ObjectBody, ObjectSnapshot,
};
use jojobot_domain::log::mail::{
    Imported as ImportedMail, ImportedState, MailEvent, Posted, PushEnd, PushOutcome,
    RawCell as MailCell, Sender, Step, To, Transition, Unreadable as UnreadableMail,
};
use jojobot_domain::log::projection::Member;
use jojobot_domain::log::sessions::{
    Change, Imported, ImportedCharter, ImportedCharterChange, ImportedEntry, ImportedHistory,
    ImportedKey, ImportedRunUsage, ImportedWording, RawCell, SessionEvent, Started, Unreadable,
    UsageKey, Verifier, Window,
};
use jojobot_domain::log::{Event, ObjectId, RecordId, RunId, SessionCardId};
use jojobot_domain::mailbox::{MessageId, MessageState, TakenBy};
use jojobot_domain::memory::types::{DeclaredType, Field, Fold, Origin, ValueType};
use jojobot_domain::memory::{EntityId, FactStatus, Provenance, Receipt, Standing, WriteClass};
use jojobot_domain::request::events::LedgerEvent;
use jojobot_domain::session::{EntryId, JournalEntry, RetiredBy, SessionState};
use jojobot_domain::teaching::events::TeachingEvent;

use crate::claims_log::codec_tests as claims;
use crate::codec::tests as mail;
use crate::codec::{decode, encode};
use crate::ledger_codec_tests as ledger;

const FROZEN: &str = include_str!("codec_frozen.json");

fn at() -> jiff::Timestamp {
    ledger::at(0)
}

fn run() -> RunId {
    RunId("run-alpha".into())
}

fn bot() -> ObjectId {
    ObjectId("obj-alpha".into())
}

fn started() -> Started {
    Started {
        run: run(),
        card: SessionCardId("card-alpha".into()),
        bot: bot(),
        focus: "working".into(),
        started_at: at(),
        timezone: Some("America/Toronto".into()),
        started_on: Some(date(2026, 11, 5)),
    }
}

fn unreadable_session() -> Unreadable {
    Unreadable {
        run: run(),
        ordinal: 4,
        at: Some(at()),
        raw: vec![RawCell {
            column: "value".into(),
            value: None,
        }],
        why: "no value".into(),
    }
}

fn session_events() -> Vec<SessionEvent> {
    let verifier = Verifier::of("alpha");
    let imported = Imported {
        started: started(),
        stored_sid: Some("sid-alpha".into()),
        state: SessionState::Wrapped,
        agent: Some("agent-alpha".into()),
        stated_day: Some(date(2026, 11, 5)),
        window: Window::Offered(verifier.clone()),
        charter_told: Some(at()),
        displaced_by: Some(RunId("run-beta".into())),
        key: Some(ImportedKey {
            verifier: Some(verifier.clone()),
            retired: Some((verifier.clone(), RetiredBy::Resumed, at())),
            taken_at: Some(at()),
        }),
        entries: vec![ImportedEntry {
            ordinal: 1,
            entry: JournalEntry {
                id: EntryId("e1".into()),
                at: at(),
                on: Some(date(2026, 11, 5)),
                text: "read the task".into(),
                touched: Some(at()),
                beat: Some("a beat".into()),
                closing: true,
                closing_focus: Some("done".into()),
            },
            wordings: vec![ImportedWording {
                ordinal: 1,
                text: "read".into(),
                touched: None,
                at: at(),
            }],
        }],
        history: vec![ImportedHistory {
            ordinal: 1,
            kind: Some("focus".into()),
            value: Some("working".into()),
            at: Some(at()),
        }],
        unreadable: vec![unreadable_session()],
        served_total: 7,
        served_days: vec![(date(2026, 11, 5), 7)],
    };
    vec![
        SessionEvent::SessionKeyIssued {
            run: run(),
            bot: bot(),
            verifier: verifier.clone(),
            minted_at: at(),
        },
        SessionEvent::SessionKeyRetired {
            run: run(),
            verifier: verifier.clone(),
            by: RetiredBy::Wrapped,
            at: at(),
            replaced_by: Some(verifier.clone()),
        },
        SessionEvent::SessionStarted(started()),
        SessionEvent::SessionChanged {
            run: run(),
            change: Change::State {
                state: SessionState::Abandoned,
                by: Some(run()),
                displaced_by: None,
            },
            at: at(),
        },
        SessionEvent::JournalEntryWritten {
            run: run(),
            entry: EntryId("e1".into()),
            ordinal: 1,
            at: at(),
            on: Some(date(2026, 11, 5)),
            text: "read the task".into(),
            beat: Some("a beat".into()),
            closing: true,
            closing_focus: Some("done".into()),
        },
        SessionEvent::JournalEntryRevised {
            run: run(),
            entry: EntryId("e1".into()),
            wording_ordinal: 2,
            text: "read the whole task".into(),
            touched: Some(at()),
            at: at(),
        },
        SessionEvent::CharterChangeNoted {
            bot: bot(),
            by: ObjectId("obj-beta".into()),
            at: at(),
        },
        SessionEvent::UsageCounted {
            key: UsageKey {
                bot: Some(bot()),
                run: Some(run()),
                day: date(2026, 11, 5),
                verb: "capture".into(),
                outcome: "refused".into(),
                fix_by: Some("retry".into()),
                code: Some("stale".into()),
            },
            increments: 1,
        },
        SessionEvent::ServedCounted {
            run: run(),
            day: date(2026, 11, 5),
            chars: 7,
        },
        SessionEvent::ServedReset {
            run: run(),
            previous_total: 7,
            at: at(),
        },
        SessionEvent::ServedBaselineImported {
            run: run(),
            chars: 7,
        },
        SessionEvent::UnreadableSessionImported(unreadable_session()),
        SessionEvent::SessionImported(Box::new(imported)),
        SessionEvent::RunUsageImported(ImportedRunUsage {
            run: run(),
            verb: "capture".into(),
            outcome: "ok".into(),
            fix_by: None,
            code: None,
            calls: 3,
        }),
        SessionEvent::CharterImported(ImportedCharter {
            source: "board".into(),
            bot: bot(),
            current: Some((ObjectId("obj-beta".into()), at())),
            history: vec![ImportedCharterChange {
                ordinal: 1,
                by: ObjectId("obj-beta".into()),
                run: Some(run()),
                at: at(),
            }],
        }),
        SessionEvent::SessionsImportCompleted,
    ]
}

/// The claim values stored under a spelling of their own, which the events of every kind leave
/// out.
fn claim_tokens() -> Vec<ClaimEvent> {
    [
        (WriteClass::Legacy, FieldValue::Removed),
        (WriteClass::Own, FieldValue::Set("own".into())),
    ]
    .into_iter()
    .map(|(class, write)| ClaimEvent::FieldWritten {
        record: RecordId("r1".into()),
        subject: ObjectId("k1".into()),
        key: KeyId("visits".into()),
        ordinal: 1,
        class,
        write,
        targets: Vec::new(),
    })
    .collect()
}

fn members() -> Vec<Member> {
    let run = RunId("run-alpha".into());
    let teaching = [
        TeachingEvent::Recorded {
            run: run.clone(),
            domain: "claims".into(),
            taught_at: at(),
        },
        TeachingEvent::Cleared { run },
    ];
    let claim_events = claims::every_kind().into_iter().chain(claim_tokens());
    let session_events = session_events().into_iter().map(|payload| Event {
        written_at: Some(at()),
        ..Event::new(&format!("Sessions{}", payload.kind()), 1, None, payload)
    });
    (teaching.into_iter().map(Member::Teaching))
        .chain(ledger::every_event().into_iter().map(Member::Ledger))
        .chain(claim_events.map(|event| Member::Claims(claims::enveloped(event))))
        .chain((mail::every_kind().into_iter()).map(|(e, _)| Member::Mail(mail::envelope(e))))
        .chain(session_events.map(Member::Sessions))
        .chain(words_and_parts())
        .collect()
}

fn session_member(payload: SessionEvent) -> Member {
    Member::Sessions(Event {
        written_at: Some(at()),
        ..Event::new(&format!("Sessions{}", payload.kind()), 1, None, payload)
    })
}

fn claims_member(payload: ClaimEvent) -> Member {
    Member::Claims(claims::enveloped(payload))
}

fn mail_member(payload: MailEvent) -> Member {
    Member::Mail(mail::envelope(payload))
}

/// Each envelope writer, and an envelope that holds none of its optional parts.
fn envelope_parts() -> Vec<Member> {
    let withdrawn = || ClaimEvent::TypeWithdrawn {
        kind: ObjectId("k5".into()),
    };
    let mut members: Vec<Member> = [
        Actor::Bot(EntityId("bot:alpha".into())),
        Actor::App(AppId::parse("watchbot").expect("an app id")),
        Actor::System("alpha".into()),
    ]
    .into_iter()
    .map(|actor| {
        let mut event = claims::enveloped(withdrawn());
        event.actor = Some(actor);
        Member::Claims(event)
    })
    .collect();
    let mut bare = claims::enveloped(withdrawn());
    bare.actor = None;
    bare.run = None;
    bare.session_card = None;
    bare.request = None;
    bare.occurred_at = None;
    bare.written_at = None;
    bare.imported_source_time = None;
    members.push(Member::Claims(bare));
    members
}

fn ledger_parts() -> Vec<Member> {
    ledger::every_event()
        .into_iter()
        .filter_map(|event| match event {
            LedgerEvent::RequestCommitted(mut commit) => {
                commit.receipt = Some("receipt-one".into());
                Some(Member::Ledger(LedgerEvent::RequestCommitted(commit)))
            }
            _ => None,
        })
        .collect()
}

fn full_body_snapshot_claim() -> (ObjectBody, ObjectSnapshot, ClaimBody) {
    let (mut body, mut snapshot, mut claim) = (None, None, None);
    for event in claims::every_kind() {
        match event {
            ClaimEvent::ObjectCreated { body: found, .. } => body = Some(found),
            ClaimEvent::ObjectWriteObserved {
                snapshot: Some(found),
                ..
            } => snapshot = Some(found),
            ClaimEvent::RecordCreated { claim: found, .. } => claim = Some(found),
            _ => {}
        }
    }
    (
        body.expect("a body"),
        snapshot.expect("a snapshot"),
        claim.expect("a claim"),
    )
}

fn claim_parts() -> Vec<Member> {
    let (mut body, mut snapshot, full) = full_body_snapshot_claim();
    body.parent = None;
    body.aliases = Vec::new();
    body.boot = None;
    body.metadata.clear();
    body.archived = true;
    body.bound_to = None;
    snapshot.crm = None;
    snapshot.parent = None;
    snapshot.archived_reason = None;
    snapshot.archived_at = None;
    snapshot.merged_into = None;
    snapshot.aliases = Vec::new();

    let mut bare = full.clone();
    bare.details = None;
    bare.provenance = Provenance::Inference;
    bare.standing = Standing::Open;
    bare.status = FactStatus::Archived;
    bare.attributes.happened_at = None;
    bare.attributes.happened_through = None;
    bare.attributes.stale_after = None;
    bare.edge = None;
    bare.derived_from = None;
    bare.refs = Vec::new();
    bare.stands_for = Vec::new();
    bare.receipt = None;
    bare.app = None;
    bare.inserted_at = None;

    let mut checked = full.clone();
    checked.provenance = Provenance::Observation;
    checked.receipt = Some(Receipt::Check("the check ran".into()));

    let mut claim_bodies = vec![bare, checked];
    for shape in ["location", "membership", "attendance", "connection"] {
        let mut linked = full.clone();
        linked.edge = Some((shape.into(), ObjectId("k2".into())));
        claim_bodies.push(linked);
    }

    let fields = [
        ValueType::Text,
        ValueType::Date,
        ValueType::DateRange,
        ValueType::Period,
        ValueType::Boolean,
        ValueType::Expression,
    ]
    .into_iter()
    .enumerate()
    .map(|(at, holds)| Field {
        key: format!("key-{at}"),
        holds,
        points_at: None,
        folds: Fold::Describes,
        required: false,
        list: false,
        one_of: None,
    })
    .collect();

    let mut events = vec![
        ClaimEvent::ObjectCreated {
            object: ObjectId("k1".into()),
            body,
        },
        ClaimEvent::ObjectWriteObserved {
            object: ObjectId("k1".into()),
            filed_under: "person:homer".into(),
            ordinal: 5,
            snapshot: Some(snapshot),
        },
        ClaimEvent::TypeDeclared {
            kind: ObjectId("k5".into()),
            declaration: DeclaredType {
                name: "tally".into(),
                fields,
                origin: Origin::Shipped,
                must: None,
            },
        },
    ];
    events.extend(
        claim_bodies
            .into_iter()
            .map(|claim| ClaimEvent::RecordRevised {
                record: RecordId("r1".into()),
                claim,
            }),
    );
    events.into_iter().map(claims_member).collect()
}

fn full_posted() -> Posted {
    mail::every_kind()
        .into_iter()
        .find_map(|(event, _)| match event {
            MailEvent::MessagePosted(posted) => Some(*posted),
            _ => None,
        })
        .expect("a posted message")
}

fn mail_parts() -> Vec<Member> {
    let message = || MessageId("m1".into());
    let mut bare = full_posted();
    bare.sender = Sender::Jojobot;
    bare.subject = None;
    bare.sender_mail_waiting_at_send = None;
    let mut full = full_posted();
    full.sender = Sender::App(AppId::parse("watchbot").expect("an app id"));
    full.in_reply_to = Some(message());
    full.supersedes = Some(message());
    full.posted_by_session = Some("run-alpha".into());

    let mut events = vec![
        MailEvent::MessagePosted(Box::new(bare.clone())),
        MailEvent::MessagePosted(Box::new(full)),
    ];
    for (from, to, taker, notes) in [
        (MessageState::Read, To::Processed, None, Some("done")),
        (
            MessageState::Processed,
            To::Quarantined,
            Some(TakenBy::Reading),
            None,
        ),
        (MessageState::Superseded, To::Read, None, None),
    ] {
        events.push(MailEvent::MessageTransitioned(Transition {
            message: message(),
            from,
            to,
            taker,
            notes: notes.map(str::to_string),
            reason: notes.map(str::to_string),
            at: at(),
        }));
    }
    for (outcome, next_due) in [
        (PushOutcome::Sent, None),
        (PushOutcome::Refused, Some(at())),
    ] {
        events.push(MailEvent::PushAttempted {
            message: message(),
            attempt: 2,
            outcome,
            at: at(),
            next_due,
        });
    }
    for outcome in [PushEnd::Sent, PushEnd::Abandoned] {
        events.push(MailEvent::PushFinished {
            message: message(),
            outcome,
            at: at(),
        });
    }
    for state in [
        ImportedState::New,
        ImportedState::Read,
        ImportedState::Processed,
    ] {
        events.push(MailEvent::MessageImported(Box::new(ImportedMail {
            posted: bare.clone(),
            state,
            taken_by: None,
            notes: None,
            history: vec![Step {
                ordinal: None,
                from: None,
                to: To::Read,
                notes: Some("a note".into()),
                reason: Some("a reason".into()),
                session: None,
                at: at(),
            }],
        })));
    }
    events.push(MailEvent::MessageImported(Box::new(ImportedMail {
        posted: bare,
        state: ImportedState::Quarantined {
            by: "alpha".into(),
            reason: "set aside".into(),
            at: None,
        },
        taken_by: None,
        notes: None,
        history: Vec::new(),
    })));
    events.push(MailEvent::UnreadableImported(Box::new(UnreadableMail {
        card: MessageId("u1".into()),
        box_id: Some("box-alpha".into()),
        raw: vec![MailCell {
            column: "body".into(),
            value: Some("a body".into()),
        }],
        why: "no sender".into(),
    })));
    events.into_iter().map(mail_member).collect()
}

fn session_parts() -> Vec<Member> {
    let verifier = Verifier::of("alpha");
    let mut bare_start = started();
    bare_start.timezone = None;
    bare_start.started_on = None;

    let changes = [
        Change::Focus("resting".into()),
        Change::Timezone(Some("America/Toronto".into())),
        Change::Timezone(None),
        Change::StatedDay(Some(date(2026, 11, 5))),
        Change::StatedDay(None),
        Change::TakenOn(date(2026, 11, 5)),
        Change::Agent("agent-alpha".into()),
        Change::WrapWindow(Window::Offered(verifier.clone())),
        Change::WrapWindow(Window::Open(verifier.clone())),
        Change::WrapWindow(Window::Closed),
        Change::CharterTold(at()),
        Change::State {
            state: SessionState::Active,
            by: None,
            displaced_by: Some(run()),
        },
    ];
    let bare_unreadable = Unreadable {
        run: run(),
        ordinal: 5,
        at: None,
        raw: vec![RawCell {
            column: "value".into(),
            value: Some("working".into()),
        }],
        why: "no moment".into(),
    };
    let bare_import = |key| Imported {
        started: bare_start.clone(),
        stored_sid: None,
        state: SessionState::Active,
        agent: None,
        stated_day: None,
        window: Window::Closed,
        charter_told: None,
        displaced_by: None,
        key,
        entries: vec![ImportedEntry {
            ordinal: 1,
            entry: JournalEntry {
                id: EntryId("e1".into()),
                at: at(),
                on: None,
                text: "read the task".into(),
                touched: None,
                beat: None,
                closing: false,
                closing_focus: None,
            },
            wordings: vec![ImportedWording {
                ordinal: 1,
                text: "read".into(),
                touched: Some(at()),
                at: at(),
            }],
        }],
        history: vec![ImportedHistory {
            ordinal: 1,
            kind: None,
            value: None,
            at: None,
        }],
        unreadable: Vec::new(),
        served_total: 0,
        served_days: Vec::new(),
    };

    let mut events = vec![
        SessionEvent::SessionStarted(bare_start.clone()),
        SessionEvent::SessionKeyRetired {
            run: run(),
            verifier: verifier.clone(),
            by: RetiredBy::Resumed,
            at: at(),
            replaced_by: None,
        },
    ];
    events.extend(
        changes
            .into_iter()
            .map(|change| SessionEvent::SessionChanged {
                run: run(),
                change,
                at: at(),
            }),
    );
    events.extend([
        SessionEvent::JournalEntryWritten {
            run: run(),
            entry: EntryId("e1".into()),
            ordinal: 2,
            at: at(),
            on: None,
            text: "read the task".into(),
            beat: None,
            closing: false,
            closing_focus: None,
        },
        SessionEvent::JournalEntryRevised {
            run: run(),
            entry: EntryId("e1".into()),
            wording_ordinal: 3,
            text: "read the task".into(),
            touched: None,
            at: at(),
        },
        SessionEvent::UsageCounted {
            key: UsageKey {
                bot: None,
                run: None,
                day: date(2026, 11, 5),
                verb: "capture".into(),
                outcome: "ok".into(),
                fix_by: None,
                code: None,
            },
            increments: 1,
        },
        SessionEvent::UnreadableSessionImported(bare_unreadable),
        SessionEvent::SessionImported(Box::new(bare_import(None))),
        SessionEvent::SessionImported(Box::new(bare_import(Some(ImportedKey {
            verifier: None,
            retired: None,
            taken_at: None,
        })))),
        SessionEvent::RunUsageImported(ImportedRunUsage {
            run: run(),
            verb: "capture".into(),
            outcome: "refused".into(),
            fix_by: Some("retry".into()),
            code: Some("stale".into()),
            calls: 1,
        }),
        SessionEvent::CharterImported(ImportedCharter {
            source: "board".into(),
            bot: bot(),
            current: None,
            history: vec![ImportedCharterChange {
                ordinal: 1,
                by: ObjectId("obj-beta".into()),
                run: None,
                at: at(),
            }],
        }),
    ]);
    events.into_iter().map(session_member).collect()
}

/// **The words and the optional parts that one value of each variant leaves out.** Each optional
/// part is here or above once present and once absent.
fn words_and_parts() -> Vec<Member> {
    [
        envelope_parts(),
        ledger_parts(),
        claim_parts(),
        mail_parts(),
        session_parts(),
    ]
    .concat()
}

fn written(member: &Member) -> String {
    String::from_utf8(encode(member)).expect("the bytes are text")
}

#[test]
fn every_variant_is_written_as_the_frozen_line_and_reads_back_to_it() {
    let members = members();
    assert_eq!(members.len(), FROZEN.lines().count());
    for (member, line) in members.iter().zip(FROZEN.lines()) {
        assert_eq!(written(member), line);
        let read = decode(line.as_bytes()).expect("a frozen line reads");
        assert_eq!(written(&read), line);
    }
}
