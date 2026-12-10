//! **This file is a contract, not a story.** It measures the widest call of
//! each read verb against the one ceiling an answer is allowed, on a fixture
//! built to be hostile. The retelling below is the fixture's reason; the
//! assertions are sizes and counts, and a verb that starts passing the ceiling
//! fails here.
//!
//! "I kept notes all year, hundreds on the same few subjects, and a long report
//! comes in every day. When I ask my assistant for all of it, do I get it in
//! parts I can follow, with nothing lost and nothing twice?"
//!
//! The answer to "how big is an answer allowed to get" is the rest of this note.
//!
//! The client renders about 30,000 characters of an answer inline and nothing
//! past roughly 50,000. One ceiling, 28,000 characters, is the most any answer
//! is meant to carry, and a list fills against it in its own order rather than
//! being cut after the fact.
//!
//! The fixture here is hostile on purpose: a household's year of notes, big
//! enough that the widest call of each read verb would pass the ceiling if
//! nothing stopped it. A hundred and twenty crocks in the pantry, three hundred
//! notes about the pantry, ten sheds with long visit records, an oven whose
//! manual was pasted whole, fifty reports in the mailbox and ninety sittings. Each
//! case asks through the served surface, so what is measured is the answer a
//! client receives.

use serde_json::{Value, json};

use jojobot_domain::text::ANSWER_CEILING;

use super::dsl::{Session, Story};
use super::list_paging::{entry_text, texts};
use super::lists::{a_list_on_the_trip, add_entry};

#[tokio::test]
async fn a_list_of_five_reads_whole_with_nothing_left_out() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    for n in 1..=5 {
        add_entry(&s, "list:packing", &entry_text(n), None).await;
    }
    let read = s.call("recall", json!({"subject": "list:packing"})).await;
    assert_eq!(texts(&read), (1..=5).map(entry_text).collect::<Vec<_>>());
    assert!(
        read.json().get("not_shown").is_none(),
        "nothing was left out: {}",
        read.raw()
    );
}

#[tokio::test]
async fn an_offset_past_the_last_entry_says_nothing_is_left_to_read() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    for n in 1..=5 {
        add_entry(&s, "list:packing", &entry_text(n), None).await;
    }
    // Paired: an offset inside the list reads the entries from there on.
    let inside = s
        .call("recall", json!({"subject": "list:packing", "offset": 3}))
        .await;
    assert_eq!(texts(&inside), (4..=5).map(entry_text).collect::<Vec<_>>());
    assert!(inside.json().get("past_the_end").is_none());

    let past = s
        .call("recall", json!({"subject": "list:packing", "offset": 5}))
        .await;
    assert!(texts(&past).is_empty(), "no entry is left: {}", past.raw());
    assert!(
        past.json()["past_the_end"].is_string(),
        "an offset past the last entry says so: {}",
        past.raw()
    );
}

/// How many entities the world holds, how many facts mention the pantry, how
/// many facts sit on one subject and how many messages wait in one box.
const ENTITIES: usize = 120;
const MARKER_FACTS: usize = 300;
const FACTS_ON_ONE_SUBJECT: usize = 60;
const MESSAGES: usize = 50;
const PLACES: usize = 10;
/// How many runs otto has had, each with a focus near the longest a run keeps,
/// so `list_runs` at its widest has more to list than one answer holds.
const RUNS: usize = 90;

/// The two days an aged world is written on: every place is described whole in
/// the first, and one of its keys is rewritten in the second.
const AUGUST: &str = "2026-08-03";
const OCTOBER: &str = "2026-10-08";

/// The verbs whose widest call still passes the ceiling, each named for the
/// call that was measured. A later slice that makes one fit removes its line
/// here, and a verb that starts passing the ceiling without being added fails
/// the case that compares the two.
///
/// Listed in the order the table measures them, which is the order the case
/// compares. A record stored over the ceiling before writes were bounded is
/// still served whole, so recalling its subject passes the ceiling; no write can
/// make such a record any more.
const STILL_OVER: &[&str] = &["recall the subject holding a record over the ceiling"];

/// A slug of ten letters that depends on nothing but the index, spread far
/// enough apart that no two screen as near-misses of each other.
fn slug(i: usize) -> String {
    let mut state = (i as u64)
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (0..10)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (b'a' + ((state >> 33) % 26) as u8) as char
        })
        .collect()
}

/// A sentence of about `len` characters.
fn filler(len: usize, seed: usize) -> String {
    let words = [
        "kiln",
        "relined",
        "stack",
        "ledger",
        "invoice",
        "shipment",
        "manifest",
        "crate",
        "counted",
        "reconciled",
        "against",
        "the",
        "flue",
        "draft",
        "burner",
        "glaze",
    ];
    let mut out = String::new();
    let mut at = seed;
    while out.len() < len {
        out.push_str(words[at % words.len()]);
        out.push(' ');
        at = at.wrapping_mul(7).wrapping_add(3);
    }
    out
}

/// The world, and the two sessions the measuring needs.
struct World {
    _story: Story,
    otto: Session,
    sigma: Session,
    heavy: String,
    /// The machine holding one record written straight into the store, larger
    /// than any answer. The write guard refuses such a record today, so this is
    /// what a store holds from before the guard, and a read serves it whole.
    oversized: String,
    /// The address of every fact that mentions the pantry, read off the store
    /// as each was written, so the walk of a search has an oracle that is not
    /// the search.
    pantry_addresses: Vec<String>,
    /// The address of every fact on the heavy place, and the handle of every
    /// place, as the store reported them.
    heavy_addresses: Vec<String>,
    place_ids: Vec<String>,
    thing_ids: Vec<String>,
    /// The id and body of every message sent to otto, as the store reported
    /// them when each was posted.
    messages: Vec<(String, String)>,
    /// The same for the box sigma owns, which sigma's own post collects.
    sigma_messages: Vec<(String, String)>,
    /// The handle of each run otto holds, oldest first, as the boot that
    /// opened it was given it.
    run_sids: Vec<String>,
}

/// Reads a verb part by part, each part at the offset the one before named,
/// until one names none. Every part is held under the ceiling on the way.
async fn walk(who: &Session, verb: &str, mut args: Value, most_parts: usize) -> Vec<Value> {
    let mut bodies = Vec::new();
    let mut offset = 0u64;
    loop {
        args["offset"] = json!(offset);
        let part = who.call(verb, args.clone()).await;
        let parts = bodies.len() + 1;
        assert!(parts < most_parts, "the walk never ends");
        assert!(
            part.size() <= ANSWER_CEILING,
            "part {parts} is {} characters",
            part.size()
        );
        let body = part.json();
        let next = body["not_shown"]["offset"].as_u64();
        bodies.push(body);
        match next {
            Some(next) => offset = next,
            None => return bodies,
        }
    }
}

/// **A world too big to write through the served surface**, seeded in the
/// stores under the server and then served by a second server whose index is
/// built from them in one pass. What is measured afterwards is still the answer
/// a client receives from the served surface.
async fn hostile_world() -> World {
    world(false, true).await
}

/// **The same world with the boxes left as a fresh binary leaves them**: the
/// note jojobot mails each bot at a start is still `new`, beside the messages
/// the world posted.
async fn unhandled_notes_world() -> World {
    world(false, false).await
}

/// **The same world with the ten places written on two days.** Each place holds
/// a colour and a size from August, and in October its colour is rewritten, so
/// every place has one key older than the thing. The server is served on the
/// October day, which is the frame the stamps are read as days in.
async fn aged_hostile_world() -> World {
    world(true, true).await
}

