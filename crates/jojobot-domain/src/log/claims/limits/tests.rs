use crate::testing::*;
use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::date;

use super::super::prepare::{CaptureRequest, ClaimSize, Door, Measures, Route, prepare};
use super::super::tests::{
    archived, body, claim, created, moment, object, record, replay, under, write,
};
use super::super::{ClaimEvent, ObjectBody, tried};
use crate::actor::Actor;
use crate::log::RecordId;
use crate::memory::{
    Edge, EdgeShape, EntityId, FactAddress, FactId, FactPatch, Provenance, capacity, review,
};

fn bot() -> Vec<ClaimEvent> {
    vec![
        ClaimEvent::ObjectCreated {
            object: object("bot:alpha"),
            body: ObjectBody {
                ..body("bot", "Alpha")
            },
        },
        ClaimEvent::AddressBound {
            object: object("bot:alpha"),
            address: "bot:alpha".to_string(),
        },
    ]
}

fn starred(id: &str, label: &str) -> Vec<ClaimEvent> {
    vec![
        created(id, claim(label, "bot:alpha", id, 3)),
        write(id, "bot:alpha", "starred", 1, "true"),
    ]
}

/// The labels of the rules that hold a seat, in the order the star room gives.
fn labels(events: &[ClaimEvent]) -> Vec<String> {
    let state = replay(events);
    let room = state.star_room(&object("bot:alpha")).expect("a bot");
    let label = |rule| state.fact(rule).expect("a held rule").id.0;
    room.live.iter().map(label).collect()
}

/// **Which records of a bot hold a seat**, one row for each way a record does
/// not.
#[test]
fn a_starred_rule_holds_a_seat_unless_it_is_something_else() {
    let thought = claim("f4", "bot:alpha", "thought", 3).with_edge(Some((
        EdgeShape::Connection.to_string(),
        object("bot:alpha"),
    )));
    let events = [
        bot(),
        starred("r1", "f1"),
        starred("r2", "f2"),
        // written without the star
        vec![
            created("r3", claim("f3", "bot:alpha", "r3", 3)),
            write("r3", "bot:alpha", "starred", 1, "false"),
        ],
        // a thought is not a rule
        vec![
            created("r4", thought),
            write("r4", "bot:alpha", "starred", 1, "true"),
        ],
        // bookkeeping is not a rule
        vec![
            created("r5", claim("f5", "bot:alpha", "mark", 3)),
            write("r5", "bot:alpha", "starred", 1, "true"),
            write("r5", "bot:alpha", "review_mark", 1, "x"),
        ],
        // a taken-back rule holds nothing
        starred("r6", "f6"),
        vec![archived("r6", "f6", "bot:alpha")],
        // an unstarred rule
        vec![created("r7", claim("f7", "bot:alpha", "plain", 3))],
    ]
    .concat();
    assert_eq!(labels(&events), vec!["f1", "f2"]);
}

/// **The oldest comes first**: the number of the label breaks a tie, as a
/// number and not as text.
#[test]
fn the_rules_come_oldest_first_and_the_label_number_breaks_a_tie() {
    let events = [
        bot(),
        starred("r10", "f10"),
        starred("r9", "f9"),
        starred("r2", "f2"),
    ]
    .concat();
    assert_eq!(labels(&events), vec!["f2", "f9", "f10"]);
}

/// A starred rule whose record the store stamped at the given moment.
fn stamped(id: &str, label: &str, at: &str) -> Vec<ClaimEvent> {
    vec![
        created(
            id,
            claim(label, "bot:alpha", id, 3).with_inserted_at(Some(moment(at))),
        ),
        write(id, "bot:alpha", "starred", 1, "true"),
    ]
}

/// A capture of `fact` by the operator, of a size that fits an answer.
fn asked(fact: &crate::memory::NewFact, record: &str) -> CaptureRequest {
    let door = Door {
        actor: Actor::Operator,
        measures: Measures {
            claim: Some(ClaimSize {
                size: 1,
                room: 100,
                row: None,
            }),
        },
        runs: BTreeMap::new(),
        run: None,
        aged_before: None,
        creating: false,
    };
    CaptureRequest::of_fact(fact, RecordId(record.to_string()), Route::Verb, door)
}

