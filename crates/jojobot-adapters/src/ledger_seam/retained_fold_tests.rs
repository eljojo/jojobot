//! **Rows an older build wrote are served as they were kept, and a merge rewrites none of
//! them.** A write that carries no class reaches its thing as before classes were kept; a key a
//! later write cleared keeps its old write and the tombstone; a merge puts each side's writes of
//! a key in the order they were taken in, the survivor last on a tie, and the log batches that
//! held them are the batches they were.

use jojobot_domain::log::claims::{ClaimBody, ClaimEvent, FieldValue, KeyId};
use jojobot_domain::log::{LogStore, ObjectId, Position, RecordId};
use jojobot_domain::memory::{
    EntityId, FactAddress, FactId, FactPatch, FactStatus, NewEntity, Provenance, Standing,
    WriteClass,
};

use crate::testing::log_harness::LogHarness;

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 6, 1)
}

async fn a_world() -> LogHarness {
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    LogHarness::boot(&Default::default(), &shipped).await
}

async fn add_thing(world: &LogHarness, id: &EntityId, name: &str) -> ObjectId {
    world
        .writes
        .add_entity(NewEntity::new(id.clone(), name, "fixture"))
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    world
        .read_claims(|state| state.resolve(id.as_str()).cloned())
        .expect("the thing is held")
}

/// One write of a key, as an older build kept it: its class, its value, its place in the
/// stream of the key, and the moment it was taken in, which an older write does not carry.
struct Kept {
    key: &'static str,
    class: WriteClass,
    write: FieldValue,
    ordinal: u64,
    at: Option<jiff::Timestamp>,
}

/// **Plant a claim of `home` with the writes an older build kept**, as raw events past the
/// verbs: the claim, then each write at its own moment.
async fn plant(world: &LogHarness, home: &ObjectId, label: &str, content: &str, kept: Vec<Kept>) {
    let record = RecordId(format!("kept-{}-{label}", home.0));
    let at = jiff::Timestamp::from_second(1_780_000_000).expect("a moment");
    let claim = ClaimBody {
        label: label.to_string(),
        home: home.clone(),
        content: content.to_string(),
        details: None,
        provenance: Provenance::Inference,
        standing: Standing::Open,
        status: FactStatus::Active,
        recorded_at: day(),
        happened_at: None,
        happened_through: None,
        stale_after: None,
        edge: None,
        derived_from: None,
        refs: Vec::new(),
        stands_for: Vec::new(),
        receipt: None,
        app: None,
        inserted_at: None,
    };
    let live = jojobot_domain::log::claims::import::live;
    let mut events = vec![live(
        ClaimEvent::RecordCreated {
            record: record.clone(),
            claim,
        },
        at,
        None,
    )];
    for write in kept {
        let mut event = live(
            ClaimEvent::FieldWritten {
                record: record.clone(),
                subject: home.clone(),
                key: KeyId(write.key.to_string()),
                ordinal: write.ordinal,
                class: write.class,
                write: write.write,
                targets: Vec::new(),
            },
            write.at.unwrap_or(at),
            None,
        );
        event.written_at = write.at;
        events.push(event);
    }
    world.submit_events(events).await;
}

fn set(value: &str) -> FieldValue {
    FieldValue::Set(value.to_string())
}