async fn world(aged: bool, handle_the_notes: bool) -> World {
    use jojobot_domain::mailbox::{MailboxName, NewMessage};
    use jojobot_domain::memory::{EntityId, EntityKind, NewEntity, NewFact};

    let (first, clock) = if aged {
        let (story, hand) = Story::begin_on_a_store_clock_that_moves("bot:otto", AUGUST).await;
        (story, Some(hand))
    } else {
        (Story::begin("bot:otto").await, None)
    };
    let opening = first.session().await;
    opening.add("bot:sigma", "Sigma").await;
    opening.add("bot:gamma", "Gamma").await;

    let memory = first.writes();
    let today: jiff::civil::Date = "2026-10-01".parse().expect("a day");
    let mut handles = Vec::new();
    for i in 0..ENTITIES {
        let id = EntityId::new(EntityKind::THING, slug(i));
        memory
            .add_entity(NewEntity::new(
                id.clone(),
                format!("Crock {}", slug(i)),
                // **Where the thing came from, at the longest a source may be.** The write guard screens
                // names and aliases against every thing already held, which
                // is what makes a thing costly to add, and it does not screen
                // this. Entities that each carry a sentence reach the ceiling
                // with the things the world already has.
                filler(190, i),
            ))
            .await
            .expect("an entity lands");
        handles.push(id);
    }
    let mut pantry_addresses = Vec::new();
    for i in 0..MARKER_FACTS {
        let written = memory
            .capture(NewFact::about(
                handles[i % 40].clone(),
                format!("pantry observation {i}: {}", filler(900, i)),
                today,
            ))
            .await
            .expect("a fact lands");
        let jojobot_domain::memory::Guarded::Written(fact) = written else {
            panic!("a fact about a thing that exists lands");
        };
        pantry_addresses.push(fact.address().to_string());
    }
    // The places: a small kind with many facts apiece, one of them heavy. A kind
    // recall costs more than the answer grows, so the kind that carries the
    // facts is kept to ten.
    let mut place_ids: Vec<String> = Vec::new();
    let mut heavy_addresses: Vec<String> = Vec::new();
    let mut heavy = None;
    for p in 0..PLACES {
        let id = EntityId::new(EntityKind::PLACE, slug(10_000 + p));
        memory
            .add_entity(NewEntity::new(
                id.clone(),
                format!("Shed {}", slug(10_000 + p)),
                "user-named",
            ))
            .await
            .expect("a place lands");
        let (facts, length) = if p == 0 {
            (FACTS_ON_ONE_SUBJECT, 780)
        } else {
            (8, 500)
        };
        for i in 0..facts {
            let mut record = NewFact::about(
                id.clone(),
                format!("long record {i}: {}", filler(length, i + p)),
                today,
            );
            if aged && i == 0 {
                record.fields = [("colour", "green"), ("size", "large")]
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect();
                record.sets = record.fields.keys().cloned().collect();
            }
            let written = memory.capture(record).await.expect("a fact lands");
            let jojobot_domain::memory::Guarded::Written(fact) = written else {
                panic!("a fact about a place that exists lands");
            };
            if p == 0 {
                heavy_addresses.push(fact.address().to_string());
            }
        }
        if p == 0 {
            heavy = Some(id.clone());
        }
        place_ids.push(id.as_str().to_string());
    }
    let heavy = heavy.expect("a heavy place");
    if let Some(hand) = &clock {
        hand.stating(OCTOBER.parse().expect("a day"));
        for id in &place_ids {
            let mut repainted =
                NewFact::about(EntityId(id.clone()), "repainted".to_string(), today);
            repainted.fields = [("colour".to_string(), "blue".to_string())]
                .into_iter()
                .collect();
            repainted.sets = ["colour".to_string()].into_iter().collect();
            memory.capture(repainted).await.expect("a fact lands");
        }
    }
    let oversized = EntityId::new(EntityKind::MACHINE, slug(20_000));
    memory
        .add_entity(NewEntity::new(
            oversized.clone(),
            format!("Oven {}", slug(20_000)),
            "user-named",
        ))
        .await
        .expect("a machine lands");
    let mut huge = NewFact::about(
        oversized.clone(),
        "written before the guard".to_string(),
        today,
    );
    huge.details = Some(filler(ANSWER_CEILING + 2_000, 7));
    memory.capture(huge).await.expect("a record lands");
    let mail = first.mail_store();
    let mut messages = Vec::new();
    let mut sigma_messages = Vec::new();
    // Posting takes the sender's mail. A third bot fills sigma's box so both
    // measured boxes keep their reports new until the calls below take them.
    for (to, from, seed, kept) in [
        ("otto", "bot:sigma", 0, &mut messages),
        ("sigma", "bot:gamma", 1000, &mut sigma_messages),
    ] {
        for i in 0..MESSAGES {
            let body = filler(700, seed + i);
            let posted = mail
                .post_message(NewMessage {
                    mailbox: MailboxName(to.into()),
                    body: body.clone(),
                    subject: Some(format!("report {i}")),
                    sender: from.into(),
                    sent_at: jiff::Timestamp::now(),
                    in_reply_to: None,
                    sender_mail_waiting_at_send: None,
                    posted_by_session: None,
                    supersedes: None,
                })
                .await
                .expect("a message lands");
            let jojobot_domain::mailbox::Guarded::Written(message) = posted else {
                panic!("a message to a box that exists lands");
            };
            kept.push((message.id.as_str().to_string(), body));
        }
    }

    // Otto's runs: each opened beside the others and given a journal entry,
    // which is what makes a run exist, with a focus near the longest kept.
    // The world's own first run is otto's too, and the oldest.
    let mut run_sids = vec![opening.run().to_string()];
    for i in 0..RUNS {
        let run = first.as_bot("bot:otto").await;
        run_sids.push(run.run().to_string());
        run.call(
            "journal",
            json!({"entry": format!("sitting {i}"), "focus": filler(190, 3000 + i)}),
        )
        .await;
    }

    // **A box that keeps its note is an older bot's.** The story's bot is made by
    // add_entity, which tells it every note the build ships, so the record of that
    // is taken back underneath and the start below sends the note, as it does to a
    // bot an older build made.
    if !handle_the_notes {
        use jojobot_domain::memory::capacity::{ENGINE_RECORD, RELEASE_NOTES_RECORD};
        use jojobot_domain::memory::{FactPatch, FactStatus};
        let otto = EntityId("bot:otto".into());
        for fact in first.reads().recall(&otto).await.expect("otto reads") {
            if fact.fields.get(ENGINE_RECORD).map(String::as_str) == Some(RELEASE_NOTES_RECORD) {
                memory
                    .update_fact(
                        &fact.address(),
                        FactPatch {
                            status: Some(FactStatus::Archived),
                            ..Default::default()
                        },
                        &otto,
                    )
                    .await
                    .expect("the ledger is taken back");
            }
        }
    }
    let story = if aged {
        first.restarted_pretending_it_is(OCTOBER).await
    } else {
        first.restarted().await
    };
    // **The note jojobot leaves each bot at a start is handled before anything is
    // measured**, so the boxes hold the messages this world posted and nothing
    // else. A processed message is in no delivery and in neither count of the
    // box, which is what the cases below read. A world built with
    // `handle_the_notes` false keeps the note `new`, as a fresh binary does.
    if handle_the_notes {
        use jojobot_domain::mailbox::Acting;
        let mail = story.mail_store();
        for note in mail
            .sent_by(&[jojobot_mcp::release_notes::SYSTEM_SENDER])
            .await
            .expect("the system's mail reads")
        {
            mail.mark_processed(
                &note.id,
                &note.mailbox,
                Some("handled"),
                Acting::unnamed(jiff::Timestamp::now()),
            )
            .await
            .expect("the note is handled");
        }
        // The server holds its mail in memory, so it reads the board again.
    }
    let otto = story.as_bot("bot:otto").await;
    let sigma = story.as_bot("bot:sigma").await;
    World {
        _story: story,
        otto,
        sigma,
        heavy: heavy.as_str().to_string(),
        oversized: oversized.as_str().to_string(),
        pantry_addresses,
        heavy_addresses,
        place_ids,
        thing_ids: handles.iter().map(|id| id.as_str().to_string()).collect(),
        messages,
        sigma_messages,
        run_sids,
    }
}

/// Every read-shaped verb at its widest, with the characters it answered.
async fn widest_calls(world: &World) -> Vec<(&'static str, usize)> {
    let o = &world.otto;
    let mut measured = Vec::new();
    measured.push((
        "search at limit 1000",
        o.answer_size(
            "search",
            json!({"query": "pantry", "limit": 1000, "details": true}),
        )
        .await,
    ));
    measured.push((
        "recall one subject with its facts",
        o.answer_size(
            "recall",
            json!({"subject": world.heavy, "facts": true, "details": true}),
        )
        .await,
    ));
    // A record already in the store that no answer could carry is served whole.
    // The guard keeps new ones out; the upgrade gate lists the ones already held.
    measured.push((
        "recall the subject holding a record over the ceiling",
        o.answer_size(
            "recall",
            json!({"subject": world.oversized, "facts": true, "details": true}),
        )
        .await,
    ));
    measured.push((
        "recall every thing of a kind",
        o.answer_size("recall", json!({"kind": "thing"})).await,
    ));
    measured.push((
        "recall every place with its facts",
        o.answer_size(
            "recall",
            json!({"kind": "place", "facts": true, "details": true}),
        )
        .await,
    ));
    measured.push((
        "list_entities",
        o.answer_size("list_entities", json!({})).await,
    ));
    measured.push((
        "list_sent with bodies",
        world
            .sigma
            .answer_size("list_sent", json!({"include_bodies": true, "limit": 1000}))
            .await,
    ));
    // Sigma's post collects sigma's own full box, so otto's box stays whole for
    // the read below.
    measured.push((
        "post_message collecting a full box",
        world
            .sigma
            .answer_size(
                "post_message",
                json!({"to": "otto", "body": "reporting in", "subject": "done"}),
            )
            .await,
    ));
    measured.push((
        "read_mailbox, everything waiting",
        o.answer_size("read_mailbox", json!({})).await,
    ));
    measured.push((
        "list_runs",
        o.answer_size("list_runs", json!({"limit": 1000})).await,
    ));
    measured
}

