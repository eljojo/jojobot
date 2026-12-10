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
use jojobot_domain::memory::{EntityId, NewEntity, NewFact};

const MARK: &str = "@#";

#[tokio::test]
async fn link_rule_leftovers_mixed_history_keeps_raw_rows_across_restarts() {
    // Sabotage: replay the oldest field version as its current value, or bind
    // an old pointer to the reused spelling; the history/reverse-link checks fail.
    const DATABASE: &str = "links_by_mark_history";
    let scratch = Scratch::new(DATABASE);
    let mut server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let mut pool = migrated_database(&server, DATABASE).await.unwrap();
    let world = jojobot_adapters::testing::TestStore::open(&pool).await;
    let store = typed_log::Store {
        writes: world.writes.clone(),
        reads: world.reads.clone(),
    };
    typed_log::run_mixed_history(&store).await;
    let holder = EntityId("person:contract-listed-bystander".into());
    let survivor = EntityId("work:theta".into());
    let claim = store
        .reads
        .recall(&holder)
        .await
        .unwrap()
        .into_iter()
        .find(|fact| fact.fields.contains_key("contract_link_history"))
        .unwrap()
        .address();
    let before = store
        .reads
        .history(&holder, "contract_link_history")
        .await
        .unwrap();
    assert_eq!(before.len(), 2);
    drop(store);
    drop(world);
    for boot in 0..3 {
        if boot > 0 {
            pool.close().await;
            server.stop().await;
            server = Dolt::start(&scratch.0, free_port()).await.unwrap();
            pool = server.database(DATABASE).await.unwrap();
        }
        let memory = jojobot_adapters::testing::TestStore::over_begun_log(
            &pool,
            std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled()),
        )
        .await;
        assert_eq!(
            memory
                .reads
                .history(&holder, "contract_link_history")
                .await
                .unwrap(),
            before,
            "boot {boot} keeps both versions and their repeated words"
        );
        assert_eq!(
            memory.reads.fields(&holder).await.unwrap()["contract_link_history"],
            format!("pantry, {survivor}, pantry")
        );
        let referring: Vec<_> = memory
            .reads
            .referring_to(&survivor)
            .await
            .unwrap()
            .into_iter()
            .filter(|fact| fact.fields.contains_key("contract_link_history"))
            .map(|fact| fact.address())
            .collect();
        assert_eq!(referring, vec![claim.clone()]);
        assert!(
            memory
                .reads
                .referring_to(&EntityId("work:omicron".into()))
                .await
                .unwrap()
                .is_empty()
        );
    }
    pool.close().await;
    server.stop().await;
}

