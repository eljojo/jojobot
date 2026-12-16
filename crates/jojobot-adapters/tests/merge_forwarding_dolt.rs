//! **The children a fold serves under the survivor** (card 2428).
//!
//! A numbered collection counts the number a child holds under a folded parent
//! as one of its own, so the next number and the refusal of a taken one are the
//! questions that tell. A merge made before events were kept left only a
//! forwarding row; how that shape reads is held where the rows are imported
//! (`claims_import_reads_a_merge_with_no_event_as_a_redirect`), because a merge
//! made now writes events and no row.

use jiff::civil::date;

use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::shared_database;

use jojobot_domain::memory::{EntityId, FactAddress, MemoryError, NewEntity, NewFact, Provenance};

/// **The log path over the case's own Dolt writer**: the verbs of `Writes` commit through the
/// writer's seam in its queue, and `Reads` answer from the State the seam holds.
struct Store {
    writes: jojobot_domain::log::claims::Writes,
    reads: jojobot_domain::log::claims::Reads,
    /// Held so the writer and the State behind the verbs stay up for the case.
    _folded: jojobot_adapters::served_state::ServedState,
}

/// A database of its own on the shared store, and the verbs and reads over it.
async fn store_of(name: &str) -> Store {
    let pool = shared_database(name).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let folded = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();
    let writer = folded.writer();
    Store {
        writes: jojobot_domain::log::claims::Writes::over_log(
            writer.family_port(),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(writer.serial()),
        reads: folded.reads(),
        _folded: folded,
    }
}

async fn thing(memory: &Store, handle: &str, name: &str, parent: Option<&EntityId>) -> EntityId {
    let id = EntityId(handle.to_string());
    memory
        .writes
        .add_entity(NewEntity {
            parent: parent.cloned(),
            ..NewEntity::new(id.clone(), name, "fixture")
        })
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    id
}

async fn say(memory: &Store, about: &EntityId, what: &str, fields: &[(&str, &str)]) -> FactAddress {
    let mut fact = NewFact::about(about.clone(), what, date(2026, 9, 1));
    fact.provenance = Provenance::Testimony;
    fact.fields = fields
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    fact.sets = fact.fields.keys().cloned().collect();
    memory
        .writes
        .capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("not blocked")
        .address()
}

async fn merge(memory: &Store, folded: &EntityId, survivor: &EntityId) {
    memory
        .writes
        .merge(
            folded,
            survivor,
            Some("filed twice"),
            date(2026, 9, 2),
            &EntityId("bot:sigma".into()),
            Some("run-a"),
        )
        .await
        .expect("the fold lands");
}

/// **The children a fold serves under the survivor count as its members**: the
/// next number follows the number a child holds under the folded parent, and a
/// number held there stays held.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_children_of_a_fold_are_served_under_its_survivor() {
    let memory = store_of("forwarded-children").await;

    let survivor = thing(&memory, "person:burns", "Burns", None).await;
    say(
        &memory,
        &survivor,
        "numbers its members",
        &[("numbers_by", "number")],
    )
    .await;
    let folded = thing(&memory, "person:homer", "Homer", None).await;
    let child = thing(&memory, "person:lisa", "Lisa", Some(&folded)).await;
    say(&memory, &child, "holds seven", &[("number", "7")]).await;
    merge(&memory, &folded, &survivor).await;

    let next = memory
        .reads
        .numbering_of(&survivor)
        .await
        .expect("reads")
        .expect("numbered")
        .next_number;
    assert_eq!(next, 8, "a child of a fold is a member of its survivor");

    let taken = memory
        .writes
        .capture({
            let mut fact = NewFact::about(
                thing(&memory, "person:apu", "Apu", Some(&survivor)).await,
                "asks for seven",
                date(2026, 9, 3),
            );
            fact.fields = [("number".to_string(), "7".to_string())].into();
            fact.sets = fact.fields.keys().cloned().collect();
            fact
        })
        .await;
    assert!(
        matches!(&taken, Err(MemoryError::NumberTaken { holder, .. }) if holder == "person:lisa"),
        "a number held under a folded parent stays held: {taken:?}"
    );
}

