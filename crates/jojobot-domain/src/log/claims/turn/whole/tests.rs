//! Every act on a whole thing, on a thing of each kind that has a rule, with everybody asking: the
//! chart is `alpha` over `beta` over `gamma` and over `omega`, with `delta` beside it.

use std::collections::BTreeSet;

use crate::actor::Actor;
use crate::log::Event;
use crate::log::claims::tests::{
    Thing, apply, archived, body, claim, created, day, object, state_of,
};
use crate::log::claims::turn::Turn;
use crate::log::claims::{ClaimEvent, MergeRequest, ObjectBody, RenameRequest, State, tried};
use crate::memory::kinds::bot_request::TARGET_BOT;
use crate::memory::{
    ASSISTANT, EntityId, INSTANCE_RECORD, MemoryError, OPERATOR, REPORTS_TO, THOUGHT_CAPACITY,
    document, kinds::STATUS, marked_stored_handle, readiness::DEPENDS_ON, review,
};
use crate::testing::SaysNo;

const EVERYBODY: [&str; 5] = ["bot:alpha", "bot:beta", "bot:gamma", "bot:delta", ASSISTANT];

fn id(handle: &str) -> EntityId {
    EntityId(handle.into())
}

fn world() -> State {
    let (alpha, beta) = ("bot:alpha", "bot:beta");
    let [over_beta, over_gamma, target, operator] =
        [alpha, beta, "bot:gamma", "person:lisa"].map(marked_stored_handle);
    let with = |handle, under, sets| Thing {
        handle,
        under,
        sets,
        ..Thing::default()
    };
    let bare = |handle| with(handle, None, &[]);
    let mut state = state_of(&[
        bare(alpha),
        with(beta, None, &[(REPORTS_TO, &over_beta)]),
        with("bot:gamma", None, &[(REPORTS_TO, &over_gamma)]),
        bare("bot:delta"),
        with("bot:omega", None, &[(REPORTS_TO, &over_beta)]),
        bare(ASSISTANT),
        bare(review::DEFRAG),
        with("role:gamma", Some("bot:gamma"), &[]),
        with("role:omega", Some("bot:omega"), &[]),
        with("thread:gamma", None, &[(THOUGHT_CAPACITY, "3")]),
        // Wider than the other, and set later.
        with("thread:omega", None, &[(THOUGHT_CAPACITY, "9")]),
        with("bot-request:gamma", None, &[(TARGET_BOT, &target)]),
        bare("bot-request:omega"),
        with("document:gamma", None, &[(document::ORDER, "a")]),
        bare("document:omega"),
        bare("person:lisa"),
        bare("person:omega"),
        with(INSTANCE_RECORD, None, &[(OPERATOR, &operator)]),
        bare("topic:omega"),
        bare("place:gamma"),
        bare("place:omega"),
    ]);
    for thing in THINGS {
        revised(&mut state, thing, false);
    }
    // `gamma` wrote into the thread, so the ceiling there binds it.
    let note = created("r-note", claim("f2", "thread:gamma", "a note", 1));
    let _ = state.apply(&Event::new("", 0, Some(Actor::Bot(id("bot:gamma"))), note));
    state
}

/// `thing` as it stands, with the badge that a rename asks for.
fn revised(state: &mut State, thing: &str, archived: bool) {
    let held = state.entity(&id(thing)).expect("the thing");
    let kind = thing.split(':').next().unwrap_or_default();
    let body = ObjectBody {
        archived,
        parent: held.parent.map(|parent| object(parent.as_str())),
        metadata: [("badge".to_string(), thing.to_string())].into(),
        ..body(kind, thing)
    };
    let object = object(thing);
    apply(state, &ClaimEvent::ObjectRevised { object, body });
}

const THINGS: [&str; 10] = [
    "bot:gamma",
    ASSISTANT,
    review::DEFRAG,
    "role:gamma",
    "thread:gamma",
    "bot-request:gamma",
    "document:gamma",
    INSTANCE_RECORD,
    "person:lisa",
    "place:gamma",
];
const ACTS: [&str; 6] = ["rename", "retype", "move", "archive", "restore", "merge"];

fn act(turn: &mut Turn<'_>, act: &str, thing: &str) -> Result<(), MemoryError> {
    let kind = thing.split(':').next().unwrap_or_default();
    let named = |to: String, under: Option<&str>| RenameRequest {
        from: id(thing),
        to: EntityId(to),
        parent: under.map(id),
        day: day(2),
        token: None,
        reason: None,
    };
    match act {
        "rename" => turn.rename(&named(format!("{kind}:kappa"), None)).map(drop),
        "retype" if kind == "place" => turn.rename(&named("org:kappa".into(), None)).map(drop),
        "retype" => turn.rename(&named("place:kappa".into(), None)).map(drop),
        "move" => (turn.rename(&named(thing.into(), Some("place:omega")))).map(drop),
        "archive" => turn.archive(&id(thing), "over").map(drop),
        "restore" => turn.restore(&id(thing), None).map(drop),
        _ => {
            let request = MergeRequest {
                folded: id(thing),
                survivor: EntityId(format!("{kind}:omega")),
                reason: None,
                day: day(2),
            };
            turn.merge(&request).map(drop)
        }
    }
}

