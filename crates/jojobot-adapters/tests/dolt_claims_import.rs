//! **Today's claims, fields and identities are imported into the event log once,
//! in the real store.** The rows are made with the port the way a deployed build
//! made them; the import reads them back, maps them and appends bounded batches
//! in one transaction. What it appended is what the pure mapping says the rows mean, and
//! nothing is appended when a row is not understood.

use std::sync::Arc;

use jiff::{Timestamp, civil::date};
use jojobot_adapters::claims_import::{ClaimsImportError, Imported, import_claims_once};
use jojobot_adapters::claims_log::codec;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{open_seam, shared_database};
use jojobot_adapters::writer::Writer;
use jojobot_domain::log::Event;
use jojobot_domain::log::claims::import::import;
use jojobot_domain::log::claims::{ClaimEvent, State};

use jojobot_domain::memory::owned::{Provision, Provisions};
use jojobot_domain::memory::{Entity, EntityId, EntityKind, NewEntity, NewFact, Provenance};

async fn thing(pool: &sqlx::MySqlPool, handle: &str, name: &str) -> EntityId {
    let id = EntityId(handle.to_string());
    jojobot_adapters::testing::legacy::seed_entity_rows(
        pool,
        NewEntity::new(id.clone(), name, "fixture"),
    )
    .await
    .expect("legacy entity rows");
    id
}

async fn say(memory: &DoltMemory, about: &EntityId, what: &str) {
    let mut fact = NewFact::about(about.clone(), what, date(2026, 9, 1));
    fact.provenance = Provenance::Testimony;
    memory
        .seed_capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
}

/// **A writer whose seam holds the log the import filled**: the reconcile plans over
/// the State the seam holds and commits through it, and a writer with no seam has none.
async fn seamed(pool: &sqlx::MySqlPool) -> Writer {
    let writer = Writer::default();
    open_seam(&writer, pool).await;
    writer
}

/// Judge PORT: a_kind_declaration_in_the_state_keeps_every_key_the_rows_keep.
/// The old Some(empty oath declaration) assertion is obsolete: no keys means None.
/// Sabotage: reconcile the build's bare keys instead of the effective stored declaration.
#[tokio::test]
async fn a_kind_declaration_in_the_state_keeps_every_key_the_rows_keep() {
    use jojobot_adapters::dolt::memory::type_field_rows;
    use jojobot_adapters::testing::legacy::seed_kind_row;
    use jojobot_domain::log::ObjectId;
    use jojobot_domain::memory::types::{DeclaredType, Field, Origin, ValueType};

    // Each refresh uses the independent SQL declaration as production boot does,
    // then reads the resulting State by replaying the committed log.
    async fn refresh(pool: &sqlx::MySqlPool) -> (DeclaredType, DeclaredType) {
        let held = type_field_rows(pool)
            .await
            .expect("the retained declarations read")
            .into_iter()
            .find(|declaration| declaration.name == "pledge")
            .expect("the rows hold pledge")
            .normalized();
        jojobot_adapters::claims_import::reconcile_supply_list_once(
            &seamed(pool).await,
            pool,
            &Provisions::default(),
            std::slice::from_ref(&held),
            &["pledge".to_string()],
            at(),
            the_day(),
        )
        .await
        .expect("the boot reconciles its effective declaration");
        let events = logged(pool).await;
        let state = State::replay(events.iter());
        let effective = state
            .declared(&ObjectId("pledge".into()))
            .expect("the State holds a declaration")
            .clone();
        (effective, held)
    }

    let pool = store("claims-kind-mixed-origin-refresh").await;
    let witness = Field::new("witness", ValueType::Text);
    seed_kind_row(
        &pool,
        "pledge",
        Origin::Shipped,
        std::slice::from_ref(&witness),
    )
    .await
    .expect("the retained shipped declaration");
    import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("the original shipped declaration imports");
    let (first, rows) = refresh(&pool).await;
    assert_eq!(first, rows, "the shipped declaration agrees with the rows");
    assert_eq!(first.fields, vec![witness.clone()]);

    // The older caller appended its key after the shipped key. The row helper
    // starts ordinals at one, so retain the actual second-key position too.
    seed_kind_row(
        &pool,
        "pledge",
        Origin::Declared,
        &[Field::new("date", ValueType::Text)],
    )
    .await
    .expect("the retained caller addition");
    sqlx::query(
        "UPDATE type_field SET ordinal = 2 WHERE type_name = 'pledge' AND key_name = 'date'",
    )
    .execute(&pool)
    .await
    .expect("the caller key follows the shipped key");
    let (added, rows) = refresh(&pool).await;
    let named = |declaration: &DeclaredType| {
        let mut keys: Vec<_> = declaration
            .fields
            .iter()
            .map(|field| field.key.clone())
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(
        named(&added),
        ["date", "witness"],
        "the State lost the shipped key the rows keep"
    );
    assert_eq!(
        added, rows,
        "the State and the rows disagree on the declaration"
    );

    seed_kind_row(&pool, "pledge", Origin::Shipped, &[])
        .await
        .expect("the later shipped refresh naming no keys lands");
    let (refreshed, rows) = refresh(&pool).await;
    assert_eq!(
        named(&refreshed),
        ["date", "witness"],
        "a call naming no keys took keys out of the State"
    );
    assert_eq!(
        refreshed, rows,
        "the refreshed declaration agrees with the rows"
    );
    assert_eq!(
        refreshed, added,
        "the empty shipped refresh leaves every field and its origin intact"
    );
}

/// A migrated store of this case's own, with the shipped kinds.
async fn store(label: &str) -> sqlx::MySqlPool {
    let pool = shared_database(label).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    pool
}

/// Every claims event the log holds, in order, as stored.
async fn logged(pool: &sqlx::MySqlPool) -> Vec<Event<ClaimEvent>> {
    // Read with plain SQL: opening a second writer on the pool for every read
    // would hold a connection each.
    let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
    )
    .fetch_all(pool)
    .await
    .expect("the log is readable");
    let mut events = Vec::new();
    for payload in payloads {
        for bytes in jojobot_adapters::testing::stored_members(&payload) {
            if let Some(event) = codec::decode_own(&bytes).expect("every stored event reads") {
                events.push(event);
            }
        }
    }
    events
}

/// What the mapping says today's rows mean, as the log stores it.
async fn expected(pool: &sqlx::MySqlPool) -> Vec<Event<ClaimEvent>> {
    let read = DoltMemory::open(pool.clone())
        .import_rows()
        .await
        .expect("the rows read");
    let mut events = import(&read.rows).expect("the rows map");
    // The import ends with the event that says it ran to its end.
    let mapped = events.len();
    events.push(jojobot_domain::log::claims::import::import_completed(
        mapped,
    ));
    events
        .iter()
        .map(|event| codec::decode(&codec::encode(event)).expect("an event reads back"))
        .collect()
}

/// The names a list of declarations carries: what a build ships, for a list that
/// is also the build's whole shipped set.
fn names_of(list: &[jojobot_domain::memory::types::DeclaredType]) -> Vec<String> {
    list.iter()
        .map(|declaration| declaration.name.clone())
        .collect()
}

/// The run's own day. `at()` is 08:00 UTC on the 15th of January 2027, so the day
/// before it is one no UTC reading of that clock gives.
fn the_day() -> jiff::civil::Date {
    date(2027, 1, 14)
}

fn at() -> Timestamp {
    Timestamp::from_second(1_800_000_000).expect("a moment")
}

/// **The import appends what the rows mean, once.** A store with things, a claim,
/// a key written and a merge: the log then holds exactly the events the mapping
/// makes of those rows, the state they replay to answers the things by their
/// handles, and a second call reads nothing and appends nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_appends_what_the_rows_mean_once() {
    let pool = store("claims-import-once").await;
    let memory = DoltMemory::open(pool.clone());
    let homer = thing(&pool, "person:homer", "Homer").await;
    let bart = thing(&pool, "person:bart", "Bart").await;
    let me = thing(&pool, "bot:sigma", "Sigma").await;
    say(&memory, &homer, "likes donuts").await;
    say(&memory, &bart, "skates").await;
    memory
        .seed_merge(
            &bart,
            &homer,
            Some("filed twice"),
            date(2026, 9, 2),
            &me,
            None,
        )
        .await
        .expect("the merge");
    assert!(
        logged(&pool).await.is_empty(),
        "the log starts with no claims event"
    );

    let writer = Writer::default();
    let first = import_claims_once(&writer, &pool, &Provisions::default(), at())
        .await
        .expect("the import runs");
    let Imported::Done { events, .. } = first else {
        panic!("the first call imports: {first:?}");
    };
    assert!(events > 0);

    let held = logged(&pool).await;
    assert_eq!(
        held.len(),
        events + 1,
        "the log holds what the call reports and the event that ends the import"
    );
    assert_eq!(
        held,
        expected(&pool).await,
        "the log holds the events the mapping makes of the rows, in its order"
    );
    let state = State::replay(&held);
    assert!(
        state.resolve("person:homer").is_some(),
        "the state answers a thing by its handle"
    );

    let again = import_claims_once(&writer, &pool, &Provisions::default(), at())
        .await
        .expect("the second call runs");
    assert_eq!(again, Imported::AlreadyDone);
    assert_eq!(
        logged(&pool).await.len(),
        events + 1,
        "a second call appends nothing"
    );
}

/// **A row the reader will not place stops the import with nothing appended.** An
/// entity whose parent names nothing the store holds is a finding; the import
/// names it and writes no event, and the next start meets the same rows.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_refuses_a_row_the_reader_will_not_place() {
    let pool = store("claims-import-finding").await;
    thing(&pool, "person:homer", "Homer").await;
    thing(&pool, "person:marge", "Marge").await;
    sqlx::query("UPDATE entity SET parent = 'person:moe' WHERE id = 'person:marge'")
        .execute(&pool)
        .await
        .expect("a parent that names nothing");

    let refused = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect_err("the import refuses");
    let ClaimsImportError::Findings { count, rows } = &refused else {
        panic!("a finding is named, not hidden: {refused:?}");
    };
    assert_eq!(*count, 1, "{rows}");
    assert!(rows.contains("person:moe"), "{rows}");
    assert!(logged(&pool).await.is_empty(), "nothing was appended");
}

/// **A merge the store holds no number for imports as a redirect.** A merge made
/// before the merge-event table has no row there, and its folded entity keeps
/// `merged_into`. The import reads that mark: the folded entity answers to its
/// survivor, as it did, and the merge count does not move.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_reads_a_merge_with_no_event_as_a_redirect() {
    let pool = store("claims-import-redirect").await;
    let memory = DoltMemory::open(pool.clone());
    let homer = thing(&pool, "person:homer", "Homer").await;
    let bart = thing(&pool, "person:bart", "Bart").await;
    let me = thing(&pool, "bot:sigma", "Sigma").await;
    memory
        .seed_merge(
            &bart,
            &homer,
            Some("filed twice"),
            date(2026, 9, 2),
            &me,
            None,
        )
        .await
        .expect("the merge");
    sqlx::query("DELETE FROM merge_event")
        .execute(&pool)
        .await
        .expect("a store from before the merge-event table");

    let imported = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("the import runs");
    assert!(matches!(imported, Imported::Done { .. }), "{imported:?}");
    let held = logged(&pool).await;
    let redirects: Vec<_> = held
        .iter()
        .filter(|event| matches!(event.payload, ClaimEvent::ObjectRedirected { .. }))
        .collect();
    assert_eq!(
        redirects.len(),
        1,
        "one folded entity, one redirect: {redirects:?}"
    );
    assert!(
        held.iter()
            .all(|event| !matches!(event.payload, ClaimEvent::ObjectsMerged { .. })),
        "no merge event row, so no numbered merge"
    );
}