#[tokio::test]
async fn link_rule_leftovers_declarations_keep_rows_across_two_store_restarts() {
    // Sabotage: recompute stored link targets from the replacement declaration
    // on replay; values, ordered targets and unsorted reverse answers must change.
    const DATABASE: &str = "links_by_mark_declarations";
    let scratch = Scratch::new(DATABASE);
    let mut server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let mut pool = migrated_database(&server, DATABASE).await.unwrap();
    let mut memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    let [holder, alpha, beta, other] = [
        "thing:contract-links-holder",
        "work:contract-links-alpha",
        "work:contract-links-beta",
        "person:contract-listed-bystander",
    ]
    .map(|id| EntityId(id.into()));
    for (id, name) in [
        (&holder, "Holder"),
        (&alpha, "Alpha"),
        (&beta, "Beta"),
        (&other, "Bystander"),
    ] {
        memory
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "contract-fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let value = format!("kitchen, {beta}, {alpha}, kitchen");
    let mut claims = Vec::new();
    for owner in [&holder, &other] {
        let fact = memory
            .writes
            .capture(memory::state(NewFact {
                fields: [("labels".into(), value.clone())].into_iter().collect(),
                ..NewFact::about(owner.clone(), "keeps the links", date(2026, 8, 1))
            }))
            .await
            .unwrap()
            .written()
            .unwrap();
        claims.push(fact.address().to_string());
    }
    let mut original_order = None;
    for stage in 0..6 {
        let fields = match stage {
            1 => Some(vec![Field::listing("labels", ValueType::Reference)]),
            2 => Some(vec![Field::new("labels", ValueType::Text)]),
            3 => Some(vec![Field::new("other_label", ValueType::Text)]),
            _ => None,
        };
        if let Some(fields) = fields {
            memory
                .writes
                .declare_type(DeclaredType::new("contract-link-changes", fields), None)
                .await
                .unwrap();
        }
        if stage >= 4 {
            drop(memory);
            pool.close().await;
            server.stop().await;
            server = Dolt::start(&scratch.0, free_port()).await.unwrap();
            pool = server.database(DATABASE).await.unwrap();
            memory = jojobot_adapters::testing::TestStore::over_begun_log(
                &pool,
                std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled()),
            )
            .await;
        }
        for owner in [&holder, &other] {
            assert_eq!(memory.reads.fields(owner).await.unwrap()["labels"], value);
            let facts = memory.reads.recall(owner).await.unwrap();
            let fact = facts
                .iter()
                .find(|fact| claims.contains(&fact.address().to_string()))
                .unwrap();
            assert_eq!(fact.field_handles(), vec![beta.clone(), alpha.clone()]);
        }
        let mut order = Vec::new();
        for target in [&alpha, &beta] {
            let answers: Vec<_> = memory
                .reads
                .referring_to(target)
                .await
                .unwrap()
                .iter()
                .map(|fact| fact.address().to_string())
                .collect();
            assert_eq!(answers.len(), 2);
            for claim in &claims {
                assert!(answers.contains(claim));
            }
            order.push(answers);
        }
        if let Some(before) = &original_order {
            assert_eq!(&order, before, "the unsorted answers survive stage {stage}");
        } else {
            original_order = Some(order);
        }
    }
    drop(memory);
    pool.close().await;
    server.stop().await;
}

#[tokio::test]
async fn marked_engine_accounts_keep_their_rows_without_linking_or_warning() {
    let world =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    for (handle, name) in [
        ("bot:sigma", "Sigma"),
        ("person:bart", "Bart"),
        ("person:lisa", "Lisa"),
    ] {
        world
            .writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let holder = EntityId("bot:sigma".into());
    let folded = EntityId("person:bart".into());
    let survivor = EntityId("person:lisa".into());
    let merged = world
        .writes
        .merge(&folded, &survivor, None, date(2026, 8, 2), &holder, None)
        .await
        .unwrap();
    world
        .writes
        .capture(memory::state(NewFact {
            fields: [("owner_of".into(), survivor.to_string())].into(),
            ..NewFact::about(holder.clone(), "names the survivor", date(2026, 8, 3))
        }))
        .await
        .unwrap()
        .written()
        .unwrap();
    let account = world
        .reads
        .recall(&survivor)
        .await
        .unwrap()
        .into_iter()
        .find(|fact| fact.id == merged.record.id)
        .expect("the merge account stays readable");
    assert_eq!(
        account.fields["merged_from"], "person:bart",
        "the account keeps the historical handle it folded"
    );
    assert!(
        !account.field_links.contains_key("merged_from"),
        "{account:?}"
    );
    let ordinary = world.reads.recall(&holder).await.unwrap();
    assert_eq!(ordinary.len(), 1);
    assert_eq!(ordinary[0].fields["owner_of"], "person:lisa");
    assert_eq!(
        ordinary[0].field_links["owner_of"],
        vec![EntityId("person:lisa".into())]
    );
}

#[path = "dolt_links_by_mark/readers.rs"]
mod readers;

#[path = "dolt_links_by_mark/reader_contract.rs"]
mod reader_contract;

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

/// **The shared link cases, on the real store**: the mixed list, the rename, the
/// edit, the merge and the bare id each decide their links as the fake does.
#[tokio::test]
async fn the_link_contract_runs_on_the_real_store() {
    let pool = shared_database("links-by-mark-contract")
        .await
        .expect("a database");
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
