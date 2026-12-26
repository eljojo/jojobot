//! **One claim through capture, revision, history and each way a State comes to hold it.**
//! The cases write through the write handle and read through the reads handle. Each read is
//! made three times: over the live State, over a replay of the log from nothing, and over a
//! snapshot taken part of the way with the rest of the log applied to it.

use std::sync::{Arc, Mutex};

use jiff::civil::date;

use super::{ClaimEvent, Reads, State, Writes};
use crate::log::projection::{FamilyLender, FamilyPort, FamilyView, Member};
use crate::log::{Event, Position};
use crate::memory::testing::state_log::StateLog;
use crate::memory::{
    EntityId, Fact, FactAddress, FactPatch, FactStatus, NewEntity, NewFact, Override, Provenance,
    Standing, kinds,
};
use crate::testing::*;

/// The append boundary in memory, keeping each event with its place in the log.
struct Log {
    state: Mutex<State>,
    events: Mutex<Vec<(Position, Event<ClaimEvent>)>>,
}

impl Log {
    fn append(&self, event: Event<ClaimEvent>) {
        let mut events = self.events.lock().expect("the events lock");
        let position = Position(events.len() as u64 + 1);
        self.state
            .lock()
            .expect("the State lock")
            .apply_at(&event, position);
        events.push((position, event));
    }

    fn mark(&self) -> usize {
        self.events.lock().expect("the events lock").len()
    }
}

impl FamilyLender for Log {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        self.state.lend(read)
    }
}

#[async_trait::async_trait]
impl FamilyPort for Log {
    async fn settle(&self) -> Result<(), crate::log::LogError> {
        Ok(())
    }
    async fn submit(
        &self,
        receipt: Option<(crate::request::Reservation, String)>,
        members: Vec<Member>,
        _at: jiff::Timestamp,
    ) -> Result<(), crate::log::LogError> {
        assert!(receipt.is_none(), "these cases append claims alone");
        for member in members {
            let Member::Claims(event) = member else {
                panic!("these cases append claims alone");
            };
            self.append(event);
        }
        Ok(())
    }
}

fn reads_over(state: State) -> Reads {
    Reads::new(Arc::new(StateLog(Mutex::new(state))), Arc::new(|| Ok(())))
}

/// The handle without its kind, which is the name a case gives the thing.
fn slug(handle: &str) -> &str {
    handle.split_once(':').map_or(handle, |(_, slug)| slug)
}

struct World {
    log: Arc<Log>,
    writes: Writes,
}

fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

/// A log with the shipped kinds, the writing bot and `things`.
async fn world(things: &[&str]) -> World {
    let log = Arc::new(Log {
        state: Mutex::new(State::default()),
        events: Mutex::new(Vec::new()),
    });
    let shipped = super::import::reconcile_kinds(&State::default(), &kinds::SHIPPED, &[]);
    for event in shipped {
        log.append(event);
    }
    let writes = Writes::over_log(log.clone(), crate::clock::Clock::Real);
    for handle in ["bot:gamma"].iter().chain(things) {
        writes
            .add_entity(NewEntity::new(id(handle), slug(handle), "fixture"))
            .await
            .expect("add")
            .written()
            .expect("added");
    }
    World { log, writes }
}

impl World {
    fn reads(&self) -> Reads {
        Reads::new(self.log.clone(), Arc::new(|| Ok(())))
    }

    async fn capture(&self, fact: NewFact) -> Fact {
        self.writes
            .capture(
                fact.with_written_by_bot(Some(id("bot:gamma")))
                    .with_session(Some("run-a".into())),
            )
            .await
            .expect("capture")
            .written()
            .expect("captured")
    }

    async fn edit(&self, address: &FactAddress, patch: FactPatch) {
        self.writes
            .update_fact(
                address,
                patch.with_session(Some("run-b".into())),
                &id("bot:gamma"),
            )
            .await
            .expect("edit")
            .written()
            .expect("edited");
    }