/// **A gap in the merge numbers is kept as the store holds it** (rule 677). A
/// merge whose rows are gone but whose folded entity still carries its mark is no
/// gap (the redirect case above). A gap needs the rows gone AND the mark cleared,
/// which a hand repair does, and a deployed store holds one. The import keeps the
/// stored numbers: the replayed State's highest merge number is the store's
/// highest, and the import names the empty number.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_keeps_a_gap_in_the_merge_numbers() {
    let pool = store("claims-import-gap").await;
    let memory = DoltMemory::open(pool.clone());
    let homer = thing(&pool, "person:homer", "Homer").await;
    let bart = thing(&pool, "person:bart", "Bart").await;
    let lisa = thing(&pool, "person:lisa", "Lisa").await;
    let me = thing(&pool, "bot:sigma", "Sigma").await;
    for folded in [&bart, &lisa] {
        memory
            .seed_merge(folded, &homer, None, date(2026, 9, 2), &me, None)
            .await
            .expect("a merge");
    }
    sqlx::query("DELETE FROM merge_event WHERE merge_no = 1")
        .execute(&pool)
        .await
        .expect("a store that lost the first merge's rows");
    sqlx::query("UPDATE entity SET merged_into = NULL WHERE id = 'person:bart'")
        .execute(&pool)
        .await
        .expect("a hand repair that cleared the folded entity's mark");
    let highest: i64 = sqlx::query_scalar("SELECT MAX(merge_no) FROM merge_event")
        .fetch_one(&pool)
        .await
        .expect("the store's highest merge number");

    let imported = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("a gap does not stop the import");
    let Imported::Done {
        empty_merge_numbers,
        ..
    } = imported
    else {
        panic!("the import ran: {imported:?}");
    };
    assert_eq!(empty_merge_numbers, vec![1], "the empty number is named");
    let events: Vec<Event<ClaimEvent>> = logged(&pool).await;
    assert_eq!(
        State::replay(events.iter()).highest_merge_number(),
        highest as u64,
        "the State keeps the store's highest merge number"
    );
}

/// A record the build supplies, as the boot hands it to the import.
fn supplied_view(handle: &str) -> Provisions {
    Provisions::new(vec![Provision::record(
        Entity {
            folded_names: Vec::new(),
            id: EntityId(handle.to_string()),
            kind: EntityKind::VIEW,
            name: "The loops view".into(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        std::collections::BTreeMap::new(),
    )])
}

/// Several records the build supplies, as the boot hands them over.
fn supplied_views(handles: &[&str]) -> Provisions {
    Provisions::new(
        handles
            .iter()
            .map(|handle| {
                Provision::record(
                    Entity {
                        folded_names: Vec::new(),
                        id: EntityId((*handle).to_string()),
                        kind: EntityKind::VIEW,
                        name: "A view".into(),
                        aliases: Vec::new(),
                        source: "jojobot".into(),
                        crm: None,
                        parent: None,
                        boot: Default::default(),
                        merged_into: None,
                        badge: None,
                        archived: None,
                    },
                    std::collections::BTreeMap::new(),
                )
            })
            .collect(),
    )
}

/// **A claim filed under a handle the build supplies is placed at the record's
/// supply identity.** The overlay's claim has no row to name, so the reader used
/// to refuse it and the boot with it (rule 508: a supplied record never stops the
/// server). The import creates the record under its supply identity, binds its
/// handle, and files the claim there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_files_a_claim_under_a_supplied_record_at_its_supply_identity() {
    let pool = store("claims-import-supplied-home").await;
    let supplied = supplied_view("view:loops");
    let memory = DoltMemory::open(pool.clone()).knowing(supplied.clone());
    let loops = EntityId("view:loops".to_string());
    say(&memory, &loops, "the board is read on Mondays").await;

    let imported = import_claims_once(&Writer::default(), &pool, &supplied, at())
        .await
        .expect("a claim under a supplied record does not stop the import");
    assert!(matches!(imported, Imported::Done { .. }), "{imported:?}");
    let held = logged(&pool).await;
    let supply = jojobot_domain::log::claims::import::supply_identity("view:loops");
    assert!(
        held.iter().any(|event| matches!(
            &event.payload,
            ClaimEvent::ObjectCreated { object, .. } if *object == supply
        )),
        "the supplied record is created under its supply identity: {held:?}"
    );
    assert!(
        held.iter().any(|event| matches!(
            &event.payload,
            ClaimEvent::AddressBound { object, address }
                if *object == supply && address == "view:loops"
        )),
        "the supplied record answers to its handle: {held:?}"
    );
    assert!(
        held.iter().any(|event| matches!(
            &event.payload,
            ClaimEvent::RecordCreated { record, .. } if record.0.starts_with("supplied/view:loops/")
        )),
        "the claim is filed under the supply identity, not under the handle: {held:?}"
    );
}

/// **A folded thing's claim keeps serving from the survivor after the import.**
/// Made with the real port, so the rows are the shape the store leaves: the
/// merge moves no row, the folded claim stays under the folded key with the
/// local id it had, and the merge row gives it the id it wears under the
/// survivor. The import is replayed into a State and the survivor is asked for
/// the key the folded thing's claim wrote.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_keeps_a_folded_things_claim_under_the_survivor() {
    let pool = store("claims-import-merged-claim").await;
    let memory = DoltMemory::open(pool.clone());
    let bart = thing(&pool, "person:bart", "Bart").await;
    let lisa = thing(&pool, "person:lisa", "Lisa").await;
    let me = thing(&pool, "bot:sigma", "Sigma").await;
    // The survivor has a claim of its own, so the folded claim's local id is taken
    // under it and the merge gives the folded one another.
    let mut own = NewFact::about(bart.clone(), "skates", date(2026, 9, 1));
    own.provenance = Provenance::Testimony;
    own.fields = [("mood".to_string(), "mischievous".to_string())]
        .into_iter()
        .collect();
    own.sets = own.fields.keys().cloned().collect();
    memory
        .seed_capture(own)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    let mut fact = NewFact::about(lisa.clone(), "plays the saxophone", date(2026, 9, 1));
    fact.provenance = Provenance::Testimony;
    fact.fields = [("instrument".to_string(), "saxophone".to_string())]
        .into_iter()
        .collect();
    fact.sets = fact.fields.keys().cloned().collect();
    memory
        .seed_capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    memory
        .seed_merge(
            &lisa,
            &bart,
            Some("filed twice"),
            date(2026, 9, 3),
            &me,
            Some("run-a"),
        )
        .await
        .expect("the fold lands");

    let read = memory.import_rows().await.expect("the reader reads");
    assert!(read.findings.is_empty(), "{:?}", read.findings);
    let events = import(&read.rows).expect("the rows map");
    let state = State::replay(events.iter());
    let survivor = read
        .rows
        .entities
        .iter()
        .find(|row| row.handle == "person:bart")
        .expect("the survivor is listed")
        .key
        .clone();
    assert_eq!(
        state
            .fields(&survivor, &[])
            .get("instrument")
            .map(String::as_str),
        Some("saxophone"),
        "the survivor lost the folded thing's key write"
    );
}

/// **A claim that cites a folded thing's claim points at a record that exists.**
/// The store accepts the citation under the address the merge serves, the
/// survivor and the new label, and keeps it so. The record behind that address
/// was created under the folded key, so the import must name the record the
/// citation was created as, or the replayed state holds a pointer to nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_points_a_citation_at_the_record_a_merged_claim_was_created_as() {
    let pool = store("claims-import-merged-citation").await;
    let memory = DoltMemory::open(pool.clone());
    let bart = thing(&pool, "person:bart", "Bart").await;
    let lisa = thing(&pool, "person:lisa", "Lisa").await;
    let me = thing(&pool, "bot:sigma", "Sigma").await;
    say(&memory, &bart, "skates").await;
    say(&memory, &lisa, "plays the saxophone").await;
    memory
        .seed_merge(
            &lisa,
            &bart,
            Some("filed twice"),
            date(2026, 9, 3),
            &me,
            Some("run-a"),
        )
        .await
        .expect("the fold lands");
    // The folded claim is served under the survivor, after the survivor's own.
    let mut citing = NewFact::about(bart.clone(), "borrowed the saxophone", date(2026, 9, 4));
    citing.provenance = Provenance::Testimony;
    citing.derived_from = Some(jojobot_domain::memory::FactAddress::new(
        bart.clone(),
        jojobot_domain::memory::FactId("f2".to_string()),
    ));
    memory
        .seed_capture(citing)
        .await
        .expect("capture")
        .written()
        .expect("the store accepts a citation at the address the merge serves");

    let read = memory.import_rows().await.expect("the reader reads");
    assert!(read.findings.is_empty(), "{:?}", read.findings);
    let state = State::replay(import(&read.rows).expect("the rows map").iter());
    let survivor = read
        .rows
        .entities
        .iter()
        .find(|row| row.handle == "person:bart")
        .expect("the survivor is listed")
        .key
        .clone();
    let cited = state
        .active_records(&survivor)
        .into_iter()
        .filter_map(|record| state.record(record))
        .find(|record| record.claim.content == "borrowed the saxophone")
        .expect("the citing claim is served from the survivor")
        .claim
        .derived_from
        .clone()
        .expect("the citation is kept");
    assert!(
        state.record(&cited).is_some(),
        "the citation names a record nothing created: {cited:?}"
    );
}

/// **Claims under a name no build supplied are skipped and named** (the import
/// places what it can). The claim is made while the build supplies the record. The
/// import then runs with no such record in the supply list and no listing of it as
/// supplied: its rows were removed by hand, so nothing is adopted and nothing is
/// refused. The claims stay in the old tables and the report names the home with
/// its claim count; a thing beside it imports as usual.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_skips_and_names_the_claims_under_a_name_nothing_supplies() {
    let pool = store("claims-import-unsupplied-home").await;
    let supplied = supplied_view("view:loops");
    let memory = DoltMemory::open(pool.clone()).knowing(supplied);
    let loops = EntityId("view:loops".to_string());
    say(&memory, &loops, "the board is read on Mondays").await;
    say(&memory, &loops, "and on Fridays").await;
    let homer = thing(&pool, "person:homer", "Homer").await;
    say(&memory, &homer, "likes donuts").await;

    let imported = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("a name nothing holds is skipped, not refused");
    let Imported::Done { skipped_homes, .. } = imported else {
        panic!("the import ran: {imported:?}");
    };
    assert_eq!(
        skipped_homes,
        vec![("view:loops".to_string(), 2)],
        "the home and its claim count are named"
    );
    let held = logged(&pool).await;
    assert!(
        held.iter().all(|event| !matches!(
            &event.payload,
            ClaimEvent::RecordCreated { record, .. } if record.0.contains("view:loops")
        )),
        "no claim of the skipped home entered the log: {held:?}"
    );
    assert!(
        held.iter().any(|event| matches!(
            &event.payload,
            ClaimEvent::RecordCreated { claim, .. } if claim.content == "likes donuts"
        )),
        "the claims of a placed thing imported: {held:?}"
    );
}

