//! Every rule on a key, one row each: the chart is `alpha` over `beta` over `gamma`, `delta` beside
//! it alone, and `omega` heading a chart of its own over `sigma`.

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::actor::Actor;
use crate::log::claims::tests::{Thing, apply, body, claim, created, object, state_of, write};
use crate::log::claims::{ClaimEvent, ObjectBody, State, prepare};
use crate::memory::{
    CLAIMS_ROLE, KEYS, MAX_CHAIN, OPERATOR, OPERATOR_POSTERS, RECORD_CAPACITY, REPORTS_TO,
    REQUIRES_AGENT, RULE_SEATS, THOUGHT_AGES_AFTER_RUNS, THOUGHT_BODY_CAP, THOUGHT_CAPACITY,
    kinds::{
        Kind,
        bot_request::{self, GENERATION, TARGET_BOT},
    },
    marked_stored_handle, named_in,
};

const ALPHA: &str = "bot:alpha";
const BETA: &str = "bot:beta";
const GAMMA: &str = "bot:gamma";
const DELTA: &str = "bot:delta";
const OMEGA: &str = "bot:omega";
const EVERYBODY: [&str; 6] = [ALPHA, BETA, GAMMA, DELTA, OMEGA, ASSISTANT];

/// The bots, and one thing of each kind with ways that stands for `gamma`.
fn world() -> State {
    let bot = |handle| Thing {
        handle,
        ..Thing::default()
    };
    let kinds = || kinds::with_ways().map(|(kind, ways)| (kappa_of(kind), ways));
    let kappas: Vec<String> = kinds().map(|(kappa, _)| kappa).collect();
    let mut things = vec![
        bot(ALPHA),
        bot(BETA),
        bot(GAMMA),
        bot(DELTA),
        bot(OMEGA),
        bot("bot:sigma"),
        bot(ASSISTANT),
        bot("thread:milhouse-moves"),
        bot("thread:simpson-kitchen"),
        bot("place:leftorium"),
        bot("bot-request:lambda"),
        bot("topic:scrapbook"),
        bot(INSTANCE_RECORD),
    ];
    things.extend(kappas.iter().map(|kappa| bot(kappa)));
    let mut state = state_of(&things);
    let mut held = vec![
        (BETA, REPORTS_TO, "bot:alpha"),
        (GAMMA, REPORTS_TO, "bot:beta"),
        ("bot:sigma", REPORTS_TO, "bot:omega"),
        (INSTANCE_RECORD, OPERATOR, "person:lisa"),
    ];
    let targets = kappas.iter().zip(kinds());
    held.extend(targets.filter_map(|(kappa, (_, ways))| Some((&**kappa, ways.stands_for?, GAMMA))));
    for (number, (home, key, value)) in (1..).zip(held) {
        let record = format!("r-{number}");
        apply(
            &mut state,
            &created(&record, claim("f1", home, "a claim", 1)),
        );
        let stored = marked_stored_handle(value);
        apply(&mut state, &write(&record, home, key, 1, &stored));
    }
    state
}

fn kappa_of(kind: &Kind) -> String {
    format!("{}:kappa", kind.token)
}

/// The rows of any kind, then the own ones of a request.
fn table_rows() -> impl Iterator<Item = &'static Row> {
    KEYS.iter().chain(bot_request::KEYS)
}

fn row_of(key: &str) -> &'static Row {
    let row = table_rows().find(|row| row.key == key);
    row.expect("a key of the table")
}

/// Who of everybody may write `key` on `thing`, when the write leaves `named` under it.
fn takers(state: &State, thing: &str, key: &str, named: &str, creating: bool) -> Vec<&'static str> {
    takers_of(state, thing, row_of(key), named, creating)
}