    /// The replay from nothing and the snapshot at `mark` answer `read` as the live State does.
    fn same_after_replay<T: std::fmt::Debug>(&self, mark: usize, read: impl Fn(&Reads) -> T) {
        let live = format!("{:?}", read(&self.reads()));
        let events = self.log.events.lock().expect("the events lock");

        let mut cold = State::default();
        for (position, event) in events.iter() {
            cold.apply_at(event, *position);
        }
        assert_eq!(
            format!("{:?}", read(&reads_over(cold))),
            live,
            "cold replay"
        );

        let mut before = State::default();
        for (position, event) in events.iter().take(mark) {
            before.apply_at(event, *position);
        }
        let mut restored = serde_json::from_slice::<State>(
            &serde_json::to_vec(&before).expect("the State serializes"),
        )
        .expect("the snapshot reads back")
        .restored()
        .expect("the snapshot is one a log built");
        for (position, event) in events.iter().skip(mark) {
            restored.apply_at(event, *position);
        }
        assert_eq!(
            format!("{:?}", read(&reads_over(restored))),
            live,
            "snapshot and tail"
        );
    }
}

/// A claim that sets `colour` on its subject.
fn colour(subject: &str, content: &str, value: &str) -> NewFact {
    build_new_fact(id(subject), content, date(2026, 4, 1))
        .with_fields([("colour".to_string(), value.to_string())].into())
        .with_sets(["colour".to_string()].into())
}

fn set_colour(value: &str) -> FactPatch {
    build_fact_patch()
        .with_fields([("colour".to_string(), value.to_string())].into())
        .with_sets(["colour".to_string()].into())
}

fn clear_colour() -> FactPatch {
    build_fact_patch().with_clear_fields(vec!["colour".to_string()])
}

/// The value the thing holds, the values written under the key in order, and how many
/// writes each of the two claims has.
fn colour_now(
    reads: &Reads,
    older: &Fact,
    newer: &Fact,
) -> (Option<String>, Vec<Option<String>>, [usize; 2]) {
    let held = reads
        .fields(&id("thing:alpha"))
        .expect("the thing's fields")
        .get("colour")
        .cloned();
    let key = reads
        .history(&id("thing:alpha"), "colour")
        .expect("the key's history")
        .into_iter()
        .map(|write| write.value)
        .collect();
    let writes = |claim: &Fact| {
        reads
            .claim_history(&claim.address())
            .expect("the claim's history")
            .len()
    };
    (held, key, [writes(older), writes(newer)])
}

fn text(values: &[Option<&str>]) -> Vec<Option<String>> {
    values.iter().map(|v| v.map(str::to_string)).collect()
}

/// **Two claims set one key.** At each step the case states the value the thing holds, the
/// writes of the key and the writes of each claim.
#[tokio::test]
async fn two_claims_that_set_one_key_keep_both_histories_at_each_step() {
    let world = world(&["thing:alpha"]).await;
    let older = world
        .capture(colour("thing:alpha", "painted red", "red"))
        .await;
    let newer = world
        .capture(colour("thing:alpha", "painted blue", "blue"))
        .await;
    let (red, blue) = (Some("red"), Some("blue"));
    assert_eq!(
        colour_now(&world.reads(), &older, &newer),
        (blue.map(str::to_string), text(&[red, blue]), [1, 1]),
        "two captures"
    );
    let mark = world.log.mark();
    let at_this_cut = |world: &World| {
        world.same_after_replay(mark, |reads| {
            (
                colour_now(reads, &older, &newer),
                reads.recall(&id("thing:alpha")),
                reads.claim_history(&older.address()),
                reads.claim_history(&newer.address()),
            )
        })
    };

    world.edit(&older.address(), set_colour("red")).await;
    assert_eq!(
        colour_now(&world.reads(), &older, &newer),
        (red.map(str::to_string), text(&[red, blue, red]), [2, 1]),
        "the older value asserted again"
    );
    at_this_cut(&world);

    world
        .edit(
            &newer.address(),
            build_fact_patch().with_content(Some("painted blue last spring".into())),
        )
        .await;
    assert_eq!(
        colour_now(&world.reads(), &older, &newer),
        (red.map(str::to_string), text(&[red, blue, red]), [2, 2]),
        "words alone write no key"
    );
    at_this_cut(&world);

    // The history records this clear, and the thing keeps the other claim's value.
    world.edit(&newer.address(), clear_colour()).await;
    assert_eq!(
        colour_now(&world.reads(), &older, &newer),
        (
            red.map(str::to_string),
            text(&[red, blue, red, None]),
            [2, 3]
        ),
        "a clear by the claim that does not hold the value"
    );
    at_this_cut(&world);

    world.edit(&older.address(), clear_colour()).await;
    assert_eq!(
        colour_now(&world.reads(), &older, &newer),
        (None, text(&[red, blue, red, None, None]), [3, 3]),
        "a clear by the holder"
    );
    at_this_cut(&world);
}