/// **An edge and a reference that name a supplied record import at its supply
/// identity.** The record has no row, so the reader must place the name the claim
/// carries on the supplied record the build gives it, or the import refuses.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_places_an_edge_and_a_reference_on_a_supplied_record() {
    let pool = store("claims-import-supplied-edge").await;
    let supplied = supplied_view("view:loops");
    let memory = DoltMemory::open(pool.clone()).knowing(supplied.clone());
    let bart = thing(&pool, "person:bart", "Bart").await;
    let loops = EntityId("view:loops".to_string());
    let mut fact = NewFact::about(bart.clone(), "reads the board", date(2026, 9, 1));
    fact.provenance = Provenance::Testimony;
    fact.edge = Some(jojobot_domain::memory::Edge::new(
        jojobot_domain::memory::EdgeShape::About,
        loops.clone(),
    ));
    fact.refs = vec![loops.clone()];
    memory
        .seed_capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");

    let imported = import_claims_once(&Writer::default(), &pool, &supplied, at())
        .await
        .expect("an edge to a supplied record does not stop the import");
    assert!(matches!(imported, Imported::Done { .. }), "{imported:?}");
    let supply = jojobot_domain::log::claims::import::supply_identity("view:loops");
    let held = logged(&pool).await;
    let body = held
        .iter()
        .find_map(|event| match &event.payload {
            ClaimEvent::RecordCreated { claim, .. } if claim.content == "reads the board" => {
                Some(claim)
            }
            _ => None,
        })
        .expect("the claim is imported");
    assert_eq!(
        body.edge.as_ref().map(|(_, object)| object),
        Some(&supply),
        "the edge names the supply identity: {body:?}"
    );
    assert_eq!(body.refs, vec![supply], "the reference names it too");
}

/// **A stored row at a supplied handle keeps the binding** (rule 508). The handle
/// is bound once, to the stored thing; the supplied record is created and never
/// takes the name from it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_leaves_a_stored_rows_handle_bound_to_the_stored_row() {
    let pool = store("claims-import-supplied-collision").await;
    thing(&pool, "view:loops", "A stored loops").await;

    let imported = import_claims_once(
        &Writer::default(),
        &pool,
        &supplied_view("view:loops"),
        at(),
    )
    .await
    .expect("a supplied handle a stored row wears does not stop the import");
    assert!(matches!(imported, Imported::Done { .. }), "{imported:?}");
    let supply = jojobot_domain::log::claims::import::supply_identity("view:loops");
    let bound: Vec<_> = logged(&pool)
        .await
        .into_iter()
        .filter_map(|event| match event.payload {
            ClaimEvent::AddressBound { object, address } if address == "view:loops" => Some(object),
            _ => None,
        })
        .collect();
    assert_eq!(bound.len(), 1, "the handle is bound once: {bound:?}");
    assert_ne!(bound[0], supply, "the stored row keeps the handle");
}

/// **A retired handle carries the day the rename was made.** The rename writes
/// its own day to the former-handle row. The import reads it back from the real
/// store and puts it on the retirement, so a replay serves the same day.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_carries_the_day_of_a_rename_on_the_retirement() {
    let pool = store("claims-import-retired-day").await;
    let memory = DoltMemory::open(pool.clone());
    let before = thing(&pool, "person:sigma", "Sigma").await;
    let after = EntityId("person:omega".to_string());
    let writer = jojobot_adapters::testing::legacy::writer_over(&pool).await;
    let writes = jojobot_domain::log::claims::Writes::over_log(
        writer.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.writer().serial());
    writes
        .rename_entity(
            &before,
            &after,
            None,
            date(2026, 9, 4),
            jojobot_domain::memory::Override::new(None, None),
            None,
        )
        .await
        .expect("the rename answers")
        .written()
        .expect("the rename lands");

    // The writer already imported the log. Its emitted rows are the independent
    // oracle for the import's retirement mapping.
    let rows = memory.import_rows().await.expect("the emitted rows read");
    let events = jojobot_domain::log::claims::import::import(&rows.rows).expect("the rows map");
    let days: Vec<_> = events
        .into_iter()
        .filter_map(|event| match event.payload {
            ClaimEvent::AddressRetired { address, day, .. } if address == "person:sigma" => {
                Some(day)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        days,
        vec![date(2026, 9, 4)],
        "the retirement carries the day"
    );
}

/// **A handle the build stopped supplying is adopted by the import, and the
/// claims filed under it are placed on the adopted object.** The operator wrote
/// on a record the build supplied; a later build stopped supplying it and nothing
/// holds a row for it. The import adopts the handle once: the claim is filed
/// under the adopted identity, which the handle resolves to.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_adopts_a_handle_the_build_stopped_supplying() {
    let pool = store("claims-import-adopt").await;
    let supplied = supplied_view("view:loops");
    let memory = DoltMemory::open(pool.clone()).knowing(supplied.clone());
    let loops = EntityId("view:loops".to_string());
    say(&memory, &loops, "the board is read on Mondays").await;
    // A boot lists what the build supplies, so a later build can tell it stopped.
    memory
        .record_supplied_handles(&[])
        .await
        .expect("the supplied handles are listed");

    // The next build supplies nothing at that handle.
    let imported = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("a retired supplied handle is adopted, not refused");
    assert!(matches!(imported, Imported::Done { .. }), "{imported:?}");
    let held = logged(&pool).await;
    let adopted = jojobot_domain::log::claims::import::adopted_identity("view:loops");
    assert!(
        held.iter().any(|event| matches!(
            &event.payload,
            ClaimEvent::ObjectCreated { object, .. } if *object == adopted
        )),
        "the handle is adopted under its own identity: {held:?}"
    );
    let state = State::replay(held.iter());
    assert_eq!(state.resolve("view:loops"), Some(&adopted));
    assert_eq!(
        state.active_records(&adopted).len(),
        1,
        "the claim sits on the adopted object"
    );
}

/// **A later boot binds only what the supply list added, and an unchanged list
/// appends nothing.** The import made the record the first build supplied. A build
/// that supplies one more appends exactly that record's creation and binding in
/// one batch; the same list again appends no batch.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_reconcile_appends_the_new_record_and_then_nothing() {
    use jojobot_adapters::claims_import::reconcile_supply_list_once;
    let pool = store("claims-reconcile").await;
    let first = supplied_views(&["view:loops"]);
    import_claims_once(&Writer::default(), &pool, &first, at())
        .await
        .expect("the import runs");
    let batches = |pool: sqlx::MySqlPool| async move {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM event_log WHERE first_position IS NOT NULL",
        )
        .fetch_one(&pool)
        .await
        .expect("the batches count")
    };
    let after_import = batches(pool.clone()).await;
    // The import takes the supplied records from the same reconcile: the identity, the
    // binding, the page and the defaults are in the log, so the first reconcile adds nothing.
    assert_eq!(
        reconcile_supply_list_once(
            &seamed(&pool).await,
            &pool,
            &first,
            &[],
            &[],
            at(),
            the_day()
        )
        .await
        .expect("reconcile runs"),
        0,
        "the import already holds the build's values"
    );
    let after_values = batches(pool.clone()).await;
    assert_eq!(after_values, after_import, "no batch");
    assert_eq!(
        reconcile_supply_list_once(
            &seamed(&pool).await,
            &pool,
            &first,
            &[],
            &[],
            at(),
            the_day()
        )
        .await
        .expect("reconcile runs"),
        0,
        "the list the log holds appends nothing"
    );
    assert_eq!(batches(pool.clone()).await, after_values);

    let later = supplied_views(&["view:loops", "view:board"]);
    assert!(
        reconcile_supply_list_once(
            &seamed(&pool).await,
            &pool,
            &later,
            &[],
            &[],
            at(),
            the_day()
        )
        .await
        .expect("reconcile runs")
            >= 2,
        "the new record's creation and binding, and its values"
    );
    assert_eq!(
        batches(pool.clone()).await,
        after_values + 1,
        "in one batch"
    );
    assert_eq!(
        reconcile_supply_list_once(
            &seamed(&pool).await,
            &pool,
            &later,
            &[],
            &[],
            at(),
            the_day()
        )
        .await
        .expect("reconcile runs"),
        0,
        "the same list again appends nothing"
    );
    assert_eq!(batches(pool.clone()).await, after_values + 1);
    let state = State::replay(logged(&pool).await.iter());
    assert_eq!(
        state.resolve("view:board"),
        Some(&jojobot_domain::log::claims::import::supply_identity(
            "view:board"
        ))
    );
}

/// **An import over an empty store still appends one member**, the event that says
/// it ran to its end, in a batch whose id begins `claims-import:`. A log that holds
/// that event is told from one that holds none, so a writer can refuse to emit
/// before the import is done. A second call finds the log holding it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_over_an_empty_store_appends_the_event_that_ends_it() {
    let pool = store("claims-import-empty").await;
    let imported = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("an empty store imports");
    let Imported::Done { events, .. } = imported else {
        panic!("the import ran: {imported:?}");
    };
    assert_eq!(events, 0, "nothing to map");
    let held = logged(&pool).await;
    assert_eq!(held.len(), 1, "one member: {held:?}");
    assert!(
        matches!(held[0].payload, ClaimEvent::ImportCompleted { events: 0 }),
        "{held:?}"
    );
    let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
    )
    .fetch_all(&pool)
    .await
    .expect("the batches read");
    assert!(
        payloads.iter().all(
            |payload| jojobot_adapters::testing::stored_batch_id(payload)
                .starts_with("claims-import:")
        ),
        "the batch id begins claims-import:"
    );
    assert!(matches!(
        import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
            .await
            .expect("a second call"),
        Imported::AlreadyDone
    ));
}

