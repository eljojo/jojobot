//! **A bare name under a reference key is refused at the write**, on the real
//! store: no link is made for it, on a capture or on an edit. The links are read
//! from the claims State.

use jojobot_adapters::fold::Folded;
use std::sync::Arc;

use jiff::civil::date;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{booted, shared_database};
use jojobot_domain::memory::EntityId;
use jojobot_domain::memory::types::{DeclaredType, Field};
use jojobot_domain::memory::{FactPatch, MemoryError, NewEntity, NewFact};

#[derive(Clone)]
struct Store {
    folded: Arc<Folded>,
    writes: jojobot_domain::log::claims::Writes,
    reads: jojobot_domain::log::claims::Reads,
}

impl Store {
    fn of(folded: impl Into<Arc<Folded>>) -> Store {
        Store::at(folded, jojobot_domain::clock::Clock::Real)
    }

    fn at(folded: impl Into<Arc<Folded>>, clock: jojobot_domain::clock::Clock) -> Store {
        let folded: Arc<Folded> = folded.into();
        let writer = folded.writer();
        Store {
            writes: jojobot_domain::log::claims::Writes::over_log(writer.write_port(), clock)
                .serialised_by(writer.serial()),
            reads: folded.reads(),
            folded,
        }
    }

    fn writer(&self) -> jojobot_adapters::writer::Writer {
        self.folded.writer()
    }
}

#[path = "support/state_links.rs"]
#[allow(dead_code)]
mod state_links;

#[tokio::test]
async fn a_bare_line_name_is_refused_without_a_dangling_link() {
    let pool = shared_database("bare_line_name").await.expect("database");
    migrate::run(&pool).await.expect("schema");
    booted(&pool).await;
    let begun = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = begun.reads.clone();
    let memory = Store::of(begun.into_folded());
    memory
        .writes
        .declare_type(
            DeclaredType::new(
                "dispatch",
                vec![Field::pointing_at(
                    "line",
                    jojobot_domain::memory::EntityKind::BOT,
                )],
            ),
            None,
        )
        .await
        .expect("declare line");
    let work = EntityId("work:alpha-queue".into());
    let bot = EntityId("bot:gamma".into());
    for (id, name) in [(&work, "Alpha"), (&bot, "Gamma")] {
        memory
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "fixture"))
            .await
            .expect("add")
            .written()
            .expect("created");
    }
    let line = |value: &str| {
        let mut fact = NewFact::about(work.clone(), "assigned a line", date(2026, 9, 1));
        fact.fields.insert("line".into(), value.into());
        fact.sets.insert("line".into());
        fact
    };
    let result = memory.writes.capture(line("dev7")).await;
    let refused = result.expect_err("a bare name needs a full handle");
    assert!(
        matches!(&refused, MemoryError::InvalidFact(_)),
        "{refused:?}"
    );
    assert!(
        refused.to_string().contains(&format!(
            "{}:dev7",
            jojobot_domain::memory::EntityKind::BOT.as_token()
        )),
        "{refused}"
    );
    assert!(refused.to_string().contains("line"), "{refused}");
    assert!(
        memory
            .reads
            .recall(&work)
            .await
            .expect("records")
            .is_empty()
    );
    memory
        .writes
        .capture(line(bot.as_str()))
        .await
        .expect("capture")
        .written()
        .expect("the handle lands");
    assert_eq!(
        memory.reads.fields(&work).await.expect("fields")["line"],
        bot.as_str()
    );
    assert_eq!(
        state_links::links_from(&reads, &work, &[&bot]),
        vec![bot.clone()],
        "the handle that landed links its bot"
    );
}

#[tokio::test]
async fn a_bare_line_name_is_refused_on_update_without_a_dangling_link() {
    let pool = shared_database("bare_line_update").await.expect("database");
    migrate::run(&pool).await.expect("schema");
    booted(&pool).await;
    let begun = jojobot_adapters::testing::TestStore::open(&pool).await;
    let reads = begun.reads.clone();
    let memory = Store::of(begun.into_folded());
    memory
        .writes
        .declare_type(
            DeclaredType::new(
                "dispatch",
                vec![Field::pointing_at(
                    "line",
                    jojobot_domain::memory::EntityKind::BOT,
                )],
            ),
            None,
        )
        .await
        .expect("declare line");
    let work = EntityId("work:alpha-queue".into());
    let first = EntityId("bot:gamma".into());
    let next = EntityId("bot:beta".into());
    for (id, name) in [(&work, "Alpha"), (&first, "Gamma"), (&next, "Beta")] {
        memory
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "fixture"))
            .await
            .expect("add")
            .written()
            .expect("created");
    }
    let mut fact = NewFact::about(work.clone(), "assigned a line", date(2026, 9, 1));
    fact.fields.insert("line".into(), first.to_string());
    fact.sets.insert("line".into());
    let captured = memory
        .writes
        .capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("the initial handle lands");
    let before = memory.reads.recall(&work).await.expect("records");
    let links_before = state_links::links_from(&reads, &work, &[&first, &next]);
    let patch = |value: &str| FactPatch {
        fields: [("line".into(), value.into())].into_iter().collect(),
        sets: ["line".into()].into_iter().collect(),
        ..Default::default()
    };
    let result = memory
        .writes
        .update_fact(
            &captured.address(),
            patch("dev7"),
            &EntityId("bot:sigma".into()),
        )
        .await;
    let refused = result.expect_err("an edit needs a full handle too");
    assert!(
        matches!(&refused, MemoryError::InvalidFact(_)),
        "{refused:?}"
    );
    assert!(refused.to_string().contains("line"), "{refused}");
    assert!(
        refused.to_string().contains(&format!(
            "{}:dev7",
            jojobot_domain::memory::EntityKind::BOT.as_token()
        )),
        "{refused}"
    );
    assert_eq!(memory.reads.recall(&work).await.expect("records"), before);
    assert_eq!(
        state_links::links_from(&reads, &work, &[&first, &next]),
        links_before,
        "the refused edit made no link"
    );
    let edited = memory
        .writes
        .update_fact(
            &captured.address(),
            patch(next.as_str()),
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("edit")
        .written()
        .expect("the corrected handle lands");
    assert_eq!(edited.fields["line"], next.as_str());
    assert_eq!(
        memory.reads.fields(&work).await.expect("fields")["line"],
        next.as_str()
    );
    assert_eq!(
        state_links::links_from(&reads, &work, &[&first, &next]),
        vec![next.clone()],
        "the corrected handle links its bot and the replaced one no longer does"
    );
}