/// **A withdrawn claim leaves the histories in place and gives up its value.**
#[tokio::test]
async fn a_withdrawn_claim_gives_up_its_value_and_keeps_its_history() {
    let world = world(&["thing:alpha"]).await;
    let older = world
        .capture(colour("thing:alpha", "painted red", "red"))
        .await;
    let newer = world
        .capture(colour("thing:alpha", "painted blue", "blue"))
        .await;
    let mark = world.log.mark();

    world
        .writes
        .retract(
            &newer.address(),
            Some("never painted"),
            date(2026, 4, 3),
            &id("bot:gamma"),
            Some("run-b"),
        )
        .await
        .expect("retract");
    let (red, blue) = (Some("red"), Some("blue"));
    assert_eq!(
        colour_now(&world.reads(), &older, &newer),
        (red.map(str::to_string), text(&[red, blue]), [1, 2]),
        "the value of the claim that still stands"
    );
    let taken_back = world
        .reads()
        .claim_history(&newer.address())
        .expect("history");
    assert_eq!(taken_back[0].status, FactStatus::Active);
    assert_eq!(taken_back[1].status, FactStatus::Archived);

    world.same_after_replay(mark, |reads| {
        (
            colour_now(reads, &older, &newer),
            reads.recall(&id("thing:alpha")),
            reads.claim_history(&newer.address()),
        )
    });
}

/// **A merge into a thing that holds the same label.** The moved claim takes a new address,
/// a claim derived from it follows, and dates, standing and writer stay, live, after a
/// replay and after a snapshot.
#[tokio::test]
async fn a_merged_claim_with_a_colliding_label_keeps_what_it_said() {
    let world = world(&["person:homer", "person:bart", "thing:alpha"]).await;
    let kept = world
        .capture(build_new_fact(id("person:homer"), "kept", date(2026, 4, 1)))
        .await;
    let moved = world
        .capture(
            build_new_fact(id("person:bart"), "moved", date(2020, 1, 1))
                .with_provenance(Provenance::Testimony)
                .with_standing(Some(Standing::Open)),
        )
        .await;
    assert_eq!(kept.id, moved.id, "the two labels collide");
    let derived = world
        .capture(
            build_new_fact(id("thing:alpha"), "worked out", date(2026, 4, 2))
                .with_derived_from(Some(moved.address()))
                .with_refs(vec![id("person:bart")]),
        )
        .await;
    let mark = world.log.mark();

    world
        .writes
        .merge(
            &id("person:bart"),
            &id("person:homer"),
            Some("filed twice"),
            date(2026, 4, 3),
            &id("bot:gamma"),
            Some("run-b"),
        )
        .await
        .expect("merge");

    let reads = world.reads();
    let survivor = reads.recall(&id("person:homer")).expect("the survivor");
    let now = survivor
        .iter()
        .find(|claim| claim.content == "moved")
        .expect("the moved claim");
    assert_ne!(now.id, kept.id, "a label of its own");
    assert_eq!(now.home, id("person:homer"));
    assert_eq!(now.provenance, Provenance::Testimony);
    assert_eq!(now.standing, Standing::Open);
    assert_eq!(now.recorded_at, date(2020, 1, 1), "the day it was made");
    assert_eq!(now.inserted_at, moved.inserted_at, "the moment it came in");
    assert!(now.inserted_at.is_some());

    let pointing = reads.recall(&id("thing:alpha")).expect("the derived claim")[0].clone();
    assert_eq!(
        pointing.derived_from,
        Some(now.address()),
        "the source follows"
    );
    assert_eq!(
        pointing.refs,
        vec![id("person:homer")],
        "the reference follows"
    );

    let written = reads.claim_history(&now.address()).expect("history");
    assert_eq!(written[0].content, "moved");
    assert_eq!(written[0].session.as_deref(), Some("run-a"));
    assert_eq!(written[0].bot, Some(id("bot:gamma")));
    assert_eq!(written[0].recorded_at, date(2020, 1, 1));

    let (address, derived_address) = (now.address(), derived.address());
    world.same_after_replay(mark, |reads| {
        (
            reads.recall(&id("person:homer")),
            reads.recall(&id("thing:alpha")),
            reads.claim_history(&address),
            reads.claim_history(&derived_address),
        )
    });
}

