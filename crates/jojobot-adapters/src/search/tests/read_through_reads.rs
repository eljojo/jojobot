//! **The memory half of the index reads the claims State through Reads**, so the
//! marks it keeps about what it could not read are driven by a State that cannot
//! answer (`blind_reads`), and a corpus a hand edit damaged is handed to the
//! consistency report directly.

use super::*;

use crate::log_capture::log_sink;

/// One entity, Alpha, in a fake store the index reads through the State: the
/// fold is loaded, the index is filled.
async fn an_index_over_one_page() -> (Arc<InMemoryMemory>, Arc<IndexedMemory>) {
    let fake = Arc::new(InMemoryMemory::booted());
    let store = Arc::new(IndexedMemory::new(fake.clone()).expect("index opens"));
    store.state().rebuild().await.expect("the fold loads");
    store
        .add_entity(NewEntity::new(
            EntityId::person("person:alpha"),
            "Alpha",
            "user-named",
        ))
        .await
        .expect("adds")
        .written()
        .expect("lands");
    store.rebuild().await.expect("rebuild");
    (fake, store)
}

/// One row to write onto Alpha's page.
fn a_ferret() -> NewFact {
    NewFact::about(
        EntityId::person("person:alpha"),
        "keeps a ferret",
        date(2026, 1, 1),
    )
}

/// **A write the store took is not failed by the projection behind it.**
///
/// The re-index re-reads the doc AFTER the store has committed, so a transient
/// fault on that read must not fail the whole verb. A caller told nothing was
/// written tries again, and the fact is recorded twice. The store is the truth;
/// an index that could not refresh is a stale projection, not a failed write.
#[tokio::test]
async fn a_write_the_store_took_is_not_failed_by_a_refresh_that_could_not_run() {
    let (_fake, store) = an_index_over_one_page().await;

    store.blind_reads(true);
    let written = store
        .capture(a_ferret())
        .await
        .expect("the store took the write, so the verb reports it");

    // The positive the whole case rests on: the write is reported, and it is the
    // write that was made. Asserting only that no error came back would pass on a
    // verb that returned an empty answer.
    let fact = written.written().expect("nothing blocks it");
    assert_eq!(fact.content, "keeps a ferret");
    let held = store
        .state()
        .recall(&EntityId::person("person:alpha"))
        .await
        .expect("the claims read");
    assert_eq!(
        held.iter().map(|f| f.content.as_str()).collect::<Vec<_>>(),
        vec!["keeps a ferret"],
        "the row is on the page: the write committed and stayed committed"
    );
}

/// **An index that could not refresh says so, on every answer.**
///
/// Keeping the write and saying nothing would move the wrong answer from the
/// caller who wrote to every session that reads afterwards — and those have no
/// way to know. `search` is the only verb served from the index, so this is where
/// it has to be said.
#[tokio::test]
async fn a_doc_the_index_could_not_re_read_makes_the_memory_half_partial() {
    let (_fake, store) = an_index_over_one_page().await;
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Loaded,
        "a scan that read the store holds all of it"
    );

    store.blind_reads(true);
    store
        .capture(a_ferret())
        .await
        .expect("the store took the write");

    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "the index holds the version before that write and has to say so"
    );
    assert_eq!(
        store.index().behind_now(),
        vec![EntityId::person("person:alpha")],
        "and it knows which document it is behind on"
    );
    // What `Partial` claims, and the half a bare "not Loaded" assertion would
    // miss: the hits that ARE there are real, and the new row is not among them.
    assert_eq!(
        store
            .search_via_port(&SearchQuery::text("person:alpha"))
            .await
            .expect("search ok")
            .len(),
        1,
        "the entity is still findable — partial is not empty"
    );
    assert!(
        store
            .search_via_port(&SearchQuery::text("ferret"))
            .await
            .expect("search ok")
            .is_empty(),
        "and the row the index could not read is the part that is missing"
    );
}