/// **The events a starred rule is admitted as**, prepared at `at` over the State
/// `before` makes: the rule goes through [`prepare`] as a capture does, not
/// through a helper that builds the claim by hand.
fn prepared(before: &[ClaimEvent], record: &str, at: &str) -> Vec<ClaimEvent> {
    let mut fact = build_new_fact(
        EntityId("bot:alpha".to_string()),
        "a rule just prepared",
        date(2026, 4, 19),
    );
    fact.fields = BTreeMap::from([("starred".to_string(), "true".to_string())]);
    fact.sets = BTreeSet::from(["starred".to_string()]);
    let mut request = asked(&fact, record);
    request.draft.moment = Some(moment(at));
    let mut state = replay(before);
    super::super::tests::declare_shipped_kinds(&mut state);
    prepare(&state, &[], &request).expect("the rule is admitted")
}

/// **A rule being prepared takes its moment when it is prepared**, so it is the
/// newest rule there is: it comes after every stamped rule, whatever the number of
/// its label. The stamped rules keep the order of their moments, not of their
/// label numbers.
#[test]
fn a_rule_prepared_at_a_moment_comes_after_every_stamped_rule() {
    let held = [
        bot(),
        stamped("r9", "f9", "2026-04-02T00:00:00Z"),
        stamped("r10", "f10", "2026-04-01T00:00:00Z"),
    ]
    .concat();
    let events = [held.clone(), prepared(&held, "r11", "2026-04-03T00:00:00Z")].concat();
    assert_eq!(labels(&events), vec!["f10", "f9", "f11"]);
}

/// **A record kept from before stamps existed has no moment, and it is the
/// oldest**, as the seats of a bot read it: it comes before every stamped rule.
#[test]
fn a_rule_kept_without_a_moment_comes_before_every_stamped_rule() {
    let events = [
        bot(),
        starred("r1", "f1"),
        stamped("r9", "f9", "2026-04-02T00:00:00Z"),
        stamped("r10", "f10", "2026-04-01T00:00:00Z"),
    ]
    .concat();
    assert_eq!(labels(&events), vec!["f1", "f10", "f9"]);
}

/// **Two rules with no moment**: the label number orders them.
#[test]
fn two_rules_without_a_moment_keep_the_label_order() {
    let events = [bot(), starred("r10", "f10"), starred("r2", "f2")].concat();
    assert_eq!(labels(&events), vec!["f2", "f10"]);
}

/// **A label with no number comes before the numbered ones** when no moment orders
/// them.
#[test]
fn a_label_with_no_number_comes_first() {
    let events = [bot(), starred("r1", "f1"), starred("r2", "zeta")].concat();
    assert_eq!(labels(&events), vec!["zeta", "f1"]);
}

/// **A starred rule a merge left on the folded bot holds no seat of the survivor**,
/// because no read of the survivor serves it. A rule the survivor wrote keeps its own.
#[test]
fn a_starred_rule_left_on_a_folded_bot_holds_no_seat() {
    let folded = [
        ClaimEvent::ObjectCreated {
            object: object("bot:beta"),
            body: body("bot", "Beta"),
        },
        ClaimEvent::AddressBound {
            object: object("bot:beta"),
            address: "bot:beta".to_string(),
        },
        created("r2", claim("f2", "bot:beta", "left behind", 3)),
        write("r2", "bot:beta", "starred", 1, "true"),
        ClaimEvent::ObjectsMerged {
            folded: object("bot:beta"),
            survivor: object("bot:alpha"),
            records: Vec::new(),
            writes: Vec::new(),
        },
    ];
    let events = [bot(), starred("r1", "f1"), folded.to_vec()].concat();
    assert_eq!(labels(&events), vec!["f1"]);
}

