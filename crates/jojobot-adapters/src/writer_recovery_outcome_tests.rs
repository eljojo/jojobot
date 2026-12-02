//! Native outcomes keep publication separate from the caller's receipt.

use std::sync::Arc;

use crate::dolt::Dolt;
use crate::testing::{Scratch, free_port, migrated_database};

#[tokio::test]
async fn writer_recovery_memory_reloads_the_whole_rail_and_reports_its_time() {
    use crate::{dolt::memory::DoltMemory, served_state::ServedState};
    use jojobot_domain::memory::testing::contract::state;
    use jojobot_domain::memory::{EntityId, NewEntity, NewFact};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[derive(Default)]
    struct CountedPackets(Arc<AtomicUsize>);
    impl CountedPackets {
        fn reset(&self) {
            self.0.store(0, Ordering::SeqCst);
        }
        fn calls(&self) -> usize {
            self.0.load(Ordering::SeqCst)
        }
    }

    let scratch = Scratch::new("writer-memory-reload");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("native store");
    let pool = migrated_database(&server, "reload_gamma")
        .await
        .expect("schema");
    let seeding = crate::testing::TestStore::open(&pool).await;
    let date = jiff::civil::date(2026, 9, 1);
    let mut seeded = Vec::new();
    for name in [
        "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "kappa", "theta",
    ] {
        let id = EntityId(format!("topic:{name}"));
        let new = NewEntity::new(id.clone(), name, "writer-recovery");
        let mut added = seeding
            .writes
            .add_entity(new.clone())
            .await
            .expect("entity");
        if let jojobot_domain::memory::Guarded::Blocked {
            attempted,
            candidates,
        } = added
        {
            added = seeding
                .writes
                .add_entity(NewEntity {
                    override_token: Some(jojobot_domain::memory::guard::override_token(
                        &attempted,
                        &candidates,
                    )),
                    override_reason: Some(
                        "different Greek entities in the recovery fixture".into(),
                    ),
                    ..new
                })
                .await
                .expect("the refusal's token lifts the screen");
        }
        assert!(
            matches!(added, jojobot_domain::memory::Guarded::Written(_)),
            "{id}: {added:?}"
        );
        for number in 0..10 {
            seeding
                .writes
                .capture(state(NewFact::about(
                    id.clone(),
                    format!("{name} {number}"),
                    date,
                )))
                .await
                .expect("claim")
                .written()
                .expect("captured");
        }
        seeded.push(id);
    }
    drop(seeding);
    let counted = CountedPackets::default();
    let armed = Arc::new(AtomicBool::new(false));
    let (port, dropped, proxy) = crate::dolt_log::tests::lost_commit_reply_proxy_counted(
        pool.connect_options().get_port(),
        armed.clone(),
        counted.0.clone(),
    )
    .await;
    let source = sqlx::mysql::MySqlPoolOptions::new()
        .connect_lazy_with((*pool.connect_options()).clone().port(port));
    let served = DoltMemory::open(source.clone()).journaled();
    let writer = crate::writer::Writer::default();
    let image = ServedState::new(writer.clone(), Arc::new(served.heartbeat_home()));
    crate::testing::open_seam(&writer, &source).await;
    image.rebuild().await.expect("published rail");
    let reads = image.reads();
    let writes = crate::follower::served_writes(
        &writer,
        jojobot_domain::clock::Clock::Real,
        &served.heartbeat_home(),
    );
    let folded = crate::search::IndexedMemory::over_reads(reads.clone(), writer.clone())
        .expect("the production search decorator");
    folded.rebuild().await.expect("published index");
    let epoch = folded.index().names_epoch();
    counted.reset();
    armed.store(true, Ordering::SeqCst);
    let error = writes
        .capture(state(NewFact::about(
            seeded[0].clone(),
            "Alpha recovered",
            date,
        )))
        .await
        .expect_err("receipt lost");
    dropped.notified().await;
    assert!(
        counted.calls() > 0,
        "the proxy counts native capture traffic"
    );
    assert!(
        matches!(error, jojobot_domain::memory::MemoryError::Indeterminate),
        "{error}"
    );
    assert!(
        folded.index().names_epoch() > epoch,
        "recovery did not invalidate dependent name caches"
    );
    counted.reset();
    // The claims live in the log and the State, so the published image is what
    // holds them: the lost capture landed once and every other thing kept its ten.
    for id in &seeded {
        let held = reads.recall(id).await.expect("published").len();
        assert_eq!(held, if id == &seeded[0] { 11 } else { 10 }, "{id}");
    }
    assert_eq!(counted.calls(), 0, "recovery discarded the image");
    let counts = writer.recovery_counts();
    assert!(writer.has_native_connection());
    assert_eq!(
        (counts.attempted, counts.recovered, counts.failed),
        (1, 1, 0)
    );
    assert!(counts.reload_micros > 0);
    println!(
        "memory reload: {} entities, 81 claims, {} microseconds",
        seeded.len(),
        counts.reload_micros
    );
    proxy.abort();
    server.stop().await;
}

