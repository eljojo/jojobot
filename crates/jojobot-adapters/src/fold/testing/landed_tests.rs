//! **The follower of a landed log write publishes the exact touched handles once.**

use super::*;
use crate::testing::log_harness::LogHarness;
use jiff::civil::date;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::memory::NewEntity;
use jojobot_domain::testing::*;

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

/// **A merge tells the subscribers that a handle moved**, with both things it touched: other
/// documents name the folded handle.
#[tokio::test]
async fn a_merge_publishes_both_things_and_a_moved_handle() {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    let (survivor, gone) = (alpha(), EntityId::person("person:beta"));
    seeded(&world.writes, &survivor, "Alpha").await;
    seeded(&world.writes, &gone, "Beta").await;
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

    assert_eq!(
        things_delivered(&seen),
        vec![(vec![gone, survivor], true)],
        "one publication, both ends, and a moved handle"
    );
}

/// **A rename tells the subscribers which two handles it touched and that a handle
/// moved.**
#[tokio::test]
async fn a_rename_publishes_both_handles_and_a_moved_handle() {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    let (old, new) = (alpha(), EntityId::person("person:beta"));
    seeded(&world.writes, &old, "Alpha").await;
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

    assert_eq!(
        things_delivered(&seen),
        vec![(vec![old, new], true)],
        "one publication, both handles, and a moved handle"
    );
}

/// **A write that went through the log path is followed by the follower**: the things it
/// touched are published once, and a write that
/// moved a handle says so.
#[tokio::test]
async fn a_write_of_the_log_path_publishes_what_it_touched() {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    seeded(&world.writes, &alpha(), "Alpha").await;
    let seen = Arc::new(Delivered::default());
    world
        .writer()
        .subscribe_borrowed(Arc::downgrade(&seen) as _);
    world
        .writes
        .capture(build_new_fact(alpha(), "a claim", date(2026, 9, 14)))
        .await
        .expect("capture lands")
        .written()
        .expect("not blocked");

    assert_eq!(
        things_delivered(&seen),
        vec![(vec![alpha()], false)],
        "one publication naming the thing"
    );
}