/// **A mention is stored as the thing and served as its handle of today.** A rename changes
/// what a read serves and changes no stored byte.
#[tokio::test]
async fn a_rename_changes_the_served_words_and_no_stored_word() {
    let world = world(&["thing:alpha", "thing:beta"]).await;
    let said = world
        .capture(build_new_fact(
            id("thing:alpha"),
            "sits beside @thing:beta",
            date(2026, 4, 1),
        ))
        .await;
    let stored = |world: &World| {
        world
            .log
            .events
            .lock()
            .expect("the events lock")
            .iter()
            .filter_map(|(_, event)| match &event.payload {
                ClaimEvent::RecordCreated { claim, .. } => Some(claim.content.clone()),
                _ => None,
            })
            .find(|content| content.starts_with("sits beside"))
            .expect("the stored claim")
    };
    let before = stored(&world);
    assert!(!before.contains("thing:beta"), "{before}");

    world
        .writes
        .rename_entity(
            &id("thing:beta"),
            &id("thing:tau"),
            None,
            date(2026, 4, 2),
            Override::default(),
            None,
        )
        .await
        .expect("rename");

    assert_eq!(stored(&world), before);
    let served = world.reads().recall(&id("thing:alpha")).expect("recall");
    assert_eq!(served[0].content, "sits beside @thing:tau");
    assert_eq!(served[0].address(), said.address());
}

/// **An imported claim with an empty list does not say what it pointed at.** A claim
/// written after the import with an empty list says it pointed at nothing. A replay
/// and a snapshot keep the two apart.
#[tokio::test]
async fn an_imported_empty_list_stays_apart_from_a_written_one() {
    let world = world(&["thing:alpha"]).await;
    let imported = world
        .capture(build_new_fact(
            id("thing:alpha"),
            "carried over",
            date(2026, 4, 1),
        ))
        .await;
    world.log.append(super::import::import_completed(1));
    let mark = world.log.mark();
    let written = world
        .capture(build_new_fact(
            id("thing:alpha"),
            "written since",
            date(2026, 4, 2),
        ))
        .await;

    let lists = |reads: &Reads, claim: &Fact| {
        let history = reads
            .claim_history(&claim.address())
            .expect("the claim's history");
        (history[0].refs.clone(), history[0].stands_for.clone())
    };
    let reads = world.reads();
    assert_eq!(lists(&reads, &imported), (None, None));
    assert_eq!(
        lists(&reads, &written),
        (Some(Vec::new()), Some(Vec::new()))
    );
    world.same_after_replay(mark, |reads| {
        (lists(reads, &imported), lists(reads, &written))
    });
}