/// **The class a write was kept under decides whether it reaches its thing, and a clear keeps
/// the write it cleared.** A key written before classes were kept reaches as it did; a key a
/// setting wrote reaches; a key the claim kept for itself stays on the claim. A clear and a
/// rewrite change the thing's values and leave the old writes in the key's history.
#[tokio::test]
async fn retained_fold_fields_keep_clears_and_class_membership() {
    let world = a_world().await;
    let home = EntityId("topic:rules-springfield".into());
    let object = add_thing(&world, &home, "Retained fields").await;
    let kept = |key, class| Kept {
        key,
        class,
        write: set("old"),
        ordinal: 1,
        at: None,
    };
    plant(
        &world,
        &object,
        "f1",
        "kept field history",
        vec![
            kept("cleared", WriteClass::Sets),
            kept("set", WriteClass::Sets),
            kept("own", WriteClass::Stays),
            kept("legacy", WriteClass::Legacy),
            kept("revived", WriteClass::Sets),
        ],
    )
    .await;
    let address = FactAddress::new(home.clone(), FactId("f1".into()));
    let caller = EntityId("bot:sigma".into());
    world
        .writes
        .update_fact(
            &address,
            FactPatch {
                clear_fields: vec!["cleared".into(), "revived".into()],
                ..Default::default()
            },
            &caller,
        )
        .await
        .expect("clear")
        .written()
        .expect("not blocked");
    world
        .writes
        .update_fact(
            &address,
            FactPatch {
                fields: [("revived".into(), "new".into())].into_iter().collect(),
                ..Default::default()
            },
            &caller,
        )
        .await
        .expect("rewrite")
        .written()
        .expect("not blocked");
    let read = world
        .reads
        .recall(&home)
        .await
        .expect("recall")
        .into_iter()
        .find(|read| read.id.as_str() == "f1")
        .expect("retained claim");
    assert_eq!(
        read.fields,
        [
            ("set", "old"),
            ("own", "old"),
            ("legacy", "old"),
            ("revived", "new")
        ]
        .into_iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
    );
    assert_eq!(read.sets, ["set".to_string()].into_iter().collect());
    assert_eq!(
        read.reaching,
        ["set".to_string(), "legacy".to_string()]
            .into_iter()
            .collect()
    );
    let history = world
        .reads
        .history(&home, "cleared")
        .await
        .expect("history");
    assert_eq!(
        history
            .iter()
            .map(|write| write.value.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("old"), None],
        "a clear keeps the old write and its own tombstone"
    );
}

/// **A merge serves each side's writes of a key in the order they were taken in**, the
/// survivor's last on a tie, and the batches that held them are not rewritten. The moments are
/// exact, a tie, out of order, or missing on older writes.
#[tokio::test]
async fn retained_fold_history_keeps_the_winner_and_each_sides_order() {
    for (days, unstamped, expected) in [
        (
            [3, 3, 3, 3],
            false,
            ["their-first", "their-last", "our-first", "our-last"],
        ),
        (
            [3, 3, 3, 3],
            true,
            ["their-first", "their-last", "our-first", "our-last"],
        ),
        (
            [5, 1, 3, 4],
            false,
            ["their-first", "their-last", "our-first", "our-last"],
        ),
        (
            [2, 4, 1, 3],
            false,
            ["their-first", "our-first", "their-last", "our-last"],
        ),
    ] {
        let world = a_world().await;
        let survivor = EntityId("topic:rules-springfield".into());
        let folded = EntityId("topic:rules-shelbyville".into());
        let ours = add_thing(&world, &survivor, "Kept destination").await;
        let theirs = add_thing(&world, &folded, "Retained source").await;
        // The four writes in the order they were kept: the survivor's two, then the folded's.
        let moment = |day: i32| -> Option<jiff::Timestamp> {
            (!unstamped).then(|| {
                format!("2026-06-{day:02}T00:00:00Z")
                    .parse()
                    .expect("stamp")
            })
        };
        let writes = [
            (&ours, "our-first", 1, days[0]),
            (&ours, "our-last", 2, days[1]),
            (&theirs, "their-first", 1, days[2]),
            (&theirs, "their-last", 2, days[3]),
        ];
        for (home, value, ordinal, day) in writes {
            plant(
                &world,
                home,
                value,
                value,
                vec![Kept {
                    key: "tone",
                    class: WriteClass::Sets,
                    write: set(value),
                    ordinal,
                    at: moment(day),
                }],
            )
            .await;
        }
        let kept_batches = || async {
            world
                .log()
                .read_from(Position(0), 10_000)
                .await
                .expect("the log reads")
        };
        let before = kept_batches().await;
        world
            .writes
            .merge(
                &folded,
                &survivor,
                None,
                jiff::civil::date(2026, 6, 6),
                &EntityId("bot:sigma".into()),
                None,
            )
            .await
            .expect("merge");
        let after = kept_batches().await;
        assert_eq!(
            &after[..before.len()],
            &before[..],
            "a logical merge must not rewrite retained batches"
        );
        let history = world
            .reads
            .history(&survivor, "tone")
            .await
            .expect("history");
        let values: Vec<_> = history
            .iter()
            .map(|write| write.value.as_deref().expect("value"))
            .collect();
        assert_eq!(values, expected, "days={days:?}, unstamped={unstamped}");
        assert_eq!(
            world
                .reads
                .fields(&survivor)
                .await
                .expect("fields")
                .get("tone")
                .map(String::as_str),
            Some("our-last")
        );
    }
}