fn takers_of(
    state: &State,
    thing: &str,
    row: &Row,
    named: &str,
    creating: bool,
) -> Vec<&'static str> {
    let (thing, key) = (EntityId(thing.into()), row.key);
    let runs = BTreeMap::new();
    let chart = Chart::new(state, &[], &runs);
    let asked = Asked {
        chart: &chart,
        home: &object(thing.as_str()),
        thing: &thing,
        named: named_in(&thing, &[(key.to_string(), named.to_string())].into()),
        creating,
    };
    let bars = |bot: &str| asked.bars(row, &EntityId(bot.into()));
    let mut bots = EVERYBODY.to_vec();
    bots.retain(|bot| bars(bot).is_none());
    bots.sort();
    // **The refusal names the bots that may**, and never one that may not; it sends for no
    // "whoever", and for the operator only where another bot will do as well.
    for barred in EVERYBODY.iter().filter_map(|bot| bars(bot)) {
        let Barred::NotYours { who, say, .. } = &barred else {
            continue;
        };
        let known = who.iter().map(EntityId::as_str);
        let known: BTreeSet<_> = known.filter(|bot| EVERYBODY.contains(bot)).collect();
        let known: Vec<_> = known.into_iter().collect();
        assert!(known.is_empty() || known == bots, "{key} on {thing}: {say}");
        assert!(who.iter().all(|bot| say.contains(bot.as_str())), "{say}");
        for word in ["whoever", "  ", "\n"] {
            assert!(!say.contains(word), "{key} on {thing} says {word:?}: {say}");
        }
        let free = say.contains("a different identity");
        assert_eq!(
            say.contains("or the operator"),
            free,
            "{key} on {thing}: {say}"
        );
        let refused = asked.refuses(barred).to_string();
        assert!(
            refused.contains(key) && refused.contains(thing.as_str()),
            "{refused}"
        );
    }
    bots
}

#[test]
fn each_key_says_who_may_write_it() {
    let state = world();
    let but = |bot: &str| {
        let mut bots = EVERYBODY.to_vec();
        bots.retain(|held| *held != bot);
        bots.sort();
        bots
    };
    // A bot does not move what binds it.
    for key in [
        THOUGHT_CAPACITY,
        THOUGHT_BODY_CAP,
        THOUGHT_AGES_AFTER_RUNS,
        RULE_SEATS,
        CLAIMS_ROLE,
        REQUIRES_AGENT,
        RECORD_CAPACITY,
    ] {
        assert_eq!(takers(&state, GAMMA, key, "5", false), but(GAMMA), "{key}");
    }
    let everybody = but("nobody");
    let nobody: Vec<&str> = Vec::new();
    let (kappa, lambda) = ("bot-request:kappa", "bot-request:lambda");
    for (thing, key, named, creating, expected) in [
        // The chain above a bot moves it, whoever is named.
        (GAMMA, REPORTS_TO, OMEGA, false, vec![ALPHA, BETA]),
        // One with no manager is adopted by the assistant, and a head places itself.
        (DELTA, REPORTS_TO, BETA, false, vec![ASSISTANT]),
        (ALPHA, REPORTS_TO, OMEGA, false, vec![ALPHA]),
        // One being made is placed by the manager it names or a bot above that one.
        (DELTA, REPORTS_TO, BETA, true, vec![ALPHA, BETA]),
        (DELTA, REPORTS_TO, "", false, nobody.clone()),
        // Nobody puts a bot under itself or under one of its reports.
        (ALPHA, REPORTS_TO, GAMMA, false, nobody.clone()),
        (GAMMA, REPORTS_TO, GAMMA, false, nobody.clone()),
        // The operator is moved by the head, at the top of the assistant's chain.
        (
            INSTANCE_RECORD,
            OPERATOR,
            "person:milhouse",
            false,
            vec![ASSISTANT],
        ),
        (
            INSTANCE_RECORD,
            OPERATOR_POSTERS,
            BETA,
            false,
            vec![ASSISTANT],
        ),
        (
            "topic:scrapbook",
            OPERATOR_POSTERS,
            BETA,
            false,
            everybody.clone(),
        ),
        // A request is written by those above its target, and the target stays.
        (
            kappa,
            bot_request::DESIRED,
            "running",
            false,
            vec![ALPHA, BETA],
        ),
        (kappa, TARGET_BOT, DELTA, false, nobody.clone()),
        (lambda, TARGET_BOT, BETA, true, vec![ALPHA]),
        (lambda, TARGET_BOT, DELTA, true, nobody.clone()),
        (kappa, GENERATION, "7", false, nobody.clone()),
        (kappa, bot_request::OBSERVED_STATE, "up", false, nobody),
        // The same words on another thing are anybody's.
        (
            "topic:scrapbook",
            bot_request::DESIRED,
            "running",
            false,
            everybody.clone(),
        ),
        ("topic:scrapbook", GENERATION, "7", false, everybody),
    ] {
        let may = takers(&state, thing, key, named, creating);
        assert_eq!(may, expected, "{key} on {thing}");
    }
}