/// **The words jojobot writes for its own records keep a record out of the seats.**
/// The same words under a person's word are a rule.
#[test]
fn a_record_in_the_words_jojobot_generates_holds_no_seat() {
    for words in [review::WORKING_ON_RECORD, "Set starred on @bot:alpha."] {
        for (provenance, seated) in [
            (Provenance::Inference, vec!["f1"]),
            (Provenance::Testimony, vec!["f1", "f2"]),
        ] {
            let record = claim("f2", "bot:alpha", words, 3).with_provenance(provenance);
            let events = [
                bot(),
                starred("r1", "f1"),
                vec![
                    created("r2", record),
                    write("r2", "bot:alpha", "starred", 1, "true"),
                ],
            ]
            .concat();
            assert_eq!(labels(&events), seated, "{words} {provenance:?}");
        }
    }
}

/// **Each bookkeeping key alone keeps a record out of the seats.**
#[test]
fn each_bookkeeping_key_alone_keeps_a_starred_record_out() {
    for key in [
        review::REVIEW_MARK,
        review::SETTINGS_RECORD,
        capacity::ENGINE_RECORD,
    ] {
        let events = [
            bot(),
            starred("r1", "f1"),
            vec![
                created("r2", claim("f2", "bot:alpha", "bookkeeping", 3)),
                write("r2", "bot:alpha", "starred", 1, "true"),
                write("r2", "bot:alpha", key, 2, "x"),
            ],
        ]
        .concat();
        assert_eq!(labels(&events), vec!["f1"], "{key}");
    }
}

/// `home` of `kind` with `live` claims, the first of them setting `key`.
fn holding(kind: &str, set: Option<(&str, &str)>, live: usize) -> Vec<ClaimEvent> {
    let home = format!("{kind}:alpha");
    let mut events = vec![
        ClaimEvent::ObjectCreated {
            object: object(&home),
            body: body(kind, "Alpha"),
        },
        ClaimEvent::AddressBound {
            object: object(&home),
            address: home.clone(),
        },
    ];
    for n in 1..=live {
        let label = format!("f{n}");
        events.push(created(&label, claim(&label, &home, "held", 1)));
    }
    if let Some((key, value)) = set {
        events.push(write("f1", &home, key, 1, value));
    }
    events
}

/// **A limit is a whole number of its least or more, read trimmed.** Anything else reads as no
/// limit, so a mistyped one never makes a thing unwritable, ages every thought at once or
/// leaves a bot with no seat.
#[test]
fn a_limit_reads_a_whole_number_of_its_least_or_more() {
    let read = |value: &str, least| {
        let state = replay(&holding("bot", Some(("a_limit", value)), 1));
        state.limit(&object("bot:alpha"), "a_limit", least)
    };
    assert_eq!((read("3", 1), read(" 7 ", 1)), (Some(3), Some(7)));
    assert_eq!((read("0", 1), read("0", 0)), (None, Some(0)));
    for bad in ["", "many", "-2", "2.5"] {
        assert_eq!((read(bad, 1), read(bad, 0)), (None, None), "{bad:?}");
    }
    let unset = replay(&holding("bot", None, 1));
    assert_eq!(unset.limit(&object("bot:alpha"), "a_limit", 0), None);
}

/// **Each room has its number, its own or the default**: a thread is bound without one, a bot has
/// seats without one, and nothing else is bound until it carries one.
#[test]
fn a_room_has_the_things_own_number_or_the_default() {
    use crate::memory::{RULE_SEATS, THOUGHT_CAPACITY};
    let number = |room: Option<super::Room>| room.map(|room| (room.limit, room.set));
    let claims = |kind: &str, set| {
        let state = replay(&holding(kind, set, 1));
        number(state.claim_room(&object(&format!("{kind}:alpha"))))
    };
    let own = |value| Some((capacity::RECORD_CAPACITY, value));
    let default = capacity::THREAD_RECORDS;
    assert_eq!(claims("thread", None), Some((default, false)));
    assert_eq!(claims("thread", own("0")), Some((default, false)));
    assert_eq!(claims("thread", own("5")), Some((5, true)));
    assert_eq!(claims("thread", own("2")), Some((2, true)));
    assert_eq!(claims("topic", None), None);
    assert_eq!(claims("topic", own("many")), None);
    assert_eq!(claims("topic", own("4")), Some((4, true)));
    let stars = |kind: &str, set| {
        let state = replay(&holding(kind, set, 1));
        number(state.star_room(&object(&format!("{kind}:alpha"))))
    };
    let seats = crate::text::CARRIED_RULES;
    assert_eq!(stars("bot", None), Some((seats, false)));
    assert_eq!(stars("bot", Some((RULE_SEATS, "0"))), Some((seats, false)));
    assert_eq!(stars("bot", Some((RULE_SEATS, "8"))), Some((8, true)));
    assert_eq!(stars("topic", Some((RULE_SEATS, "8"))), None);
    let thoughts = |set| {
        let state = replay(&holding("bot", set, 1));
        number(state.thought_room(&object("bot:alpha"), &BTreeMap::new(), None))
    };
    assert_eq!(thoughts(None), None);
    assert_eq!(thoughts(Some((THOUGHT_CAPACITY, "0"))), Some((0, true)));
}