/// **Only an absent home is skipped; a handle two things once wore is refused by
/// name.** A claim filed under the text of a handle that more than one thing wore
/// has a home, and nothing may guess which: skipping it would drop a thing's data
/// as though its rows had been removed. The import names the ambiguity and appends
/// nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_refuses_a_claim_filed_under_a_handle_two_things_once_wore() {
    let pool = store("claims-import-ambiguous-home").await;
    thing(&pool, "person:homer", "Homer").await;
    thing(&pool, "person:marge", "Marge").await;
    let badges: Vec<String> =
        sqlx::query_scalar("SELECT badge FROM entity WHERE badge IS NOT NULL ORDER BY id")
            .fetch_all(&pool)
            .await
            .expect("the badges read");
    for (ordinal, badge) in badges.iter().take(2).enumerate() {
        sqlx::query(
            "INSERT INTO entity_former_handle (former_handle, badge, changed_at, ordinal)
             VALUES ('person:milhouse', ?, '2026-10-01', ?)",
        )
        .bind(badge)
        .bind(ordinal as i64 + 1)
        .execute(&pool)
        .await
        .expect("a former handle two things wore");
    }
    for statement in [
        "INSERT INTO fact (entity, id, content, details, provenance, standing, status,
                           recorded_at, edge_shape, edge_object, event_kind, derived_from,
                           derived_from_id, inserted_at, stale_after, happened_at,
                           happened_through)
         VALUES ('person:milhouse', 'f1', 'filed under the old text', NULL, 'testimony',
                 'settled', 'active', '2026-10-08', NULL, NULL, NULL, NULL, NULL,
                 '2026-10-08T14:02:10Z', NULL, NULL, NULL)",
        "INSERT INTO fact_write (entity, fact_id, ordinal, content, details, provenance,
                                standing, status, recorded_at, edge_shape, edge_object,
                                derived_from, derived_from_id, inserted_at, stale_after,
                                written_at, happened_at, happened_through, session)
         VALUES ('person:milhouse', 'f1', 1, 'filed under the old text', NULL, 'testimony',
                 'settled', 'active', '2026-10-08', NULL, NULL, NULL, NULL,
                 '2026-10-08T14:02:10Z', NULL, '2026-10-08T14:02:10Z', NULL, NULL, NULL)",
    ] {
        sqlx::query(statement)
            .execute(&pool)
            .await
            .expect("the claim lands");
    }

    let refused = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect_err("an ambiguous home is refused, not skipped");
    let ClaimsImportError::Findings { rows, .. } = &refused else {
        panic!("the ambiguity is named: {refused:?}");
    };
    assert!(rows.contains("more than one thing"), "{rows}");
    assert!(logged(&pool).await.is_empty(), "nothing was appended");
}

/// **A pointer that names nothing the store holds is imported as written and
/// named.** The deployed boot logs such a value and serves, so the import does the
/// same. Three live claims: one edge at a name nothing holds, one lineage at a
/// removed home, one key write linking a name nothing holds. Each reads back with
/// its pointer as stored, and the report names all three.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_carries_a_pointer_at_a_name_nothing_holds_as_written() {
    let pool = store("claims-import-dangling-pointer").await;
    let memory = DoltMemory::open(pool.clone());
    let marge = thing(&pool, "person:marge", "Marge").await;
    let bart = thing(&pool, "person:bart", "Bart").await;
    let homer = thing(&pool, "person:homer", "Homer").await;
    let mut friend = NewFact::about(marge.clone(), "has a friend", date(2026, 9, 1));
    friend.provenance = Provenance::Testimony;
    friend.edge = Some(jojobot_domain::memory::Edge::new(
        jojobot_domain::memory::EdgeShape::About,
        homer.clone(),
    ));
    memory
        .seed_capture(friend)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    say(&memory, &marge, "follows from another").await;
    let mut spouse = NewFact::about(bart.clone(), "is married", date(2026, 9, 1));
    spouse.provenance = Provenance::Testimony;
    spouse
        .fields
        .insert("spouse".to_string(), "person:marge".to_string());
    spouse.sets.insert("spouse".to_string());
    memory
        .seed_capture(spouse)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    for statement in [
        "UPDATE fact SET edge_object = 'person:ralph' WHERE content = 'has a friend'",
        "UPDATE fact_write SET edge_object = 'person:ralph' WHERE content = 'has a friend'",
        "UPDATE fact SET derived_from = 'view:loops', derived_from_id = 'f1' \
         WHERE content = 'follows from another'",
        "UPDATE fact_write SET derived_from = 'view:loops', derived_from_id = 'f1' \
         WHERE content = 'follows from another'",
        "UPDATE field_link SET target = 'person:moe'",
    ] {
        sqlx::query(statement)
            .execute(&pool)
            .await
            .expect("the pointer is broken by hand");
    }

    let imported = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("a pointer at nothing does not stop the import");
    let Imported::Done {
        dangling_pointers, ..
    } = imported
    else {
        panic!("the import ran: {imported:?}");
    };
    let mut named: Vec<(&str, &str)> = dangling_pointers
        .iter()
        .map(|pointer| (pointer.column.as_str(), pointer.value.as_str()))
        .collect();
    named.sort_unstable();
    // A claim's head and its write each carry the pointer, and each is named.
    named.dedup();
    assert_eq!(
        named,
        [
            ("derived_from", "view:loops"),
            ("edge_object", "person:ralph"),
            ("target", "person:moe")
        ],
        "the report names each pointer"
    );
    let held = logged(&pool).await;
    assert!(
        held.iter().any(|event| matches!(
            &event.payload,
            ClaimEvent::RecordCreated { claim, .. }
                if claim.content == "has a friend"
                    && claim.edge.as_ref().is_some_and(|(_, object)| object.0 == "person:ralph")
        )),
        "the edge reads back as stored: {held:?}"
    );
    assert!(
        held.iter().any(|event| matches!(
            &event.payload,
            ClaimEvent::RecordCreated { claim, .. }
                if claim.content == "follows from another"
                    && claim.derived_from.as_ref().is_some_and(|from| from.0.contains("view:loops"))
        )),
        "the lineage reads back as stored: {held:?}"
    );
    assert!(
        held.iter().any(|event| matches!(
            &event.payload,
            ClaimEvent::FieldWritten { targets, .. }
                if targets.iter().any(|target| target.0 == "person:moe")
        )),
        "the link reads back as stored: {held:?}"
    );
    // The State the log replays to serves the lineage as the store's own read does.
    let state = State::replay(held.iter());
    let record = held
        .iter()
        .find_map(|event| match &event.payload {
            ClaimEvent::RecordCreated { record, claim }
                if claim.content == "follows from another" =>
            {
                Some(record.clone())
            }
            _ => None,
        })
        .expect("the claim was imported");
    let from_the_store = Some(jojobot_domain::memory::FactAddress::new(
        EntityId("view:loops".to_string()),
        jojobot_domain::memory::FactId("f1".to_string()),
    ));
    assert!(from_the_store.is_some(), "the store serves the lineage");
    assert_eq!(
        state
            .fact(&record)
            .expect("the State serves it")
            .derived_from,
        from_the_store,
        "the State serves the lineage the store serves"
    );
}

/// **A pointer at a name two things once wore still stops the import**, because
/// the import never guesses which: the pair of the case above.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_still_refuses_a_pointer_at_a_name_two_things_wore() {
    let pool = store("claims-import-ambiguous-pointer").await;
    let memory = DoltMemory::open(pool.clone());
    let marge = thing(&pool, "person:marge", "Marge").await;
    let homer = thing(&pool, "person:homer", "Homer").await;
    let badges: Vec<String> =
        sqlx::query_scalar("SELECT badge FROM entity WHERE badge IS NOT NULL ORDER BY id")
            .fetch_all(&pool)
            .await
            .expect("the badges read");
    for (ordinal, badge) in badges.iter().take(2).enumerate() {
        sqlx::query(
            "INSERT INTO entity_former_handle (former_handle, badge, changed_at, ordinal)
             VALUES ('person:milhouse', ?, '2026-10-01', ?)",
        )
        .bind(badge)
        .bind(ordinal as i64 + 1)
        .execute(&pool)
        .await
        .expect("a former handle two things wore");
    }
    let mut friend = NewFact::about(marge.clone(), "has a friend", date(2026, 9, 1));
    friend.provenance = Provenance::Testimony;
    friend.edge = Some(jojobot_domain::memory::Edge::new(
        jojobot_domain::memory::EdgeShape::About,
        homer.clone(),
    ));
    memory
        .seed_capture(friend)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    sqlx::query("UPDATE fact SET edge_object = 'person:milhouse' WHERE content = 'has a friend'")
        .execute(&pool)
        .await
        .expect("the pointer is broken by hand");

    let refused = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect_err("an ambiguous pointer is refused");
    let ClaimsImportError::Findings { rows, .. } = &refused else {
        panic!("the ambiguity is named: {refused:?}");
    };
    assert!(rows.contains("more than one thing"), "{rows}");
    assert!(logged(&pool).await.is_empty(), "nothing was appended");
}

/// **A renamed record keeps its identity through a real store, and two records
/// cannot share a first handle.** The first build supplies `view:loops`; a later
/// one supplies the same record as `view:board`, naming its first handle. One
/// reconcile moves the address on the same identity. Two records naming one first
/// handle are refused before anything is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_reconcile_moves_a_renamed_record_and_refuses_two_with_one_first_handle() {
    use jojobot_adapters::claims_import::reconcile_supply_list_once;
    let pool = store("claims-reconcile-rename").await;
    import_claims_once(
        &Writer::default(),
        &pool,
        &supplied_views(&["view:loops"]),
        at(),
    )
    .await
    .expect("the import runs");

    let renamed = Provisions::new(
        supplied_views(&["view:board"])
            .records()
            .map(|(entity, fields)| {
                Provision::record(entity.clone(), fields.clone()).first_supplied_as("view:loops")
            })
            .collect(),
    );
    reconcile_supply_list_once(
        &seamed(&pool).await,
        &pool,
        &renamed,
        &[],
        &[],
        at(),
        the_day(),
    )
    .await
    .expect("the rename reconciles");
    let retired_on: Vec<_> = logged(&pool)
        .await
        .iter()
        .filter_map(|event| match &event.payload {
            ClaimEvent::AddressRetired { address, day, .. } if address == "view:loops" => {
                Some(*day)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        retired_on,
        vec![the_day()],
        "the rename retires the old spelling on the run's day, not on the clock's UTC day"
    );
    let state = State::replay(logged(&pool).await.iter());
    let identity = jojobot_domain::log::claims::import::supply_identity("view:loops");
    assert_eq!(state.resolve("view:board"), Some(&identity));
    assert_eq!(state.resolve("view:loops"), None);

    let twice = Provisions::new(
        ["view:board", "view:upgrade-fixture-view"]
            .iter()
            .flat_map(|handle| {
                supplied_views(&[handle])
                    .records()
                    .map(|(entity, fields)| {
                        Provision::record(entity.clone(), fields.clone())
                            .first_supplied_as("view:loops")
                    })
                    .collect::<Vec<_>>()
            })
            .collect(),
    );
    let refused = reconcile_supply_list_once(
        &seamed(&pool).await,
        &pool,
        &twice,
        &[],
        &[],
        at(),
        the_day(),
    )
    .await
    .expect_err("two records with one first handle are refused");
    assert!(
        matches!(&refused, ClaimsImportError::Unmappable(why) if why.contains("first supplied under")),
        "{refused:?}"
    );
}

/// **A current name answers before a former one.** A build supplies `view:loops`
/// while a stored thing once wore that handle and left it. A claim filed under the
/// text belongs to the record the build supplies now, as `DoltMemory::resolve`
/// answers: badge, stored id, supplied handle, former handle, adoption. The claim
/// lands on the supply identity, not on the thing that wore the handle before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_places_a_current_supplied_name_before_a_former_one() {
    let pool = store("claims-import-current-before-former").await;
    let supplied = supplied_view("view:loops");
    let memory = DoltMemory::open(pool.clone()).knowing(supplied.clone());
    thing(&pool, "person:homer", "Homer").await;
    let badge: String = sqlx::query_scalar("SELECT badge FROM entity WHERE id = 'person:homer'")
        .fetch_one(&pool)
        .await
        .expect("the thing wears a badge");
    sqlx::query(
        "INSERT INTO entity_former_handle (former_handle, badge, changed_at, ordinal)
         VALUES ('view:loops', ?, '2026-10-01', 1)",
    )
    .bind(&badge)
    .execute(&pool)
    .await
    .expect("a former handle the thing wore");
    say(
        &memory,
        &EntityId("view:loops".to_string()),
        "the board is read on Mondays",
    )
    .await;

    import_claims_once(&Writer::default(), &pool, &supplied, at())
        .await
        .expect("the import runs");
    let held = logged(&pool).await;
    let supply = jojobot_domain::log::claims::import::supply_identity("view:loops");
    let state = State::replay(held.iter());
    let claims_on_it = state
        .active_records(&supply)
        .into_iter()
        .filter(|record| {
            state
                .fact(record)
                .is_some_and(|fact| fact.content == "the board is read on Mondays")
        })
        .count();
    assert_eq!(
        claims_on_it, 1,
        "the claim sits on the record the build supplies now: {held:?}"
    );
}

