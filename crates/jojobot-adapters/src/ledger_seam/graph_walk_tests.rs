//! **What `walk` and `walk_in_window` answer over the State the seam holds, and how much
//! of it a window reads.** The things are written through the seam and the walk reads
//! them back through `Reads`, as a served view does.

use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::memory::filter::{Direction, Order};
use jojobot_domain::memory::graph::{
    Follow, GraphQuery, Object, Selected, Selection, Window, walk, walk_in_window,
};
use jojobot_domain::memory::guard::override_token;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::search::DocScan;
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{EntityId, EntityKind, Guarded, NewEntity, NewFact};
use jojobot_domain::session::{EntryId, JournalEntry, SessionState};

use super::logstore_tests::{booted, reads_of};
use super::{Seam, SeamPort};
use crate::testing::log_harness::LogHarness;

/// A seam with no things, and a handle over its port.
async fn an_empty_seam() -> (Arc<Seam>, Writes) {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let writes = Writes::over_log(Arc::new(SeamPort(seam.clone())), Clock::Real);
    (seam, writes)
}

/// A name for the `i`th of sixty things: five letters, none a prefix of another, so the
/// near-miss screen holds no two of them against each other as it would sixty numbered
/// names.
fn word(i: usize) -> String {
    let mut n = i * 7919 + 12345;
    (0..5)
        .map(|_| {
            let letter = (b'a' + (n % 26) as u8) as char;
            n /= 26;
            letter
        })
        .collect()
}

/// Create the `i`th thing of a sixty, a place named by its own word.
async fn staged(writes: &Writes, id: &EntityId, i: usize) {
    let new = NewEntity::new(id.clone(), word(i), "fixture");
    match writes
        .add_entity(new.clone())
        .await
        .expect("the write answers")
    {
        Guarded::Written(_) => {}
        // Sixty names are many for the screen; the fixture lifts it as a caller does.
        Guarded::Blocked {
            attempted,
            candidates,
        } => {
            let lifted = NewEntity {
                override_token: Some(override_token(&attempted, &candidates)),
                override_reason: Some("a fixture of sixty similar names".into()),
                ..new
            };
            writes
                .add_entity(lifted)
                .await
                .expect("the write answers")
                .written()
                .expect("the lifted write lands");
        }
    }
}

fn selecting(select: Selection) -> GraphQuery {
    GraphQuery {
        select,
        ..GraphQuery::default()
    }
}

fn handles(found: &[Object]) -> Vec<&str> {
    found.iter().map(|o| o.entity.id.as_str()).collect()
}

/// A minimal run, projected as the sessions a caller hands a walk are.
fn a_run(bot: &str, id: &str, focus: &str, text: &str) -> DocScan {
    use jojobot_domain::log::sessions::{KeyTrail, Run, Window};
    jojobot_domain::session::projected(
        &Run {
            run: jojobot_domain::log::RunId(id.into()),
            id: jojobot_domain::log::SessionCardId(id.into()),
            sid: None,
            bot: jojobot_domain::log::ObjectId(bot.into()),
            agent: None,
            focus: focus.into(),
            started_at: "2026-07-24T09:00:00Z".parse().expect("a timestamp"),
            state: SessionState::Active,
            timezone: None,
            started_on: None,
            stated_day: None,
            served_chars: 0,
            window: Window::Closed,
            charter_told_at: None,
            key_trail: KeyTrail {
                retired: None,
                taken_at: None,
                displaced_by: None,
            },
            entries: vec![JournalEntry {
                id: EntryId("e1".into()),
                at: "2026-07-24T09:05:00Z".parse().expect("a timestamp"),
                on: None,
                text: text.into(),
                touched: None,
                beat: None,
                closing_focus: None,
                closing: false,
            }],
        },
        &EntityId(bot.into()),
    )
}