/// **A write's references and marks follow the handle a thing wears now**, for a thing the build
/// stopped supplying as for one it never supplied: read back after a rename, the write serves
/// the handle the thing wears, never the one it had. Paired with a thing that was never
/// supplied, which is the control.
/// Judge PORT: an_adoption_moves_the_references_and_marks_a_write_kept_onto_the_badge.
/// Sabotage: serve a reference by the handle written instead of the handle the object wears.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_adoption_moves_the_references_and_marks_a_write_kept_onto_the_badge() {
    use jojobot_adapters::testing::log_harness::LogHarness;
    use jojobot_adapters::testing::overlay_contract::shipped_record;
    use jojobot_domain::memory::owned::Provisions;
    use jojobot_domain::memory::{FactPatch, Override};

    let retired = EntityId("view:loops".into());
    let caller = EntityId("bot:sigma".into());
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    let supplying =
        LogHarness::boot(&Provisions::new(vec![shipped_record("loops")]), &shipped).await;

    // The build supplies the view and the operator writes on it: a claim, and a claim of another
    // thing that points at it and stands for it.
    let on_view = say_on(&supplying, &retired, "answers a question").await;
    let author = EntityId("person:krusty".into());
    add_on(&supplying, &author, "Krusty").await;
    let pointing = point(
        &supplying,
        &author,
        &retired,
        &on_view,
        "points at the view",
        &caller,
    )
    .await;

    // The control is a thing that was never supplied, pointed at the same way.
    let plain = EntityId("person:homer".into());
    add_on(&supplying, &plain, "Homer").await;
    let on_plain = say_on(&supplying, &plain, "answers too").await;
    let pointing_plain = point(
        &supplying,
        &author,
        &plain,
        &on_plain,
        "points at homer",
        &caller,
    )
    .await;

    // A later build stops supplying the view.
    let later =
        LogHarness::boot_over(supplying.log().clone(), &Provisions::default(), &shipped).await;
    let rename = |from: EntityId, to: &str| {
        let later = &later;
        let to = EntityId(to.to_string());
        async move {
            later
                .writes
                .rename_entity(&from, &to, None, date(2026, 9, 4), Override::none(), None)
                .await
                .expect("rename_entity ok")
                .written()
                .expect("not blocked");
            to
        }
    };
    let adopted_now = rename(retired.clone(), "view:contract-succeeded").await;
    let plain_now = rename(plain.clone(), "person:lisa").await;
    for (pointing, thing_now) in [(&pointing_plain, &plain_now), (&pointing, &adopted_now)] {
        let writes = later
            .reads
            .claim_history(pointing)
            .await
            .expect("history reads");
        let last = writes.last().expect("the claim has writes");
        assert_eq!(
            last.refs.as_deref(),
            Some(std::slice::from_ref(thing_now)),
            "the write's references serve the handle the thing wears now"
        );
        assert_eq!(
            last.stands_for
                .as_deref()
                .map(|marks| marks.iter().map(|m| m.home.clone()).collect::<Vec<_>>()),
            Some(vec![thing_now.clone()]),
            "the write's marks serve the handle the thing wears now"
        );
    }
    let _ = FactPatch::default();
}

async fn add_on(
    store: &jojobot_adapters::testing::log_harness::LogHarness,
    id: &EntityId,
    name: &str,
) {
    store
        .writes
        .add_entity(NewEntity::new(id.clone(), name, "fixture"))
        .await
        .expect("add")
        .written()
        .expect("not blocked");
}

async fn say_on(
    store: &jojobot_adapters::testing::log_harness::LogHarness,
    about: &EntityId,
    what: &str,
) -> FactAddress {
    let mut fact = NewFact::about(about.clone(), what, date(2026, 9, 1));
    fact.provenance = Provenance::Testimony;
    store
        .writes
        .capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("not blocked")
        .address()
}

async fn point(
    store: &jojobot_adapters::testing::log_harness::LogHarness,
    author: &EntityId,
    at: &EntityId,
    standing_for: &FactAddress,
    words: &str,
    caller: &EntityId,
) -> FactAddress {
    let mut pointing = NewFact::about(author.clone(), words, date(2026, 9, 1));
    pointing.provenance = Provenance::Testimony;
    pointing.refs = vec![at.clone()];
    let pointing = store
        .writes
        .capture(pointing)
        .await
        .expect("capture")
        .written()
        .expect("not blocked")
        .address();
    store
        .writes
        .update_fact(
            &pointing,
            jojobot_domain::memory::FactPatch {
                stands_for: Some(vec![standing_for.clone()]),
                ..Default::default()
            },
            caller,
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("not blocked");
    pointing
}
