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
use crate::mailbox::visibility::MailReader;
use crate::memory::search::{Found, Hit, SearchQuery};
use crate::memory::{EntityId, EntityKind};
use crate::session::EntryId;
use crate::testing::build_claim_body;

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

/// Gives a thing a name of its own, as a record has, in place of its handle.
fn named(held: &mut Memory, handle: &str, name: &str) {
    let object = ObjectId(handle.into());
    let mut body = held.claims.object(&object).expect("held").clone();
    body.name = name.into();
    apply(
        &mut held.claims,
        &ClaimEvent::ObjectRevised { object, body },
    );
}

/// These things, and on each of the first `told` of them a claim with each of `said`.
fn telling(handles: &[&'static str], told: usize, said: &[&str]) -> Memory {
    let mut held = holding(handles);
    for home in handles.iter().take(told) {
        for (at, content) in said.iter().enumerate() {
            let label = format!("f{}", at + 2);
            let claim = build_claim_body(
                &label,
                ObjectId((*home).into()),
                *content,
                jiff::civil::date(2026, 3, 1),
            );
            let record = RecordId(format!("{home}#{label}"));
            apply(
                &mut held.claims,
                &ClaimEvent::RecordCreated { record, claim },
            );
        }
    }
    held
}

/// What the first five hits of a search for `word` are: each thing by its handle, each claim
/// by its address.
fn first_five(held: &Memory, word: &str) -> Vec<String> {
    let index = Index::default();
    let (words, _) = index.at(held);
    let page = words
        .page(
            held,
            &SearchQuery {
                limit: Some(5),
                ..SearchQuery::text(word)
            },
        )
        .expect("the search answers");
    let called = |hit: &Hit| match &hit.found {
        Found::Thing(thing) => thing.id.to_string(),
        Found::Claim(fact) => fact.address().to_string(),
        other => panic!("a thing or a claim: {other:?}"),
    };
    page.hits.iter().map(called).collect()
}

/// A claim that says a word twice scores above a handle that holds it once, on the words alone.
/// The class of a hit counts too, and things are fewer than claims.
#[test]
fn a_thing_whose_name_holds_the_word_stands_before_a_claim_that_mentions_it() {
    let held = telling(
        &["list:homer-chores", "thing:alpha"],
        2,
        &[
            "chores",
            "chores chores",
            "chores chores chores",
            "the chores",
        ],
    );
    let first = first_five(&held, "chores");
    assert_eq!(first[0], "list:homer-chores", "{first:?}");
}

/// The page of every thing of a kind stays among the hits for the kind's word, though one of
/// them has many claims that carry the word in their own handle.
#[test]
fn a_thing_with_few_claims_is_among_the_first_five_for_the_word_of_its_kind() {
    let mut held = telling(
        &["person:alpha", "person:beta"],
        1,
        &[
            "person",
            "person person",
            "person person person",
            "a person",
            "person, a person",
        ],
    );
    named(&mut held, "person:alpha", "Alpha");
    named(&mut held, "person:beta", "Beta");
    let first = first_five(&held, "person");
    for thing in ["person:alpha", "person:beta"] {
        assert!(first.contains(&thing.to_string()), "{thing}: {first:?}");
    }
}

/// A message counts for more when fewer messages share its box, so it stands before one that says
/// the same in a full box.
#[test]
fn a_message_in_a_quiet_box_stands_before_one_that_says_the_same_in_a_full_box() {
    let mut held = holding(&["bot:alpha", "bot:beta", "bot:gamma"]);
    let object = |held: &Memory, handle: &str| {
        held.claims
            .resolve(handle)
            .expect("the bot is there")
            .clone()
    };
    let (quiet, full) = (object(&held, "bot:alpha"), object(&held, "bot:beta"));
    let letters = [
        ("m1", &full, "the kiln"),
        ("m2", &quiet, "the kiln"),
        ("m3", &full, "the flue"),
        ("m4", &full, "the flue"),
        ("m5", &full, "the flue"),
    ];
    for (at, (id, to, body)) in letters.into_iter().enumerate() {
        let posted = MailEvent::MessagePosted(Box::new(Posted {
            message: MessageId(id.into()),
            sender: Sender::Object(to.clone()),
            recipient: to.clone(),
            subject: None,
            body: body.into(),
            in_reply_to: None,
            thread_root: MessageId(id.into()),
            supersedes: None,
            sent_at: jiff::Timestamp::from_second(at as i64).expect("an instant"),
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
        }));
        held.mail
            .apply_in_run(&posted, None)
            .expect("the message goes out");
    }
    let bot = |slug: &str| EntityId(format!("bot:{slug}"));
    let index = Index::default();
    let (words, _) = index.at(&held);
    let query = SearchQuery {
        mail: Some(MailReader::Bot {
            caller: bot("gamma"),
            below: [bot("alpha"), bot("beta")].into(),
            above: Default::default(),
        }),
        ..SearchQuery::text("kiln")
    };
    let page = words.page(&held, &query).expect("the search answers");
    let found: Vec<_> = page
        .hits
        .iter()
        .filter_map(|hit| match &hit.found {
            Found::Letter(message) => Some(message.id.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(found, ["m2", "m1"], "{found:?}");
}

/// A search with a kind and no word scores a hit by its class too. Here things are fewer than
/// claims, so they come first.
#[test]
fn a_search_of_one_kind_with_no_word_puts_the_things_before_their_claims() {
    let held = telling(
        &["person:alpha", "person:beta"],
        1,
        &["one", "two", "three", "four", "five"],
    );
    let index = Index::default();
    let (words, _) = index.at(&held);
    let query = SearchQuery {
        kind: Some(EntityKind::PERSON),
        ..SearchQuery::default()
    };
    let page = words.page(&held, &query).expect("the search answers");
    let things: Vec<_> = page
        .hits
        .iter()
        .take(2)
        .map(|hit| matches!(hit.found, Found::Thing(_)))
        .collect();
    assert_eq!(things, [true, true], "{:?}", page.hits);
}

/// What a box adds to a message is cut down by how few of the texts are messages. A page that
/// holds the word once then stands before a message that does, in the box that holds most mail.
#[test]
fn a_page_stands_before_a_message_in_the_box_that_holds_most_mail() {
    let mut held = telling(
        &["thing:beta", "bot:alpha", "bot:gamma"],
        1,
        &[
            "one", "two", "three", "four", "five", "six", "seven", "eight",
        ],
    );
    let object = ObjectId("thing:beta".into());
    let mut body = held.claims.object(&object).expect("held").clone();
    body.metadata.insert(
        "prose".into(),
        "the kiln stands in the yard behind the shed".into(),
    );
    apply(
        &mut held.claims,
        &ClaimEvent::ObjectRevised { object, body },
    );
    let bot = |held: &Memory, handle: &str| {
        held.claims
            .resolve(handle)
            .expect("the bot is there")
            .clone()
    };
    let (other, reader) = (bot(&held, "bot:alpha"), bot(&held, "bot:gamma"));
    let letters = [
        ("m1", &reader, "the kiln"),
        ("m2", &reader, "the flue"),
        ("m3", &reader, "the flue"),
        ("m4", &reader, "the flue"),
        ("m5", &reader, "the flue"),
        ("m6", &other, "the flue"),
    ];
    for (at, (id, to, body)) in letters.into_iter().enumerate() {
        let posted = MailEvent::MessagePosted(Box::new(Posted {
            message: MessageId(id.into()),
            sender: Sender::Object(other.clone()),
            recipient: to.clone(),
            subject: None,
            body: body.into(),
            in_reply_to: None,
            thread_root: MessageId(id.into()),
            supersedes: None,
            sent_at: jiff::Timestamp::from_second(at as i64).expect("an instant"),
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
        }));
        held.mail
            .apply_in_run(&posted, None)
            .expect("the message goes out");
    }
    let index = Index::default();
    let (words, _) = index.at(&held);
    let query = SearchQuery {
        mail: Some(MailReader::Bot {
            caller: EntityId("bot:gamma".into()),
            below: Default::default(),
            above: Default::default(),
        }),
        ..SearchQuery::text("kiln")
    };
    let page = words.page(&held, &query).expect("the search answers");
    let found: Vec<_> = page
        .hits
        .iter()
        .map(|hit| match &hit.found {
            Found::Page(thing) => thing.id.to_string(),
            Found::Letter(message) => message.id.to_string(),
            other => panic!("a page or a message: {other:?}"),
        })
        .collect();
    assert_eq!(found, ["thing:beta", "m1"], "{found:?}");
}