/// "Whatever I ask my assistant for, how big can the answer get?"
///
/// **The widest call of each read verb against the one ceiling.** Prints the
/// table, so a run with `--nocapture` is the measurement, and asserts the two
/// things a ceiling is: the verbs this slice has made fit do fit, and the set
/// still over it is exactly the set written down in `STILL_OVER`.
#[tokio::test]
async fn the_widest_call_of_each_read_verb_against_the_one_ceiling() {
    let world = hostile_world().await;
    let measured = widest_calls(&world).await;

    eprintln!("ceiling {ANSWER_CEILING}");
    for (call, size) in &measured {
        let verdict = if *size > ANSWER_CEILING {
            "OVER"
        } else {
            "fits"
        };
        eprintln!("{size:>8}  {verdict:4}  {call}");
    }

    let over: Vec<&str> = measured
        .iter()
        .filter(|(_, size)| *size > ANSWER_CEILING)
        .map(|(call, _)| *call)
        .collect();
    assert_eq!(
        over, STILL_OVER,
        "the calls over the ceiling are not the calls written down as still over it"
    );
}

/// "Show me everything I noted about the pantry. Can I read all of it, in parts, with nothing twice?"
///
/// **Search at its widest fits under the ceiling, and walking on from where it
/// stops returns every hit exactly once.** Three hundred facts mention the
/// pantry, far more than fit in one answer. Each part, status bar included,
/// is under the ceiling; the offset each names reads the next; and the parts
/// together are exactly the facts that were written, which the store handed
/// back as each was written and which search did not produce.
#[tokio::test]
async fn search_at_its_widest_fits_and_walking_on_returns_every_hit_exactly_once() {
    let world = hostile_world().await;
    let mut seen: Vec<String> = Vec::new();
    let bodies = walk(
        &world.otto,
        "search",
        json!({"query": "pantry", "limit": 1000, "details": true}),
        100,
    )
    .await;
    let parts = bodies.len();
    for body in &bodies {
        for hit in body["results"].as_array().expect("a list of results") {
            assert_eq!(hit["hit"], "fact", "only facts mention the pantry: {hit}");
            seen.push(hit["address"].as_str().expect("an address").to_string());
        }
    }
    assert!(parts > 2, "the facts took several parts: {parts}");
    let mut walked = seen.clone();
    walked.sort();
    walked.dedup();
    assert_eq!(walked.len(), seen.len(), "no hit came back twice");
    let mut written = world.pantry_addresses.clone();
    written.sort();
    assert_eq!(
        walked, written,
        "every fact that was written, and nothing else"
    );
}

/// "I read my pantry notes forty at a time. Do the pages add up to all of them?"
///
/// **`limit` is a page and `offset` is where the next page starts.** Three
/// hundred facts read forty at a time come back as pages of at most forty: fewer
/// where forty would pass the ceiling, and a page cut short says so, naming how
/// many it left out and the offset that reads on. Together they are exactly the
/// facts that were written, each once. The real index answers, not a double.
#[tokio::test]
async fn pages_of_forty_walk_the_whole_ranking_once() {
    let world = hostile_world().await;
    let mut seen: Vec<String> = Vec::new();
    // Each page's size, and the remaining count when the ceiling cut it short.
    let mut pages: Vec<(usize, Option<u64>)> = Vec::new();
    let mut offset = 0u64;
    loop {
        let page = world
            .otto
            .call(
                "search",
                json!({"query": "pantry", "limit": 40, "details": true, "offset": offset}),
            )
            .await;
        assert!(page.size() <= ANSWER_CEILING, "{}", page.size());
        let body = page.json();
        let hits = body["results"].as_array().expect("a list of results");
        if hits.is_empty() {
            assert!(body["past_the_end"].is_string(), "{body}");
            break;
        }
        // A page near the end of the ranking was asked for fewer than forty,
        // because fewer than forty were left.
        let asked = 40.min(MARKER_FACTS - offset as usize);
        offset += hits.len() as u64;
        let remaining = body["not_shown"]["count"].as_u64();
        if let Some(left) = remaining {
            assert_eq!(
                left as usize + offset as usize,
                MARKER_FACTS,
                "the remaining count accounts for the whole ranking: {body}"
            );
            assert_eq!(
                body["not_shown"]["offset"], offset,
                "a cut page names where the next one starts: {body}"
            );
        }
        pages.push((hits.len(), remaining.filter(|_| hits.len() < asked)));
        seen.extend(
            hits.iter()
                .map(|h| h["address"].as_str().expect("an address").to_string()),
        );
        assert!(pages.len() < 50, "the walk never ends");
    }
    // A page holds forty unless the ceiling cut it, and a cut says so. "At most
    // forty" and a count of pages cannot tell this from pages of seven, which
    // tile the ranking just as well.
    let (last, full) = pages.split_last().expect("a walk has pages");
    for (n, cut) in full {
        assert!(
            *n == 40 || cut.is_some(),
            "a page short of forty that does not say it was cut: {pages:?}"
        );
    }
    assert!(last.0 <= 40, "the last page holds the rest: {pages:?}");
    assert!(
        pages.iter().any(|(_, cut)| cut.is_some()),
        "the world is big enough that the ceiling cuts a page, or the checks above \
         were never asked a question: {pages:?}"
    );
    assert_eq!(
        pages.iter().map(|(n, _)| n).sum::<usize>(),
        MARKER_FACTS,
        "the pages hold every fact: {pages:?}"
    );
    let mut walked = seen.clone();
    walked.sort();
    walked.dedup();
    assert_eq!(walked.len(), seen.len(), "no hit came back twice");
    let mut written = world.pantry_addresses.clone();
    written.sort();
    assert_eq!(
        walked, written,
        "every fact that was written, and nothing else"
    );
}

/// "Fifty reports are waiting for my assistant. Does it take all of them, and tell me which bodies I still have to ask for?"
///
/// **A box far past the ceiling is still delivered whole in count and under the
/// ceiling in size.** Every waiting message is taken, which the box counts
/// confirm from the other side. The answer carries the oldest bodies whole and
/// then leaves bodies out, each flagged, and names by id the messages that did
/// not fit even as an envelope. Nothing is lost: every message is accounted for
/// exactly once in the answer, and every body that was left out is whole when
/// asked for by id.
#[tokio::test]
async fn a_box_past_the_ceiling_is_taken_whole_and_the_answer_stays_under_it() {
    let world = hostile_world().await;
    let delivery = world.otto.call("read_mailbox", json!({})).await;
    assert!(delivery.size() <= ANSWER_CEILING, "{}", delivery.size());
    let body = delivery.json();

    let messages = body["messages"].as_array().expect("a list of messages");
    let whole: Vec<&Value> = messages.iter().filter(|m| m["body"].is_string()).collect();
    let flagged: Vec<&Value> = messages
        .iter()
        .filter(|m| m["body_elided"] == true)
        .collect();
    assert!(!whole.is_empty(), "the oldest bodies come whole");
    assert_eq!(
        whole.len() + flagged.len(),
        messages.len(),
        "a message is either whole or flagged, never both and never neither"
    );
    for left_out in &flagged {
        assert!(left_out["body"].is_null(), "{left_out}");
        assert!(left_out["body_bytes"].as_u64().is_some(), "{left_out}");
    }
    let named: Vec<String> = body["not_shown"]["ids"]
        .as_array()
        .map(|ids| {
            ids.iter()
                .map(|id| id.as_str().expect("an id").to_string())
                .collect()
        })
        .unwrap_or_default();
    assert!(
        flagged.len() + named.len() > 0,
        "fifty messages of seven hundred characters do not fit whole"
    );
    assert_eq!(
        body["not_shown"]["count"].as_u64().unwrap_or(0) as usize,
        named.len(),
        "{body}"
    );

    // Every message is in the answer exactly once, as itself or as an id.
    let mut accounted: Vec<String> = messages
        .iter()
        .map(|m| m["id"].as_str().expect("an id").to_string())
        .chain(named.iter().cloned())
        .collect();
    accounted.sort();
    let mut posted: Vec<String> = world.messages.iter().map(|(id, _)| id.clone()).collect();
    posted.sort();
    assert_eq!(accounted, posted, "no message lost, none twice");

    // Taken: the box counts say so from the other side.
    let counted = world
        .otto
        .call("read_mailbox", json!({"counts_only": true}))
        .await
        .json();
    assert_eq!(counted["counts"]["new"], 0, "{counted}");
    assert_eq!(counted["counts"]["read"], MESSAGES, "{counted}");

    // Reachable: each body that was left out is whole by id.
    for (id, expected) in &world.messages {
        let left_out = flagged.iter().any(|m| m["id"] == *id) || named.contains(id);
        if !left_out {
            continue;
        }
        let read = world
            .otto
            .call("read_message", json!({"message_id": id}))
            .await
            .json();
        // The store keeps a body without the trailing space the fixture ends on.
        assert_eq!(read["body"], expected.trim_end(), "{id}");
    }
}