/// **A handle one thing left twice has one owner.** A thing wore `person:milhouse`,
/// left it, took it back and left it again, so its history holds the former handle
/// twice, both rows under one badge. A claim filed under that text belongs to that
/// one thing: the import places it there and finds nothing ambiguous. The case with
/// two different things stays refused (the case above).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_places_a_handle_one_thing_left_twice_on_that_thing() {
    let pool = store("claims-import-left-twice").await;
    thing(&pool, "person:homer", "Homer").await;
    let badge: String = sqlx::query_scalar("SELECT badge FROM entity WHERE id = 'person:homer'")
        .fetch_one(&pool)
        .await
        .expect("the thing wears a badge");
    for ordinal in 1..=2_i64 {
        sqlx::query(
            "INSERT INTO entity_former_handle (former_handle, badge, changed_at, ordinal)
             VALUES ('person:milhouse', ?, '2026-10-01', ?)",
        )
        .bind(&badge)
        .bind(ordinal)
        .execute(&pool)
        .await
        .expect("a former handle the one thing left twice");
    }
    for statement in [
        "INSERT INTO fact (entity, id, content, details, provenance, standing, status,
                           recorded_at, edge_shape, edge_object, event_kind, derived_from,
                           derived_from_id, inserted_at, stale_after, happened_at,
                           happened_through)
         VALUES ('person:milhouse', 'f1', 'filed under the old text', NULL, 'testimony',
                 'settled', 'active', '2026-10-08', NULL, NULL, NULL, NULL, NULL,
                 '2026-10-08T14:02:10Z', NULL, NULL, NULL)",
        "INSERT INTO fact_write (entity, fact_id, ordinal, content, details, provenance,
                                standing, status, recorded_at, edge_shape, edge_object,
                                derived_from, derived_from_id, inserted_at, stale_after,
                                written_at, happened_at, happened_through, session)
         VALUES ('person:milhouse', 'f1', 1, 'filed under the old text', NULL, 'testimony',
                 'settled', 'active', '2026-10-08', NULL, NULL, NULL, NULL,
                 '2026-10-08T14:02:10Z', NULL, '2026-10-08T14:02:10Z', NULL, NULL, NULL)",
    ] {
        sqlx::query(statement)
            .execute(&pool)
            .await
            .expect("the claim lands");
    }

    import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("a handle one thing left twice is placed, not refused");
    let state = State::replay(logged(&pool).await.iter());
    assert_eq!(
        state
            .active_records(&jojobot_domain::log::ObjectId(badge))
            .len(),
        1,
        "the claim sits on the one thing that wore the handle"
    );
}

/// **A release that changes a shipped kind reaches the State.** The import does
/// not declare kinds; the reconcile does, the first time and when a build changes
/// one. An earlier build's list declared `person` with another key. The build now
/// ships it as `seed` writes it today: one reconcile appends only that kind's new
/// declaration, the State's kind equals the build's, the import's marker stays
/// before it, and the same list appends nothing the second time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_reconcile_declares_a_shipped_kind_the_build_changed() {
    use jojobot_adapters::claims_import::reconcile_supply_list_once;
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
    let pool = store("claims-reconcile-kinds").await;
    import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("the import runs");
    let build = jojobot_domain::memory::kinds::shipped_declarations();
    // The list an earlier build declared: the same kinds, `person` with another key.
    let earlier: Vec<DeclaredType> = build
        .iter()
        .map(|declaration| {
            if declaration.name == "person" {
                DeclaredType::shipped("person", vec![Field::new("an_old_key", ValueType::Text)])
            } else {
                declaration.clone()
            }
        })
        .collect();
    let run = |list: Vec<DeclaredType>| {
        let pool = pool.clone();
        async move {
            reconcile_supply_list_once(
                &seamed(&pool).await,
                &pool,
                &Provisions::default(),
                &list,
                &names_of(&list),
                at(),
                the_day(),
            )
            .await
            .expect("reconcile runs")
        }
    };
    assert_eq!(
        jojobot_adapters::claims_import::declare_the_kinds_once(
            &seamed(&pool).await,
            &pool,
            &[],
            at()
        )
        .await
        .expect("the kinds are declared"),
        build.len(),
        "the kind step makes the kind object of every shipped kind"
    );
    assert_eq!(
        run(earlier.clone()).await,
        build.len(),
        "the first boot declares every shipped kind"
    );
    assert_eq!(run(earlier).await, 0, "the same list appends nothing");
    assert_eq!(
        run(build.clone()).await,
        1,
        "only the kind the build changed is declared again"
    );
    let held = logged(&pool).await;
    let state = State::replay(held.iter());
    let person = build
        .iter()
        .find(|declaration| declaration.name == "person")
        .expect("person is shipped");
    assert_eq!(
        state.declared(&jojobot_domain::log::ObjectId("person".into())),
        Some(person),
        "the State's kind is the build's"
    );
    let ended = held
        .iter()
        .position(|event| matches!(event.payload, ClaimEvent::ImportCompleted { .. }))
        .expect("the import ended");
    let declared = held
        .iter()
        .rposition(
            |event| matches!(&event.payload, ClaimEvent::TypeDeclared { kind, .. } if kind.0 == "person"),
        )
        .expect("the kind is declared");
    assert!(
        ended < declared,
        "the import's marker stays before the new declaration"
    );
    assert_eq!(
        run(build).await,
        0,
        "the build's list appends nothing again"
    );
}

/// **The import holds the declaration the store serves, rule included.** A caller
/// declares a type with a `must` rule; `type_write` keeps neither the rule nor the
/// origin. A second type has no `type_write` row at all, as a type declared before
/// that table existed. The State the import replays to answers both as the store
/// does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_holds_a_declared_type_as_the_store_serves_it() {
    use jojobot_domain::memory::types::{Field, ValueType};
    let pool = store("claims-import-declared-type").await;
    for name in ["sketch", "doodle"] {
        let mut declared = jojobot_domain::memory::types::DeclaredType::new(
            name,
            vec![Field::new("mood", ValueType::Text)],
        );
        if name == "sketch" {
            declared = declared.with_must("mood");
        }
        seed_declaration(&pool, declared)
            .await
            .expect("the declaration lands");
    }
    sqlx::query("DELETE FROM type_write WHERE name = 'doodle'")
        .execute(&pool)
        .await
        .expect("the account goes");

    let imported = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("the import runs");
    assert!(matches!(imported, Imported::Done { .. }), "{imported:?}");

    let state = State::replay(logged(&pool).await.iter());
    let served = [
        jojobot_domain::memory::types::DeclaredType::new(
            "sketch",
            vec![Field::new("mood", ValueType::Text)],
        )
        .with_must("mood"),
        jojobot_domain::memory::types::DeclaredType::new(
            "doodle",
            vec![Field::new("mood", ValueType::Text)],
        ),
    ];
    for name in ["sketch", "doodle"] {
        let wanted = served
            .iter()
            .find(|declared| declared.name == name)
            .expect("the store serves the type");
        assert_eq!(
            state.declared(&jojobot_domain::log::ObjectId(name.to_string())),
            Some(wanted),
            "the State answers {name} as the store does"
        );
    }
    assert!(
        served
            .iter()
            .any(|declared| declared.name == "sketch" && declared.must.is_some()),
        "the case holds a rule to lose"
    );
}

/// **A thing whose row was removed by hand is skipped whatever rows it left.** The
/// entity row of one thing is deleted. `removed_beside` names more tables whose
/// rows under it are deleted too, so the case can leave the thing's key writes and
/// entity writes with no claim row at all. The import must finish, name the home,
/// and import the thing beside it.
async fn a_hand_removed_thing_is_skipped(label: &str, removed_beside: &[&str]) {
    let pool = store(label).await;
    let memory = DoltMemory::open(pool.clone());
    let marge = thing(&pool, "person:marge", "Marge").await;
    let mut mood = NewFact::about(marge.clone(), "is calm", date(2026, 9, 1));
    mood.provenance = Provenance::Testimony;
    mood.fields.insert("mood".to_string(), "calm".to_string());
    mood.sets.insert("mood".to_string());
    memory
        .seed_capture(mood)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    let homer = thing(&pool, "person:homer", "Homer").await;
    say(&memory, &homer, "likes donuts").await;

    sqlx::query("DELETE FROM entity WHERE id = 'person:marge'")
        .execute(&pool)
        .await
        .expect("the entity row goes");
    for table in removed_beside {
        let statement = format!("DELETE FROM {table} WHERE entity = 'person:marge'");
        sqlx::query(sqlx::AssertSqlSafe(statement))
            .execute(&pool)
            .await
            .expect("the rows go");
    }

    let imported = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("a thing removed by hand is skipped, not refused");
    let Imported::Done { skipped_homes, .. } = imported else {
        panic!("the import ran: {imported:?}");
    };
    assert!(
        skipped_homes.iter().any(|(home, _)| home == "person:marge"),
        "the removed home is named: {skipped_homes:?}"
    );
    let held = logged(&pool).await;
    assert!(
        held.iter().any(|event| matches!(
            &event.payload,
            ClaimEvent::RecordCreated { claim, .. } if claim.content == "likes donuts"
        )),
        "the claims of the thing beside it imported: {held:?}"
    );
}

