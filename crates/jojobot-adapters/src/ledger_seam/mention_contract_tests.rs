//! **A mention is stored as the mark of the thing it names and served as the handle the
//! thing wears now**, over the claims State a write handle and a reads handle share. The
//! stored form is read from the State itself, beneath the render, because every read above
//! it shows handles whether or not marks were stored.

use std::collections::BTreeMap;

use jiff::civil::date;
use jojobot_domain::memory::{
    Entity, EntityId, Fact, FactAddress, Guarded, NewEntity, NewFact, guard,
};

use crate::testing::log_harness::LogHarness;

pub(super) fn other_caller() -> EntityId {
    EntityId("bot:sigma".into())
}

pub(super) fn state(mut fact: NewFact) -> NewFact {
    fact.sets = fact.fields.keys().cloned().collect();
    fact
}

/// A log world that holds the caller the edits name.
pub(super) async fn world() -> LogHarness {
    let harness = LogHarness::boot(&Default::default(), &[]).await;
    add(
        &harness,
        NewEntity::new(other_caller(), "Sigma", "the roster"),
    )
    .await;
    harness
}

/// **An entity the guard is expected to wave through.** A fixture's names are its slugs, so
/// two of one family share rare words and the shared-word reason refuses the second: setup
/// insists the way a bot does, with the token the refusal minted and a reason. A refusal for
/// any other reason fails the case.
pub(super) async fn add(harness: &LogHarness, new: NewEntity) -> Entity {
    let id = new.id.clone();
    let first = harness
        .writes
        .add_entity(new.clone())
        .await
        .expect("add_entity answers");
    let written = match first {
        Guarded::Blocked {
            attempted,
            candidates,
        } if candidates
            .iter()
            .all(|m| m.reason == guard::MatchReason::SharedWord) =>
        {
            harness
                .writes
                .add_entity(NewEntity {
                    override_token: Some(guard::override_token(&attempted, &candidates)),
                    override_reason: Some("a fixture of the same family".into()),
                    ..new
                })
                .await
                .expect("add_entity answers")
                .written()
        }
        other => other.written(),
    };
    written.unwrap_or_else(|| panic!("the guard must not block {id}"))
}

/// Make sure `id` exists: setup, not the subject under test.
pub(super) async fn ensure(harness: &LogHarness, id: &EntityId) {
    let known = harness.reads.list_entities(None).await.expect("listed");
    if known.iter().any(|e| &e.id == id) {
        return;
    }
    add(
        harness,
        NewEntity::new(id.clone(), id.slug(), "contract-fixture"),
    )
    .await;
}

/// **A fact the guard is expected to wave through**, with its subject and its edge object
/// provisioned first.
pub(super) async fn capture(harness: &LogHarness, fact: NewFact) -> Fact {
    ensure(harness, &fact.subject).await;
    if let Some(edge) = &fact.edge {
        ensure(harness, &edge.object).await;
    }
    let subject = fact.subject.clone();
    harness
        .writes
        .capture(fact)
        .await
        .expect("capture answers")
        .written()
        .unwrap_or_else(|| panic!("the guard must not block {subject}"))
}

/// **The claim as the State stores it**, with its marks and no render over it.
pub(super) fn raw(harness: &LogHarness, address: &FactAddress) -> Fact {
    harness.read_claims(|state| {
        let located = state
            .claim_at(&address.to_string())
            .unwrap_or_else(|| panic!("the State holds {address}"));
        state
            .fact(&located.record)
            .unwrap_or_else(|| panic!("the State serves {address}"))
    })
}