/// "I start a fresh install and my box already holds a note from jojobot beside the reports. Does the delivery still fit?"
///
/// **A box measured exactly as a fresh binary leaves it, with the release notes
/// still `new`, is taken whole and the answer stays under the ceiling.** The
/// notes are messages in the box, as many as the system left, so the box holds
/// that many more than the reports the world posted. Each of them is carried or
/// named exactly once, and the box counts say all were taken.
#[tokio::test]
async fn a_box_holding_the_unhandled_release_note_is_taken_whole_under_the_ceiling() {
    let world = unhandled_notes_world().await;
    let notes = world
        ._story
        .mail_store()
        .sent_by(&[jojobot_mcp::release_notes::SYSTEM_SENDER])
        .await
        .expect("the system's mail reads")
        .into_iter()
        .filter(|note| note.mailbox.0 == "otto")
        .count();
    assert!(notes >= 1, "the system left otto its notes");

    let before = world
        .otto
        .call("read_mailbox", json!({"counts_only": true}))
        .await
        .json();
    assert_eq!(
        before["counts"]["new"],
        MESSAGES + notes,
        "the box holds the posted reports and the notes jojobot left: {before}"
    );

    let delivery = world.otto.call("read_mailbox", json!({})).await;
    assert!(delivery.size() <= ANSWER_CEILING, "{}", delivery.size());
    let body = delivery.json();

    let messages = body["messages"].as_array().expect("a list of messages");
    let named: Vec<String> = body["not_shown"]["ids"]
        .as_array()
        .map(|ids| {
            ids.iter()
                .map(|id| id.as_str().expect("an id").to_string())
                .collect()
        })
        .unwrap_or_default();
    let mut accounted: Vec<String> = messages
        .iter()
        .map(|m| m["id"].as_str().expect("an id").to_string())
        .chain(named.iter().cloned())
        .collect();
    accounted.sort();
    accounted.dedup();
    assert_eq!(
        accounted.len(),
        MESSAGES + notes,
        "every message, the notes too, is carried or named once: {body}"
    );
    let posted: Vec<&String> = world.messages.iter().map(|(id, _)| id).collect();
    for id in &posted {
        assert!(accounted.contains(id), "the posted report {id} is lost");
    }
    let counted = world
        .otto
        .call("read_mailbox", json!({"counts_only": true}))
        .await
        .json();
    assert_eq!(counted["counts"]["new"], 0, "{counted}");
    assert_eq!(counted["counts"]["read"], MESSAGES + notes, "{counted}");
}

/// "I send one short note while fifty reports wait. Does the reply bury my receipt?"
///
/// **A post that collects a box past the ceiling stays under it and takes
/// every message.** The delivery that rides on a post is the same delivery a
/// read makes, fitted in the room the post's own receipt leaves. Each message
/// is carried or named exactly once, the box counts say all were taken, and
/// every body left out is whole when asked for by id.
#[tokio::test]
async fn a_post_that_collects_a_box_past_the_ceiling_stays_under_it_and_takes_every_message() {
    let world = hostile_world().await;
    let posted = world
        .sigma
        .call(
            "post_message",
            json!({"to": "otto", "body": "reporting in", "subject": "done"}),
        )
        .await;
    assert!(posted.size() <= ANSWER_CEILING, "{}", posted.size());
    let body = posted.json();
    let mail = &body["your_mail"];

    let messages = mail["messages"].as_array().expect("a list of messages");
    let flagged: Vec<&Value> = messages
        .iter()
        .filter(|m| m["body_elided"] == true)
        .collect();
    let named: Vec<String> = mail["not_shown"]["ids"]
        .as_array()
        .map(|ids| {
            ids.iter()
                .map(|id| id.as_str().expect("an id").to_string())
                .collect()
        })
        .unwrap_or_default();
    assert!(
        flagged.len() + named.len() > 0,
        "fifty messages of seven hundred characters do not fit whole beside a receipt: {mail}"
    );

    let mut accounted: Vec<String> = messages
        .iter()
        .map(|m| m["id"].as_str().expect("an id").to_string())
        .chain(named.iter().cloned())
        .collect();
    accounted.sort();
    let mut waiting: Vec<String> = world
        .sigma_messages
        .iter()
        .map(|(id, _)| id.clone())
        .collect();
    waiting.sort();
    assert_eq!(accounted, waiting, "no message lost, none twice");

    let counted = world
        .sigma
        .call("read_mailbox", json!({"counts_only": true}))
        .await
        .json();
    assert_eq!(counted["counts"]["new"], 0, "{counted}");
    assert_eq!(counted["counts"]["read"], MESSAGES, "{counted}");

    for (id, expected) in &world.sigma_messages {
        let left_out = flagged.iter().any(|m| m["id"] == *id) || named.contains(id);
        if !left_out {
            continue;
        }
        let read = world
            .sigma
            .call("read_message", json!({"message_id": id}))
            .await
            .json();
        assert_eq!(read["body"], expected.trim_end(), "{id}");
    }
}

/// "Some bodies were left out of my last read. Does the next one tell me what I already took?"
///
/// **The next read names what was taken and not shown.** The messages the first
/// read left out are owed, so they come back named as leftovers, and none of
/// them is delivered a second time.
#[tokio::test]
async fn a_second_read_names_every_message_the_first_took() {
    let world = hostile_world().await;
    world.otto.call("read_mailbox", json!({})).await;
    let again = world.otto.call("read_mailbox", json!({})).await.json();
    assert_eq!(again["count"], 0, "nothing is fresh: {again}");
    assert_eq!(again["leftovers"]["count"], MESSAGES, "{again}");
}

/// "Show me everything my assistant knows about. Do I see each thing once?"
///
/// **A walk of `list_entities` returns each entity once under the ceiling.**
/// The things, each with a sentence of where it came from, and the people and
/// bots beside them are past the ceiling whole. Each part, status bar included, is under it, the offset each
/// part names reads the next, and the parts together are exactly the entities
/// the store lists as browsable, which the store's own port answers and the
/// verb did not produce.
#[tokio::test]
async fn a_walk_of_list_entities_returns_each_entity_once_under_the_ceiling() {
    let world = hostile_world().await;
    let mut seen: Vec<String> = Vec::new();
    let bodies = walk(&world.otto, "list_entities", json!({}), 100).await;
    let parts = bodies.len();
    for body in &bodies {
        let listed = body["entities"].as_array().expect("a list of entities");
        assert_eq!(body["count"], listed.len(), "{body}");
        for entity in listed {
            seen.push(entity["id"].as_str().expect("an id").to_string());
        }
    }
    assert!(parts > 1, "the entities took several parts: {parts}");
    let mut walked = seen.clone();
    walked.sort();
    walked.dedup();
    assert_eq!(walked.len(), seen.len(), "no entity came back twice");
    // The oracle is the served port's listing: a browse answers from the claims
    // State, and the store beneath may hold rows the State was not told of.
    let mut stored: Vec<String> = world
        ._story
        .reads()
        .list_entities(None)
        .await
        .expect("the store lists its entities")
        .into_iter()
        .filter(jojobot_domain::memory::Entity::browsable)
        .map(|entity| entity.id.as_str().to_string())
        .collect();
    stored.sort();
    assert_eq!(
        walked, stored,
        "every entity the store holds, and nothing else"
    );
}