/// The removed thing still has its claim rows and its entity writes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_skips_a_hand_removed_thing_that_left_its_entity_writes() {
    a_hand_removed_thing_is_skipped("claims-import-removed-writes", &[]).await;
}

/// The removed thing has left only its key writes and entity writes: no claim row,
/// no write of a claim.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_skips_a_hand_removed_thing_that_left_only_key_writes() {
    a_hand_removed_thing_is_skipped("claims-import-removed-key-writes", &["fact", "fact_write"])
        .await;
}

/// A record no build supplies any more has no entity row and no entity write. Its
/// claim rows were removed by hand and its key writes remain: they are the only
/// rows that name the home.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_skips_a_home_that_only_key_writes_name() {
    let pool = store("claims-import-key-writes-only").await;
    let memory = DoltMemory::open(pool.clone()).knowing(supplied_view("view:loops"));
    let loops = EntityId("view:loops".to_string());
    let mut mood = NewFact::about(loops.clone(), "is read", date(2026, 9, 1));
    mood.provenance = Provenance::Testimony;
    mood.fields.insert("mood".to_string(), "calm".to_string());
    mood.sets.insert("mood".to_string());
    memory
        .seed_capture(mood)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    let homer = thing(&pool, "person:homer", "Homer").await;
    say(&memory, &homer, "likes donuts").await;
    for table in ["fact", "fact_write"] {
        let statement = format!("DELETE FROM {table} WHERE entity = 'view:loops'");
        sqlx::query(sqlx::AssertSqlSafe(statement))
            .execute(&pool)
            .await
            .expect("the rows go");
    }

    let imported = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("key writes under a home nothing holds are skipped, not refused");
    let Imported::Done { skipped_homes, .. } = imported else {
        panic!("the import ran: {imported:?}");
    };
    assert_eq!(
        skipped_homes,
        vec![("view:loops".to_string(), 0)],
        "the home is named with no claim left"
    );
}

/// **Each table that files rows under a home can be the only one that names it.**
/// One arm per table (`field_write` alone has a case of its own): a record no build
/// supplies any more keeps rows in that table alone, and the import skips and names
/// the home.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_skips_a_home_that_one_table_alone_names() {
    for (kept, removed) in [
        (
            "fact_write",
            ["fact", "field_write", "field_link"].as_slice(),
        ),
        (
            "fact_event_metadata",
            ["fact", "fact_write", "field_write", "field_link"].as_slice(),
        ),
        (
            "field_link",
            ["fact", "fact_write", "field_write"].as_slice(),
        ),
    ] {
        let pool = store(&format!("claims-import-only-{kept}")).await;
        let memory = DoltMemory::open(pool.clone()).knowing(supplied_view("view:loops"));
        let loops = EntityId("view:loops".to_string());
        let mut mood = NewFact::about(loops.clone(), "is read", date(2026, 9, 1));
        mood.provenance = Provenance::Testimony;
        mood.fields.insert("mood".to_string(), "calm".to_string());
        mood.sets.insert("mood".to_string());
        memory
            .seed_capture(mood)
            .await
            .expect("capture")
            .written()
            .expect("not blocked");
        let local: String = sqlx::query_scalar("SELECT id FROM fact WHERE entity = 'view:loops'")
            .fetch_one(&pool)
            .await
            .expect("the claim row");
        for table in removed {
            let statement = format!("DELETE FROM {table} WHERE entity = 'view:loops'");
            sqlx::query(sqlx::AssertSqlSafe(statement))
                .execute(&pool)
                .await
                .expect("the rows go");
        }
        if kept == "fact_event_metadata" {
            sqlx::query(
                "INSERT INTO fact_event_metadata (fact_home, fact_id, `key`, value) \
                 VALUES ('view:loops', ?, 'kind', 'note')",
            )
            .bind(&local)
            .execute(&pool)
            .await
            .expect("a metadata row");
        }
        if kept == "field_link" {
            sqlx::query(
                "INSERT INTO field_link (entity, `key`, ordinal, target) \
                 VALUES ('view:loops', 'ruled_by', 1, 'person:homer')",
            )
            .execute(&pool)
            .await
            .expect("a link row");
        }

        let imported = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
            .await
            .unwrap_or_else(|why| panic!("{kept} alone under a removed home refused: {why}"));
        let Imported::Done { skipped_homes, .. } = imported else {
            panic!("the import ran: {imported:?}");
        };
        assert_eq!(
            skipped_homes,
            vec![("view:loops".to_string(), 0)],
            "{kept} alone names the home"
        );
    }
}

/// **A link row on a home somebody holds, with no key write naming it, is still a
/// finding.** The pair of the cases above: only a removed home's links are dropped
/// with it. Homer's link row has no write behind it, and the import names it
/// instead of dropping it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_still_refuses_a_link_row_on_a_live_home_with_no_key_write() {
    let pool = store("claims-import-orphan-link-live").await;
    thing(&pool, "person:homer", "Homer").await;
    sqlx::query(
        "INSERT INTO field_link (entity, `key`, ordinal, target) \
         SELECT COALESCE(badge, id), 'ruled_by', 1, COALESCE(badge, id) \
         FROM entity WHERE id = 'person:homer'",
    )
    .execute(&pool)
    .await
    .expect("a link row with no write behind it");

    let refused = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect_err("a link row on a live home with no key write is a finding");
    let ClaimsImportError::Findings { rows, .. } = &refused else {
        panic!("the finding is named: {refused:?}");
    };
    assert!(rows.contains("no field_write row"), "{rows}");
    assert!(logged(&pool).await.is_empty(), "nothing was appended");
}

/// **A served declaration whose keys differ from the newest account is imported,
/// though no rule differs.** A caller declares `sketch` with one key, then with two;
/// the account of the second is gone, so the newest account holds one key and the
/// store serves two. The State the import replays to answers the two.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_holds_the_keys_the_store_serves_over_an_older_account() {
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
    let pool = store("claims-import-older-account").await;
    for keys in [&["mood"][..], &["mood", "hat"][..]] {
        seed_declaration(
            &pool,
            DeclaredType::new(
                "sketch",
                keys.iter()
                    .map(|key| Field::new(key, ValueType::Text))
                    .collect(),
            ),
        )
        .await
        .expect("the declaration lands");
    }
    sqlx::query(
        "DELETE FROM type_write WHERE name = 'sketch' \
         AND ordinal = (SELECT m FROM (SELECT MAX(ordinal) AS m FROM type_write \
         WHERE name = 'sketch') newest)",
    )
    .execute(&pool)
    .await
    .expect("the newest account goes");

    import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("the import runs");
    let state = State::replay(logged(&pool).await.iter());
    let served = [DeclaredType::new(
        "sketch",
        vec![
            Field::new("mood", ValueType::Text),
            Field::new("hat", ValueType::Text),
        ],
    )];
    let wanted = served
        .iter()
        .find(|declared| declared.name == "sketch")
        .expect("the store serves the type");
    assert_eq!(wanted.fields.len(), 2, "the case holds two served keys");
    assert_eq!(
        state.declared(&jojobot_domain::log::ObjectId("sketch".to_string())),
        Some(wanted),
        "the State answers sketch as the store does"
    );
}

/// **A kind a later build stops shipping is taken back, and only that kind.** An
/// earlier build shipped `dobro` and `person`; the build now ships neither. The
/// reconcile withdraws `dobro`, whose kind no object wears, and keeps `person`,
/// which Homer wears (a kind with an object is never left undeclared), and keeps
/// `sketch`, a type a caller declared and no build ships. A second run appends
/// nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_reconcile_withdraws_a_shipped_kind_the_build_stopped_shipping() {
    use jojobot_adapters::claims_import::reconcile_supply_list_once;
    use jojobot_domain::log::ObjectId;
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
    let pool = store("claims-reconcile-removed-kind").await;
    thing(&pool, "person:homer", "Homer").await;
    seed_declaration(
        &pool,
        DeclaredType::new("sketch", vec![Field::new("mood", ValueType::Text)]),
    )
    .await
    .expect("a caller's type");
    import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("the import runs");
    let dobro = DeclaredType::shipped("dobro", vec![Field::new("strings", ValueType::Text)]);
    let earlier: Vec<DeclaredType> = jojobot_domain::memory::kinds::shipped_declarations()
        .into_iter()
        .chain([dobro])
        .collect();
    let now: Vec<DeclaredType> = earlier
        .iter()
        .filter(|declaration| declaration.name != "dobro" && declaration.name != "person")
        .cloned()
        .collect();
    let run = |list: Vec<DeclaredType>| {
        let pool = pool.clone();
        async move {
            reconcile_supply_list_once(
                &seamed(&pool).await,
                &pool,
                &Provisions::default(),
                &list,
                &names_of(&list),
                at(),
                the_day(),
            )
            .await
            .expect("reconcile runs")
        }
    };
    run(earlier).await;
    let withdrawn = run(now.clone()).await;
    assert_eq!(withdrawn, 1, "the kind nothing wears is withdrawn");
    let state = State::replay(logged(&pool).await.iter());
    assert_eq!(
        state.declared(&ObjectId("dobro".into())),
        None,
        "the kind the build dropped is no longer declared"
    );
    assert!(
        state.declared(&ObjectId("person".into())).is_some(),
        "a kind an object wears stays declared"
    );
    assert!(
        state.declared(&ObjectId("sketch".into())).is_some(),
        "a caller's declaration is never the build's to take back"
    );
    assert_eq!(run(now).await, 0, "a second run appends nothing");
}

/// **A name the build ships is not withdrawn because the list compared leaves it
/// out.** The reconcile is handed the declarations to compare and, apart from them,
/// every name the build ships. A shipped kind missing from the compared list stays
/// declared; the same kind missing from the shipped names goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_reconcile_keeps_a_shipped_name_the_compared_list_leaves_out() {
    use jojobot_adapters::claims_import::reconcile_supply_list_once;
    use jojobot_domain::log::ObjectId;
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
    let pool = store("claims-reconcile-ships-apart").await;
    import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("the import runs");
    let dobro = DeclaredType::shipped("dobro", vec![Field::new("strings", ValueType::Text)]);
    let list = vec![dobro];
    let run = |compared: Vec<DeclaredType>, ships: Vec<String>| {
        let pool = pool.clone();
        async move {
            reconcile_supply_list_once(
                &seamed(&pool).await,
                &pool,
                &Provisions::default(),
                &compared,
                &ships,
                at(),
                the_day(),
            )
            .await
            .expect("reconcile runs")
        }
    };
    run(list.clone(), names_of(&list)).await;
    let kept = run(Vec::new(), names_of(&list)).await;
    assert_eq!(kept, 0, "the build ships it, so nothing is withdrawn");
    let state = State::replay(logged(&pool).await.iter());
    assert!(
        state.declared(&ObjectId("dobro".into())).is_some(),
        "the declaration stays"
    );
    assert_eq!(
        run(Vec::new(), Vec::new()).await,
        1,
        "a name the build does not ship goes"
    );
}