/// **Dropping a served index releases the native write fence.** A writer that
/// took the fence holds it until its connection closes. The memory index, the
/// mail index and the push nudge are subscribed to that writer, so a
/// subscription that owned the writer back kept the
/// connection open after every owner had gone, and a fresh writer in the same
/// process could not write.
#[tokio::test]
async fn writer_recovery_a_dropped_index_frees_the_native_fence_for_a_fresh_writer() {
    use crate::{dolt::memory::DoltMemory, served_state::ServedState};
    use jojobot_domain::memory::testing::contract::state;
    use jojobot_domain::memory::{EntityId, NewEntity, NewFact};

    let scratch = Scratch::new("writer-fence-drop");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("native store");
    let pool = migrated_database(&server, "fence_drop")
        .await
        .expect("schema");
    let native = Arc::new(DoltMemory::open(pool.clone()).journaled());
    crate::testing::TestStore::open(&pool).await;
    let date = jiff::civil::date(2026, 9, 1);
    let id = EntityId("topic:alpha".into());

    let first = crate::writer::Writer::default();
    crate::testing::open_seam(&first, &pool).await;
    let image = ServedState::new(first.clone(), Arc::new(native.heartbeat_home()));
    image.rebuild().await.expect("published rail");
    let indexed = crate::search::IndexedMemory::over_reads(image.reads(), first.clone())
        .expect("the production search decorator");
    drop(image);
    // **The mail index and the push nudge are subscribed as the binary does.**
    // Each holds the writer, so a strong subscription from the publication would
    // keep the connection open after every owner had gone.
    struct Quiet;
    impl jojobot_domain::push::Nudge for Quiet {
        fn nudge(&self) {}
    }
    let mail = Arc::new(
        jojobot_domain::log::mail::Mail::over_log(
            first.family_port(),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(first.serial()),
    );
    let mail_index = Arc::new(crate::search::IndexedMailboxes::new(
        mail.clone(),
        indexed.index(),
    ));
    mail_index.subscribe();
    let nudge = crate::nudge::NudgeOnPost::subscribe(&first, Arc::new(Quiet));
    let writes = jojobot_domain::log::claims::Writes::over_log(
        first.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(first.serial());
    writes
        .add_entity(NewEntity::new(id.clone(), "alpha", "fence"))
        .await
        .expect("entity")
        .written()
        .expect("lands");
    assert!(
        first.has_native_connection(),
        "the first writer took the fence"
    );
    // The handle over the first writer's port holds that writer too, so it goes with the rest.
    drop((indexed, mail_index, nudge, mail, writes));
    drop(first);

    let second = crate::writer::Writer::default();
    crate::testing::open_seam(&second, &pool).await;
    let fresh = ServedState::new(second.clone(), Arc::new(native.heartbeat_home()));
    fresh.rebuild().await.expect("published rail");
    let writes = jojobot_domain::log::claims::Writes::over_log(
        second.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(second.serial());
    let mut taken = false;
    for _ in 0..20 {
        let landed = writes
            .capture(state(NewFact::about(id.clone(), "alpha, again", date)))
            .await
            .map(|guarded| guarded.written().is_some());
        if landed.unwrap_or(false) {
            taken = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    assert!(taken, "the fresh writer never took the fence");
    server.stop().await;
}