/// **A kind says who writes each of its own keys, and nobody else does.** On a thing that stands for
/// `gamma`, the bots of other chains write none, and the ones above `gamma` write the spec alone.
/// It asks every kind there is, so a kind or a sort of writer that is new answers here as well.
#[test]
fn an_own_key_of_a_kind_is_no_strangers() {
    let state = world();
    for (kind, ways) in kinds::with_ways() {
        let thing = kappa_of(kind);
        for row in ways.keys {
            let may = takers_of(&state, &thing, row, "", false);
            let moves = ways.stands_for.is_some_and(|target| target != row.key);
            let above = moves && row.writer == Writer::Spec;
            let bots = [DELTA, OMEGA, ALPHA, BETA].map(|bot| may.contains(&bot));
            assert_eq!(bots, [false, false, above, above], "{} on {thing}", row.key);
        }
    }
}

/// **The head is the top of the assistant's own chain**, and an archived bot there is not it.
#[test]
fn the_head_is_the_top_of_the_assistants_chain() {
    let mut state = world();
    apply(
        &mut state,
        &created("r-top", claim("f1", ASSISTANT, "a claim", 1)),
    );
    let over = marked_stored_handle(OMEGA);
    apply(&mut state, &write("r-top", ASSISTANT, REPORTS_TO, 1, &over));
    let posters = |state: &State| takers(state, INSTANCE_RECORD, OPERATOR_POSTERS, BETA, false);
    assert_eq!(posters(&state), [OMEGA]);
    apply(
        &mut state,
        &ClaimEvent::ObjectRevised {
            object: object(OMEGA),
            body: ObjectBody {
                archived: true,
                ..body("bot", "Omega")
            },
        },
    );
    assert_eq!(posters(&state), [ASSISTANT]);
}

