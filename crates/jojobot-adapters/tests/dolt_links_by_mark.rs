//! **Whether a field value links is decided when it is written, over the real
//! store** (rules 355 and 646). A comma item that is a handle links under any
//! key; loose text beside it is kept; a type declared afterwards moves no link.
//! The first two cases write through a real writer and read the links from the
//! claims State. The cases below them read the row readers of the bare store over
//! rows they plant by hand: they are the old store's readers and go with the
//! trait (step 6).

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{Scratch, free_port, migrated_database, shared_database};
use jojobot_domain::memory::testing::contract as memory;
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{EntityId, Memory, NewEntity, NewFact};

const MARK: &str = "@#";

#[path = "dolt_links_by_mark/readers.rs"]
mod readers;

#[path = "dolt_links_by_mark/reader_contract.rs"]
mod reader_contract;

async fn badge_of(pool: &sqlx::MySqlPool, handle: &str) -> String {
    sqlx::query_scalar::<_, Option<String>>("SELECT badge FROM entity WHERE id = ?")
        .bind(handle)
        .fetch_one(pool)
        .await
        .expect("the entity row is readable")
        .expect("a created entity is given a badge")
}

async fn stored(pool: &sqlx::MySqlPool, holder_badge: &str, key: &str) -> String {
    sqlx::query_scalar("SELECT value FROM field_write WHERE entity = ? AND `key` = ?")
        .bind(holder_badge)
        .bind(key)
        .fetch_one(pool)
        .await
        .expect("the stored value reads")
}

async fn link_rows(pool: &sqlx::MySqlPool) -> Vec<(String, String, i64, String)> {
    sqlx::query_as("SELECT entity, `key`, ordinal, target FROM field_link ORDER BY 1, 2, 3, 4")
        .fetch_all(pool)
        .await
        .expect("the link table reads")
}

/// **A world on the server this process shares**: a database of its own, the
/// schema, the kinds and three things. The case never stops or restarts the
/// store, so it needs none of its own.
async fn shared_world(name: &str) -> (sqlx::MySqlPool, DoltMemory, [EntityId; 3]) {
    let pool = shared_database(name).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let (memory, things) = seeded(&pool).await;
    (pool, memory, things)
}

/// The memory over the pool, with the kinds seeded and the three things added.
async fn seeded(pool: &sqlx::MySqlPool) -> (DoltMemory, [EntityId; 3]) {
    let memory = DoltMemory::open(pool.clone());
    let things = [
        "thing:contract-links-holder",
        "work:contract-links-alpha",
        "work:contract-links-beta",
    ]
    .map(|handle| EntityId(handle.into()));
    for (id, label) in things.iter().zip(["Holder", "Alpha", "Beta"]) {
        jojobot_adapters::testing::legacy::seed_entity_rows(
            pool,
            NewEntity::new(id.clone(), label, "contract-fixture"),
        )
        .await
        .expect("the legacy entity row is seeded");
    }
    (memory, things)
}

/// **The verbs of the log over a real writer**, and the fold that holds the writer up for the
/// case.
struct Written {
    verbs: jojobot_domain::log::claims::Writes,
    _folded: jojobot_adapters::fold::Folded,
}

impl std::ops::Deref for Written {
    type Target = jojobot_domain::log::claims::Writes;

    fn deref(&self) -> &Self::Target {
        &self.verbs
    }
}