/// **A browse by one kind answers that kind alone.** The objects, what archival and a
/// fold left out, what another identity's runs were counted as, and the children of
/// one parent all come back as the fixture holds them. The cases that need the whole
/// listing still answer: a named handle, a walk and a query naming no kind.
#[tokio::test]
async fn a_kind_only_walk_answers_that_kind_and_what_it_counted() {
    let (seam, writes) = an_empty_seam().await;
    for (handle, name, parent) in [
        ("place:springfield", "Springfield", None),
        ("place:quahog", "Quahog", None),
        ("place:contract-atlas", "Atlas", None),
        ("place:gorge-spot", "Gorge Spot", Some("place:springfield")),
        ("place:far-country", "Far Country", None),
        ("person:bart", "Bart", None),
        ("person:kenny", "Kenny", None),
        ("place:wharf-road", "Wharf Road", None),
    ] {
        let mut new = NewEntity::new(EntityId(handle.into()), name, "user-named");
        new.parent = parent.map(|p| EntityId(p.into()));
        writes
            .add_entity(new)
            .await
            .expect("the fixture is written")
            .written()
            .expect("nothing collides");
    }
    writes
        .archive_entity(
            &EntityId("place:far-country".into()),
            "a mistaken write",
            None,
        )
        .await
        .expect("the place is archived");
    // **A thing folded into another keeps its row**, which a merge leaves behind.
    writes
        .merge(
            &EntityId("place:wharf-road".into()),
            &EntityId("place:contract-atlas".into()),
            Some("filed twice"),
            jiff::civil::date(2026, 10, 1),
            &EntityId("bot:gamma".into()),
            None,
        )
        .await
        .expect("the place is folded");
    let strangers_run = a_run("bot:delta", "contract-delta-run", "delta's own", "a beat");

    let asked = |select: Selection, follow: Option<Follow>| {
        let mut query = selecting(select);
        query.follow = follow;
        query
    };
    let places = || Selection {
        kind: Some(EntityKind::PLACE),
        asked_by: Some(EntityId("bot:gamma".into())),
        ..Selection::default()
    };

    let reads = reads_of(&seam);
    // The browse: that kind alone is answered.
    let browsed = walk(
        &reads,
        std::slice::from_ref(&strangers_run),
        &asked(places(), None),
    )
    .await
    .expect("a kind selects");
    assert_eq!(
        handles(&browsed.objects),
        vec![
            "place:contract-atlas",
            "place:gorge-spot",
            "place:quahog",
            "place:springfield"
        ],
        "every browsable place and no person, no run"
    );
    assert_eq!(
        browsed.archived_excluded, 1,
        "the archived place is counted"
    );
    assert_eq!(browsed.merged_excluded, 1, "the folded place is counted");
    assert_eq!(
        browsed.withheld, 0,
        "another bot's run is no place, so it is not counted against a place browse"
    );

    // The parent narrows the same set.
    let children = walk(
        &reads,
        &[],
        &asked(
            Selection {
                parent: Some(EntityId("place:springfield".into())),
                ..places()
            },
            None,
        ),
    )
    .await
    .expect("a kind and a parent select");
    assert_eq!(handles(&children.objects), vec!["place:gorge-spot"]);

    // The sessions the caller hands in join the listing, and a run is found by its own
    // kind: the run the caller owns is there while the other bot's is counted.
    let own_run = a_run("bot:gamma", "contract-gamma-run", "gamma's own", "a beat");
    let runs = walk(
        &reads,
        &[own_run, strangers_run.clone()],
        &asked(
            Selection {
                kind: Some(EntityKind::SESSION),
                asked_by: Some(EntityId("bot:gamma".into())),
                ..Selection::default()
            },
            None,
        ),
    )
    .await
    .expect("runs select");
    assert_eq!(handles(&runs.objects), vec!["session:contract-gamma-run"]);
    assert_eq!(
        runs.withheld, 1,
        "the other bot's run is counted, not shown"
    );

    // The whole listing, wherever the walk may reach past one kind.
    let named = Selection {
        subject: Some(EntityId("place:springfield".into())),
        ..places()
    };
    let unkinded = Selection {
        parent: Some(EntityId("place:springfield".into())),
        asked_by: Some(EntityId("bot:gamma".into())),
        ..Selection::default()
    };
    for (what, query) in [
        ("a named handle", asked(named, None)),
        ("a walk", asked(places(), Some(Follow::hop()))),
        ("a query naming a parent and no kind", asked(unkinded, None)),
    ] {
        walk(&reads, &[], &query).await.expect(what);
    }
}

