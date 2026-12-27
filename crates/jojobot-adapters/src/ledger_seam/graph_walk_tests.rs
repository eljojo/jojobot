//! **What a question finds over the State the seam holds.** The things are written through the
//! seam, and the question reads them back through `Reads`, as a served view does.

use jojobot_domain::testing::*;
use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::memory::filter::{Direction, Order};
use jojobot_domain::memory::graph::{Follow, GraphQuery, Selection};
use jojobot_domain::memory::guard::override_token;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::testing::walked::{Object, walk};
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{EntityId, EntityKind, Guarded, NewEntity};

use super::Seam;
use super::logstore_tests::{booted, reads_of};
use crate::testing::log_harness::LogHarness;

/// A seam with no things, and a handle over its port.
async fn an_empty_seam() -> (Arc<Seam>, Writes) {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let writes = crate::writer::Writer::holding(seam.clone()).writes(Clock::Real);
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

/// **A browse by one kind answers that kind alone.** The objects, what archival and a
/// fold left out, and the children of one parent all come back as the fixture holds them. The cases that need the whole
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

    let asked = |select: Selection, follow: Option<Follow>| {
        let mut query = selecting(select);
        query.follow = follow;
        query
    };
    let places = || Selection {
        kind: Some(EntityKind::PLACE),
        ..Selection::default()
    };

    let reads = reads_of(&seam);
    // The browse: that kind alone is answered.
    let browsed = walk(&reads, &asked(places(), None))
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
    assert_eq!(browsed.picked.archived, 1, "the archived place is counted");
    assert_eq!(browsed.picked.merged, 1, "the folded place is counted");

    // The parent narrows the same set.
    let children = walk(
        &reads,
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

    // The whole listing, wherever the walk may reach past one kind.
    let named = Selection {
        subject: Some(EntityId("place:springfield".into())),
        ..places()
    };
    let unkinded = Selection {
        parent: Some(EntityId("place:springfield".into())),
        ..Selection::default()
    };
    for (what, query) in [
        ("a named handle", asked(named, None)),
        ("a walk", asked(places(), Some(Follow::hop()))),
        ("a query naming a parent and no kind", asked(unkinded, None)),
    ] {
        walk(&reads, &query).await.expect(what);
    }
}

/// **A browse in order places the whole selection.** Sixty places each hold a size; many tie, one
/// holds a word where a number goes, and one holds none.
#[tokio::test]
async fn a_browse_in_order_places_ties_words_and_missing_values() {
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
        let mut fact = build_new_fact(id.clone(), "was visited", jiff::civil::date(2026, 10, 1));
        if i != 41 {
            fact.fields.insert("size".into(), size);
            fact.sets.insert("size".into());
        }
        writes.capture(fact).await.expect("the record is written");
    }
    let query = selecting(Selection {
        kind: Some(EntityKind::PLACE),
        order: Some(Order::new("size", Direction::Ascending)),
        ..Selection::default()
    });
    let full = walk(reads, &query).await.expect("a kind selects");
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
}

/// 🚨 **A roots question over one kind still asks whether a parent of another kind stands.** The
/// child of a standing project is no root, and the work with no parent beside it is. Paired in
/// one answer so an empty answer cannot pass.
#[tokio::test]
async fn a_roots_question_over_one_kind_finds_a_parent_of_another() {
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
        kind: Some(EntityKind::WORK),
        ..Selection::default()
    });
    let found = walk(&reads_of(&seam), &query).await.expect("roots select");
    assert_eq!(
        handles(&found.objects),
        vec!["work:gamma"],
        "the child of a standing parent of another kind is not a root"
    );
}
