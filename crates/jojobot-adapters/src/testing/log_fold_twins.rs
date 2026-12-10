//! **The cases the fold's tests held over a fake, run over a log world.** Each case writes
//! through the write handle and reads through the reads of a log, the path the served process
//! runs, and states what it expects as values; none compares with a store.

use std::collections::BTreeMap;

use jiff::civil::date;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::testing::contract;
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{EntityId, EntityPatch, NewEntity, NewFact, Override};

use super::log_harness::LogHarness;
use super::log_memory::LogMemory;
use jojobot_domain::log::claims::{Reads, Writes};

struct Store {
    writes: Writes,
    reads: Reads,
    memory: LogMemory,
}

impl Store {
    fn of(harness: &LogHarness) -> Self {
        Self {
            writes: harness.writes.clone(),
            reads: harness.reads.clone(),
            memory: LogMemory::of(harness),
        }
    }
}

fn person(slug: &str) -> EntityId {
    EntityId::person(format!("person:{slug}"))
}

async fn world() -> (LogHarness, Store) {
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    let harness = LogHarness::boot(&Provisions::default(), &shipped).await;
    let port = Store::of(&harness);
    (harness, port)
}

async fn add(port: &Store, id: &EntityId, name: &str) {
    port.writes
        .add_entity(NewEntity::new(id.clone(), name, "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
}

async fn say(port: &Store, about: &EntityId, words: &str, day: i8, field: (&str, &str)) {
    port.writes
        .capture(contract::state(NewFact {
            fields: BTreeMap::from([(field.0.to_string(), field.1.to_string())]),
            ..NewFact::about(about.clone(), words, date(2026, 9, day))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
}

/// Judge report row: fold/testing/tests.rs `merge_moves_the_fold_to_the_survivor`. **A merge moves
/// fields, not only claims.** The survivor's key starts reading. The case no longer holds that
/// the folded handle reads no key: over the log that handle forwards to the survivor.
#[tokio::test]
async fn a_merge_moves_the_fields_to_the_survivor_over_the_log() {
    let (_world, port) = world().await;
    let (alpha, beta) = (person("alpha"), person("beta"));
    add(&port, &alpha, "Alpha").await;
    add(&port, &beta, "Beta").await;
    say(
        &port,
        &alpha,
        "alpha's own due date",
        1,
        ("due_on", "2026-09-14"),
    )
    .await;
    port.writes
        .merge(
            &alpha,
            &beta,
            Some("same thing"),
            date(2026, 9, 10),
            &person("gamma"),
            None,
        )
        .await
        .expect("merge ok");

    // Over the log the folded handle forwards to its survivor, so the fields read under it are
    // the survivor's: the key is not lost with the folded thing, and it is not held twice.
    assert_eq!(
        port.reads.fields(&alpha).await.expect("fields ok"),
        port.reads.fields(&beta).await.expect("fields ok"),
        "the folded handle answers what its survivor holds"
    );
    let listed = port.reads.list_entities(None).await.expect("lists");
    assert_eq!(
        listed
            .iter()
            .find(|row| row.id == alpha)
            .and_then(|row| row.merged_into.clone()),
        Some(beta.clone()),
        "the folded row forwards to its survivor"
    );
    assert_eq!(
        port.reads
            .fields(&beta)
            .await
            .expect("fields ok")
            .get("due_on"),
        Some(&"2026-09-14".to_string()),
        "the survivor holds what moved"
    );
}

/// Judge report row: fold/testing/tests.rs `the_fold_forwards_the_keys_a_switched_store_holds_off_a_thing`.
#[tokio::test]
async fn own_fields_stay_off_the_thing_and_settings_reach_it_over_the_log() {
    let (_world, port) = world().await;
    contract::own_fields_stay_while_settings_and_computed_keys_reach(&port.memory).await;
}

/// Judge report row: fold/testing/tests.rs `declaring_a_counter_changes_what_the_same_two_writes_already_fold_to`.
/// Two writes read newest-only, then as their sum once the key is declared a counter, with no
/// write after the declaration.
#[tokio::test]
async fn declaring_a_counter_changes_what_the_same_two_writes_already_fold_to_over_the_log() {
    let (_world, port) = world().await;
    let alpha = person("alpha");
    add(&port, &alpha, "Alpha").await;
    say(&port, &alpha, "lap one", 1, ("laps", "1")).await;
    say(&port, &alpha, "lap two", 2, ("laps", "1")).await;
    assert_eq!(
        port.reads
            .fields(&alpha)
            .await
            .expect("fields ok")
            .get("laps"),
        Some(&"1".to_string()),
        "undeclared, laps folds newest-write-wins: the second write alone"
    );
    port.writes
        .declare_type(
            DeclaredType::new("running", vec![Field::summing("laps")]),
            None,
        )
        .await
        .expect("declare ok");
    assert_eq!(
        port.reads
            .fields(&alpha)
            .await
            .expect("fields ok")
            .get("laps"),
        Some(&"2".to_string()),
        "declared a counter, the same two writes sum to two"
    );
}

/// Judge report row: fold/testing/tests.rs `a_rename_drops_the_old_handles_entry_so_it_answers_current_data`.
/// A read under the old handle after a rename and a later write answers what the thing holds
/// now, not what it held before the rename.
#[tokio::test]
async fn an_old_handle_answers_current_data_after_a_rename_over_the_log() {
    let (_world, port) = world().await;
    let (alpha, gamma) = (person("alpha"), person("gamma"));
    add(&port, &alpha, "Alpha").await;
    say(&port, &alpha, "before the rename", 1, ("due_on", "before")).await;
    assert_eq!(
        port.reads
            .fields(&alpha)
            .await
            .expect("fields ok")
            .get("due_on"),
        Some(&"before".to_string())
    );
    port.writes
        .rename_entity(
            &alpha,
            &gamma,
            None,
            date(2026, 9, 2),
            Override::none(),
            None,
        )
        .await
        .expect("rename ok")
        .written()
        .expect("not blocked");
    say(&port, &gamma, "after the rename", 3, ("due_on", "after")).await;
    assert_eq!(
        port.reads
            .fields(&alpha)
            .await
            .expect("fields ok")
            .get("due_on"),
        Some(&"after".to_string()),
        "the old handle resolves through history to current data"
    );
}

/// Judge report row: fold/testing/tests.rs `a_rename_drops_the_cached_fields_that_name_the_old_handle`.
/// A field that names a renamed thing is served under the handle the thing wears now.
#[tokio::test]
async fn a_field_naming_a_renamed_thing_reads_the_new_handle_over_the_log() {
    let (_world, port) = world().await;
    port.writes
        .declare_type(
            DeclaredType::new(
                "fold-pointing",
                vec![Field::new("friend", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("the type is declared");
    let (alpha, gamma, holder) = (person("alpha"), person("gamma"), person("kenny"));
    add(&port, &alpha, "Alpha").await;
    add(&port, &holder, "Kenny").await;
    say(
        &port,
        &holder,
        "has a friend",
        1,
        ("friend", &alpha.to_string()),
    )
    .await;
    assert_eq!(
        port.reads
            .fields(&holder)
            .await
            .expect("fields ok")
            .get("friend"),
        Some(&alpha.to_string())
    );
    port.writes
        .rename_entity(
            &alpha,
            &gamma,
            None,
            date(2026, 9, 2),
            Override::none(),
            None,
        )
        .await
        .expect("rename ok")
        .written()
        .expect("not blocked");
    assert_eq!(
        port.reads
            .fields(&holder)
            .await
            .expect("fields ok")
            .get("friend"),
        Some(&gamma.to_string()),
        "the holder names the friend by the handle it wears now"
    );
}

/// The links the two referring cases read: two holders of the friend field point at alpha, one
/// at beta, and gamma has no holder.
async fn a_world_with_links() -> (LogHarness, Store) {
    let (harness, port) = world().await;
    port.writes
        .declare_type(
            DeclaredType::new(
                "fill-pointing",
                vec![Field::new("friend", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("the type is declared");
    let (kenny, stan) = (person("kenny"), person("stan"));
    for (id, name) in [
        (person("alpha"), "Alpha"),
        (person("beta"), "Beta"),
        (person("gamma"), "Gamma"),
        (kenny.clone(), "Kenny"),
        (stan.clone(), "Stan"),
    ] {
        add(&port, &id, name).await;
    }
    for (holder, friend) in [
        (&kenny, person("alpha")),
        (&stan, person("alpha")),
        (&stan, person("beta")),
    ] {
        say(
            &port,
            holder,
            "has a friend",
            1,
            ("friend", &friend.to_string()),
        )
        .await;
    }
    (harness, port)
}

/// Judge report rows: fold/testing/tests.rs `entity_writes_patch_referring_without_asking_for_unchanged_names`
/// and `entity_writes_keep_referring_lists_equal_to_the_store`. **An entity change keeps the
/// records that point at a thing, and in the order they were held, in every list; a claim written
/// with an entity change adds its links; a rename moves the list to the new handle.**
#[tokio::test]
async fn entity_writes_keep_the_records_pointing_at_a_thing_over_the_log() {
    let (_world, port) = a_world_with_links().await;
    let (alpha, beta, gamma) = (person("alpha"), person("beta"), person("gamma"));
    let (stan, milhouse, butters, marjorine) = (
        person("stan"),
        person("milhouse"),
        person("butters"),
        person("marjorine"),
    );
    let baseline = port.reads.referring_to(&alpha).await.expect("answers");
    assert_eq!(baseline.len(), 2, "two holders point at alpha");
    assert_eq!(
        port.reads.referring_to(&beta).await.expect("answers").len(),
        1
    );
    assert!(
        port.reads
            .referring_to(&gamma)
            .await
            .expect("answers")
            .is_empty()
    );

    add(&port, &milhouse, "Milhouse").await;
    port.writes
        .update_entity(
            &stan,
            EntityPatch {
                source: Some("entity-parity".into()),
                ..EntityPatch::default()
            },
        )
        .await
        .expect("update ok")
        .written()
        .expect("update lands");
    assert_eq!(
        port.reads.referring_to(&alpha).await.expect("answers"),
        baseline,
        "an add and a metadata edit leave the holders and their order as they were"
    );
    port.writes
        .archive_entity(&stan, "set aside", None)
        .await
        .expect("archive ok");
    port.writes
        .restore_entity(&stan, None, None)
        .await
        .expect("restore ok");
    port.writes
        .set_prose(&stan, "A friend's page.", None)
        .await
        .expect("prose ok");
    assert_eq!(
        port.reads.referring_to(&alpha).await.expect("answers"),
        baseline,
        "an archive, a restore and a page leave the holders and their order as they were"
    );

    port.writes
        .add_entity_with_first_claim(
            NewEntity::new(butters.clone(), "Butters", "user-named"),
            contract::state(NewFact {
                fields: BTreeMap::from([("friend".into(), alpha.to_string())]),
                ..NewFact::about(butters, "has a friend", date(2026, 9, 2))
            }),
        )
        .await
        .expect("add with claim ok")
        .written()
        .expect("first claim lands");
    assert_eq!(
        port.reads
            .referring_to(&alpha)
            .await
            .expect("answers")
            .len(),
        3,
        "a creation with its first claim adds a holder"
    );
    port.writes
        .update_entity_with_claim(
            &stan,
            EntityPatch {
                source: Some("entity-with-claim".into()),
                ..EntityPatch::default()
            },
            contract::state(NewFact {
                fields: BTreeMap::from([("friend".into(), gamma.to_string())]),
                ..NewFact::about(stan.clone(), "another friend", date(2026, 9, 3))
            }),
        )
        .await
        .expect("edit with claim ok")
        .written()
        .expect("edit with claim lands");
    assert_eq!(
        port.reads
            .referring_to(&gamma)
            .await
            .expect("answers")
            .len(),
        1,
        "an edit with a claim adds the claim's link"
    );
    port.writes
        .rename_entity(
            &gamma,
            &marjorine,
            None,
            date(2026, 9, 4),
            Override::none(),
            None,
        )
        .await
        .expect("rename ok")
        .written()
        .expect("rename lands");
    assert_eq!(
        port.reads
            .referring_to(&marjorine)
            .await
            .expect("answers")
            .len(),
        1,
        "the holder follows the rename to the new handle"
    );
}

/// Judge report row: the prose case of the deleted fold refresh file, `a_prose_write_is_served_as_a_fold_filled_anew_serves_it`.
/// **A page written onto a thing is served as a State rebuilt from the log serves it.** After
/// `set_prose` the document read of the thing carries the exact prose, and a second world booted
/// over the same log, as a restart does, serves the same document.
#[tokio::test]
async fn a_prose_write_is_served_as_a_state_rebuilt_from_the_log_serves_it() {
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    let live = LogHarness::boot(&Provisions::default(), &shipped).await;
    let port = Store::of(&live);
    let alpha = person("alpha");
    add(&port, &alpha, "Alpha").await;
    port.writes
        .set_prose(&alpha, "walks the quokka at dawn", None)
        .await
        .expect("prose lands");

    let restarted =
        LogHarness::boot_over(live.log().clone(), &Provisions::default(), &shipped).await;
    let served = port.reads.scan_entity(&alpha).await.expect("scan ok");
    let anew = restarted.reads.scan_entity(&alpha).await.expect("scan ok");
    assert_eq!(
        served.as_ref().map(|doc| doc.prose.clone()),
        anew.as_ref().map(|doc| doc.prose.clone()),
        "the prose differs between the live State and one rebuilt from the log"
    );
    assert_eq!(
        served.map(|doc| doc.prose).as_deref(),
        Some("walks the quokka at dawn")
    );
}

/// Keeps every change the writer delivers, in the order it delivers them.
#[derive(Default)]
struct Delivered(std::sync::Mutex<Vec<crate::writer::publish::Change>>);

#[async_trait::async_trait]
impl crate::writer::publish::Subscriber for Delivered {
    async fn changed(&self, changes: &[crate::writer::publish::Change]) {
        self.0.lock().expect("delivered").extend_from_slice(changes);
    }
}

/// The publications that name a thing, each as the things it names and whether a handle moved.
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

/// A failed holder scan must not suppress the rename's publication.
#[tokio::test]
async fn a_failed_holder_scan_still_publishes_the_rename() {
    use jojobot_domain::log::claims::{ClaimsLender, State};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Declines(AtomicUsize);
    impl ClaimsLender for Declines {
        fn lend(&self, _read: &mut dyn FnMut(&State)) -> bool {
            self.0.fetch_add(1, Ordering::SeqCst);
            false
        }
    }

    let (world, port) = world().await;
    let (old, new) = (person("alpha"), person("beta"));
    add(&port, &old, "Alpha").await;
    let declines = Arc::new(Declines(AtomicUsize::new(0)));
    let follower = crate::follower::Follower::over_lender(world.writer(), declines.clone());
    // Use only this follower: the harness's usual follower would mask a lost publish.
    let writes = Writes::over_log(world.port(), jojobot_domain::clock::Clock::Real)
        .serialised_by(world.writer().serial())
        .with_after_append(Arc::new(follower));
    let seen = Arc::new(Delivered::default());
    world
        .writer()
        .subscribe_borrowed(Arc::downgrade(&seen) as _);

    writes
        .rename_entity(
            &old,
            &new,
            None,
            date(2026, 9, 10),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename lands")
        .written()
        .expect("not blocked");

    assert_eq!(
        declines.0.load(Ordering::SeqCst),
        2,
        "both holder scans failed"
    );
    assert!(
        world
            .reads
            .scan_entity(&new)
            .await
            .expect("the State reads")
            .is_some(),
        "the failure belongs to the holder scan, not the committed rename"
    );
    assert_eq!(things_delivered(&seen), vec![(vec![old, new], true)]);
}

async fn a_world_that_is_heard() -> (LogHarness, Store, std::sync::Arc<Delivered>) {
    let (harness, port) = world().await;
    let seen = std::sync::Arc::new(Delivered::default());
    harness
        .writer()
        .subscribe_borrowed(std::sync::Arc::downgrade(&seen) as _);
    (harness, port, seen)
}

/// Judge report row: fold/testing/landed_tests.rs `a_merge_the_image_cannot_follow_publishes_both_things_and_a_moved_handle`.
/// **A merge tells the subscribers once, naming both the folded thing and its survivor, and that a
/// handle moved.** (The order of the two names is not held: the fold named the folded thing first,
/// the log names them in the order of its events, and a subscriber reads each.)
#[tokio::test]
async fn a_merge_publishes_both_things_once_and_a_moved_handle_over_the_log() {
    let (_world, port, seen) = a_world_that_is_heard().await;
    let (survivor, gone) = (person("alpha"), person("beta"));
    add(&port, &survivor, "Alpha").await;
    add(&port, &gone, "Beta").await;
    let before = things_delivered(&seen).len();
    port.writes
        .merge(
            &gone,
            &survivor,
            Some("the same"),
            date(2026, 9, 11),
            &person("sigma"),
            None,
        )
        .await
        .expect("merge ok");
    let published = &things_delivered(&seen)[before..];
    assert_eq!(published.len(), 1, "one publication: {published:?}");
    let (mut touched, names_changed) = published[0].clone();
    touched.sort();
    assert_eq!(
        touched,
        [survivor, gone],
        "both ends, each once: {published:?}"
    );
    assert!(names_changed, "a merge says a handle moved");
}

/// Judge report row: fold/testing/landed_tests.rs `a_rename_the_image_cannot_follow_publishes_both_handles_and_a_moved_handle`.
#[tokio::test]
async fn a_rename_publishes_both_handles_once_and_a_moved_handle_over_the_log() {
    let (_world, port, seen) = a_world_that_is_heard().await;
    let (old, new) = (person("alpha"), person("beta"));
    add(&port, &old, "Alpha").await;
    let before = things_delivered(&seen).len();
    port.writes
        .rename_entity(&old, &new, None, date(2026, 9, 10), Override::none(), None)
        .await
        .expect("rename ok")
        .written()
        .expect("not blocked");
    let published = &things_delivered(&seen)[before..];
    assert_eq!(published.len(), 1, "one publication: {published:?}");
    let (mut touched, names_changed) = published[0].clone();
    touched.sort();
    assert_eq!(
        touched,
        [old, new],
        "both handles, each once: {published:?}"
    );
    assert!(names_changed, "a rename says a handle moved");
}

/// Judge report row: fold/testing/landed_tests.rs `a_write_of_the_log_path_publishes_what_it_touched`.
/// A capture publishes the one thing it touched, says no handle moved, and moves the
/// generation the write summary serves.
#[tokio::test]
async fn a_capture_publishes_the_one_thing_it_touched_over_the_log() {
    let (harness, port, seen) = a_world_that_is_heard().await;
    let alpha = person("alpha");
    add(&port, &alpha, "Alpha").await;
    let before = things_delivered(&seen).len();
    let generations = |seen: &Delivered| -> Vec<Option<u64>> {
        seen.0
            .lock()
            .expect("delivered")
            .iter()
            .filter_map(|change| match change {
                crate::writer::publish::Change::Things { generation, .. } => Some(*generation),
                _ => None,
            })
            .collect()
    };
    let before_generation = generations(&seen).last().copied().flatten();
    say(&port, &alpha, "a claim", 1, ("due_on", "2026-09-14")).await;
    assert_eq!(
        things_delivered(&seen)[before..],
        [(vec![alpha], false)],
        "one publication naming the thing, no handle moved"
    );
    assert!(
        generations(&seen).last().copied().flatten() > before_generation,
        "the generation the publication carries moved"
    );
    let _ = harness;
}

/// A graph whose texts hold mentions: a claim worded twice that names a pet in its content,
/// its details and one of its fields, a page worded twice, an archived thing whose reason names
/// a person, a claim worked out from the first, and a child of the first thing. Returns the
/// things (homer, marge, the pet, the archived pet) and the address of the first claim.
async fn a_graph_with_mentions(
    port: &Store,
) -> (Vec<EntityId>, jojobot_domain::memory::FactAddress) {
    use jojobot_domain::memory::FactPatch;
    port.writes
        .declare_type(
            DeclaredType::new(
                "alpha",
                vec![
                    Field::new("rating", ValueType::Number),
                    Field::new("selector", ValueType::Expression),
                ],
            ),
            None,
        )
        .await
        .expect("declares fields");
    let homer = person("homer");
    let marge = person("marge");
    let dog = EntityId("pet:santas-little-helper".into());
    for (id, name) in [
        (&homer, "Homer"),
        (&marge, "Marge"),
        (&dog, "Santas Little Helper"),
    ] {
        add(port, id, name).await;
    }
    let claim = port
        .writes
        .capture(NewFact {
            details: Some("checks @pet:santas-little-helper".into()),
            fields: [
                ("selector".into(), "owner = pet:santas-little-helper".into()),
                ("purpose".into(), "fixture".into()),
            ]
            .into_iter()
            .collect(),
            sets: ["selector".into()].into_iter().collect(),
            ..NewFact::about(
                homer.clone(),
                "feeds @pet:santas-little-helper at dusk",
                date(2026, 7, 1),
            )
        })
        .await
        .expect("captures")
        .written()
        .expect("lands");
    port.writes
        .update_fact(
            &claim.address(),
            FactPatch {
                content: Some("feeds @pet:santas-little-helper at dawn".into()),
                ..FactPatch::default()
            },
            &homer,
        )
        .await
        .expect("the claim is re-worded");
    port.writes
        .set_prose(&marge, "walks @pet:santas-little-helper at dawn", None)
        .await
        .expect("prose lands");
    port.writes
        .set_prose(&marge, "walks @pet:santas-little-helper at dusk", None)
        .await
        .expect("prose lands again");
    let snowball = EntityId("pet:snowball".into());
    add(port, &snowball, "Snowball").await;
    port.writes
        .archive_entity(&snowball, "moved in with @person:marge", None)
        .await
        .expect("archives");
    let mut derived = NewFact::about(
        marge.clone(),
        "checks @pet:santas-little-helper",
        date(2026, 7, 1),
    );
    derived.derived_from = Some(claim.address());
    derived.fields.insert("about".into(), dog.to_string());
    port.writes
        .capture(derived)
        .await
        .expect("captures dependent")
        .written()
        .expect("lands");
    let mut child = NewEntity::new(EntityId("thing:alpha".into()), "Alpha", "user-named");
    child.parent = Some(homer.clone());
    port.writes
        .add_entity(child)
        .await
        .expect("adds child")
        .written()
        .expect("lands");
    (vec![homer, marge, dog, snowball], claim.address())
}

/// Judge report row: fold/testing/reads_differential_tests.rs `no_read_serves_a_badge_and_every_one_serves_the_handle`.
/// **After the target of a mention is renamed, every read that serves text serves the new handle
/// and no raw mention mark**: recall, the claim chains, the key histories and trails, the
/// backing, the fields, both scans, the entity versions, the claims built on a claim, the
/// records pointing at the target, and the reason an archive recorded.
#[tokio::test]
async fn no_read_serves_a_badge_and_every_one_serves_the_handle_over_the_log() {
    use jojobot_domain::memory::mention::MARK;
    let (world, port) = world().await;
    let (things, source) = a_graph_with_mentions(&port).await;
    let reads = &world.reads;
    let now = EntityId("pet:brian".into());
    port.writes
        .rename_entity(
            &things[2],
            &now,
            None,
            date(2026, 7, 1),
            Override::none(),
            None,
        )
        .await
        .expect("renames target")
        .written()
        .expect("lands");
    let check = |door: &str, texts: Vec<String>| {
        assert!(!texts.is_empty(), "{door} returned no text");
        for text in texts {
            assert!(!text.contains(MARK), "{door} served a badge: {text}");
            assert!(
                text.contains("pet:brian"),
                "{door} missed the current handle: {text}"
            );
        }
    };
    check(
        "recall",
        reads
            .recall(&things[0])
            .await
            .expect("recall")
            .into_iter()
            .flat_map(|fact| std::iter::once(fact.content).chain(fact.details))
            .collect(),
    );
    check(
        "claim_history",
        reads
            .claim_history(&source)
            .await
            .expect("chain")
            .into_iter()
            .flat_map(|write| std::iter::once(write.content).chain(write.details))
            .collect(),
    );
    check(
        "claim_histories",
        reads
            .claim_histories(&things[0])
            .await
            .expect("chains")
            .into_values()
            .flatten()
            .flat_map(|write| std::iter::once(write.content).chain(write.details))
            .collect(),
    );
    check(
        "history",
        reads
            .history(&things[0], "selector")
            .await
            .expect("history")
            .into_iter()
            .filter_map(|write| write.note)
            .collect(),
    );
    check(
        "key_trails",
        reads
            .key_trails(&things[0])
            .await
            .expect("trails")
            .history
            .into_values()
            .flatten()
            .filter_map(|write| write.note)
            .collect(),
    );
    check(
        "backing",
        reads
            .backing(&things[0])
            .await
            .expect("backing")
            .into_values()
            .filter_map(|held| held.note)
            .collect(),
    );
    check(
        "fields",
        vec![reads.fields(&things[0]).await.expect("fields")["selector"].clone()],
    );
    check(
        "scan_entity",
        vec![
            reads
                .scan_entity(&things[1])
                .await
                .expect("scan")
                .expect("document")
                .prose,
        ],
    );
    check(
        "scan",
        reads
            .scan()
            .await
            .expect("corpus")
            .into_iter()
            .map(|doc| doc.prose)
            .filter(|prose| !prose.is_empty())
            .collect(),
    );
    check(
        "entity_history",
        reads
            .entity_history(&things[1])
            .await
            .expect("versions")
            .into_iter()
            .filter_map(|version| version.snapshot.map(|snapshot| snapshot.prose))
            .filter(|prose| !prose.is_empty())
            .collect(),
    );
    check(
        "built_on",
        reads
            .built_on(&source)
            .await
            .expect("derived")
            .into_iter()
            .map(|fact| fact.content)
            .collect(),
    );
    check(
        "referring_to",
        reads
            .referring_to(&now)
            .await
            .expect("referring")
            .into_iter()
            .map(|fact| fact.content)
            .collect(),
    );
    let listed = reads.list_entities(None).await.expect("listing");
    let reasons: Vec<&str> = listed
        .iter()
        .filter_map(|entity| entity.archived.as_ref())
        .map(|archived| archived.reason.as_str())
        .collect();
    assert_eq!(reasons.len(), 1, "the archived thing is listed: {listed:?}");
    assert!(
        reasons.iter().all(|reason| !reason.contains(MARK)),
        "the reason an archive recorded served a badge: {reasons:?}"
    );
}

/// **The corpus scan serves each listed thing's own document, a folded thing's forwarding
/// document included.** A merge leaves the folded row in the listing. The scan reads the same
/// document of each thing that `scan_entity` serves for it: the survivor's once, and the folded
/// thing's forwarding stub, not the survivor's a second time.
#[tokio::test]
async fn a_scan_serves_the_forwarding_document_of_a_folded_thing_once_over_the_log() {
    let (world, port) = world().await;
    let (homer, marge) = (person("homer"), person("marge"));
    add(&port, &homer, "Homer").await;
    add(&port, &marge, "Marge").await;
    port.writes
        .set_prose(&marge, "keeps the house", None)
        .await
        .expect("prose lands");
    port.writes
        .merge(
            &homer,
            &marge,
            Some("filed twice"),
            date(2026, 9, 3),
            &person("sigma"),
            None,
        )
        .await
        .expect("merge ok");

    let scanned = world.reads.scan().await.expect("the corpus scans");
    for who in [&homer, &marge] {
        let alone = world
            .reads
            .scan_entity(who)
            .await
            .expect("the document reads")
            .expect("the thing has a document");
        let in_the_scan: Vec<_> = scanned
            .iter()
            .filter(|doc| doc.doc_id == alone.doc_id)
            .collect();
        assert_eq!(
            in_the_scan,
            [&alone],
            "the scan serves {who}'s document once, as scan_entity serves it"
        );
    }
}

/// Judge report row: fold_image_tests.rs `the_history_of_a_claim_with_no_mention_reads_no_roster`.
/// **The history of a claim keeps plain words as written and serves a mention, in the content or
/// in the details, as the handle it names.** The branch with no mention and the branch with one
/// are held as a pair.
#[tokio::test]
async fn the_history_of_a_claim_serves_plain_words_and_mentions_over_the_log() {
    let (_world, port) = world().await;
    let (plain, mentioning, other, in_details) = (
        person("lisa"),
        person("marge"),
        person("homer"),
        person("bart"),
    );
    for id in [&plain, &mentioning, &other, &in_details] {
        add(&port, id, &id.0).await;
    }
    let mut written = Vec::new();
    for (about, words, details) in [
        (&plain, "plays the saxophone".to_string(), None),
        (&mentioning, format!("saw @{}", other.0), None),
        (
            &in_details,
            "keeps bees".to_string(),
            Some(format!("met @{}", other.0)),
        ),
    ] {
        let mut fact = contract::state(NewFact::about(about.clone(), words, date(2026, 9, 2)));
        fact.details = details;
        written.push(
            port.writes
                .capture(fact)
                .await
                .expect("captured")
                .written()
                .expect("not blocked"),
        );
    }

    let chains = port.reads.claim_histories(&plain).await.expect("histories");
    assert_eq!(chains.len(), 1, "{chains:?}");
    assert_eq!(
        chains[&written[0].id][0].content, "plays the saxophone",
        "plain words come back as written"
    );
    for (about, fact) in [(&mentioning, &written[1]), (&in_details, &written[2])] {
        let chains = port.reads.claim_histories(about).await.expect("histories");
        let rendered = &chains[&fact.id][0];
        let text = format!(
            "{} {}",
            rendered.content,
            rendered.details.clone().unwrap_or_default()
        );
        assert!(
            text.contains(&format!("@{}", other.0)),
            "the mention reads as its handle: {text}"
        );
    }
}

/// Judge report row: fold_image_tests.rs `a_holder_query_serves_every_thing_from_the_state`.
/// **One key query finds the ordinary holders, a role that holds the key and the survivor of a
/// merge**, with the folded thing among them left out.
#[tokio::test]
async fn a_holder_query_finds_a_role_a_survivor_and_a_plain_holder_over_the_log() {
    use jojobot_domain::memory::filter::Test;
    let (_world, port) = world().await;
    let (role, survivor, folded_away, plain) = (
        EntityId("role:kappa".into()),
        person("marge"),
        person("homer"),
        person("lisa"),
    );
    for id in [&role, &survivor, &folded_away, &plain] {
        add(&port, id, &id.0).await;
    }
    for id in [&role, &survivor, &plain] {
        let mut fact = contract::state(NewFact::about(
            id.clone(),
            "holds an agent",
            date(2026, 9, 2),
        ));
        fact.fields.insert("agent".into(), "a1".into());
        fact.sets.insert("agent".into());
        port.writes
            .capture(fact)
            .await
            .expect("captured")
            .written()
            .expect("not blocked");
    }
    port.writes
        .merge(
            &folded_away,
            &survivor,
            Some("filed twice"),
            date(2026, 9, 3),
            &person("sigma"),
            None,
        )
        .await
        .expect("merged");

    let held = port
        .reads
        .keys_holding("agent", &Test::NotEquals(String::new()), None)
        .await
        .expect("who holds");
    for id in [&role, &survivor, &plain] {
        assert!(held.contains(id), "{id:?} holds: {held:?}");
    }
    assert!(
        !held.contains(&folded_away),
        "the folded thing holds nothing of its own: {held:?}"
    );
}

/// Judge report row: fold/testing/reads_differential_tests.rs `reads_children_matches_the_port`.
/// The children of a thing are exactly the thing filed under it, not an empty or unrelated list.
#[tokio::test]
async fn the_children_of_a_thing_are_the_thing_filed_under_it_over_the_log() {
    let (world, port) = world().await;
    let (things, _) = a_graph_with_mentions(&port).await;
    assert_eq!(
        world.reads.children(&things[0]).await.expect("children"),
        vec![EntityId("thing:alpha".into())]
    );
    assert!(
        world
            .reads
            .children(&things[1])
            .await
            .expect("children")
            .is_empty(),
        "a thing with nothing filed under it has no children"
    );
}

/// Judge report row: fold/testing/reads_differential_tests.rs `reads_thought_writers_matches_the_port`.
/// The writers of a thread are the exact bot whose thought points at it, not only a count.
#[tokio::test]
async fn the_writers_of_a_thread_are_the_bot_whose_thought_points_at_it_over_the_log() {
    use jojobot_domain::memory::{Edge, EdgeShape};
    let (world, port) = world().await;
    let bot = EntityId("bot:contract-order-lease-bot".into());
    let thread = EntityId("thread:contract-order-ceiling".into());
    for (id, name) in [(&bot, "Beta"), (&thread, "Gamma")] {
        add(&port, id, name).await;
    }
    let mut thought = NewFact::about(bot.clone(), "follow the thread", date(2026, 7, 1));
    thought.edge = Some(Edge::new(EdgeShape::Connection, thread.clone()));
    port.writes
        .capture(thought)
        .await
        .expect("captures thought")
        .written()
        .expect("lands");
    assert_eq!(
        world.reads.thought_writers(&thread).await.expect("writers"),
        vec![bot]
    );
}

/// Judge report row: fold/testing/reads_differential_tests.rs `reads_numbering_matches_the_port_with_a_taken_back_number`.
/// After a number 7 is issued, taken back, and 3 is assigned, the next number stays 8, the
/// member keeps 7 as retired, and the rename history holds the numbered spelling `/3`.
#[tokio::test]
async fn a_taken_back_number_is_not_issued_again_over_the_log() {
    let (world, port) = world().await;
    let (things, _) = a_graph_with_mentions(&port).await;
    let root = &things[0];
    let child = EntityId("thing:alpha".into());
    let mut founding = NewFact::about(root.clone(), "numbers the collection", date(2026, 7, 1));
    founding.fields.insert("numbers_by".into(), "rank".into());
    founding.sets.insert("numbers_by".into());
    port.writes
        .capture(founding)
        .await
        .expect("founds")
        .written()
        .expect("lands");
    let mut first = NewFact::about(child.clone(), "holds the first number", date(2026, 7, 1));
    first.fields.insert("rank".into(), "7".into());
    first.sets.insert("rank".into());
    let first = port
        .writes
        .capture(first)
        .await
        .expect("numbers")
        .written()
        .expect("lands");
    port.writes
        .retract(&first.address(), None, date(2026, 7, 1), root, None)
        .await
        .expect("takes back number");
    let mut second = NewFact::about(child.clone(), "holds another number", date(2026, 7, 1));
    second.fields.insert("rank".into(), "3".into());
    second.sets.insert("rank".into());
    port.writes
        .capture(second)
        .await
        .expect("numbers again")
        .written()
        .expect("lands");

    let numbering = world.reads.numbering_of(root).await.expect("numbering");
    assert_eq!(numbering.as_ref().map(|scope| scope.next_number), Some(8));
    let all = port.reads.list_entities(None).await.expect("lists");
    let scope = world.reads.numbered_scope(root, &all).await.expect("scope");
    assert!(
        scope.as_ref().is_some_and(|scope| scope
            .members
            .iter()
            .any(|member| member.retired.contains(&7))),
        "the member keeps the taken-back number as retired: {scope:?}"
    );
    let formers = world.reads.former_handles().await.expect("formers");
    assert!(
        formers
            .iter()
            .any(|former| former.former == EntityId(format!("{root}/3"))),
        "the numbered spelling is a former handle: {formers:?}"
    );
}

/// **The account a merge hands back names the survivor where its reason named the folded
/// thing.** The reason mentions the thing being folded. The receipt's account and a later
/// recall of the survivor serve the same words: the survivor's handle stands where the
/// folded thing's did.
#[tokio::test]
async fn the_account_of_a_merge_names_the_survivor_in_the_receipt_and_in_a_later_recall() {
    let (_world, port) = world().await;
    let (homer, marge) = (person("homer"), person("marge"));
    add(&port, &homer, "Homer").await;
    add(&port, &marge, "Marge").await;
    let merged = port
        .writes
        .merge(
            &homer,
            &marge,
            Some("same as @person:homer"),
            date(2026, 9, 3),
            &person("sigma"),
            None,
        )
        .await
        .expect("merge ok");
    assert_eq!(merged.record.content, "same as @person:marge");
    let recalled = port.reads.recall(&marge).await.expect("recall ok");
    let account = recalled
        .iter()
        .find(|fact| fact.address() == merged.record.address())
        .expect("the survivor serves the account");
    assert_eq!(account.content, "same as @person:marge");
}

/// **A merge that landed answers its caller even when the State cannot be read after the
/// commit.** The port stops lending the State once the batch is on the log. The merge is
/// on the log, so the caller is told it landed: the survivor, the folded handle, the count
/// of claims moved and the account. A retry would be refused as already merged, and a read
/// after the outage shows the new world.
#[tokio::test]
async fn a_merge_that_landed_answers_when_the_state_cannot_be_read_after_the_commit() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::Event;
    use jojobot_domain::log::claims::{ClaimEvent, ClaimsLender, State, WritePort};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// A port whose State is unreadable once a batch has landed through it.
    struct BlindAfterTheCommit {
        inner: Arc<dyn WritePort>,
        landed: AtomicBool,
    }
    impl ClaimsLender for BlindAfterTheCommit {
        fn lend(&self, read: &mut dyn FnMut(&State)) -> bool {
            !self.landed.load(Ordering::SeqCst)
                && jojobot_domain::log::claims::ClaimsLender::lend(self.inner.as_ref(), read)
        }
    }

    impl jojobot_domain::log::projection::FamilyLender for BlindAfterTheCommit {
        fn lend(
            &self,
            read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>),
        ) -> bool {
            !self.landed.load(Ordering::SeqCst)
                && jojobot_domain::log::projection::FamilyLender::lend(self.inner.as_ref(), read)
        }
    }
    #[async_trait::async_trait]
    impl WritePort for BlindAfterTheCommit {
        async fn settle(&self) -> Result<(), jojobot_domain::memory::MemoryError> {
            self.inner.settle().await
        }
        fn needs_the_writer(&self) -> bool {
            self.inner.needs_the_writer()
        }
        async fn submit(
            &self,
            receipt: Option<(jojobot_domain::request::Reservation, String)>,
            ledger: Vec<jojobot_domain::request::events::LedgerEvent>,
            claims: Vec<Event<ClaimEvent>>,
            at: jiff::Timestamp,
        ) -> Result<(), jojobot_domain::memory::MemoryError> {
            self.inner.submit(receipt, ledger, claims, at).await?;
            self.landed.store(true, Ordering::SeqCst);
            Ok(())
        }
        fn app_attempt(
            &self,
            key: &jojobot_domain::request::events::AppKey,
        ) -> Result<
            Option<(String, jojobot_domain::app::AppReceipt)>,
            jojobot_domain::memory::MemoryError,
        > {
            self.inner.app_attempt(key)
        }
    }

    let (world, port) = world().await;
    let (homer, marge) = (person("homer"), person("marge"));
    add(&port, &homer, "Homer").await;
    add(&port, &marge, "Marge").await;
    say(&port, &homer, "plays the saxophone", 1, ("note", "n1")).await;
    let blind = Writes::over_log(
        Arc::new(BlindAfterTheCommit {
            inner: world.port(),
            landed: AtomicBool::new(false),
        }),
        Clock::Real,
    )
    .serialised_by(world.writer().serial());

    let merged = blind
        .merge(
            &homer,
            &marge,
            Some("same as @person:homer"),
            date(2026, 9, 3),
            &person("sigma"),
            None,
        )
        .await
        .expect("a merge that is on the log answers its caller");
    assert_eq!(merged.survivor.id, marge);
    assert_eq!(merged.folded, homer);
    assert_eq!(merged.rehomed, 1, "the one claim of the folded thing moved");

    let served = port.reads.recall(&marge).await.expect("recall ok");
    assert_eq!(
        served
            .iter()
            .map(|fact| fact.content.as_str())
            .collect::<Vec<_>>(),
        ["plays the saxophone", "same as @person:marge"],
        "the merge is on the log: the moved claim and the account"
    );
}

/// **A claim stored under a folded thing's key that no merge event lists is served to nobody.**
/// The log holds a claim homed on the folded object after the merge, planted as a raw event.
/// The survivor does not serve it and the folded handle lists none of it, while the claim the
/// merge did move is served by the survivor.
#[tokio::test]
async fn a_claim_under_a_folded_key_that_no_event_lists_is_served_to_nobody_over_the_log() {
    let (world, port) = world().await;
    let (homer, marge) = (person("homer"), person("marge"));
    add(&port, &homer, "Homer").await;
    add(&port, &marge, "Marge").await;
    say(&port, &homer, "owes a dollar", 1, ("note", "n1")).await;
    port.writes
        .merge(
            &homer,
            &marge,
            Some("one boy, filed twice"),
            date(2026, 6, 3),
            &person("sigma"),
            None,
        )
        .await
        .expect("the fold lands");
    world
        .plant_a_claim_under_a_folded_thing(&homer, "a stray claim")
        .await;
    contract::a_claim_under_a_folded_key_that_no_event_lists_is_served_to_nobody(
        &port.memory,
        &marge,
        &homer,
        "a stray claim",
        "owes a dollar",
    )
    .await;
}