/// **A browse reads the objects its window will serve and stops there.** Sixty places
/// each hold a record; the room has space for 35 of them at 100 apiece. The read takes
/// the 36th, the first that overflows, and not the 24 behind it. What it did not read
/// is counted: none before the window and 24 after it.
///
/// Paired with the same browse read in full: the objects it did read are the ones the
/// full read has in the same places, field for field, so reading less never meant
/// reading differently. And with an offset the objects before it are not read at all.
#[tokio::test]
async fn a_windowed_browse_reads_what_fits_and_counts_what_it_did_not() {
    let (seam, writes) = an_empty_seam().await;
    let names: Vec<EntityId> = (0..60)
        .map(|i| EntityId::new(EntityKind::PLACE, format!("window-{i:02}")))
        .collect();
    for (i, id) in names.iter().enumerate() {
        staged(&writes, id, i).await;
        writes
            .capture(NewFact::about(
                id.clone(),
                "was visited",
                jiff::civil::date(2026, 10, 1),
            ))
            .await
            .expect("the record is written");
    }
    let query = selecting(Selection {
        kind: Some(EntityKind::PLACE),
        ..Selection::default()
    });
    let cost = |_: &Object| 100usize;
    let window = |offset: usize| Window {
        offset,
        budget: 3_500,
        size_of: &cost,
    };

    let reads = reads_of(&seam);
    let read = walk_in_window(&reads, &[], &query, Some(window(0)))
        .await
        .expect("a kind selects");
    assert_eq!(
        read.objects.len(),
        36,
        "the 35 that fit and the one that overflowed are read, and no other"
    );
    assert_eq!((read.skipped, read.left_over), (0, 24));
    assert_eq!(
        handles(&read.objects)[..2],
        [names[0].as_str(), names[1].as_str()]
    );

    let full = walk(&reads, &[], &query).await.expect("a kind selects");
    assert_eq!(
        full.objects.len(),
        60,
        "the read in full answers every object, which is what the window saves"
    );
    assert_eq!((full.skipped, full.left_over), (0, 0));
    for (windowed, whole) in read.objects.iter().zip(&full.objects) {
        assert_eq!(
            format!("{windowed:?}"),
            format!("{whole:?}"),
            "an object read in a window is the object the full read has"
        );
    }
    assert_eq!(
        (read.withheld, read.archived_excluded, read.merged_excluded),
        (full.withheld, full.archived_excluded, full.merged_excluded),
        "what the selection counted does not depend on what was read"
    );

    let later = walk_in_window(&reads, &[], &query, Some(window(10)))
        .await
        .expect("a kind selects");
    assert_eq!(
        later.objects.len(),
        36,
        "the ten before the offset are not read"
    );
    assert_eq!((later.skipped, later.left_over), (10, 14));
    assert_eq!(handles(&later.objects)[0], names[10].as_str());
}

