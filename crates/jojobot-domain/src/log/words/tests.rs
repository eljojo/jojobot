use std::sync::mpsc;
use std::time::Duration;

use super::{Index, Words};
use crate::log::claims::ClaimEvent;
use crate::log::claims::tests::{Thing, apply, state_of};
use crate::log::mail::{MailEvent, Posted, Sender};
use crate::log::projection::Memory;
use crate::log::sessions::{SessionEvent, Started};
use crate::log::{ObjectId, RecordId, RunId, SessionCardId};
use crate::mailbox::MessageId;
use crate::memory::EntityKind;
use crate::memory::search::{Found, Hit, SearchQuery};
use crate::session::EntryId;

fn holding(handles: &[&'static str]) -> Memory {
    let things = handles.iter().map(|handle| Thing {
        handle,
        ..Thing::default()
    });
    Memory {
        claims: state_of(&things.collect::<Vec<_>>()),
        ..Memory::default()
    }
}

/// The claims that say "holds", as many as `limit`, and how many there are.
fn found(words: &Words, held: &Memory, limit: usize) -> (Vec<String>, usize) {
    let query = SearchQuery {
        limit: Some(limit),
        ..SearchQuery::text("holds")
    };
    let page = words.page(held, &query).expect("the search answers");
    let address = |hit: &Hit| match &hit.found {
        Found::Claim(fact) => fact.address().to_string(),
        other => panic!("only claims say it: {other:?}"),
    };
    (page.hits.iter().map(address).collect(), page.total)
}

#[test]
fn a_question_does_not_wait_for_one_that_still_reads() {
    let held = holding(&["work:alpha"]);
    let index = Index::default();
    let (reading, texts) = index.at(&held);
    assert!(texts > 0, "the first question reads every text");
    std::thread::scope(|scope| {
        let (answered, waits) = mpsc::channel();
        let (index, held) = (&index, &held);
        scope.spawn(move || {
            let (words, texts) = index.at(held);
            answered.send((found(&words, held, 5).1, texts))
        });
        let beside = waits.recv_timeout(Duration::from_secs(20));
        drop(reading);
        assert_eq!(beside, Ok((1, 0)), "it waited, or read the texts again");
    });
}

#[test]
fn each_moment_is_answered_from_its_own_words() {
    let (before, after) = (
        holding(&["work:alpha"]),
        holding(&["work:alpha", "work:beta"]),
    );
    let index = Index::default();
    for (held, total) in [(&before, 1), (&after, 2), (&before, 1)] {
        let (words, _) = index.at(held);
        assert_eq!(found(&words, held, 5).1, total);
    }
}

/// Each moment differs from the first in one part of the memory, and the index has to see it.
#[test]
fn a_change_of_each_part_is_read_by_the_next_question() {
    let (at, run) = (jiff::Timestamp::UNIX_EPOCH, RunId("r1".into()));
    let (thing, claim) = (
        ObjectId("bot:gamma".into()),
        RecordId("bot:gamma#f1".into()),
    );
    let started = SessionEvent::SessionStarted(Started {
        run: run.clone(),
        card: SessionCardId("s1".into()),
        bot: thing.clone(),
        focus: String::new(),
        started_at: at,
        timezone: None,
        started_on: None,
    });
    let mut held = holding(&["bot:gamma"]);
    held.sessions.apply(&started).expect("the run starts");

    let said = |event: ClaimEvent| {
        let mut now = held.clone();
        apply(&mut now.claims, &event);
        now
    };
    let mut reworded = held.claims.record(&claim).expect("held").claim.clone();
    reworded.content = "what it carries".into();
    let mut renamed = held.claims.object(&thing).expect("held").clone();
    renamed.name = "beta".into();
    let mut written = held.clone();
    let posted = MailEvent::MessagePosted(Box::new(Posted {
        message: MessageId("m1".into()),
        sender: Sender::Object(thing.clone()),
        recipient: thing.clone(),
        subject: None,
        body: "what it holds".into(),
        in_reply_to: None,
        thread_root: MessageId("m1".into()),
        supersedes: None,
        sent_at: at,
        sender_mail_waiting_at_send: None,
        posted_by_session: None,
    }));
    let sent = written.mail.apply_in_run(&posted, None);
    sent.expect("the message goes out");
    let mut told = held.clone();
    let beat = SessionEvent::JournalEntryWritten {
        run,
        entry: EntryId("e1".into()),
        ordinal: 1,
        at,
        on: None,
        text: "what it holds".into(),
        beat: None,
        closing: false,
        closing_focus: None,
    };
    told.sessions.apply(&beat).expect("the entry is written");

    let moments = [
        (
            "a claim",
            said(ClaimEvent::RecordRevised {
                record: claim,
                claim: reworded,
            }),
        ),
        (
            "a thing",
            said(ClaimEvent::ObjectRevised {
                object: thing.clone(),
                body: renamed,
            }),
        ),
        (
            "a name",
            said(ClaimEvent::AddressBound {
                object: thing,
                address: "bot:beta".into(),
            }),
        ),
        ("a message", written),
        ("a journal entry", told),
    ];
    for (what, now) in moments {
        let index = Index::default();
        drop(index.at(&held));
        assert!(index.at(&now).1 > 0, "{what} is not read");
    }
}

#[test]
fn an_index_left_half_read_is_begun_again() {
    let held = holding(&["work:alpha"]);
    let index = Index::default();
    drop(index.at(&held));
    std::thread::scope(|scope| {
        let failed = scope.spawn(|| {
            let _words = index.words.write();
            panic!("a question fails while it reads");
        });
        assert!(failed.join().is_err());
    });
    let (words, texts) = index.at(&held);
    assert!(texts > 0, "every text is read again");
    assert_eq!(found(&words, &held, 5).1, 1);
}

#[test]
fn of_hits_that_rank_alike_the_first_addresses_are_kept() {
    // The first by address is the last that was read.
    let index = Index::default();
    drop(index.at(&holding(&["work:delta", "work:beta", "work:gamma"])));
    let held = holding(&["work:delta", "work:beta", "work:gamma", "work:alpha"]);
    let (words, _) = index.at(&held);
    let first = ["work:alpha#f1", "work:beta#f1"].map(String::from);
    assert_eq!(found(&words, &held, 2), (first.to_vec(), 4));
}

#[test]
fn a_text_that_was_written_again_is_one_hit_of_a_search_that_has_no_word() {
    let mut held = holding(&["work:alpha"]);
    let index = Index::default();
    drop(index.at(&held));
    let record = RecordId("work:alpha#f1".into());
    let mut claim = held.claims.record(&record).expect("held").claim.clone();
    claim.content = "what it carries".into();
    apply(
        &mut held.claims,
        &ClaimEvent::RecordRevised { record, claim },
    );
    let (words, _) = index.at(&held);
    let query = SearchQuery {
        kind: Some(EntityKind::WORK),
        ..SearchQuery::default()
    };
    let page = words.page(&held, &query).expect("the search answers");
    assert_eq!(page.total, 2, "the thing and its one claim");
}