/// **A reference and a mark at a name nothing holds are imported as written and
/// named**, as an edge, a lineage and a link are. A claim that refers to Homer and
/// stands for another claim of Marge's has both broken by hand: the reference now
/// names a thing nothing holds, and the mark a home nothing holds. The import keeps
/// the claim and the report names both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_carries_a_reference_and_a_mark_at_names_nothing_holds() {
    let pool = store("claims-import-dangling-ref-mark").await;
    let memory = DoltMemory::open(pool.clone());
    let marge = thing(&pool, "person:marge", "Marge").await;
    let homer = thing(&pool, "person:homer", "Homer").await;
    let source = memory
        .seed_capture(NewFact::about(marge.clone(), "a note", date(2026, 9, 1)))
        .await
        .expect("capture")
        .written()
        .expect("not blocked")
        .address();
    let mut summary = NewFact::about(marge, "sums it up", date(2026, 9, 1));
    summary.provenance = Provenance::Testimony;
    summary.refs = vec![homer];
    let summary = memory
        .seed_capture(summary)
        .await
        .expect("capture")
        .written()
        .expect("not blocked")
        .address();
    // The mark is written as a store an older build filled holds it: an edit is
    // decided over the State a writer holds, and this store has none.
    let home: String = sqlx::query_scalar("SELECT COALESCE(badge, id) FROM entity WHERE id = ?")
        .bind(summary.home.as_str())
        .fetch_one(&pool)
        .await
        .expect("the thing has a key");
    sqlx::query(
        "INSERT INTO fact_stands_for (fact_home, fact_id, ordinal, source_home, source_id)
         VALUES (?, ?, 0, ?, ?)",
    )
    .bind(&home)
    .bind(summary.local.as_str())
    .bind(&home)
    .bind(source.local.as_str())
    .execute(&pool)
    .await
    .expect("the mark is stored");
    sqlx::query("UPDATE fact_write SET stands_for = ? WHERE entity = ? AND fact_id = ?")
        .bind(format!("[[\"{home}\",\"{}\"]]", source.local.as_str()))
        .bind(&home)
        .bind(summary.local.as_str())
        .execute(&pool)
        .await
        .expect("the write keeps the mark");
    for statement in [
        "UPDATE fact_event_ref SET entity = 'person:ralph'",
        "UPDATE fact_stands_for SET source_home = 'person:moe'",
    ] {
        sqlx::query(statement)
            .execute(&pool)
            .await
            .expect("the pointer is broken by hand");
    }

    let imported = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("a reference and a mark at nothing do not stop the import");
    let Imported::Done {
        dangling_pointers, ..
    } = imported
    else {
        panic!("the import ran: {imported:?}");
    };
    let mut named: Vec<(&str, &str)> = dangling_pointers
        .iter()
        .map(|pointer| (pointer.column.as_str(), pointer.value.as_str()))
        .collect();
    named.sort_unstable();
    named.dedup();
    assert_eq!(
        named,
        [("refs", "person:ralph"), ("stands_for", "person:moe")],
        "the report names the reference and the mark"
    );
}

/// **A thing that holds one claim, with two key writes no claim row holds.** The
/// held claim sets `mood` to `happy`. One orphan write is on that key and is the
/// newest of it, at a moment far ahead of every other (so a read that counts it
/// shows); the other is on `hair`, a key no held write names. Returns the badge the
/// thing is filed under.
async fn homer_with_two_orphan_writes(
    memory: &DoltMemory,
    pool: &sqlx::MySqlPool,
) -> (EntityId, String) {
    let homer = thing(pool, "person:homer", "Homer").await;
    let mut fact = NewFact::about(homer.clone(), "eats donuts", date(2026, 9, 1));
    fact.provenance = Provenance::Testimony;
    fact.fields = [("mood".to_string(), "happy".to_string())]
        .into_iter()
        .collect();
    fact.sets = fact.fields.keys().cloned().collect();
    memory
        .seed_capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    let badge: String = sqlx::query_scalar("SELECT badge FROM entity WHERE id = ?")
        .bind(homer.as_str())
        .fetch_one(pool)
        .await
        .expect("the thing wears a badge");
    for (key, ordinal, value, claim) in [("mood", 9, "wary", "f99"), ("hair", 3, "blue", "f98")] {
        sqlx::query(
            "INSERT INTO field_write (entity, `key`, ordinal, value, fact_id, written_at, write_class)
             VALUES (?, ?, ?, ?, ?, '2099-01-01T00:00:00Z', 'sets')",
        )
        .bind(&badge)
        .bind(key)
        .bind(ordinal)
        .bind(value)
        .bind(claim)
        .execute(pool)
        .await
        .expect("the write lands");
    }
    (homer, badge)
}

/// **A key write whose claim no row holds does not refuse the boot.** The boot
/// calls `import_claims_once`, which refuses a store on any finding, so the write
/// is no finding: it is left out of the rows, named in the answer with its place,
/// and the rest imports. The write stays in the old table. **Paired**: the write
/// of the claim that is held reaches the log. One orphan is on a key with a held
/// write and one is on a key without, and both are named.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_goes_on_over_a_key_write_whose_claim_no_row_holds() {
    let pool = store("claims-import-orphan-write").await;
    let memory = DoltMemory::open(pool.clone());
    let (_homer, badge) = homer_with_two_orphan_writes(&memory, &pool).await;

    let imported = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("a write with no claim does not refuse the boot");
    let Imported::Done {
        skipped_key_writes, ..
    } = imported
    else {
        panic!("the import ran: {imported:?}");
    };
    let mut named = skipped_key_writes.clone();
    named.sort();
    assert_eq!(
        named,
        [format!("{badge}/hair#3"), format!("{badge}/mood#9")],
        "both orphans are named: the one on a key with a held write and the one on a key without"
    );
    let held = logged(&pool).await;
    let written: Vec<_> = held
        .iter()
        .filter_map(|event| match &event.payload {
            ClaimEvent::FieldWritten { record, write, .. } => Some((record.0.clone(), write)),
            _ => None,
        })
        .collect();
    assert_eq!(
        written.len(),
        1,
        "only the write of the held claim entered the log: {written:?}"
    );

    // **The value the thing serves, read both ways: the rule is that a value no
    // claim backs is not a fact, so the State drops the orphan.** The orphan write
    // is the newest of its key (ordinal 9 against the held write's 1), so a build
    // that served it would show `wary`. Neither does: the State drops it by rule,
    // and the store's own read of the served value reaches a key's writes through a
    // join on the claim row (`writes_stored_at`), so a write with no claim row is
    // not part of the VALUE it serves. This says nothing of the store's ages and
    // history, which still list the orphan (the next case). If that join ever stops
    // dropping it, the first assertion fails and names the old rows as the side
    // that moved.
    let served_by_the_store: std::collections::BTreeMap<String, String> =
        [("mood".to_string(), "happy".to_string())]
            .into_iter()
            .collect();
    let state = State::replay(held.iter());
    let served_by_the_state = state.fields(&jojobot_domain::log::ObjectId(badge.clone()), &[]);
    assert_eq!(
        served_by_the_store.get("mood").map(String::as_str),
        Some("happy"),
        "the deployed build does not fold a write that has no claim row"
    );
    assert_eq!(
        served_by_the_state.get("mood"),
        served_by_the_store.get("mood"),
        "the State serves what the store served: skipping the write moves no value"
    );
    assert!(
        !served_by_the_store.contains_key("hair") && !served_by_the_state.contains_key("hair"),
        "an orphan on a key no held write names serves nothing, in either"
    );
}

/// **Over a key write with no claim, the store and the State agree on the history
/// of a key and differ on the ages of the thing. The difference is known, and the
/// State is the side that is right**: a value no claim backs is not a fact. The
/// history of a key (`history` and `key_trails`) reads the writes without a
/// join, but drops a write whose claim row it cannot find, so it lists what the
/// State lists. The ages (`field_ages`, through `newest_change`)
/// read `field_write` and count the write's moment as a change of the thing, and the
/// State's `newest_change` does not. The orphan is placed at a moment far ahead of
/// every other, so the ages show it. When the store's ages drop the orphan too, the
/// last assertions fail and the case is rewritten to say they agree.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_agrees_with_the_stores_history_and_differs_on_its_ages_over_a_key_write_with_no_claim()
 {
    let pool = store("claims-import-orphan-history").await;
    let memory = DoltMemory::open(pool.clone());
    let (homer, badge) = homer_with_two_orphan_writes(&memory, &pool).await;
    import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("a write with no claim does not refuse the boot");
    let state = State::replay(logged(&pool).await.iter());
    let object = jojobot_domain::log::ObjectId(badge.clone());

    // What each read path of the store returns for the thing, next to the State.
    let ahead: jiff::Timestamp = "2099-01-01T00:00:00Z".parse().expect("a moment");
    let count = |trails: &jojobot_domain::memory::KeyTrails, key: &str| {
        trails.history.get(key).map_or(0, Vec::len)
    };
    let reads = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .reads;
    let own_trails = reads.key_trails(&homer).await.expect("the trails read");
    let legacy_newest: Option<String> =
        sqlx::query_scalar("SELECT MAX(written_at) FROM field_write WHERE entity = ?")
            .bind(&badge)
            .fetch_one(&pool)
            .await
            .expect("the legacy change moment reads");
    let legacy_newest =
        legacy_newest.map(|moment| moment.parse::<jiff::Timestamp>().expect("a moment"));
    let state_trails = state.key_trails(&object);
    let observed = [
        (
            "history mood",
            reads.history(&homer, "mood").await.expect("history").len(),
        ),
        (
            "history hair",
            reads.history(&homer, "hair").await.expect("history").len(),
        ),
        ("key_trails mood", count(&own_trails, "mood")),
        ("key_trails hair", count(&own_trails, "hair")),
        ("state trails mood", count(&state_trails, "mood")),
        ("state trails hair", count(&state_trails, "hair")),
        (
            "field_ages counts the orphan",
            usize::from(legacy_newest == Some(ahead)),
        ),
        (
            "state ages count the orphan",
            usize::from(state.newest_change(&object) == Some(ahead)),
        ),
    ];
    // The history of a key: the store and the State list the held write and not the
    // orphan, and a key only an orphan names has no history in either.
    assert_eq!(
        observed[..6],
        [
            ("history mood", 1),
            ("history hair", 0),
            ("key_trails mood", 1),
            ("key_trails hair", 0),
            ("state trails mood", 1),
            ("state trails hair", 0),
        ],
        "the history of a key agrees: the orphan is in none of them"
    );
    // The ages: the store's read counts the orphan's moment, the State's does
    // not. A known difference, with the State right.
    assert_eq!(
        observed[6..],
        [
            ("field_ages counts the orphan", 1),
            ("state ages count the orphan", 0),
        ],
        "the store's ages count a write no claim backs and the State's do not"
    );
    // **The per-key ages agree**: the moment of the write that holds each key's
    // value. The orphan holds neither key (a write no claim backs holds nothing), so
    // `mood` is held since the held write's moment and `hair` is held by none, in
    // the store's two reads and in the State, and the orphan's moment is in none.
    let held_in_the_state = state.held_since(&object, &[]);
    let held_rows: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT w.`key`, w.written_at FROM field_write w \
         JOIN fact f ON f.entity = w.entity AND f.id = w.fact_id \
         WHERE w.entity = ? AND f.status = 'active' ORDER BY w.ordinal",
    )
    .bind(&badge)
    .fetch_all(&pool)
    .await
    .expect("the backed key writes read");
    let held_in_the_store: std::collections::BTreeMap<String, jiff::Timestamp> = held_rows
        .into_iter()
        .map(|(key, moment)| {
            (
                key,
                moment
                    .expect("the fixture write has a time")
                    .parse()
                    .expect("a moment"),
            )
        })
        .collect();
    assert_eq!(
        held_in_the_store.keys().collect::<Vec<_>>(),
        held_in_the_state.keys().collect::<Vec<_>>(),
        "the same keys are held: mood by its claim, hair by none"
    );
    assert!(
        held_in_the_store.contains_key("mood") && !held_in_the_store.contains_key("hair"),
        "{held_in_the_store:?}"
    );
    assert!(
        held_in_the_store
            .values()
            .chain(held_in_the_state.values())
            .all(|moment| *moment < ahead),
        "no key is held since the orphan's moment"
    );
}