/// **Every key of the table, and what everybody hears who writes it.** The words are the stored ones
/// and stand here in the order of the rows, so a row that moves, or changes its word, its writer or
/// what it names, is red here. `gamma` wrote into the thread and the place, and nobody is the
/// operator yet.
#[test]
fn every_row_says_who_writes_its_key() {
    let mut state = world();
    apply(&mut state, &write("r-5", INSTANCE_RECORD, OPERATOR, 2, ""));
    let (thread, place, kappa) = (
        "thread:milhouse-moves",
        "place:leftorium",
        "bot-request:kappa",
    );
    for thing in [thread, place] {
        let event = created(&format!("{thing}-f1"), claim("f1", thing, "a note", 1));
        let by = Some(Actor::Bot(EntityId(GAMMA.into())));
        let _ = state.apply(&crate::log::Event::new("", 0, by, event));
    }
    let mut all = EVERYBODY.to_vec();
    all.sort();
    let but_gamma: Vec<_> = (all.iter().copied()).filter(|bot| *bot != GAMMA).collect();
    let (above, head) = (vec![ALPHA, BETA], vec![ASSISTANT]);
    let claims = vec![ALPHA, ASSISTANT, BETA];
    let (all, none) = (|| all.clone(), Vec::new);
    let open = || [all(), all(), all(), all(), all()];
    let request = |on: Vec<&'static str>| [all(), all(), all(), all(), on];
    const GUARDED: Option<&str> = Some("a guarded key");
    const DUE: Option<&str> = Some("a key that makes a thing fall due");
    let (kept, dropped, refused) = ((false, false), (true, true), (false, true));
    //   (the keys; who may write them on a bot, a thread, a place, the instance and a request;
    //    whether a copy is dropped, and refused where it is not; why no app is granted them)
    let itself = || [but_gamma.clone(), all(), all(), all(), all()];
    let thoughts = || [but_gamma.clone(), above.clone(), all(), all(), all()];
    type Told<'a> = (
        &'a [&'a str],
        [Vec<&'a str>; 5],
        (bool, bool),
        Option<&'a str>,
    );
    let table: Vec<Told> = vec![
        (&["thought_capacity"], thoughts(), kept, GUARDED),
        (
            &["record_capacity"],
            [but_gamma.clone(), claims.clone(), claims, all(), all()],
            kept,
            GUARDED,
        ),
        (&["thought_body_cap"], itself(), kept, GUARDED),
        (&["thought_ages_after_runs"], thoughts(), kept, GUARDED),
        (
            &["rule_seats", "claims_role", "requires_agent"],
            itself(),
            kept,
            GUARDED,
        ),
        (
            &["reports_to"],
            [above.clone(), none(), none(), none(), above.clone()],
            kept,
            GUARDED,
        ),
        (
            &["operator_posters"],
            [all(), all(), all(), head, all()],
            kept,
            GUARDED,
        ),
        (&["operator"], open(), kept, GUARDED),
        (
            &[
                "defragged_at",
                "review_mark",
                "settings_record",
                "engine_record",
                "release_notes_told",
                "archive_reason",
            ],
            open(),
            dropped,
            Some("a key that only jojobot writes"),
        ),
        (
            &["outcome", "last_check_in", "counts_from"],
            open(),
            kept,
            DUE,
        ),
        (&["due_on"], open(), refused, DUE),
        (
            &[
                "read_from",
                "read_ref",
                "starred",
                "subject",
                "purpose",
                "recorded_by",
            ],
            open(),
            kept,
            Some("a key that labels a record"),
        ),
        (
            &[
                "observed_state",
                "observed_generation",
                "runtime_ref",
                "last_result",
            ],
            request(none()),
            kept,
            None,
        ),
        (&["generation"], request(none()), kept, None),
        (&["target_bot"], request(none()), kept, None),
        (
            &["desired", "machine", "model", "bound_app"],
            request(above.clone()),
            kept,
            None,
        ),
    ];
    let told: Vec<&str> = table.iter().flat_map(|(keys, ..)| *keys).copied().collect();
    let rows: Vec<&str> = table_rows().map(|row| row.key).collect();
    assert_eq!(rows, told);
    let named = table_rows().filter_map(|row| Some((row.key, row.names?)));
    let kinds = [
        ("reports_to", EntityKind::BOT),
        ("operator", EntityKind::PERSON),
        ("target_bot", EntityKind::BOT),
    ];
    assert_eq!(named.collect::<Vec<_>>(), kinds);
    for (keys, who, copied, grant) in &table {
        for key in *keys {
            let on = |thing| takers(&state, thing, key, "", false);
            let may = [GAMMA, thread, place, INSTANCE_RECORD, kappa].map(on);
            assert_eq!(&may, who, "{key}");
            let sent = [key.to_string()];
            let refused = prepare::server_written_key(&sent, &BTreeSet::new()).is_some();
            let dropped = memory::copied_read_key(None, key);
            assert_eq!((dropped, refused), *copied, "{key}");
            assert_eq!(crate::app::key_never_granted(key), *grant, "{key}");
        }
    }
    // Two sorts that no bot writes on a request, and one that is fixed once set: each says whose.
    let runs = BTreeMap::new();
    let chart = Chart::new(&state, &[], &runs);
    let asked = Asked {
        chart: &chart,
        home: &object(kappa),
        thing: &EntityId(kappa.into()),
        named: None,
        creating: false,
    };
    for (keys, whose) in [
        (table[12].0, "the bound_app of"),
        (table[13].0, "jojobot works it out"),
        (table[14].0, "fixed once set"),
    ] {
        for key in keys {
            let said = asked.not_yours(row_of(key));
            assert!(said.to_string().contains(whose), "{key}: {said}");
        }
    }
}

/// **A ceiling binds the bots that write into the thing.** `gamma` wrote a claim of the thread, so
/// the bots above it set its ceilings; the assistant sets the one on its claims whatever it wrote.
/// The claim that set a ceiling makes no writer, and a thread nobody wrote into binds nobody.
#[test]
fn a_ceiling_is_set_above_the_bots_it_binds() {
    let mut state = world();
    let writes = |state: &mut State, thing: &str, label: &str, bot: &str, sets: Option<&str>| {
        let record = format!("{thing}-{label}");
        let event = created(&record, claim(label, thing, "a note", 1));
        let by = crate::log::Event::new("", 0, Some(Actor::Bot(EntityId(bot.into()))), event);
        let _ = state.apply(&by);
        if let Some(key) = sets {
            apply(state, &write(&record, thing, key, 1, "5"));
        }
    };
    let (thread, place) = ("thread:milhouse-moves", "place:leftorium");
    writes(&mut state, thread, "f1", DELTA, Some(THOUGHT_CAPACITY));
    let free = takers(&state, thread, THOUGHT_CAPACITY, "9", false);
    assert_eq!(
        free.len(),
        EVERYBODY.len(),
        "nobody wrote into it: {free:?}"
    );
    writes(&mut state, thread, "f2", GAMMA, None);
    writes(&mut state, place, "f1", GAMMA, None);
    for (thing, key, expected) in [
        (thread, THOUGHT_CAPACITY, vec![ALPHA, BETA]),
        (thread, THOUGHT_AGES_AFTER_RUNS, vec![ALPHA, BETA]),
        (thread, RECORD_CAPACITY, vec![ALPHA, ASSISTANT, BETA]),
        (place, RECORD_CAPACITY, vec![ALPHA, ASSISTANT, BETA]),
    ] {
        let may = takers(&state, thing, key, "9", false);
        assert_eq!(may, expected, "{key} on {thing}");
    }
    // The assistant sets the one on claims although it wrote there itself, and not its own.
    writes(&mut state, thread, "f3", ASSISTANT, None);
    let may = takers(&state, thread, RECORD_CAPACITY, "9", false);
    assert_eq!(may, [ALPHA, ASSISTANT, BETA]);
    assert!(!takers(&state, ASSISTANT, RECORD_CAPACITY, "9", false).contains(&ASSISTANT));
    // Elsewhere a thought's ceiling binds the thing alone.
    let free = takers(&state, place, THOUGHT_CAPACITY, "9", false);
    assert_eq!(free.len(), EVERYBODY.len(), "{free:?}");
}

