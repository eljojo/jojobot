//! What each voice is asked of a claim, and what is asked of an edit that is not asked of a new
//! claim.

use super::*;
use crate::log::claims::tests::{Thing, state_of};
use crate::log::claims::tried;
use crate::memory::FactId;
use crate::memory::owned::OVERLAY_NAME;
use crate::testing::*;

const ALPHA: &str = "thing:alpha";

/// `act` in a change by `by` over a thing that holds one claim.
fn over_a_thing(by: Actor, act: impl FnOnce(&mut Turn<'_>, &EntityId)) {
    let state = state_of(&[Thing {
        handle: ALPHA,
        ..Thing::default()
    }]);
    let at = Timestamp::from_second(1_800_000_000).expect("a moment");
    tried(&state, by, at, |turn| {
        act(turn, &EntityId(ALPHA.into()));
        Ok(())
    })
    .expect("the turn is whole");
}

fn says(words: &str, key: Option<&str>) -> FactPatch {
    let keys = key.map(|key| (key.to_string(), "2026-04-20".to_string()));
    let day = jiff::civil::date(2026, 4, 19);
    let claim = build_new_fact(EntityId(ALPHA.into()), words, day);
    claim.with_fields(keys.into_iter().collect()).said()
}

/// **Only the build writes the name it keeps over its own record.**
#[test]
fn only_a_supply_writes_the_key_of_an_overlay() {
    for voice in [Voice::Caller, Voice::First, Voice::Supply] {
        over_a_thing(Actor::Operator, |turn, thing| {
            let written = turn.new_claim(voice, thing, says("a name", Some(OVERLAY_NAME)));
            assert_eq!(written.is_ok(), voice == Voice::Supply, "{written:?}");
        });
    }
}

/// **Nobody sends the mark of a stored link**, whoever speaks and whatever the key.
#[test]
fn no_voice_sends_the_mark_of_a_link() {
    let voices = [Voice::Caller, Voice::First, Voice::Supply];
    for voice in voices.into_iter().chain([Voice::Engine, Voice::AsSaid]) {
        over_a_thing(Actor::Operator, |turn, thing| {
            let mut marked = says("a claim", None);
            marked.fields = [("k".to_string(), "thing:alpha, @#x".to_string())].into();
            let written = turn.new_claim(voice, thing, marked);
            assert!(
                matches!(written, Err(MemoryError::InvalidFact(_))),
                "{written:?}"
            );
        });
    }
}

/// **A key jojobot works out is refused on a new claim**, and an edit may carry it.
#[test]
fn a_key_of_ours_is_refused_on_a_new_claim_and_not_on_an_edit() {
    over_a_thing(Actor::Operator, |turn, thing| {
        let made = turn.capture(thing, says("due", Some("due_on")));
        assert!(made.is_err(), "{made:?}");
        let note = says("a note", None);
        let note = turn.capture(thing, note).expect("a claim");
        let label = turn.fact(&note).expect("the claim").id;
        let patch = build_fact_patch().with_fields(says("", Some("due_on")).fields);
        let edited = turn.edit(&FactAddress::new(thing.clone(), FactId(label.0)), patch);
        assert!(edited.is_ok(), "{edited:?}");
    });
}

/// **The first claim of a thing is filed under nobody when a run makes it**, and the change goes on
/// under the bot after it.
#[test]
fn the_first_claim_of_a_made_thing_is_told_by_its_run_alone() {
    let bot = Actor::Bot(EntityId("bot:gamma".into()));
    over_a_thing(bot.clone(), |turn, thing| {
        turn.run = Some(RunId("run-a".into()));
        let mut filed = |voice| {
            let from = turn.change.events.len();
            turn.new_claim(voice, thing, says("a claim", None))
                .expect("it lands");
            turn.change.events[from].actor.clone()
        };
        let nobody = Actor::System(BOTLESS_ACTOR.into());
        assert_eq!(filed(Voice::First), Some(nobody));
        assert_eq!(filed(Voice::Caller), Some(bot));
    });
}

/// **The reason of a restore is stored as it was sent**, so it may name a thing that nobody made.
#[test]
fn the_words_of_a_restore_are_not_bound() {
    for voice in [Voice::Engine, Voice::AsSaid] {
        over_a_thing(Actor::Operator, |turn, thing| {
            let made = turn.new_claim(voice, thing, says("found under @thing:omega", None));
            assert_eq!(made.is_ok(), voice == Voice::AsSaid, "{made:?}");
        });
    }
}

/// **The words of a new entry draw its edge**, and an edit that names another thing keeps it.
#[test]
fn an_edit_of_an_entry_draws_no_edge() {
    let state = state_of(&["list:alpha", ALPHA, "thing:beta"].map(|handle| Thing {
        handle,
        ..Thing::default()
    }));
    let list = EntityId("list:alpha".into());
    let at = Timestamp::from_second(1_800_000_000).expect("a moment");
    let entry = |thing: &str| {
        says(&format!("Paint @{thing}"), None)
            .with_fields([(memory::document::ORDER.to_string(), "1".to_string())].into())
            .with_provenance(Some(memory::Provenance::Inference))
    };
    tried(&state, Actor::Operator, at, |turn| {
        let made = turn.capture(&list, entry(ALPHA))?;
        let held = turn.fact(&made)?;
        assert_eq!(held.edge.as_ref().expect("an edge").object.0, ALPHA);
        turn.edit(&held.address(), entry("thing:beta"))?;
        assert_eq!(turn.fact(&made)?.edge, held.edge);
        Ok(())
    })
    .expect("both land");
}

/// **What a caller says of a role by the name it wore is filed under the name it wears**, and a
/// claim that holds the lease is not taken back by a caller.
#[test]
fn a_role_is_written_under_its_name_and_a_caller_takes_no_lease_back() {
    let held = [
        ("holder", "session:contract-gamma-run"),
        ("claimed_at", "2026-04-19T00:00:00Z"),
    ];
    let state = state_of(&[Thing {
        handle: "role:alpha",
        wore: &["role:omega"],
        sets: &held,
        ..Thing::default()
    }]);
    let at = Timestamp::from_second(1_800_000_000).expect("a moment");
    let day = jiff::civil::date(2026, 4, 19);
    tried(&state, Actor::Operator, at, |turn| {
        let note = turn.capture(&EntityId("role:omega".into()), says("a note", None))?;
        assert_eq!(turn.fact(&note)?.subject.0, "role:alpha");
        let lease = FactAddress::new(EntityId("role:alpha".into()), FactId("f1".into()));
        let taken = turn.retract(&lease, Some("not ours"), day);
        let refused = taken.err().map(|refused| refused.is("RoleFieldGuarded"));
        assert_eq!(refused, Some(true));
        Ok(())
    })
    .expect("the turn is whole");
}