/// **A refresh that runs takes the mark off.** The state is "the index is behind
/// on this document", not "something went wrong once" — so the write that catches
/// it up clears it, and the answers stop hedging.
#[tokio::test]
async fn a_refresh_that_runs_clears_the_mark_and_the_hedge() {
    let (_fake, store) = an_index_over_one_page().await;

    store.blind_reads(true);
    store.capture(a_ferret()).await.expect("the store took it");
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale)
    );

    store.blind_reads(false);
    store
        .capture(NewFact {
            content: "plays the sousaphone".into(),
            ..a_ferret()
        })
        .await
        .expect("the store took it");

    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Loaded,
        "the doc was re-read whole, so nothing on it is behind any more"
    );
    assert!(store.index().behind_now().is_empty());
    // The re-read is of the whole document, so the row written while the State
    // could not answer comes back with it.
    for missed in ["ferret", "sousaphone"] {
        assert_eq!(
            store
                .search_via_port(&SearchQuery::text(missed))
                .await
                .expect("search ok")
                .len(),
            1,
            "{missed} is findable once the refresh runs"
        );
    }
}

/// **The other way into `Partial`, and it takes away far more.**
///
/// A boot fill that never ran leaves the index holding nothing except what this
/// process has written since. A stale doc leaves it holding everything except one
/// write. Those are opposite claims about an empty result, and a caller decides
/// whether to believe one on exactly that difference — so `Partial` has to say
/// which state it is reporting. And the state does not last until a restart: the
/// next search makes the fill again.
#[tokio::test]
async fn a_boot_scan_that_never_ran_is_partial_for_the_other_reason() {
    // The store holds both pages before the server starts: nothing has been written
    // through the index.
    let fake = Arc::new(InMemoryMemory::booted());
    for (handle, name) in [("person:alpha", "Alpha"), ("person:beta", "Beta")] {
        fake.add_entity(NewEntity::new(EntityId::person(handle), name, "user-named"))
            .await
            .expect("adds")
            .written()
            .expect("lands");
    }
    fake.capture(NewFact::about(
        EntityId::person("person:beta"),
        "restrings the harp",
        date(2026, 1, 1),
    ))
    .await
    .expect("captures")
    .written()
    .expect("lands");
    let store = Arc::new(IndexedMemory::new(fake).expect("index opens"));
    store.state().rebuild().await.expect("the fold loads");

    store.blind_reads(true);
    store
        .rebuild()
        .await
        .expect_err("the State cannot answer the fill");
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Unread,
        "nothing was read and nothing has been written"
    );

    store.blind_reads(false);
    store
        .capture(a_ferret())
        .await
        .expect("the store took the write");

    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Unscanned),
        "the fill never ran, so the index holds only the page this write touched"
    );
    assert!(
        store.index().behind_now().is_empty(),
        "and no document is behind: this write was re-read, which is the other state"
    );
    // Blind again to read the state itself: a search makes the fill again, so "the
    // fill never ran" is only observable while it still cannot run.
    store.blind_reads(true);
    assert_eq!(
        store
            .search_via_port(&SearchQuery::text("ferret"))
            .await
            .expect("search ok")
            .len(),
        1,
        "what this process wrote is indexed and findable"
    );
    assert!(
        store
            .search_via_port(&SearchQuery::text("harp"))
            .await
            .expect("search ok")
            .is_empty(),
        "and the page the fill never read is the part that is missing"
    );
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Unscanned),
        "the wider claim still wins: almost nothing is searchable"
    );

    // The first search that reaches the State fills the half that was never read.
    store.blind_reads(false);
    assert_eq!(
        store
            .search_via_port(&SearchQuery::text("harp"))
            .await
            .expect("search ok")
            .len(),
        1,
        "the page arrives on the first search that can reach the State"
    );
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Loaded,
        "…and the answer stops hedging, because the fill behind it ran"
    );
}