/// **An active claim takes a place, and so does one that draws an edge.** One taken back, the
/// review mark and a record of an act of jojobot's own take none.
#[test]
fn a_live_claim_takes_a_place_and_a_record_of_jojobots_own_does_not() {
    let on = |label: &str| claim(label, "thread:alpha", "held", 1);
    let about = Some((EdgeShape::About.to_string(), object("thread:alpha")));
    let events = [
        holding("thread", None, 1),
        vec![
            created("r2", on("f2").with_edge(about)),
            created("r3", on("f3")),
            archived("r3", "f3", "thread:alpha"),
            created("r4", on("f4")),
            write("r4", "thread:alpha", "review_mark", 1, "true"),
            created("r5", on("f5")),
            write("r5", "thread:alpha", "engine_record", 1, "restore"),
        ],
    ]
    .concat();
    let live = replay(&events).live_claims(&object("thread:alpha"));
    assert_eq!(live, [record("f1"), record("r2")]);
}

/// **What a thing takes, by its kind, its number, what it holds and whether the one place in
/// reserve is asked for**: that lands one claim over a full thing, once.
#[test]
fn a_thing_takes_a_claim_by_its_number_and_the_one_in_reserve() {
    //   (kind, its number, live claims, borrow, the ceiling a refusal names)
    let rows = [
        ("thread", None, 2, false, None),
        (
            "thread",
            None,
            3,
            false,
            Some("ceiling is 3 (the default for a thread)"),
        ),
        ("thread", None, 2, true, None),
        ("thread", None, 3, true, None),
        ("thread", None, 4, true, Some("ceiling is 3 ")),
        ("thread", None, 5, false, Some("ceiling is 3 ")),
        ("thread", Some("5"), 4, false, None),
        (
            "thread",
            Some("5"),
            5,
            false,
            Some("ceiling is 5 (set on the thing)"),
        ),
        ("thread", Some("2"), 2, false, Some("ceiling is 2 ")),
        ("topic", None, 40, false, None),
        ("topic", Some("4"), 4, false, Some("ceiling is 4 ")),
    ];
    for (kind, number, live, borrow, refused) in rows {
        let set = number.map(|number| (capacity::RECORD_CAPACITY, number));
        let mut state = replay(&holding(kind, set, live));
        super::super::tests::declare_shipped_kinds(&mut state);
        let home = EntityId(format!("{kind}:alpha"));
        let mut fact = build_new_fact(home, "one more", date(2026, 4, 19));
        fact.borrow = borrow;
        let answer = prepare(&state, &[], &asked(&fact, "new"));
        let row = format!("{kind} {number:?} {live} {borrow}: {answer:?}");
        let Some(ceiling) = refused else {
            assert!(answer.is_ok(), "{row}");
            continue;
        };
        let holds = format!("holds {live} live");
        let words = [&holds, ceiling, "brings 1 more"];
        assert!(answer.says_no("OverCapacity", &words), "{row}");
        let shown = claims_shown(&answer.unwrap_err(), "records");
        assert_eq!(shown.len(), live, "{kind} {number:?} {live} {borrow}");
    }
}