/// **A claim planted as raw events, with its text exactly as given**: the way a claim that
/// predates a rule, or a store an older build wrote, holds it. A write through the verbs
/// resolves or refuses such text, so it cannot make this state.
pub(super) async fn plant(
    harness: &LogHarness,
    subject: &EntityId,
    content: &str,
    details: &str,
    day: jiff::civil::Date,
) -> FactAddress {
    use jojobot_domain::log::RecordId;
    use jojobot_domain::log::claims::{ClaimBody, ClaimEvent, import::live};
    use jojobot_domain::memory::{FactStatus, Provenance, Standing};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static PLANTED: AtomicUsize = AtomicUsize::new(0);
    let number = PLANTED.fetch_add(1, Ordering::SeqCst);
    let home = harness
        .read_claims(|state| state.resolve(subject.as_str()).cloned())
        .unwrap_or_else(|| panic!("{subject} is held by the State"));
    let label = format!("planted-{number}");
    let claim = ClaimBody {
        label: label.clone(),
        home,
        content: content.to_string(),
        details: Some(details.to_string()),
        provenance: Provenance::Inference,
        standing: Standing::Open,
        status: FactStatus::Active,
        recorded_at: day,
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
    let at = jiff::Timestamp::from_second(1_790_000_000 + number as i64).unwrap();
    harness
        .submit_events(vec![live(
            ClaimEvent::RecordCreated {
                record: RecordId(format!("planted-record-{number}")),
                claim,
            },
            at,
            None,
        )])
        .await;
    FactAddress::new(subject.clone(), jojobot_domain::memory::FactId(label))
}

/// How many claims a thing holds.
pub(super) async fn raw_count(harness: &LogHarness, subject: &EntityId) -> usize {
    harness
        .reads
        .recall(subject)
        .await
        .expect("the State answers")
        .len()
}

/// The claim a thing's read serves, found by id.
pub(super) async fn served(
    harness: &LogHarness,
    subject: &EntityId,
    address: &FactAddress,
) -> Fact {
    harness
        .reads
        .recall(subject)
        .await
        .expect("the State answers")
        .into_iter()
        .find(|f| f.id == address.local)
        .expect("the claim is there")
}

/// **A numbered collection and its members**: a collection that numbers by `number`, three
/// decisions numbered 1, 2 and 4, and a fourth, numbered 3, that has been archived.
pub(super) struct Ordinances {
    pub(super) collection: EntityId,
    pub(super) parking: EntityId,
}

pub(super) async fn ordinances(harness: &LogHarness, name: &str, handles: [&str; 5]) -> Ordinances {
    let [collection, curfew, parking, leaves, fireworks] = handles.map(|h| EntityId(h.to_string()));
    add(
        harness,
        NewEntity::new(collection.clone(), name, "contract-fixture"),
    )
    .await;
    capture(
        harness,
        state(NewFact {
            fields: BTreeMap::from([("numbers_by".to_string(), "number".to_string())]),
            ..NewFact::about(collection.clone(), "numbers its members", date(2026, 5, 1))
        }),
    )
    .await;
    for (id, title, number) in [
        (&curfew, "Curfew", "1"),
        (&parking, "Parking", "2"),
        (&leaves, "Leaf burning", "3"),
        (&fireworks, "Fireworks", "4"),
    ] {
        add(
            harness,
            NewEntity {
                parent: Some(collection.clone()),
                ..NewEntity::new(id.clone(), format!("{title} of {name}"), "contract-fixture")
            },
        )
        .await;
        capture(
            harness,
            state(NewFact {
                fields: BTreeMap::from([
                    ("number".to_string(), number.to_string()),
                    ("title".to_string(), title.to_string()),
                ]),
                ..NewFact::about(
                    id.clone(),
                    format!("{title} is ordinance {number}"),
                    date(2026, 5, 2),
                )
            }),
        )
        .await;
    }
    harness
        .writes
        .archive_entity(&leaves, "repealed", None)
        .await
        .expect("archive answers");
    Ordinances {
        collection,
        parking,
    }
}

pub(super) fn numbered(collection: &EntityId, number: u64) -> EntityId {
    EntityId(format!("{collection}/{number}"))
}

mod no_badge;
mod numbered_misses;
mod numbers_archives_parents;
mod rename_everything;
mod rename_follows;
mod screens;
mod stale_addresses;
mod stored_and_served;
mod text_edits;
