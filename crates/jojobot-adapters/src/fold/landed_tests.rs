//! **A landed log write remains successful when its projection cannot refresh**
//! (rule 130), and its follower publishes the exact touched handles once.

use super::*;
use crate::search::{IndexedMemory, Retrieval};
use crate::testing::log_harness::LogHarness;
use jiff::civil::date;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::memory::search::{Coverage, Search, SearchQuery};
use jojobot_domain::memory::{NewEntity, NewFact};

fn alpha() -> EntityId {
    EntityId::person("person:alpha")
}

async fn seeded(store: &Writes, id: &EntityId, name: &str) {
    store
        .add_entity(NewEntity::new(id.clone(), name, "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
}

/// A loaded projection whose post-write reader cannot lend the State.
async fn unavailable_index(world: &LogHarness) -> Arc<IndexedMemory> {
    let indexed = Arc::new(
        IndexedMemory::over_reads_that_can_go_blind(world.reads.clone(), world.writer())
            .expect("index opens"),
    );
    indexed.rebuild().await.expect("the trusted State fills");
    indexed.blind_reads(true);
    indexed
}

fn coverage(indexed: &Arc<IndexedMemory>) -> Coverage {
    Retrieval::new(indexed.index(), vec![indexed.clone()]).memory_coverage()
}

/// **A committed capture returns its Fact while an unavailable post-write reader
/// marks the projection stale.** Recovery reads the claim and fills that projection.
#[tokio::test]
async fn a_write_that_lands_and_a_refresh_that_fails_answers_landed_not_failed() {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    seeded(&world.writes, &alpha(), "Alpha").await;
    let indexed = unavailable_index(&world).await;
    let fact = world
        .writes
        .capture(NewFact::about(
            alpha(),
            "captured while the fold could not refresh",
            date(2026, 9, 14),
        ))
        .await
        .expect("a failed projection refresh does not fail a committed write")
        .written()
        .expect("capture's landed payload is a Fact");
    let Coverage::Partial(behind) = coverage(&indexed) else {
        panic!("a failed post-write refresh must report stale coverage");
    };
    assert_eq!(
        behind,
        search::Behind::Stale,
        "a write-path fold gap is always Stale, never Unscanned"
    );
    assert_eq!(fact.content, "captured while the fold could not refresh");
    assert!(
        indexed.rebuild_scanned().await.is_err(),
        "nothing was installed from the State it could not trust: the image is dropped"
    );
    assert!(
        indexed
            .index()
            .search(&SearchQuery::text("captured"))
            .expect("search")
            .is_empty(),
        "the unavailable State installed no new claim in the projection"
    );

    // Recovery can read the committed claim and catch the projection up.
    indexed.blind_reads(false);
    indexed
        .rebuild()
        .await
        .expect("the trusted State fills again");
    assert_eq!(coverage(&indexed), Coverage::Loaded);
    let recalled = world.reads.recall(&alpha()).await.expect("recall ok");
    assert!(
        recalled.iter().any(|f| f.id == fact.id),
        "the write must be visible in the store even though the fold refresh failed: \
         {recalled:?}",
    );
}

/// Keeps every change the writer delivers.
#[derive(Default)]
struct Delivered(std::sync::Mutex<Vec<crate::writer::publish::Change>>);

#[async_trait]
impl crate::writer::publish::Subscriber for Delivered {
    async fn changed(&self, changes: &[crate::writer::publish::Change]) {
        self.0.lock().expect("delivered").extend_from_slice(changes);
    }
}

/// **The things a write touched and whether a handle moved, as delivered after
/// the write**; a publication that names no thing is left out.
fn things_delivered(seen: &Delivered) -> Vec<(Vec<EntityId>, bool)> {
    seen.0
        .lock()
        .expect("delivered")
        .iter()
        .filter_map(|change| match change {
            crate::writer::publish::Change::Things {
                touched,
                names_changed,
                ..
            } if !touched.is_empty() => Some((touched.clone(), *names_changed)),
            _ => None,
        })
        .collect()
}

/// **A merge the image could not follow still tells the subscribers that a handle
/// moved**, with both things it touched: other documents name the folded handle,
/// so the index must read the corpus again and not only the two things.
#[tokio::test]
async fn a_merge_the_image_cannot_follow_publishes_both_things_and_a_moved_handle() {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    let (survivor, gone) = (alpha(), EntityId::person("person:beta"));
    seeded(&world.writes, &survivor, "Alpha").await;
    seeded(&world.writes, &gone, "Beta").await;
    let indexed = unavailable_index(&world).await;
    let seen = Arc::new(Delivered::default());
    world
        .writer()
        .subscribe_borrowed(Arc::downgrade(&seen) as _);

    world
        .writes
        .merge(
            &gone,
            &survivor,
            Some("the same"),
            date(2026, 9, 11),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("the write lands");
    assert_eq!(coverage(&indexed), Coverage::Partial(search::Behind::Stale));

    assert_eq!(
        things_delivered(&seen),
        vec![(vec![gone, survivor], true)],
        "one publication, both ends, and a moved handle"
    );
}

/// **A rename the image could not follow still tells the subscribers which two
/// handles it touched and that a handle moved.**
#[tokio::test]
async fn a_rename_the_image_cannot_follow_publishes_both_handles_and_a_moved_handle() {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    let (old, new) = (alpha(), EntityId::person("person:beta"));
    seeded(&world.writes, &old, "Alpha").await;
    let indexed = unavailable_index(&world).await;
    let seen = Arc::new(Delivered::default());
    world
        .writer()
        .subscribe_borrowed(Arc::downgrade(&seen) as _);

    world
        .writes
        .rename_entity(
            &old,
            &new,
            None,
            date(2026, 9, 10),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the write lands");
    assert_eq!(coverage(&indexed), Coverage::Partial(search::Behind::Stale));

    assert_eq!(
        things_delivered(&seen),
        vec![(vec![old, new], true)],
        "one publication, both handles, and a moved handle"
    );
}

/// **A write that went through the log path is followed by the follower**: the things it
/// touched are published once, so the search index reads them again, and a write that
/// moved a handle says so.
#[tokio::test]
async fn a_write_of_the_log_path_publishes_what_it_touched() {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    seeded(&world.writes, &alpha(), "Alpha").await;
    let seen = Arc::new(Delivered::default());
    world
        .writer()
        .subscribe_borrowed(Arc::downgrade(&seen) as _);
    let before = world.follower.generation();
    world
        .writes
        .capture(NewFact::about(alpha(), "a claim", date(2026, 9, 14)))
        .await
        .expect("capture lands")
        .written()
        .expect("not blocked");

    assert_eq!(
        things_delivered(&seen),
        vec![(vec![alpha()], false)],
        "one publication naming the thing"
    );
    let after = world.follower.generation();
    assert_ne!(before, after, "the generation the summary serves moved");
}