/// **A write is held to the number of claims from before it**, so it does not buy its own place,
/// and the refusal says whose number that was.
#[test]
fn a_claim_that_raises_the_number_does_not_buy_its_own_place() {
    let own = Some((capacity::RECORD_CAPACITY, "2"));
    for (kind, set, live, ceiling) in [
        ("topic", own, 2, "ceiling is 2 (set on the thing)"),
        ("thread", None, 3, "ceiling is 3 (the default for a thread)"),
    ] {
        let mut state = replay(&holding(kind, set, live));
        super::super::tests::declare_shipped_kinds(&mut state);
        let home = EntityId(format!("{kind}:alpha"));
        let mut fact = build_new_fact(home, "one more", date(2026, 4, 19));
        fact.fields = BTreeMap::from([(capacity::RECORD_CAPACITY.to_string(), "9".to_string())]);
        fact.sets = BTreeSet::from([capacity::RECORD_CAPACITY.to_string()]);
        let answer = prepare(&state, &[], &asked(&fact, "new"));
        assert!(
            answer.says_no("OverCapacity", &[ceiling]),
            "{kind}: {answer:?}"
        );
    }
}

/// **A thought is held to the number that its own write leaves**, whether the write makes the
/// room, lowers it or raises it. The refusal names that number.
#[test]
fn a_thought_is_held_to_the_number_its_own_write_leaves() {
    use crate::memory::THOUGHT_CAPACITY;
    //   (the number before, the thoughts held, the number the write sets, the one it is refused at)
    let rows = [
        (None, 0, "0", Some("holds 0 of 0")),
        (None, 1, "1", Some("holds 1 of 1")),
        (None, 2, "1", Some("holds 2 of 1")),
        (None, 1, "2", None),
        (Some("2"), 1, "1", Some("holds 1 of 1")),
        (Some("1"), 1, "2", None),
    ];
    let shape = EdgeShape::Connection.to_string();
    for (before, held, sets, refused) in rows {
        let row = format!("{before:?} {held} {sets}");
        let mut events = holding("topic", before.map(|number| (THOUGHT_CAPACITY, number)), 1);
        for n in 0..held {
            let thought = claim(&format!("f{}", n + 2), "topic:alpha", "a thought", 1);
            let thought = (thought.with_provenance(Provenance::Inference))
                .with_edge(Some((shape.clone(), object("topic:alpha"))));
            events.push(created(&format!("t{n}"), thought));
        }
        let mut state = replay(&events);
        super::super::tests::declare_shipped_kinds(&mut state);
        let home = EntityId("topic:alpha".to_string());
        let mut fact = build_new_fact(home.clone(), "one more", date(2026, 4, 19));
        fact.edge = Some(Edge::new(EdgeShape::Connection, home.clone()));
        fact.fields = BTreeMap::from([(THOUGHT_CAPACITY.to_string(), sets.to_string())]);
        fact.sets = BTreeSet::from([THOUGHT_CAPACITY.to_string()]);
        let answer = prepare(&state, &[], &asked(&fact, "new"));
        match refused {
            Some(room) => assert!(answer.says_no("RoomFull", &[room]), "{row}: {answer:?}"),
            None => assert!(answer.is_ok(), "{row}: {answer:?}"),
        }
        if held == 0 {
            continue;
        }
        // A thought that stood keeps its place under a number its own edit sets.
        let patch = FactPatch {
            fields: fact.fields.clone(),
            sets: fact.sets.clone(),
            ..Default::default()
        };
        let address = FactAddress::new(home, FactId("f2".into()));
        let at = moment("2026-04-19T00:00:00Z");
        let edited = tried(&state, Actor::Operator, at, |turn| {
            turn.edit(&address, patch)
        });
        assert!(edited.is_ok(), "{row}: {edited:?}");
    }
}

/// **A claim a merge left on the folded thing without an address takes no place on the survivor**,
/// because no caller can reach it to archive it.
#[test]
fn a_claim_left_on_a_folded_thing_takes_no_place() {
    let folded = [
        ClaimEvent::ObjectCreated {
            object: object("thread:beta"),
            body: body("thread", "Beta"),
        },
        created("r2", claim("f2", "thread:beta", "left behind", 3)),
        ClaimEvent::ObjectsMerged {
            folded: object("thread:beta"),
            survivor: object("thread:alpha"),
            records: Vec::new(),
            writes: Vec::new(),
        },
    ];
    let events = [holding("thread", None, 1), folded.to_vec()].concat();
    let live = replay(&events).live_claims(&object("thread:alpha"));
    assert_eq!(live, [record("f1")]);
}