/// **A fill clears only what its own reading covered.**
///
/// A whole-corpus fill says "nothing is behind" on the strength of having read
/// everything. That is a claim about the State **as of the moment it read**: a
/// write can commit, fail its re-read and mark the index behind while the fill is
/// still in flight. Clearing the whole mark set on arrival then vouches for a write
/// the fill never saw, and `search` reports complete coverage over a document the
/// index does not hold — rule 130's shape, in the channel built to report exactly
/// this.
#[tokio::test]
async fn a_fill_in_flight_does_not_clear_a_mark_its_snapshot_predates() {
    let (_fake, store) = an_index_over_one_page().await;
    assert_eq!(store.memory_coverage_via_port(), Coverage::Loaded);

    // A fill begins and takes its snapshot…
    let began = store.index().reading_begins();
    let snapshot = store.read_corpus().await.expect("the corpus reads");

    // …underneath it a write commits and its re-read cannot run…
    store.blind_reads(true);
    store.capture(a_ferret()).await.expect("the store took it");
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "the index says it is behind, which is the mark the fill must not clear"
    );

    // …and the fill's ingest lands with the snapshot it took before that write.
    store.blind_reads(false);
    store
        .index()
        .ingest_all(&snapshot, began, &Default::default())
        .expect("the ingest lands");

    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "a reading taken before the write cannot vouch for the write"
    );
}

/// **A fill in flight does not clear a corpus failure its snapshot predates** — the
/// sibling of the mark race above, on the flag rather than on the set.
#[tokio::test]
async fn a_fill_in_flight_does_not_clear_a_corpus_failure_it_predates() {
    let (_fake, store) = an_index_over_one_page().await;
    assert_eq!(store.memory_coverage_via_port(), Coverage::Loaded);

    let began = store.index().reading_begins();
    let snapshot = store.read_corpus().await.expect("the corpus reads");

    // A refresh of the whole corpus cannot reach the State.
    store.index().refresh_failed();
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "the index says it is behind the State, which is what must survive"
    );

    store
        .index()
        .ingest_all(&snapshot, began, &Default::default())
        .expect("the ingest lands");

    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "a reading taken before the failure cannot vouch for the State after it"
    );
}

/// **A vanished doc leaves no ghost.** Eviction has to key on the id the postings
/// were written under — the store's doc id — not the entity handle. It keyed on the
/// handle, so in the real store (where a doc id is the entity's own badge, not its
/// handle) the delete matched nothing: the entity was gone and every one of its hits
/// was still being served, forever, from the last scan.
#[tokio::test]
async fn reindexing_a_vanished_doc_evicts_every_hit_it_had() {
    let (_fake, store) = an_index_over_one_page().await;
    // A doc the State holds nothing for, under an id that is not its handle.
    let kenny = EntityId::person("person:kenny");
    store
        .index()
        .ingest_doc(
            &scan(
                "outline-uuid-kenny",
                Some(entity("person:kenny", "Kenny")),
                "Kenny is allergic to penicillin.",
                vec![fact(
                    "person:kenny",
                    "f1",
                    "keeps a ferret",
                    date(2026, 1, 1),
                )],
            ),
            &Default::default(),
        )
        .expect("the doc is indexed");
    for held in ["ferret", "penicillin"] {
        assert_eq!(
            store
                .search_via_port(&SearchQuery::text(held))
                .await
                .expect("search ok")
                .len(),
            1,
            "{held:?} is served while the doc is indexed"
        );
    }

    store.reindex(&kenny).await.expect("reindex ok");

    for gone in ["ferret", "penicillin"] {
        assert!(
            store
                .search_via_port(&SearchQuery::text(gone))
                .await
                .expect("search ok")
                .is_empty(),
            "{gone:?} must be gone from the index with its doc"
        );
    }
    assert!(
        store
            .search_via_port(&SearchQuery::text("person:kenny"))
            .await
            .expect("search ok")
            .is_empty(),
        "…and so must the entity, pin and all"
    );
    assert!(
        !store
            .search_via_port(&SearchQuery::text("person:alpha"))
            .await
            .expect("search ok")
            .is_empty(),
        "…while the entity whose page remains is still served"
    );
}