/// "I asked for a page after the last one. Am I told, or shown an empty house?"
///
/// **An offset past the last entity says so** and carries nothing, so a caller
/// that overshot is told rather than shown an empty inventory.
#[tokio::test]
async fn an_offset_past_the_last_entity_says_it_is_past_the_end() {
    let world = hostile_world().await;
    let body = world
        .otto
        .call("list_entities", json!({"offset": 100_000}))
        .await
        .json();
    assert!(body["past_the_end"].is_string(), "{body}");
    assert_eq!(body["entities"].as_array().map(Vec::len), Some(0), "{body}");
    assert!(body.get("not_shown").is_none(), "{body}");
}

/// "I sent fifty reports. Can I see where every one of them got to?"
///
/// **A walk of `list_sent` returns each message once.** Fifty messages with
/// their bodies are far past the ceiling. Each part is under it, the offset
/// each part names reads the next, and the parts together are exactly the
/// messages that were sent.
#[tokio::test]
async fn a_walk_of_list_sent_returns_each_message_once_under_the_ceiling() {
    let world = hostile_world().await;
    let mut seen: Vec<String> = Vec::new();
    let bodies = walk(
        &world.sigma,
        "list_sent",
        json!({"include_bodies": true, "limit": 1000}),
        100,
    )
    .await;
    let parts = bodies.len();
    let mut left_out_by_the_last: Option<u64> = None;
    for body in &bodies {
        let ids: Vec<String> = body["messages"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|m| m["id"].as_str().expect("an id").to_string())
            .collect();
        assert!(!ids.is_empty(), "a part carries at least one message");
        if let Some(promised) = left_out_by_the_last {
            let from_here = ids.len() as u64 + body["not_shown"]["count"].as_u64().unwrap_or(0);
            assert_eq!(
                promised, from_here,
                "what was left out is what the rest return"
            );
        }
        seen.extend(ids);
        left_out_by_the_last = body["not_shown"]["count"].as_u64();
    }
    assert!(parts > 1, "the messages took several parts: {parts}");
    let mut walked = seen.clone();
    walked.sort();
    walked.dedup();
    assert_eq!(walked.len(), seen.len(), "no message came back twice");
    let mut sent: Vec<String> = world.messages.iter().map(|(id, _)| id.clone()).collect();
    sent.sort();
    assert_eq!(
        walked, sent,
        "every message that was sent, and nothing else"
    );
}

/// "How many sittings has my assistant had, and can I read the whole history?"
///
/// **A walk of `list_runs` returns each run once, newest first, under the
/// ceiling.** Otto has ninety runs, far more than one answer holds. Each part is
/// under it, the offset each names reads the next, and the parts together are
/// exactly the runs that were opened, which the boots handed back as each was
/// opened and which `list_runs` did not produce.
#[tokio::test]
async fn a_walk_of_list_runs_returns_each_run_once_under_the_ceiling() {
    let world = hostile_world().await;
    let mut seen: Vec<String> = Vec::new();
    let bodies = walk(&world.otto, "list_runs", json!({"limit": 1000}), 100).await;
    let parts = bodies.len();
    for body in &bodies {
        let sids: Vec<String> = body["runs"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|r| r["run"].as_str().expect("a run name").to_string())
            .collect();
        assert!(!sids.is_empty(), "a part carries at least one run");
        seen.extend(sids);
        if let Some(next) = body["not_shown"]["offset"].as_u64() {
            assert_eq!(next as usize, seen.len(), "the offset counts runs read");
        }
    }
    assert!(parts > 1, "the runs took several parts: {parts}");
    let mut opened = world.run_sids.clone();
    opened.reverse();
    assert_eq!(seen, opened, "every run that was opened, newest first");
}

/// "I wrote six long notes about the pantry, a page of detail each. Reading them
/// a page at a time, does a page ever run over the ceiling?"
///
/// **The room the rest of the answer takes is what decides how many long notes
/// a page carries, and this is the case that holds it.** The first page carries
/// one note, and a second would bring the answer past the ceiling by the room the
/// envelope takes: the notes are long enough that a fill which counted only the
/// notes would carry two. They are written through the surface, one fact each
/// with its detail, because the world above cannot show this. The returned hit
/// supplies the note's actual shape for the envelope measurement. The walk
/// returns every note once. A page that completes the collection can carry more
/// because it needs no continuation.
#[tokio::test]
async fn a_page_of_long_pantry_notes_stays_under_the_ceiling_and_the_walk_returns_each_note_once() {
    const PROBE_DETAIL: usize = 13_385;
    const NOTES: usize = 6;

    async fn pantry(detail: usize) -> (Story, Session, Vec<String>) {
        let (story, s) = Story::begin_with_session("bot:otto").await;
        s.add("thing:shelf", "The Shelf").await;
        let mut written = Vec::new();
        for i in 0..NOTES {
            let details: String = filler(detail + 80, i).chars().take(detail).collect();
            written.push(
                s.call(
                    "capture",
                    json!({
                        "subject": "thing:shelf",
                        "content": format!("pantry note {i:02}"),
                        "details": details,
                    }),
                )
                .await
                .field("address"),
            );
        }
        (story, s, written)
    }

    // A real first page supplies the record and continuation shapes. Leave
    // half its envelope outside the two records, so only their envelope is over.
    let (_probe_story, probe, _) = pantry(PROBE_DETAIL).await;
    let page = probe
        .call(
            "search",
            json!({"query": "pantry", "limit": 2, "details": true}),
        )
        .await;
    let body = page.json();
    let probe_hits = body["results"].as_array().expect("two probe notes");
    assert_eq!(probe_hits.len(), 2, "{body}");
    let bare_pair: usize = probe_hits
        .iter()
        .map(|hit| hit.to_string().chars().count())
        .sum();
    let envelope = page.size() - bare_pair;
    let note_detail = PROBE_DETAIL + (ANSWER_CEILING - bare_pair - envelope / 2) / 2;
    let (_story, s, mut written) = pantry(note_detail).await;

    let mut seen: Vec<String> = Vec::new();
    let bodies = walk(
        &s,
        "search",
        json!({"query": "pantry", "limit": 1000, "details": true}),
        20,
    )
    .await;
    for body in &bodies {
        for hit in body["results"].as_array().expect("a list of results") {
            seen.push(hit["address"].as_str().expect("an address").to_string());
        }
    }
    let first = &bodies[0];
    let hits = first["results"].as_array().expect("the first page's notes");
    assert_eq!(hits.len(), 1, "the first envelope leaves room for one note");
    let item_size = hits[0].to_string().chars().count();
    assert!(
        item_size * 2 < ANSWER_CEILING,
        "the notes alone fit twice: {item_size} characters each"
    );
    let mut pair = first.clone();
    pair["results"] = json!([hits[0].clone(), hits[0].clone()]);
    let pair_size = pair.to_string().chars().count();
    assert!(
        pair_size > ANSWER_CEILING,
        "two notes with the served envelope use {pair_size} characters"
    );
    let mut walked = seen.clone();
    walked.sort();
    walked.dedup();
    assert_eq!(walked.len(), seen.len(), "no note came back twice");
    written.sort();
    assert_eq!(walked, written, "every note that was written, and no other");
}