/// **A world written through a real writer**, so the claims State holds the
/// things and the links its writes make: the case reads those, and not rows.
async fn written_world(
    name: &str,
) -> (
    sqlx::MySqlPool,
    Written,
    jojobot_domain::log::claims::Reads,
    [EntityId; 3],
) {
    let pool = shared_database(name).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let begun = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = begun.reads.clone();
    let folded = begun.into_folded();
    let writer = folded.writer();
    let writes = Written {
        verbs: jojobot_domain::log::claims::Writes::over_log(
            writer.write_port(),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(writer.serial()),
        _folded: folded,
    };
    let things = [
        "thing:contract-links-holder",
        "work:contract-links-alpha",
        "work:contract-links-beta",
    ]
    .map(|handle| EntityId(handle.into()));
    for (id, label) in things.iter().zip(["Holder", "Alpha", "Beta"]) {
        writes
            .add_entity(NewEntity::new(id.clone(), label, "contract-fixture"))
            .await
            .expect("add")
            .written()
            .expect("created");
    }
    (pool, writes, reads, things)
}

/// **A list with a loose item among its handles keeps the handle as a link and
/// the loose item as it was; declaring the key a list of references afterwards
/// moves no link.** The claims that point at a thing are read from the State.
#[tokio::test]
async fn a_mixed_list_links_its_handle_and_a_later_declaration_moves_no_link() {
    let (_pool, writes, reads, [holder, alpha, beta]) = written_world("links-by-mark-write").await;
    let held = writes
        .capture(NewFact {
            fields: [
                ("labels".to_string(), format!("kitchen, {alpha}")),
                ("note".to_string(), "only words".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(holder.clone(), "worded loosely", date(2026, 8, 1))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("the claim lands");
    assert_eq!(
        held.fields["labels"],
        format!("kitchen, {alpha}"),
        "the handle and the loose item are served as written"
    );
    let pointing = |target: &EntityId| {
        let (reads, target) = (reads.clone(), target.clone());
        async move {
            reads
                .referring_to(&target)
                .await
                .expect("answers")
                .iter()
                .map(|fact| fact.address().to_string())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        pointing(&alpha).await,
        vec![held.address().to_string()],
        "the one handle links"
    );
    assert!(pointing(&beta).await.is_empty(), "nothing else links");

    writes
        .declare_type(
            DeclaredType::new(
                "contract-links-labelled",
                vec![Field::listing("labels", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("declare_type ok");
    assert_eq!(
        pointing(&alpha).await,
        vec![held.address().to_string()],
        "a declaration moves no link"
    );
    assert!(pointing(&beta).await.is_empty());
}

/// **A bare id written under a declared reference key links at the write.** The id
/// of an existing thing is a link when the key is declared a reference.
#[tokio::test]
async fn a_bare_id_under_a_declared_key_links_at_the_write() {
    let (_pool, writes, reads, [holder, alpha, _]) = written_world("links-by-mark-r3").await;
    writes
        .declare_type(
            DeclaredType::new(
                "contract-links-friended",
                vec![Field::listing("friends", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("declare_type ok");
    let alpha_badge = reads
        .at(|state| {
            let object = state.resolve(alpha.as_str()).expect("the target is held");
            jojobot_domain::log::claims::patch_write::storage_key_in(state, object).to_string()
        })
        .expect("the target key reads");
    let held = writes
        .capture(NewFact {
            fields: [("friends".to_string(), alpha_badge)].into_iter().collect(),
            ..NewFact::about(holder.clone(), "names a thing by its id", date(2026, 8, 1))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("the claim lands");
    assert_eq!(
        held.fields["friends"],
        alpha.as_str(),
        "the id is served as the handle"
    );
    let pointing: Vec<String> = reads
        .referring_to(&alpha)
        .await
        .expect("answers")
        .iter()
        .map(|fact| fact.address().to_string())
        .collect();
    assert_eq!(pointing, vec![held.address().to_string()], "and it links");
}

/// **R2: text that wears no mark is served as written, never resolved into a
/// link at read time.** A value of plain handle text that the marking left alone
/// names whoever owns the spelling today if a read resolves it; the read must not.
#[tokio::test]
async fn unmarked_handle_text_is_served_as_written_and_follows_no_rename() {
    let (pool, memory, [holder, alpha, _]) = shared_world("links-by-mark-r2").await;
    memory
        .seed_capture(NewFact {
            sets: ["owner_of".to_string()].into_iter().collect(),
            fields: [("owner_of".to_string(), alpha.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "names one thing", date(2026, 8, 1))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("the claim lands");
    let holder_badge = badge_of(&pool, holder.as_str()).await;
    sqlx::query("UPDATE field_write SET value = ? WHERE entity = ? AND `key` = 'owner_of'")
        .bind(alpha.as_str())
        .bind(&holder_badge)
        .execute(&pool)
        .await
        .expect("the older pass's text is written");
    let renamed = EntityId("work:contract-links-now".into());
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let folded = jojobot_adapters::testing::TestStore::over(&pool, std::sync::Arc::new(memory))
        .await
        .into_folded();
    let port = folded.writer();
    let writer = jojobot_domain::log::claims::Writes::over_log(
        port.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(port.serial());
    writer
        .rename_entity(
            &alpha,
            &renamed,
            None,
            date(2026, 8, 2),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing collides with the new handle");
    let served = folded
        .reads()
        .fields(&holder)
        .await
        .expect("the fields read");
    assert_eq!(
        served.get("owner_of").map(String::as_str),
        Some(alpha.as_str()),
        "text that was never marked is not followed through a rename"
    );
}

/// **The shared link cases, on the real store**: the mixed list, the rename, the
/// edit, the merge and the bare id each decide their links as the fake does.
#[tokio::test]
async fn the_link_contract_runs_on_the_real_store() {
    let (pool, _, _) = shared_world("links-by-mark-contract").await;
    // All logical leaves share one real log, preserving the original fixture order.
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let world = jojobot_adapters::testing::TestStore::open(&pool).await;
    let store = typed_log::Store {
        writes: world.at(jojobot_domain::clock::Clock::Real),
        reads: world.reads.clone(),
    };
    typed_log::run_all_typed_kinds(&store).await;
    typed_log::a_numbered_reference_keeps_both_existence_gates(&store).await;
    typed_log::run_all_links(&store).await;
    let mut former: Vec<String> = store
        .reads
        .at(|state| {
            let member = state
                .resolve("person:contract-typed-renamed-again")
                .expect("the renamed member is held");
            state
                .former_handles()
                .into_iter()
                .filter(|former| former.badge == member.0)
                .map(|former| former.former.to_string())
                .collect()
        })
        .expect("the historical handles read");
    former.sort();
    assert_eq!(
        former,
        [
            "person:contract-typed-guest",
            "person:contract-typed-renamed"
        ],
        "the numbered rename moves the stored member and retires only its real handles"
    );
}

/// **F1: a reader of the record and the fold link by the marks, not by the words.**
/// A value of plain handle text that wears no mark names a thing that owns the
/// spelling today. The record's own links, the fold's lists of who points here and
/// the store all leave it unlinked, while a mark in a mixed list is linked.
#[tokio::test]
async fn the_record_and_the_fold_link_by_the_marks_and_not_by_the_words() {
    let (pool, store_memory, [holder, alpha, beta]) = shared_world("links-by-mark-readers").await;
    store_memory
        .seed_capture(memory::state(NewFact {
            fields: [
                ("owner_of".to_string(), alpha.to_string()),
                ("labels".to_string(), format!("kitchen, {beta}")),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(holder.clone(), "names two things", date(2026, 8, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("the claim lands");
    let own = store_memory
        .seed_capture(NewFact {
            fields: [("legacy".into(), format!("pantry, {beta}"))]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "separate marked claim", date(2026, 8, 1))
        })
        .await
        .unwrap()
        .written()
        .unwrap();
    assert!(!own.sets.contains("legacy"));
    assert!(!own.reaching.contains("legacy"));
    let holder_badge = badge_of(&pool, holder.as_str()).await;
    let beta_badge = badge_of(&pool, beta.as_str()).await;
    let legacy_raw = format!("pantry, {alpha}, {MARK}{beta_badge}");
    sqlx::query("UPDATE field_write SET value = ? WHERE entity = ? AND `key` = 'legacy'")
        .bind(&legacy_raw)
        .bind(&holder_badge)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE field_write SET value = ? WHERE entity = ? AND `key` = 'owner_of'")
        .bind(alpha.as_str())
        .bind(&holder_badge)
        .execute(&pool)
        .await
        .expect("the older pass's text is written");
    sqlx::query("DELETE FROM field_link WHERE entity = ? AND `key` = 'owner_of'")
        .bind(&holder_badge)
        .execute(&pool)
        .await
        .expect("and it drew no row");

    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let folded = std::sync::Arc::new(
        jojobot_adapters::testing::TestStore::over(
            &pool,
            std::sync::Arc::new(store_memory.clone()),
        )
        .await
        .into_folded(),
    );
    let reads = folded.reads();
    let port = folded.writer();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        port.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(port.serial());
    for (what, claims) in [
        ("the store", reads.recall(&holder).await.expect("recall")),
        (
            "the fold",
            folded.reads().recall(&holder).await.expect("recall"),
        ),
    ] {
        let linked: Vec<String> = claims
            .iter()
            .flat_map(|fact| fact.field_handles())
            .map(|id| id.to_string())
            .collect();
        assert_eq!(
            linked,
            vec![beta.to_string(), beta.to_string()],
            "{what}: only the marked item links, never the plain words"
        );
    }
    for (what, pointing) in [
        (
            "the store",
            reads.referring_to(&alpha).await.expect("answers"),
        ),
        (
            "the fold",
            folded.reads().referring_to(&alpha).await.expect("answers"),
        ),
    ] {
        assert!(
            pointing.is_empty(),
            "{what}: nothing points at alpha: {pointing:?}"
        );
    }
    readers::assert_log_links(reads.clone(), port.clone(), &holder, &alpha, &beta, false).await;
    readers::assert_log_links(folded.reads(), port.clone(), &holder, &alpha, &beta, false).await;
    for fields in [
        vec![
            Field::listing("labels", ValueType::Reference),
            Field::listing("legacy", ValueType::Reference),
            Field::listing("owner_of", ValueType::Reference),
        ],
        vec![
            Field::new("labels", ValueType::Reference),
            Field::new("legacy", ValueType::Reference),
            Field::new("owner_of", ValueType::Reference),
        ],
        vec![
            Field::new("labels", ValueType::Text),
            Field::new("legacy", ValueType::Text),
            Field::new("owner_of", ValueType::Text),
        ],
    ] {
        writes
            .declare_type(DeclaredType::new("contract-legacy-links", fields), None)
            .await
            .unwrap();
        folded.rebuild().await.unwrap();
        for layer in [reads.clone(), folded.reads()] {
            readers::assert_log_links(layer, port.clone(), &holder, &alpha, &beta, false).await;
        }
        folded.rebuild().await.unwrap();
        readers::assert_log_links(folded.reads(), port.clone(), &holder, &alpha, &beta, false)
            .await;
        assert_eq!(stored(&pool, &holder_badge, "legacy").await, legacy_raw);
    }
}

#[path = "dolt_links_by_mark/typed_log.rs"]
mod typed_log;

#[tokio::test]
async fn typed_kind_leaves_run_through_real_log_handles() {
    let pool = shared_database("links_typed_log")
        .await
        .expect("a database");
    migrate::run(&pool).await.expect("the schema");
    let world = jojobot_adapters::testing::TestStore::open(&pool).await;
    let store = typed_log::Store {
        writes: world.at(jojobot_domain::clock::Clock::Real),
        reads: world.reads.clone(),
    };
    typed_log::run_all_typed_kinds(&store).await;
}

#[tokio::test]
async fn numbered_reference_existence_runs_through_real_log_handles() {
    let pool = shared_database("links_reference_log")
        .await
        .expect("a database");
    migrate::run(&pool).await.expect("the schema");
    let world = jojobot_adapters::testing::TestStore::open(&pool).await;
    let store = typed_log::Store {
        writes: world.at(jojobot_domain::clock::Clock::Real),
        reads: world.reads.clone(),
    };
    typed_log::a_numbered_reference_keeps_both_existence_gates(&store).await;
}

#[tokio::test]
async fn link_leaves_run_through_real_log_handles() {
    let pool = shared_database("links_leaves_log")
        .await
        .expect("a database");
    migrate::run(&pool).await.expect("the schema");
    let world = jojobot_adapters::testing::TestStore::open(&pool).await;
    let store = typed_log::Store {
        writes: world.at(jojobot_domain::clock::Clock::Real),
        reads: world.reads.clone(),
    };
    typed_log::run_all_links(&store).await;
}