/// **A thought goes quiet when its last touch is before the moment**, and at the moment it is
/// live. One with no recorded touch is live, and with no moment nothing is quiet.
/// **A room is over only past its number**, and a quiet thought is outside the count.
#[test]
fn a_thought_last_touched_before_the_moment_is_quiet() {
    let bot = object("bot:alpha");
    let setting = Some((crate::memory::THOUGHT_CAPACITY, "2"));
    let mut state = replay(&holding("bot", setting, 1));
    let touches = [
        ("t1", Some("2026-03-09T23:59:59Z")),
        ("t2", Some("2026-03-10T00:00:00Z")),
        ("t3", None),
    ];
    for (id, touched) in touches {
        let thought = claim(id, "bot:alpha", "a thought", 1)
            .with_edge(Some((EdgeShape::Connection.to_string(), bot.clone())));
        let mut event = under(None, None, created(id, thought));
        event.written_at = touched.map(moment);
        state.apply(&event);
    }
    let room = |before| state.thought_room(&bot, &BTreeMap::new(), before);
    let aged = room(Some(moment("2026-03-10T00:00:00Z"))).unwrap();
    assert_eq!(aged.quiet, [record("t1")]);
    assert_eq!(aged.live, [record("t2"), record("t3")]);
    assert!(!aged.over(), "a full room is not over");
    let plain = room(None).unwrap();
    assert_eq!((plain.live.len(), plain.quiet.len()), (3, 0));
    assert!(plain.over());
}

/// **The moment a thought goes quiet by is the start of the run as many runs back as the bot
/// says, or the default.** Fewer runs than that ask no question, and more never push it back, or a
/// bot that has run for years would never age anything.
#[test]
fn a_thought_goes_quiet_by_the_run_that_many_runs_back() {
    use crate::log::sessions::{SessionEvent, Started};
    use crate::memory::{AGES_AFTER_RUNS, THOUGHT_AGES_AFTER_RUNS};
    let start = |n: usize| moment(&format!("2026-02-{n:02}T00:00:00Z"));
    //   (runs, the number on the bot, the run whose start is the moment)
    for (runs, own, expected) in [
        (3, Some("3"), Some(1)),
        (3, Some("2"), Some(2)),
        (3, Some("0"), None),
        (3, None, None),
        (AGES_AFTER_RUNS - 1, None, None),
        (AGES_AFTER_RUNS, None, Some(1)),
        (AGES_AFTER_RUNS + 5, None, Some(6)),
    ] {
        let own = own.map(|own| (THOUGHT_AGES_AFTER_RUNS, own));
        let claims = replay(&holding("bot", own, 1));
        let mut sessions = crate::log::sessions::State::default();
        for n in 1..=runs {
            let started = Started {
                run: crate::log::RunId(format!("r{n}")),
                card: crate::log::SessionCardId(format!("r{n}")),
                bot: object("bot:alpha"),
                focus: String::new(),
                started_at: start(n),
                timezone: None,
                started_on: None,
            };
            let begun = sessions.apply(&SessionEvent::SessionStarted(started));
            begun.expect("the run begins");
        }
        let before = claims.quiet_before(&object("bot:alpha"), &sessions);
        assert_eq!(before, expected.map(start), "{runs} {own:?}");
    }
}

/// **Who wrote a claim first**: the bot its first write names, else the one its run belongs to,
/// else nobody. A write may name its bot by the id it is filed under or by its handle.
#[test]
fn the_first_writer_is_the_bot_named_then_the_bot_of_the_run() {
    let mut state = replay(&holding("bot", None, 0));
    for event in [
        ClaimEvent::ObjectCreated {
            object: object("o-beta"),
            body: body("bot", "Beta"),
        },
        ClaimEvent::AddressBound {
            object: object("o-beta"),
            address: "bot:beta".into(),
        },
    ] {
        state.apply(&under(None, None, event));
    }
    let bot = |name: &str| EntityId(name.into());
    let runs = BTreeMap::from([(crate::log::RunId("run-a".into()), bot("bot:alpha"))]);
    //   (the bot named, the run, the writer)
    for (n, (named, run, writer)) in [
        (Some("bot:beta"), Some("run-a"), Some("o-beta")),
        (Some("o-beta"), None, Some("o-beta")),
        (None, Some("run-a"), Some("bot:alpha")),
        (None, Some("run-unknown"), None),
        (None, None, None),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("r{n}");
        let made = created(&id, claim(&id, "bot:alpha", "held", 1));
        state.apply(&under(named.map(|name| Actor::Bot(bot(name))), run, made));
        let held = state.record(&record(&id)).expect("the claim is held");
        assert_eq!(
            state.writer_of(held, &runs),
            writer.map(object),
            "{named:?} {run:?}"
        );
    }
}