/// A real row whose two-fact page reaches the ceiling without an extra frame.
async fn two_facts_at_the_ceiling() -> (Story, Session, Session, Vec<String>) {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.call("read_mailbox", json!({})).await;
    s.add("bot:gamma", "Gamma").await;
    let sender = story.as_bot("bot:gamma").await;
    s.add("thing:alpha", "Alpha").await;
    let mut written = Vec::new();
    for n in 0..3 {
        written.push(
            s.call(
                "capture",
                json!({"subject": "thing:alpha", "content": format!("note {n}"),
                       "details": "k".repeat(5_000), "provenance": "testimony"}),
            )
            .await
            .field("address"),
        );
    }
    let args = json!({"subject": "thing:alpha", "facts": true, "details": true,
                      "limit": 2, "reship": true});
    s.call("recall", args.clone()).await;
    let quiet = s.call("recall", args.clone()).await;
    assert_eq!(
        quiet.json()["objects"][0]["facts"].as_array().map(Vec::len),
        Some(2)
    );
    assert!(quiet.json().get("status_bar").is_none(), "{}", quiet.raw());
    let room = ANSWER_CEILING - quiet.size();
    // Each alias has at most 200 characters. Quotes and commas cost three
    // characters per alias, except that the last one has no comma.
    let count = room.div_ceil(203);
    let text = room - (3 * count - 1);
    let aliases: Vec<String> = (0..count)
        .map(|n| {
            let len = text / count + usize::from(n < text % count);
            format!("{n:04} {}", "x".repeat(len - 5))
        })
        .collect();
    s.call(
        "update_entity",
        json!({"handle": "thing:alpha", "aliases": aliases}),
    )
    .await;
    let (quiet, quiet_size) = s.answer_and_size("recall", args).await;
    assert_eq!(
        quiet["objects"][0]["facts"].as_array().map(Vec::len),
        Some(2)
    );
    assert!(quiet.get("status_bar").is_none(), "{quiet}");
    assert!(quiet_size <= ANSWER_CEILING, "quiet page: {quiet_size}");
    assert!(
        quiet_size >= ANSWER_CEILING - 1,
        "quiet page is not at the boundary: {quiet_size}"
    );
    (story, s, sender, written)
}

/// A page that fits without waiting mail must still fit when its bar is present.
#[tokio::test]
async fn s6_recall_cut_facts_counts_waiting_mail_inside_the_ceiling() {
    let (_story, s, sender, mut written) = two_facts_at_the_ceiling().await;
    sender
        .call(
            "post_message",
            json!({"to": "otto", "body": "the shipment landed"}),
        )
        .await;

    let (waiting, waiting_size) = s
        .answer_and_size(
            "recall",
            json!({"subject": "thing:alpha", "facts": true, "details": true, "reship": true}),
        )
        .await;
    assert_eq!(waiting["status_bar"]["mail_waiting"], 1, "{waiting}");
    assert!(
        waiting_size <= ANSWER_CEILING,
        "a cut recall with waiting mail served {waiting_size} characters"
    );
    let bodies = walk(
        &s,
        "recall",
        json!({"subject": "thing:alpha", "facts": true, "details": true, "reship": true}),
        5,
    )
    .await;
    let mut seen = Vec::new();
    for body in &bodies {
        assert_eq!(body["status_bar"]["mail_waiting"], 1, "{body}");
        assert!(body.get("over_budget").is_none(), "{body}");
        let facts = body["objects"][0]["facts"].as_array().expect("facts");
        assert!(!facts.is_empty(), "a page makes progress");
        seen.extend(
            facts
                .iter()
                .map(|fact| fact["address"].as_str().unwrap().to_owned()),
        );
    }
    assert!(bodies.len() > 1, "the facts were cut");
    seen.sort();
    written.sort();
    assert_eq!(seen, written, "every fact is returned once");
}

#[tokio::test]
async fn s6_recall_cut_facts_counts_held_changed_inside_the_ceiling() {
    let (_story, s, other, _) = two_facts_at_the_ceiling().await;
    s.add("thing:beta", "Beta").await;
    s.call("recall", json!({"subject": "thing:beta", "facts": true}))
        .await;
    let added = other.call("capture", json!({
        "subject": "thing:beta", "content": "the shipment landed", "provenance": "testimony",
    })).await.field("address");
    let (body, size) = s
        .answer_and_size(
            "recall",
            json!({
                "subject": "thing:alpha", "facts": true, "details": true, "reship": true,
            }),
        )
        .await;
    assert!(
        body["held_changed"]
            .as_array()
            .is_some_and(|notices| notices.iter().any(|notice| {
                notice["handle"] == "thing:beta" && notice["claims_new"] == json!([added])
            })),
        "{body}"
    );
    assert!(
        size <= ANSWER_CEILING,
        "a cut recall with held news served {size} characters"
    );
    assert!(body.get("over_budget").is_none(), "{body}");
}

#[tokio::test]
async fn s6_recall_cut_facts_counts_argument_name_teaching_inside_the_ceiling() {
    let (_story, s, _, _) = two_facts_at_the_ceiling().await;
    let args = json!({"handle": "thing:alpha", "facts": true, "details": true, "reship": true});
    let (body, size) = s.answer_and_size("recall", args.clone()).await;
    assert!(
        body["teaching"].as_array().is_some_and(|notes| notes
            .iter()
            .any(|note| { note.as_str().is_some_and(|line| line.contains("subject")) })),
        "{body}"
    );
    assert!(
        size <= ANSWER_CEILING,
        "a cut recall with argument teaching served {size} characters"
    );
    let (again, size) = s.answer_and_size("recall", args).await;
    assert!(size <= ANSWER_CEILING, "the repeat served {size}");
    assert!(again.get("teaching").is_none(), "{again}");
}

#[tokio::test]
async fn s6_recall_cut_facts_counts_a_dropped_claims_note_inside_the_ceiling() {
    let (_story, s, _, _) = two_facts_at_the_ceiling().await;
    s.call(
        "capture",
        json!({"subject": "bot:otto", "content": "Use the small note budget",
        "sets": {"setting_token_saving": "on"}, "provenance": "testimony"}),
    )
    .await;
    s.call("start_here", json!({"compacted": true, "brief": true}))
        .await;
    let (body, size) = s
        .answer_and_size(
            "recall",
            json!({
                "subject": "thing:alpha", "facts": true, "details": true, "reship": true,
            }),
        )
        .await;
    assert!(
        body["left_out"].to_string().contains("claims_note"),
        "{body}"
    );
    assert!(body.get("teaching").is_none(), "{body}");
    assert!(
        size <= ANSWER_CEILING,
        "a cut recall with an omitted claim note served {size} characters"
    );
}

async fn hold_five_subjects(s: &Session) -> [&'static str; 5] {
    let people = [
        ("person:homer", "Homer"),
        ("person:marge", "Marge"),
        ("person:bart", "Bart"),
        ("person:lisa", "Lisa"),
        ("person:maggie", "Maggie"),
    ];
    for (handle, name) in people {
        if handle == "person:maggie" {
            s.add_over_the_screen(handle, name).await;
        } else {
            s.add(handle, name).await;
        }
        s.call("recall", json!({"subject": handle, "facts": true}))
            .await;
    }
    people.map(|(handle, _)| handle)
}

async fn change_the_held_subjects(sender: &Session, people: &[&str]) {
    for handle in people {
        for n in 0..12 {
            sender
                .call(
                    "capture",
                    json!({"subject": handle,
                "content": format!("shipment note {n}"), "provenance": "testimony"}),
                )
                .await;
        }
    }
}

fn assert_five_changed_subjects(body: &Value, people: &[&str]) {
    let changed = body["held_changed"].as_array().expect("held news");
    assert_eq!(changed.len(), people.len(), "{body}");
    for handle in people {
        assert!(
            changed.iter().any(|notice| notice["handle"] == *handle
                && notice["claims_new"].as_array().map(Vec::len) == Some(12)),
            "{body}"
        );
    }
}

/// An oversize first object is cut against the same finish as the browse page.
#[tokio::test]
async fn s6_recall_finished_browse_cuts_the_first_object_with_held_news() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let sender = story.as_bot("bot:gamma").await;
    s.add("thing:alpha", "Alpha").await;
    s.add("thing:omega", "Omega").await;
    for n in 0..80 {
        s.call(
            "capture",
            json!({"subject": "thing:alpha", "content": format!("note {n}"),
            "details": "k".repeat(500), "provenance": "testimony"}),
        )
        .await;
    }
    let people = hold_five_subjects(&s).await;
    let args = json!({"kind": "thing", "facts": true, "details": true, "reship": true});
    s.call("recall", args.clone()).await;
    let quiet = s.call("recall", args.clone()).await;
    assert_eq!(
        quiet.json()["objects"][0]["id"],
        "thing:alpha",
        "{}",
        quiet.raw()
    );
    assert!(
        quiet.json()["objects"][0]["facts_not_shown"]["count"]
            .as_u64()
            .unwrap_or(0)
            > 0
    );
    assert!(
        quiet.size() >= ANSWER_CEILING - 1_000,
        "quiet browse: {}",
        quiet.size()
    );
    assert!(
        quiet.size() <= ANSWER_CEILING,
        "quiet browse: {}",
        quiet.size()
    );
    change_the_held_subjects(&sender, &people).await;
    let (body, size) = s.answer_and_size("recall", args).await;
    assert_five_changed_subjects(&body, &people);
    assert_eq!(body["objects"][0]["id"], "thing:alpha", "{body}");
    assert!(
        body["objects"][0]["facts_not_shown"]["count"]
            .as_u64()
            .unwrap_or(0)
            > 0
    );
    assert!(
        body["not_shown"]["count"].as_u64().unwrap_or(0) > 0,
        "{body}"
    );
    assert!(
        size <= ANSWER_CEILING,
        "a cut browse with held news served {size} characters"
    );
    assert!(body.get("over_budget").is_none(), "{body}");
}