/// **A windowed browse in order reads the front of the order and no more.** Sixty
/// places each hold a size; many tie, one holds a word where a number goes, and one
/// holds none. The head of the ordering names the first dozen and the ties of the last,
/// and a window the room fits inside it reads those objects only.
///
/// Paired: a window that reaches past a head that was cut is not served from it. It
/// reads what it always read, and its objects are the full read's, in the same places,
/// for a room that runs past the head and for an offset that starts beyond it.
#[tokio::test]
async fn an_ordered_window_is_served_from_the_head_of_the_order_and_never_past_it() {
    let harness = LogHarness::boot(
        &Provisions::default(),
        &[DeclaredType::new(
            "place",
            vec![Field::new("size", ValueType::Number)],
        )],
    )
    .await;
    let (writes, reads) = (&harness.writes, &harness.reads);
    let names: Vec<EntityId> = (0..60)
        .map(|i| EntityId::new(EntityKind::PLACE, format!("window-{i:02}")))
        .collect();
    for (i, id) in names.iter().enumerate() {
        staged(writes, id, i).await;
        let size = match i {
            13 => "many".to_string(),
            _ => (i % 9).to_string(),
        };
        let mut fact = NewFact::about(id.clone(), "was visited", jiff::civil::date(2026, 10, 1));
        if i != 41 {
            fact.fields.insert("size".into(), size);
            fact.sets.insert("size".into());
        }
        writes.capture(fact).await.expect("the record is written");
    }
    let mut query = selecting(Selection {
        kind: Some(EntityKind::PLACE),
        order: Some(Order::new("size", Direction::Ascending)),
        ..Selection::default()
    });
    let full = walk(reads, &[], &query).await.expect("a kind selects");
    assert_eq!(full.objects.len(), 60);
    assert_eq!(
        handles(&full.objects)[..3],
        [names[0].as_str(), names[9].as_str(), names[18].as_str()],
        "the full read places the smallest first, and a tie in the order it came in"
    );
    assert_eq!(
        handles(&full.objects)[58..],
        [names[13].as_str(), names[41].as_str()],
        "a word where a number goes and no value at all come last"
    );
    let head = reads
        .ordered_first_k(
            "size",
            ValueType::Number,
            Direction::Ascending,
            Some(EntityKind::PLACE),
            None,
            12,
        )
        .await
        .expect("a head");
    assert!(
        head.cut,
        "{} of 58 placed things stand in the head",
        head.head.len()
    );
    assert!(head.head.len() >= 12, "the ties of the last are not cut");
    query.select.ordered_head = Some(head.clone());

    let cost = |_: &Object| 100usize;
    let window = |offset: usize, budget: usize| Window {
        offset,
        budget,
        size_of: &cost,
    };
    let same_as_full = |served: &Selected, from: usize| {
        let served: Vec<&str> = handles(&served.objects);
        let whole: Vec<&str> = handles(&full.objects[from..from + served.len()]);
        assert_eq!(served, whole, "the objects from {from}, in order");
    };

    // Five fit, and the sixth is the one that overflows.
    let inside = walk_in_window(reads, &[], &query, Some(window(0, 500)))
        .await
        .expect("a kind selects");
    assert_eq!(
        inside.objects.len(),
        6,
        "the five that fit and the one that overflowed, and no other"
    );
    assert_eq!((inside.skipped, inside.left_over), (0, 54));
    same_as_full(&inside, 0);

    // Past the head: a room for forty, and an offset beyond the head.
    for (offset, budget) in [(0, 4_000), (head.head.len() + 3, 500)] {
        let past = walk_in_window(reads, &[], &query, Some(window(offset, budget)))
            .await
            .expect("a kind selects");
        assert_eq!(
            handles(&past.objects),
            handles(&full.objects),
            "answered in full, as a question the window cannot serve is"
        );
        assert_eq!((past.skipped, past.left_over), (0, 0));
    }

    // A head that was not cut is every placed thing, and the rest follow in the order
    // they came in: the whole order is served.
    let whole_head = reads
        .ordered_first_k(
            "size",
            ValueType::Number,
            Direction::Ascending,
            Some(EntityKind::PLACE),
            None,
            100,
        )
        .await
        .expect("a head");
    assert!(!whole_head.cut);
    query.select.ordered_head = Some(whole_head);
    let all = walk_in_window(reads, &[], &query, Some(window(0, 100_000)))
        .await
        .expect("a kind selects");
    assert_eq!(all.objects.len(), 60);
    same_as_full(&all, 0);
}

/// 🚨 **A roots question over candidates the caller decided still asks whether the
/// parent stands, whether or not the parent is a candidate.** The index chose the
/// children of a standing parent that is not itself among the candidates: those
/// children are not roots, and the thing with no parent beside them is. Paired in one
/// answer so an empty answer cannot pass.
#[tokio::test]
async fn a_roots_question_over_decided_candidates_finds_a_parent_outside_them() {
    let (seam, writes) = an_empty_seam().await;
    writes
        .add_entity(NewEntity::new(
            EntityId("project:atlas".into()),
            "Atlas",
            "fixture",
        ))
        .await
        .expect("the project is written")
        .written()
        .expect("nothing collides");
    for (handle, parent) in [("work:beta", Some("project:atlas")), ("work:gamma", None)] {
        let mut new = NewEntity::new(EntityId(handle.into()), handle, "fixture");
        new.parent = parent.map(|p| EntityId(p.into()));
        writes
            .add_entity(new)
            .await
            .expect("the thing is written")
            .written()
            .expect("nothing collides");
    }
    let query = selecting(Selection {
        roots: true,
        candidates: Some(vec![
            EntityId("work:beta".into()),
            EntityId("work:gamma".into()),
        ]),
        candidates_exact: true,
        ..Selection::default()
    });
    let cost = |_: &Object| 100usize;
    let window = Window {
        offset: 0,
        budget: 10_000,
        size_of: &cost,
    };

    let found = walk_in_window(&reads_of(&seam), &[], &query, Some(window))
        .await
        .expect("roots select");
    assert_eq!(
        handles(&found.objects),
        vec!["work:gamma"],
        "the child of a standing parent outside the candidates is not a root"
    );
}