#[test]
fn a_walk_up_the_chart_ends_at_the_top_and_where_it_loops() {
    let mut state = world();
    let runs = BTreeMap::new();
    let above = |state: &State, bot: &str| {
        let chart = Chart::new(state, &[], &runs);
        let above = chart.chain_above(&EntityId(bot.into())).into_iter();
        above.map(|bot| bot.0).collect::<Vec<_>>()
    };
    assert_eq!(above(&state, GAMMA), [BETA, ALPHA]);
    assert!(above(&state, ALPHA).is_empty() && above(&state, "bot:nobody").is_empty());
    apply(
        &mut state,
        &created("r-9", claim("f1", ALPHA, "a claim", 1)),
    );
    let stored = marked_stored_handle(GAMMA);
    apply(&mut state, &write("r-9", ALPHA, REPORTS_TO, 1, &stored));
    assert_eq!(above(&state, GAMMA), [BETA, ALPHA]);
    // A value that names no bot ends the walk.
    apply(
        &mut state,
        &write("r-9", ALPHA, REPORTS_TO, 2, "whoever is free"),
    );
    assert_eq!(above(&state, GAMMA), [BETA, ALPHA]);

    // A chart is read so far up and no further.
    let links: Vec<_> = (0..2 * MAX_CHAIN).map(|n| format!("bot:{n}")).collect();
    let things: Vec<_> = (links.iter())
        .map(|handle| Thing {
            handle,
            ..Thing::default()
        })
        .collect();
    let mut long = state_of(&things);
    for (number, pair) in links.windows(2).enumerate() {
        let record = format!("l-{number}");
        apply(
            &mut long,
            &created(&record, claim("f1", &pair[0], "a claim", 1)),
        );
        let over = marked_stored_handle(&pair[1]);
        apply(&mut long, &write(&record, &pair[0], REPORTS_TO, 1, &over));
    }
    assert_eq!(above(&long, &links[0]), links[1..=MAX_CHAIN]);
}

/// **The way on fits the act.** A head that stands is asked, and one that is being made is made bare
/// first.
#[test]
fn a_refusal_of_a_place_in_the_chart_fits_the_act() {
    let state = world();
    let runs = BTreeMap::new();
    let chart = Chart::new(&state, &[], &runs);
    let said = |chart: &Chart<'_>, thing: &str, key: &'static str, named: &str, creating: bool| {
        let thing = EntityId(thing.into());
        let asked = Asked {
            chart,
            home: &object(thing.as_str()),
            thing: &thing,
            named: named_in(&thing, &[(key.to_string(), named.to_string())].into()),
            creating,
        };
        let row = row_of(key);
        let barred = asked.bars(row, &EntityId(DELTA.into()));
        asked.refuses(barred.expect("delta may not")).to_string()
    };
    let bare = "make it without reports_to";
    let standing = said(&chart, ALPHA, REPORTS_TO, OMEGA, false);
    assert!(
        standing.contains(ALPHA) && !standing.contains(bare),
        "{standing}"
    );
    let making = said(&chart, ALPHA, REPORTS_TO, OMEGA, true);
    assert!(making.contains(bare) && making.contains(ALPHA), "{making}");
    // The operator acts through the assistant, so a refusal that names it sends for nobody else.
    let adopted = said(&chart, DELTA, REPORTS_TO, BETA, false);
    assert!(
        adopted.contains(ASSISTANT) && !adopted.contains("operator"),
        "{adopted}"
    );
}