/// **A row whose subject names nothing is counted and said out loud.** This is the
/// split-brain tell a hand edit leaves: the row stays reachable through its home
/// doc, so nothing breaks and nothing looks wrong — which is exactly the problem.
/// A scan that silently normalizes a corruption is how the corruption becomes
/// permanent.
///
/// Never a failure, never a drop: the fact is still indexed and still found.
async fn an_orphan_scan_reports_itself(noise: bool) {
    let logged = log_sink();
    if noise {
        // A sibling test in this binary logging the same family of warning, about a
        // doc whose id begins with this case's own and whose subject is spelled like
        // its own well-formed one.
        tracing::warn!(
            doc = %"outline-uuid-noisy-orphan-2",
            entity = %"person:alpha",
            count = 1,
            subjects = ?["person:alpha"],
            "fact rows name a subject that is no known entity"
        );
    }

    let orphan = Fact {
        subject: EntityId::person("person:alphaa"),
        ..fact("person:alpha", "f1", "plays chess", date(2026, 1, 1))
    };
    // Its own doc id, unique in this binary. The sink is the binary's — one
    // subscriber shared by every test in it — so anything counted over its text has
    // to be counted by something no other test can log.
    let reported_doc = if noise {
        "outline-uuid-noisy-orphan"
    } else {
        "outline-uuid-orphan-report"
    };
    let doc = scan(
        reported_doc,
        Some(entity("person:alpha", "Alpha")),
        "",
        vec![
            orphan,
            fact("person:alpha", "f2", "plays go", date(2026, 1, 2)),
        ],
    );
    report_consistency(&doc, &search::known_entities(std::slice::from_ref(&doc)));

    // Only the lines whose `doc` field is this case's own id, matched as a whole
    // word: the rest of the sink is other tests', and an id that merely starts with
    // this one is not this one.
    let own_doc = format!("doc={reported_doc}");
    let names_own_doc = |line: &str| line.split_whitespace().any(|word| word == own_doc);
    let text = logged
        .text()
        .lines()
        .filter(|line| names_own_doc(line))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(names_own_doc(&text), "the log must say which doc: {text}");
    assert!(text.contains("person:alphaa"), "…and which subject: {text}");
    assert!(
        text.split_whitespace().any(|word| word == "count=1"),
        "…and how many: {text}"
    );
    assert!(
        !text.contains("person:alpha\""),
        "the doc's own well-formed subject is not an orphan: {text}"
    );

    // …and the row is still there. Reporting it is not quarantining it.
    let index = Arc::new(index_of(vec![doc]));
    assert_eq!(
        Retrieval::new(index, vec![])
            .search(&SearchQuery::text("chess"))
            .await
            .expect("search ok")
            .len(),
        1,
        "a counted row is still indexed and still findable"
    );
}

#[tokio::test]
async fn a_scan_counts_and_logs_a_subject_that_names_no_entity() {
    an_orphan_scan_reports_itself(false).await;
}

/// **The same case, with another test's warning in the shared sink.** The sink is
/// the binary's one subscriber, so what this case counts has to be its own lines.
#[tokio::test]
async fn a_scan_report_is_counted_over_its_own_doc_whatever_else_the_binary_logs() {
    an_orphan_scan_reports_itself(true).await;
}

/// **A row about another live entity is counted too** — the consistency check the
/// orphan counter cannot make. A hand edit that retypes a subject cell into a
/// handle that *exists* orphans nothing and leaves every read working, while the
/// entity is quietly readable under one id and writable under another.
///
/// Legitimate as often as not — a fact about one entity is frequently written on
/// another's page — so this is a signal, never a fault: counted, logged with its
/// doc, and the row left exactly where it is.
#[tokio::test]
async fn a_scan_counts_and_logs_a_row_about_another_entity() {
    let logged = log_sink();
    const DOC: &str = "outline-uuid-c05m3";

    let elsewhere = Fact {
        subject: EntityId::person("person:beta"),
        ..fact("person:alpha", "f1", "took the ferry", date(2026, 1, 1))
    };
    let docs = vec![
        scan(
            DOC,
            Some(entity("person:alpha", "Alpha")),
            "",
            vec![
                elsewhere,
                fact("person:alpha", "f2", "took the bus", date(2026, 1, 2)),
            ],
        ),
        scan(
            "outline-uuid-beta",
            Some(entity("person:beta", "Beta")),
            "",
            Vec::new(),
        ),
    ];
    let known = search::known_entities(&docs);
    for doc in &docs {
        report_consistency(doc, &known);
    }

    let text = logged.text();
    assert!(text.contains(DOC), "the log must say which doc: {text}");
    assert!(text.contains("person:beta"), "…and which subject: {text}");
    assert!(
        text.contains("count=1"),
        "…and how many — the doc's own subject is not one of them: {text}"
    );

    // Counted is not quarantined: the row is still indexed and still found.
    assert_eq!(
        Retrieval::new(Arc::new(index_of(docs)), vec![])
            .search(&SearchQuery::text("ferry"))
            .await
            .expect("search ok")
            .len(),
        1
    );
}