/// Run history has its own inner cut, before the final object page is selected.
#[tokio::test]
async fn s6_recall_finished_history_cuts_wordings_with_held_news() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let sender = story.as_bot("bot:gamma").await;
    s.call(
        "journal",
        json!({"entry": "k".repeat(1_000), "focus": "reading the shipment"}),
    )
    .await;
    for n in 1..40 {
        s.call(
            "amend_journal",
            json!({"entry": format!("{n:02} {}", "k".repeat(1_000))}),
        )
        .await;
    }
    let people = hold_five_subjects(&s).await;
    let args = json!({"subject": format!("session:{}", s.run()),
        "history": "journal", "history_most": 100, "reship": true});
    s.call("recall", args.clone()).await;
    let quiet = s.call("recall", args.clone()).await;
    assert!(
        quiet.size() >= ANSWER_CEILING - 1_500,
        "quiet history: {}",
        quiet.size()
    );
    assert!(
        quiet.size() <= ANSWER_CEILING,
        "quiet history: {}",
        quiet.size()
    );
    let quiet_history = quiet.json()["objects"][0]["history"].clone();
    let quiet_shown = quiet_history["shown"].as_u64().expect("shown");
    let total = quiet_history["count"]
        .as_u64()
        .expect("the full history count");
    // Repeated writes also amend automatic beats; the manual entry has 40 wordings.
    assert!(
        quiet_history["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| {
                entry["count"] == 40
                    && entry["wordings"].as_array().unwrap().iter().any(|wording| {
                        wording["text"]
                            .as_str()
                            .is_some_and(|text| text.starts_with("39 "))
                    })
            }),
        "{quiet_history}"
    );
    assert!(quiet_shown > 0 && quiet_shown < total);
    change_the_held_subjects(&sender, &people).await;
    let (body, size) = s.answer_and_size("recall", args).await;
    assert_five_changed_subjects(&body, &people);
    assert!(
        size <= ANSWER_CEILING,
        "a run history with held news served {size} characters"
    );
    let history = &body["objects"][0]["history"];
    let shown = history["shown"].as_u64().expect("shown");
    assert!(shown > 0 && shown < quiet_shown, "{history}");
    assert_eq!(history["count"].as_u64(), Some(total));
    assert_eq!(history["not_shown"]["count"].as_u64(), Some(total - shown));
    assert!(body.get("over_budget").is_none(), "{body}");
}

/// "I wrote sixty long visit notes about the big shed. Do they all arrive?"
///
/// **One subject with far more facts than fit comes back in parts that each fit
/// the ceiling, and walking on returns every fact once.** The heavy place holds
/// sixty long records, far past the ceiling. The offset names how many of its
/// facts have been read, the count each part states is what the later parts
/// return, and the facts together are exactly those the store reported.
#[tokio::test]
async fn a_subject_past_the_ceiling_is_read_in_parts_that_return_each_fact_once() {
    let world = hostile_world().await;
    let mut seen: Vec<String> = Vec::new();
    let bodies = walk(
        &world.otto,
        "recall",
        json!({"subject": world.heavy, "facts": true, "details": true}),
        100,
    )
    .await;
    let parts = bodies.len();
    let mut left_out_by_the_last: Option<u64> = None;
    for body in &bodies {
        assert_eq!(body["count"], 1, "one subject is one object: {body}");
        let addresses: Vec<String> = body["objects"][0]["facts"]
            .as_array()
            .expect("the facts")
            .iter()
            .map(|f| f["address"].as_str().expect("an address").to_string())
            .collect();
        assert!(!addresses.is_empty(), "a part carries at least one fact");
        if let Some(promised) = left_out_by_the_last {
            let from_here =
                addresses.len() as u64 + body["not_shown"]["count"].as_u64().unwrap_or(0);
            assert_eq!(
                promised, from_here,
                "what was left out is what the rest return"
            );
        }
        seen.extend(addresses);
        left_out_by_the_last = body["not_shown"]["count"].as_u64();
    }
    assert!(parts > 1, "the facts took several parts: {parts}");
    let mut walked = seen.clone();
    walked.sort();
    walked.dedup();
    assert_eq!(walked.len(), seen.len(), "no fact came back twice");
    let mut written = world.heavy_addresses.clone();
    written.sort();
    assert_eq!(
        walked, written,
        "every fact that was written, and nothing else"
    );
}

/// "Show me all my sheds, with their notes. Does any shed go missing?"
///
/// **A kind past the ceiling is read in parts, and walking on returns every
/// thing once.** The places carry facts and one of them alone is past the
/// ceiling, so its facts are cut where it stands and the answer names the call
/// that reads them; the other places come whole in the parts around it. The
/// objects of all the parts are exactly the places that were written.
#[tokio::test]
async fn a_kind_past_the_ceiling_is_read_in_parts_that_return_each_thing_once() {
    let world = hostile_world().await;
    let mut seen: Vec<String> = Vec::new();
    let mut cut: Vec<String> = Vec::new();
    let bodies = walk(
        &world.otto,
        "recall",
        json!({"kind": "place", "facts": true, "details": true}),
        100,
    )
    .await;
    let parts = bodies.len();
    let mut left_out_by_the_last: Option<u64> = None;
    for body in &bodies {
        let objects = body["objects"].as_array().expect("objects");
        assert!(!objects.is_empty(), "a part carries at least one object");
        assert_eq!(body["count"], objects.len(), "{body}");
        for object in objects {
            seen.push(object["id"].as_str().expect("an id").to_string());
            if object["facts_not_shown"].is_object() {
                cut.push(object["id"].as_str().expect("an id").to_string());
                // Every fact is accounted for: carried, or counted as left out.
                let carried = object["facts"].as_array().expect("facts").len();
                let left_out = object["facts_not_shown"]["count"]
                    .as_u64()
                    .expect("a count");
                assert_eq!(
                    carried as u64 + left_out,
                    FACTS_ON_ONE_SUBJECT as u64,
                    "{object}"
                );
                // …and the answer names the call that reads them: this place alone.
                assert!(
                    object["facts_not_shown"]["how_to_proceed"]
                        .as_str()
                        .expect("a way on")
                        .contains(&world.heavy),
                    "{object}"
                );
            }
        }
        if let Some(promised) = left_out_by_the_last {
            let from_here = objects.len() as u64 + body["not_shown"]["count"].as_u64().unwrap_or(0);
            assert_eq!(
                promised, from_here,
                "what was left out is what the rest return"
            );
        }
        left_out_by_the_last = body["not_shown"]["count"].as_u64();
    }
    assert!(parts > 1, "the places took several parts: {parts}");
    let mut walked = seen.clone();
    walked.sort();
    walked.dedup();
    assert_eq!(walked.len(), seen.len(), "no place came back twice");
    let mut written = world.place_ids.clone();
    written.sort();
    assert_eq!(
        walked, written,
        "every place that was written, and nothing else"
    );
    assert_eq!(
        cut,
        vec![world.heavy.clone()],
        "only the heavy place had its facts cut, and said so"
    );
}