/// **What a claim on a thing is, by the edge it draws and who wrote it.** A connection that
/// another bot wrote on a bot is no thought of it, and no rule. A claim on a thing that is no bot
/// is the thing's own, whoever wrote it.
#[test]
fn a_claim_is_a_thought_or_a_rule_or_neither() {
    let (own, other) = (Some("bot:alpha"), Some("bot:beta"));
    //   (the kind of the thing, the edge, the writer, a thought, a rule)
    let rows = [
        ("bot", None, own, false, true),
        ("bot", None, other, false, true),
        ("bot", Some(EdgeShape::About), own, false, true),
        ("bot", Some(EdgeShape::About), other, false, true),
        ("bot", Some(EdgeShape::Connection), own, true, false),
        ("bot", Some(EdgeShape::Connection), None, true, false),
        ("bot", Some(EdgeShape::Connection), other, false, false),
        ("topic", Some(EdgeShape::Connection), other, true, false),
    ];
    for (kind, edge, writer, thought, rule) in rows {
        let mut state = replay(&holding(kind, None, 0));
        let beta = ClaimEvent::ObjectCreated {
            object: object("bot:beta"),
            body: body("bot", "Beta"),
        };
        state.apply(&under(None, None, beta));
        let home = object(&format!("{kind}:alpha"));
        let drawn = edge.map(|shape| (shape.to_string(), home.clone()));
        let made = created("r1", claim("f1", &home.0, "held", 1).with_edge(drawn));
        let writer = writer.map(|writer| Actor::Bot(EntityId(writer.into())));
        state.apply(&under(writer.clone(), None, made));
        let held = state.record(&record("r1")).expect("the claim is held");
        let row = format!("{kind} {edge:?} {writer:?}");
        let is_thought = state.is_thought(&home, held, &BTreeMap::new());
        assert_eq!(is_thought, thought, "{row}");
        let fact = state.fact(&record("r1")).expect("the claim is served");
        assert_eq!(review::is_rule(&fact), rule, "{row}");
    }
}

/// **The cap of a thought counts its content and its details together, in characters**, against
/// the thing's own cap, or the default one where the thing has a capacity.
#[test]
fn a_thought_is_measured_with_its_details_against_its_cap() {
    use crate::memory::{DEFAULT_THOUGHT_BODY_CAP as DEFAULT, THOUGHT_BODY_CAP, THOUGHT_CAPACITY};
    let cap = Some((THOUGHT_BODY_CAP, "5"));
    let capacity = Some((THOUGHT_CAPACITY, "10"));
    let long = "x".repeat(DEFAULT);
    //   (content, details, what the thing sets, the length and the cap it is over)
    for (content, details, set, over) in [
        ("abcdef", None, cap, Some((6, 5))),
        ("abc", Some("def"), cap, Some((6, 5))),
        ("abc", Some("de"), cap, None),
        (&long, None, capacity, None),
        (&long, Some("y"), capacity, Some((DEFAULT + 1, DEFAULT))),
        (&long, Some(&long), None, None),
        ("ééé", Some("éé"), cap, None),
        ("ééé", Some("ééé"), cap, Some((6, 5))),
    ] {
        let state = replay(&holding("bot", set, 1));
        let thought = claim("f9", "bot:alpha", content, 1).with_details(details.map(String::from));
        let measured = state.over_its_cap(&object("bot:alpha"), &thought);
        assert_eq!(measured, over, "{content} {details:?} {set:?}");
    }
}