/// **A write re-reads its doc and counts the subjects it finds**, as the fill does:
/// one naming no entity, and one naming another that exists. The write goes through
/// the subscriber, so a re-read that dropped the report goes quiet for as long as
/// the server stays up — exactly the window in which a damaged page does its harm.
/// The State serves no such page, so the re-read is handed one.
#[tokio::test]
async fn a_write_re_reads_its_doc_and_counts_the_subjects_it_finds() {
    let logged = log_sink();
    const DOC: &str = "outline-uuid-w4r1t3";
    let (_fake, store) = an_index_over_one_page().await;
    let kappa = EntityId::person("person:kappa");
    store
        .add_entity(NewEntity::new(kappa.clone(), "Kappa", "user-named"))
        .await
        .expect("adds")
        .written()
        .expect("lands");

    store.plant_next_read(scan(
        DOC,
        Some(entity("person:alpha", "Alpha")),
        "",
        vec![
            Fact {
                subject: EntityId::person("person:iota"),
                ..fact(
                    "person:alpha",
                    "f1",
                    "subject cell retyped by hand",
                    date(2026, 1, 1),
                )
            },
            Fact {
                subject: kappa,
                ..fact(
                    "person:alpha",
                    "f2",
                    "subject cell retyped onto a live handle",
                    date(2026, 1, 1),
                )
            },
        ],
    ));
    store
        .capture(a_ferret())
        .await
        .expect("capture ok")
        .written()
        .expect("lands");

    // Per LINE, not per buffer: the sink is process-wide and append-only, so a
    // substring match would happily find another test's event.
    let text = logged.text();
    let own_doc = format!("doc={DOC}");
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.split_whitespace().any(|word| word == own_doc))
        .collect();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("person:iota") && l.contains("no known entity")),
        "the write path must count the orphan subject: {text}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("person:kappa")
                && l.contains("about a different entity that exists")),
        "…and the foreign one, not only the orphans: {text}"
    );
}

/// **The answer never claims to be complete after a fill that could not read the
/// State.** Rule 130: a wrong answer is a defect, and a wrong answer that vouches
/// for itself is worse. A change of unknown reach reaches a filled index, which
/// reads the corpus again and cannot: the answers still come (degrade, don't
/// error) and say they hold an older version, until a fill reads the State.
#[tokio::test]
async fn coverage_stops_claiming_loaded_when_a_fill_cannot_reach_the_state() {
    let (_fake, store) = an_index_over_one_page().await;
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Loaded,
        "a fill that just succeeded is complete coverage"
    );

    store.blind_reads(true);
    crate::writer::publish::Subscriber::changed(
        store.as_ref(),
        &[crate::writer::publish::Change::Things {
            touched: Vec::new(),
            names_changed: true,
            generation: None,
        }],
    )
    .await;

    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "the index could not read the State, so it holds an older version"
    );
    assert_eq!(
        store
            .search_via_port(&SearchQuery::text("person:alpha"))
            .await
            .expect("search ok")
            .len(),
        1,
        "degrade, don't error: the last good fill still answers"
    );

    store.blind_reads(false);
    assert_eq!(
        store
            .search_via_port(&SearchQuery::text("person:alpha"))
            .await
            .expect("search ok")
            .len(),
        1,
        "the entity is still there and still served"
    );
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Loaded,
        "the search that could reach the State made the fill, so the hedge is gone"
    );
}