/// `act` on `thing`: the bots it lands for, and what the others are told.
fn row(state: &State, asked: &str, thing: &str) -> String {
    let (mut lands, mut codes) = (Vec::new(), BTreeSet::new());
    let mut state = state.clone();
    if asked == "restore" {
        revised(&mut state, thing, true);
    }
    for bot in EVERYBODY {
        let at = jiff::Timestamp::UNIX_EPOCH;
        match tried(&state, Actor::Bot(id(bot)), at, |turn| {
            act(turn, asked, thing)
        }) {
            Ok(_) => lands.push(bot.trim_start_matches("bot:")),
            Err(MemoryError::Declined(refused)) => drop(codes.insert(refused.code)),
            Err(other) => panic!("{asked} {thing} by {bot}: {other:?}"),
        }
    }
    let lands = match lands.len() {
        0 => "nobody".to_string(),
        5 => "everybody".to_string(),
        _ => lands.join(" "),
    };
    let codes: Vec<_> = codes.into_iter().collect();
    match codes.is_empty() {
        true => format!("{thing} {asked}: {lands}"),
        false => format!("{thing} {asked}: {lands} | {}", codes.join(" ")),
    }
}

#[test]
fn each_act_says_who_may_do_it() {
    let state = world();
    let rows = THINGS
        .iter()
        .flat_map(|thing| ACTS.map(|act| row(&state, act, thing)));
    let rows: Vec<_> = rows.filter(|row| !row.ends_with(": everybody")).collect();
    let expected = "\
bot:gamma retype: alpha beta | HandleDeclined RetypeCarriesGuardedKeys
bot:gamma archive: alpha beta gamma assistant | HandleDeclined
bot:gamma restore: alpha beta gamma assistant | HandleDeclined
bot:gamma merge: alpha | HandleDeclined MergeCarriesGuardedKeys
bot:assistant rename: nobody | ShippedBotKeepsItsHandle
bot:assistant retype: nobody | ShippedBotKeepsItsHandle
bot:assistant archive: assistant | HandleDeclined
bot:assistant restore: assistant | HandleDeclined
bot:assistant merge: nobody | ShippedBotKeepsItsHandle
bot:defrag rename: nobody | ShippedBotKeepsItsHandle
bot:defrag retype: nobody | ShippedBotKeepsItsHandle
bot:defrag archive: assistant | HandleDeclined
bot:defrag restore: assistant | HandleDeclined
bot:defrag merge: nobody | ShippedBotKeepsItsHandle
role:gamma rename: gamma assistant | HandleDeclined
role:gamma retype: gamma assistant | HandleDeclined
role:gamma move: gamma assistant | HandleDeclined
role:gamma archive: gamma assistant | HandleDeclined
role:gamma restore: gamma assistant | HandleDeclined
role:gamma merge: assistant | HandleDeclined
thread:gamma retype: alpha beta | RetypeCarriesGuardedKeys
thread:gamma merge: alpha beta | MergeCarriesGuardedKeys
bot-request:gamma retype: nobody | RetypeCarriesGuardedKeys
bot-request:gamma merge: nobody | MergeCarriesGuardedKeys
document:gamma retype: nobody | DocumentKeepsItsKind
topic:instance rename: nobody | SettingsRecordStays
topic:instance retype: nobody | SettingsRecordStays
topic:instance move: nobody | SettingsRecordStays
topic:instance archive: nobody | SettingsRecordStays
topic:instance merge: nobody | SettingsRecordStays
person:lisa retype: nobody | RenameWouldUnseatTheOperator
person:lisa archive: nobody | ArchiveWouldUnseatTheOperator
person:lisa merge: nobody | MergeWouldUnseatTheOperator";
    assert_eq!(rows.join("\n"), expected, "{}", rows.join("\n"));
}

/// `thing` with these keys, given the handle `to` by a bot. `before` is what happened first.
fn retyped(
    thing: &str,
    sets: &[(&str, &str)],
    before: &[ClaimEvent],
    to: &str,
) -> Result<(), MemoryError> {
    let handles = ["bot:gamma", "work:beta", thing];
    let things = handles.map(|handle| Thing {
        handle,
        sets: if handle == thing { sets } else { &[] },
        ..Thing::default()
    });
    let mut state = state_of(&things);
    revised(&mut state, thing, false);
    before.iter().for_each(|event| apply(&mut state, event));
    let (by, at) = (Actor::Bot(id("bot:gamma")), jiff::Timestamp::UNIX_EPOCH);
    let request = RenameRequest {
        from: id(thing),
        to: id(to),
        parent: None,
        day: day(2),
        token: None,
        reason: None,
    };
    tried(&state, by, at, |turn| turn.rename(&request).map(drop)).map(drop)
}

/// **Work that was finished stays finished as a project**, whatever has happened to its needs since.
/// A thing that no such rule stood over is asked as if it finished now.
#[test]
fn a_finished_thing_is_asked_about_its_needs_only_when_nothing_asked_before() {
    let need = marked_stored_handle("work:beta");
    let sets = [(DEPENDS_ON, need.as_str()), (STATUS, "done")];
    retyped("work:alpha", &sets, &[], "project:alpha").expect("it was finished as work");
    retyped("project:alpha", &sets, &[], "work:alpha").expect("it was finished as a project");
    let refused = retyped("thing:alpha", &sets, &[], "work:alpha");
    let unmet = matches!(refused, Err(MemoryError::UnmetNeeds { .. }));
    assert!(unmet, "{refused:?}");
}

/// **A document keeps its kind while a section stands**, and may change it once none does.
#[test]
fn a_document_whose_sections_are_all_archived_may_change_its_kind() {
    let (sets, thing) = ([(document::ORDER, "a")], "document:alpha");
    let refused = retyped(thing, &sets, &[], "topic:alpha");
    assert!(refused.says_no("DocumentKeepsItsKind", &[]), "{refused:?}");
    let gone = archived("document:alpha#f1", "f1", thing);
    retyped(thing, &sets, &[gone], "topic:alpha").expect("no section stands");
}