/// **A write of a claim a merge physically moved is imported on the claim row the
/// merge put it at.** The shape a store made before `merge_event` existed leaves:
/// the claim's rows are filed under the survivor with the label the merge gave it,
/// and the key write still names the address it was made at. The shape is made
/// here by moving the rows of a merge the port made, so the key write's address
/// is the stored one and the claim rows sit where the old build put them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_import_places_a_write_of_a_claim_a_merge_moved_on_the_row_it_was_moved_to() {
    let pool = store("claims-import-legacy-moved").await;
    let memory = DoltMemory::open(pool.clone());
    let bart = thing(&pool, "person:bart", "Bart").await;
    let lisa = thing(&pool, "person:lisa", "Lisa").await;
    let me = thing(&pool, "bot:sigma", "Sigma").await;
    let mut own = NewFact::about(bart.clone(), "skates", date(2026, 9, 1));
    own.provenance = Provenance::Testimony;
    memory
        .seed_capture(own)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    let mut moved = NewFact::about(lisa.clone(), "plays the saxophone", date(2026, 9, 1));
    moved.provenance = Provenance::Testimony;
    moved.fields = [("instrument".to_string(), "saxophone".to_string())]
        .into_iter()
        .collect();
    moved.sets = moved.fields.keys().cloned().collect();
    memory
        .seed_capture(moved)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    memory
        .seed_merge(
            &lisa,
            &bart,
            Some("filed twice"),
            date(2026, 9, 3),
            &me,
            Some("run-a"),
        )
        .await
        .expect("the fold lands");
    let key_of = |handle: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, String>("SELECT badge FROM entity WHERE id = ?")
                .bind(handle)
                .fetch_one(&pool)
                .await
                .expect("a badge")
        }
    };
    let (lisa_key, bart_key) = (key_of("person:lisa").await, key_of("person:bart").await);
    let new_label: String = sqlx::query_scalar(
        "SELECT survivor_id FROM merge_event WHERE folded = ? AND folded_id = 'f1' AND ordinal > 0",
    )
    .bind(&lisa_key)
    .fetch_one(&pool)
    .await
    .expect("the merge moved the claim and named its new label");
    for statement in [
        "UPDATE fact SET entity = ?, id = ? WHERE entity = ? AND id = 'f1'",
        "UPDATE fact_write SET entity = ?, fact_id = ? WHERE entity = ? AND fact_id = 'f1'",
    ] {
        sqlx::query(statement)
            .bind(&bart_key)
            .bind(&new_label)
            .bind(&lisa_key)
            .execute(&pool)
            .await
            .expect("the claim's rows move to the survivor");
    }

    let imported = import_claims_once(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("a moved claim's write is placed, not refused");
    let Imported::Done {
        skipped_key_writes, ..
    } = imported
    else {
        panic!("the import ran: {imported:?}");
    };
    assert!(
        skipped_key_writes.is_empty(),
        "the write has a claim, so it is not skipped: {skipped_key_writes:?}"
    );
    let state = State::replay(logged(&pool).await.iter());
    let survivor = jojobot_domain::log::ObjectId(bart_key);
    assert_eq!(
        state
            .fields(&survivor, &[])
            .get("instrument")
            .map(String::as_str),
        Some("saxophone"),
        "the write reached the survivor through the claim row the merge moved it to"
    );
}

/// **A relist after an unrelated write keeps the operator's name on a record the
/// build supplies, over the real store.** The import binds the record in the log,
/// so the claims State lists it under the build's name; the relist the next write
/// makes has to put the operator's name and aliases back over that row.
///
/// **The import's Writer is dropped after it drains.** A Writer that lives on holds
/// the log's single-writer lock, and the journaled store the case then writes
/// through waits for it and gives up.
///
/// **The search assertions are controls and carry none of the proof**: the
/// operator's own update refreshes the record in the index, and the unrelated add
/// re-indexes only the entity it names, so they hold with the fix removed. The
/// listing assertion after the unrelated write is the one the fix moves.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_relist_after_an_unrelated_write_keeps_the_operators_name_on_a_supplied_record_in_the_real_store()
 {
    use jojobot_adapters::search::{IndexedMemory, Retrieval};
    use jojobot_domain::actor::Actor;
    use jojobot_domain::log::claims::job;
    use jojobot_domain::memory::EntityPatch;
    use jojobot_domain::memory::search::{Hit, Search, SearchQuery};

    let pool = store("claims-import-relist-supplied-name").await;
    let supplied = supplied_view("view:loops");
    let view = EntityId("view:loops".to_string());
    {
        let writer = Writer::default();
        let imported = import_claims_once(&writer, &pool, &supplied, at())
            .await
            .expect("the import runs");
        assert!(matches!(imported, Imported::Done { .. }), "{imported:?}");
        writer.drain().await;
    }
    jojobot_adapters::testing::declare_shipped_kinds_in_the_log_supplying(&pool, &supplied).await;

    // The stack the server serves through: the journaled store that knows what the
    // build supplies, the fold over it, and the index over it, so a search by the
    // name is read too.
    let folded = jojobot_adapters::testing::TestStore::knowing(&pool, supplied)
        .await
        .folded;
    let indexed = Arc::new(
        IndexedMemory::over_reads(folded.reads(), folded.writer()).expect("the search index opens"),
    );
    // The boot opens the ledgers before it fills the fold; an edit is decided over
    // the State they hold.
    folded
        .writer()
        .open_ledgers(&pool)
        .await
        .expect("the ledgers open");
    folded.rebuild().await.expect("the fold loads");
    indexed.rebuild().await.expect("the boot scan reads");
    let retrieval = Retrieval::new(indexed.index(), vec![indexed.clone()]);

    // **The operator names the record through the stack, as the server does**: the
    // write is logged as a claim on the record and filed in the rows under its
    // handle, and the listing reads the name back.
    let writer = folded.writer();
    {
        let (writes, view) = (
            jojobot_domain::log::claims::Writes::over_log(
                writer.write_port(),
                jojobot_domain::clock::Clock::Real,
            )
            .serialised_by(writer.serial()),
            view.clone(),
        );
        writer
            .run_as_a_job(async move {
                job::within(
                    job::test_job(&Actor::Operator),
                    writes.update_entity(
                        &view,
                        EntityPatch {
                            name: Some("Weekly rounds".into()),
                            aliases: Some(vec!["rounds".into()]),
                            ..Default::default()
                        },
                    ),
                )
                .await
            })
            .await
            .expect("the operator names the view")
            .written()
            .expect("it lands");
    }
    let named = |listed: &[Entity]| {
        listed
            .iter()
            .find(|entity| entity.id == view)
            .map(|entity| (entity.name.clone(), entity.aliases.clone()))
    };
    let found_by_name = || async {
        retrieval
            .search(&SearchQuery::text("Weekly"))
            .await
            .expect("search ok")
            .iter()
            .any(|hit| matches!(hit, Hit::Entity { entity, .. } if entity.id == view))
    };
    let wanted = Some(("Weekly rounds".to_string(), vec!["rounds".to_string()]));
    assert_eq!(
        named(&folded.reads().list_entities(None).await.expect("lists")),
        wanted,
        "the control: the listing wears the operator's name before the unrelated write"
    );
    assert!(
        found_by_name().await,
        "the control: a search finds the record by the operator's name before the write"
    );

    let unrelated = jojobot_domain::log::claims::Writes::over_log(
        writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.serial());
    writer
        .run_as_a_job(async move {
            job::within(
                job::test_job(&Actor::Operator),
                unrelated.add_entity(NewEntity::new(
                    EntityId("person:homer".to_string()),
                    "Homer",
                    "fixture",
                )),
            )
            .await
        })
        .await
        .expect("the unrelated entity is added")
        .written()
        .expect("not blocked");
    assert!(
        found_by_name().await,
        "a search by the operator's name no longer finds the record after the unrelated write"
    );
    assert_eq!(
        named(&folded.reads().list_entities(None).await.expect("lists")),
        wanted,
        "the relist after the unrelated write kept the operator's name and aliases"
    );
}

// Legacy declaration rows are the import input, including the older account without must.
async fn seed_declaration(
    pool: &sqlx::MySqlPool,
    declared: jojobot_domain::memory::types::DeclaredType,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM type_field WHERE type_name = ? AND owner = 'type'")
        .bind(&declared.name)
        .execute(&mut *tx)
        .await?;
    for (ordinal, field) in declared.fields.iter().enumerate() {
        sqlx::query("INSERT INTO type_field (type_name, key_name, ordinal, holds, folds, origin, owner, required, one_of, must) VALUES (?, ?, ?, ?, ?, 'declared', 'type', ?, ?, ?)")
            .bind(&declared.name).bind(&field.key).bind(ordinal as i64 + 1)
            .bind(field.holds_token()).bind(field.folds.as_token())
            .bind(field.required).bind(field.one_of_cell()).bind(declared.must.as_deref())
            .execute(&mut *tx).await?;
    }
    let ordinal: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(ordinal), 0) + 1 FROM type_write WHERE name = ?")
            .bind(&declared.name)
            .fetch_one(&mut *tx)
            .await?;
    let fields: Vec<_> = declared
        .fields
        .iter()
        .map(|field| {
            serde_json::json!({
                "key": field.key, "holds": field.holds_token(), "folds": field.folds.as_token(),
                "required": field.required, "one_of": field.one_of_cell(),
            })
        })
        .collect();
    sqlx::query("INSERT INTO type_write (name, ordinal, written_at, by_session, fields) VALUES (?, ?, ?, NULL, ?)")
        .bind(&declared.name).bind(ordinal).bind(at().to_string())
        .bind(serde_json::Value::Array(fields).to_string()).execute(&mut *tx).await?;
    tx.commit().await
}