/// "Show me all my crocks. Does any crock go missing?"
///
/// **A kind whose objects carry no facts is filled the same way.** A hundred and
/// twenty things are past the ceiling by their fields alone, so the parts are
/// whole objects, the count each states is what the later parts return, and the
/// things together are exactly those that were written.
#[tokio::test]
async fn a_kind_without_facts_past_the_ceiling_is_read_in_parts_too() {
    let world = hostile_world().await;
    let mut seen: Vec<String> = Vec::new();
    let bodies = walk(&world.otto, "recall", json!({"kind": "thing"}), 100).await;
    let parts = bodies.len();
    let mut left_out_by_the_last: Option<u64> = None;
    for body in &bodies {
        let objects = body["objects"].as_array().expect("objects");
        assert!(!objects.is_empty(), "a part carries at least one object");
        if let Some(promised) = left_out_by_the_last {
            let from_here = objects.len() as u64 + body["not_shown"]["count"].as_u64().unwrap_or(0);
            assert_eq!(
                promised, from_here,
                "what was left out is what the rest return"
            );
        }
        seen.extend(
            objects
                .iter()
                .map(|o| o["id"].as_str().expect("an id").to_string()),
        );
        left_out_by_the_last = body["not_shown"]["count"].as_u64();
    }
    assert!(parts > 1, "the things took several parts: {parts}");
    let mut walked = seen.clone();
    walked.sort();
    walked.dedup();
    assert_eq!(walked.len(), seen.len(), "no thing came back twice");
    let mut written = world.thing_ids.clone();
    written.sort();
    assert_eq!(
        walked, written,
        "every thing that was written, and nothing else"
    );
}

/// "How old is what I know about each shed?"
///
/// **A kind of places whose keys are different ages is read in parts that all
/// fit, and every place says how old it is.** Ten places are written on two
/// days: colour and size in August, colour again in October. Every object of
/// every part carries the October day it was last learned about and the August
/// day of its size, which is the one key older than the thing, and every part,
/// those fields included, is under the ceiling. The places walked are exactly
/// the places written, so the days were not bought by dropping an object.
#[tokio::test]
async fn a_kind_of_places_of_different_ages_says_each_ones_age_under_the_ceiling() {
    let world = aged_hostile_world().await;
    let mut seen: Vec<String> = Vec::new();
    let bodies = walk(
        &world.otto,
        "recall",
        json!({"kind": "place", "facts": true, "details": true}),
        100,
    )
    .await;
    let parts = bodies.len();
    for body in &bodies {
        for object in body["objects"].as_array().expect("objects") {
            assert_eq!(object["as_of"], OCTOBER, "{object}");
            assert_eq!(
                object["fields_as_of"],
                json!({"size": AUGUST}),
                "only the size is older than the place: {object}"
            );
            seen.push(object["id"].as_str().expect("an id").to_string());
        }
    }
    assert!(parts > 1, "the places took several parts: {parts}");
    seen.sort();
    let mut written = world.place_ids.clone();
    written.sort();
    assert_eq!(seen, written, "every place that was written, once");
}

/// "I pasted the oven manual in whole. Do I get it whole, and does the pointer promise only what is true?"
///
/// **One fact larger than the ceiling is served whole, and the pointer that
/// sends a caller to it does not promise otherwise.** A place whose one fact is
/// past the ceiling cannot fit in a part of a kind recall, so its facts are cut
/// and `facts_not_shown` names the call that reads them. That call returns the
/// fact whole, over the ceiling, because a fact is never cut mid-record. The
/// pointer says so; a sentence promising parts that fit would be false for
/// exactly the fact that triggers it.
#[tokio::test]
async fn a_fact_larger_than_the_ceiling_is_served_whole_and_the_pointer_says_so() {
    use jojobot_domain::memory::{EntityId, EntityKind, Guarded, NewEntity, NewFact};

    let first = Story::begin("bot:otto").await;
    let memory = first.writes();
    let today: jiff::civil::Date = "2026-10-01".parse().expect("a day");
    let huge = filler(ANSWER_CEILING + 5_000, 3);
    let mut written_len = 0;
    let mut place_ids: Vec<String> = Vec::new();
    for (p, size) in [(0usize, huge.len()), (1, 200)] {
        let id = EntityId::new(EntityKind::PLACE, slug(20_000 + p));
        let added = memory
            .add_entity(NewEntity::new(
                id.clone(),
                format!("Shed {}", slug(20_000 + p)),
                "user-named",
            ))
            .await;
        assert!(
            matches!(added, Ok(Guarded::Written(_))),
            "a place lands: {added:?}"
        );
        let mut fact = NewFact::about(id.clone(), format!("record {p}"), today);
        fact.details = Some(filler(size, p));
        let outcome = memory.capture(fact).await;
        let Ok(Guarded::Written(fact)) = outcome else {
            panic!("a fact about a place that exists lands: {outcome:?}");
        };
        if p == 0 {
            written_len = fact.details.as_deref().map_or(0, str::len);
        }
        place_ids.push(id.as_str().to_string());
    }
    assert!(
        written_len > ANSWER_CEILING,
        "the store kept the fact whole: {written_len}"
    );
    let story = first.restarted().await;
    let otto = story.as_bot("bot:otto").await;
    let heavy = place_ids[0].clone();

    // The kind recall cuts the heavy place's facts where it stands and says where
    // to read them.
    let mut pointer: Option<Value> = None;
    let mut offset = 0u64;
    for _ in 0..5 {
        let part = otto
            .call(
                "recall",
                json!({"kind": "place", "facts": true, "details": true, "offset": offset}),
            )
            .await;
        assert!(part.size() <= ANSWER_CEILING, "{}", part.size());
        let body = part.json();
        for object in body["objects"].as_array().expect("objects") {
            if object["facts_not_shown"].is_object() {
                assert_eq!(object["id"], heavy.as_str(), "{object}");
                pointer = Some(object["facts_not_shown"].clone());
            }
        }
        match body["not_shown"]["offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    let pointer = pointer.expect("the heavy place had its facts cut and said so");

    // Read alone, the one fact comes back whole and over the ceiling.
    let (body, size) = otto
        .answer_and_size(
            "recall",
            json!({"subject": heavy, "facts": true, "details": true}),
        )
        .await;
    assert!(
        size > ANSWER_CEILING,
        "a fact is never cut mid-record: {size}"
    );
    let facts = body["objects"][0]["facts"].as_array().expect("the facts");
    assert_eq!(facts.len(), 1, "one fact, not cut to none: {size}");
    assert_eq!(
        facts[0]["details"].as_str().map(str::len),
        Some(written_len),
        "the fact came back whole"
    );
    assert!(body.get("not_shown").is_none(), "nothing left to read on");

    // And the pointer says it: this is the one word the old sentence lacked.
    let said = pointer["how_to_proceed"].as_str().expect("a way on");
    assert!(said.contains(&heavy), "it names the place: {said}");
    assert!(
        said.contains("whole"),
        "it says the fact comes back whole: {said}"
    );
}

/// A handle slug that sorts nowhere near the order the story asks for, so the
/// order under test cannot be the handles' own.
fn scattered_slug(i: usize) -> String {
    let mut state = (i as u64)
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (0..10)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (b'a' + ((state >> 33) % 26) as u8) as char
        })
        .collect()
}

/// **An order is held across the cut of an answer.** More things than one window
/// holds are ordered by a declared number, the answer names the offset that reads
/// on, and the pages read one after the other are the whole order: no thing
/// twice, none lost, and none out of place at the seam.
#[tokio::test]
async fn an_order_holds_across_the_pages_of_an_answer() {
    const THINGS: usize = 45;
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-10-09", None).await;
    s.call(
        "declare_type",
        json!({"name": "board", "fields": [{"key": "rank", "holds": "number"}]}),
    )
    .await;
    // Rank runs 1..=THINGS in a scrambled creation order, and every thing carries
    // enough that one answer cannot hold them all.
    let padding = "x".repeat(1_100);
    let mut by_rank: Vec<(usize, String)> = Vec::new();
    for i in 0..THINGS {
        let handle = format!("thing:{}", scattered_slug(i));
        let rank = (i * 17) % THINGS + 1;
        s.add(&handle, &scattered_slug(i + 1_000)).await;
        s.call(
            "capture",
            json!({"subject": handle, "content": "ranked", "provenance": "testimony",
                   "sets": {"rank": rank.to_string(), "padding": padding}}),
        )
        .await;
        by_rank.push((rank, handle));
    }
    by_rank.sort();
    let expected: Vec<String> = by_rank.into_iter().map(|(_, handle)| handle).collect();

    let mut seen: Vec<String> = Vec::new();
    let mut pages = 0;
    let mut offset = 0u64;
    loop {
        let page = s
            .call(
                "recall",
                json!({"kind": "thing", "order": {"key": "rank", "direction": "ascending"},
                       "offset": offset}),
            )
            .await;
        pages += 1;
        seen.extend(page.ids());
        match page.json()["not_shown"]["offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
        assert!(pages < 20, "the pages never end: {}", page.raw());
    }
    assert!(
        pages >= 2,
        "one window must not hold them all: {pages} page"
    );
    assert_eq!(seen, expected, "the order held across {pages} pages");
}
