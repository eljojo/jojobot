//! Index ingestion, rollback, reload and session entry eviction.

use super::*;

/// **What a search names, of the one kind `class` picks out, is exactly one.** The
/// five cases below each scan one thing in two docs or writes and ask the same
/// question of the answer; only the kind, the index and the words differ.
fn answers_once(
    index: &FullTextIndex,
    query: &SearchQuery,
    class: impl Fn(&Hit) -> Option<String>,
    why: &str,
) {
    let found: Vec<String> = index
        .search(query)
        .expect("search ok")
        .iter()
        .filter_map(class)
        .collect();
    assert_eq!(found.len(), 1, "{why}: {found:?}");
}

/// **Deduped by identity, not by the whole hit.** The same claim can be
/// sitting in two docs at once — a correction has landed and one doc's
/// re-index has not caught up with it yet — and both answer the same
/// query until it does. `identity` keys a fact on its address, never its
/// content, so two copies of one claim differing only in what they say
/// are one fact and must be one hit. A dedupe comparing whole hits would
/// see two different bodies and keep both — the stale one included.
#[tokio::test]
async fn one_fact_scanned_into_two_docs_answers_once() {
    let stale = fact(
        "person:milhouse",
        "f1",
        "the couch needs a leg fixed, quimby-forty",
        date(2026, 1, 1),
    );
    let fresh = fact(
        "person:milhouse",
        "f1",
        "the couch is fixed now, quimby-forty",
        date(2026, 1, 2),
    );
    let index = index_of(vec![
        scan("doc-a-stale", None, "", vec![stale]),
        scan("doc-b-fresh", None, "", vec![fresh]),
    ]);

    answers_once(
        &index,
        &SearchQuery::text("quimby-forty"),
        |hit| match hit {
            Hit::Fact { fact, .. } => Some(fact.address().to_string()),
            _ => None,
        },
        "one claim sitting in two docs must answer once, not once per doc",
    );
}

/// **The same shape, for an entity.** `identity` keys an entity on its
/// id, never its name or fields, so two copies of one entity's own doc
/// disagreeing about what it is called are one entity and must be one
/// hit — the same catching-up reindex the fact case covers, one layer up.
#[tokio::test]
async fn one_entity_scanned_into_two_docs_answers_once() {
    let index = index_of(vec![
        scan(
            "doc-a-stale",
            Some(entity("person:milhouse", "Milhouse, quimby-forty")),
            "",
            vec![],
        ),
        scan(
            "doc-b-fresh",
            Some(entity(
                "person:milhouse",
                "Milhouse Van Houten, quimby-forty",
            )),
            "",
            vec![],
        ),
    ]);

    answers_once(
        &index,
        &SearchQuery::text("quimby-forty"),
        |hit| match hit {
            Hit::Entity { entity, .. } => Some(entity.id.to_string()),
            _ => None,
        },
        "one entity sitting in two docs must answer once, not once per doc",
    );
}

/// **The same shape, for prose.** `identity` keys a prose hit on its
/// `doc_id` alone — the one thing that has to name the SAME page for two
/// writes to collide at all, unlike a fact or an entity, which carry
/// their own address independent of which doc they arrived through. Two
/// writes under one doc id, with different bodies, are one page's prose
/// and must be one hit.
#[tokio::test]
async fn one_pages_prose_scanned_into_two_docs_answers_once() {
    let index = index_of(vec![
        scan(
            "doc-milhouse",
            None,
            "the couch needs a leg fixed, quimby-forty",
            vec![],
        ),
        scan(
            "doc-milhouse",
            None,
            "the couch is fixed now, quimby-forty",
            vec![],
        ),
    ]);

    answers_once(
        &index,
        &SearchQuery::text("quimby-forty"),
        |hit| match hit {
            Hit::Prose { doc_id, .. } => Some(doc_id.clone()),
            _ => None,
        },
        "one page's prose written twice must answer once, not once per write",
    );
}

/// **The same shape, for mail.** `identity` keys a message hit on its
/// mailbox and id, never its body — a message a board read handed over
/// twice, once before and once after an edit, is one message and must be
/// one hit.
#[tokio::test]
async fn one_message_scanned_into_two_writes_answers_once() {
    let index = FullTextIndex::open().expect("index opens");
    index
        .ingest_mail(&[
            message(
                "42",
                "inbox",
                "milhouse",
                None,
                "the shipment is short a crate, quimby-forty",
                MessageState::New,
            ),
            message(
                "42",
                "inbox",
                "milhouse",
                None,
                "the shipment arrived complete after all, quimby-forty",
                MessageState::Read,
            ),
        ])
        .expect("ingest mail");

    answers_once(
        &index,
        &asking_for_mail("quimby-forty"),
        |hit| match hit {
            Hit::Message { message, .. } => Some(format!("{}/{}", message.mailbox, message.id)),
            _ => None,
        },
        "one message written twice must answer once, not once per write",
    );
}

/// **The same shape, for a session's own beat.** A run's entries are
/// diffed against the mirror per beat id, one run at a time — so two
/// overlapping reads of ONE run in a single ingest each diff against the
/// same empty mirror and each re-add every beat they hold, including one
/// the other write already added. This is the real shape an append-only
/// chronology takes: the run gains a beat, and a catching-up reindex
/// writes the new beat while the old one's own text is untouched, so its
/// snippet is identical in both writes — `identity` keys a session hit on
/// (bot, run, snippet), and the older beat is one hit, however many
/// writes it survived unchanged through.
#[tokio::test]
async fn one_beat_scanned_into_two_writes_of_a_run_answers_once() {
    let stale = run(
        "run-1",
        "bot:milhouse",
        "chasing a bug",
        "the couch needs a leg fixed, quimby-forty",
    );
    let mut fresh = stale.clone();
    // **`focus` moves on; the old beat's own text does not.** Giving the
    // two writes a different focus is what makes the identity arm worth
    // sabotaging: swap it for `working_on` (which carries `focus`) and
    // the two writes of the SAME beat stop matching, because that field
    // is the one thing that genuinely differs between them.
    fresh.focus = "found it, wrapping up".into();
    fresh.entries.push(super::RunEntry {
        id: jojobot_domain::session::EntryId("e2".into()),
        text: "found it".into(),
    });

    let index = FullTextIndex::open().expect("index opens");
    index
        .ingest_sessions(&[stale, fresh])
        .expect("sessions ingested");

    answers_once(
        &index,
        &SearchQuery {
            text: Some("quimby-forty".into()),
            asked_by: Some(EntityId("bot:milhouse".into())),
            ..SearchQuery::default()
        },
        |hit| match hit {
            Hit::Session { session, .. } => Some(session.0.clone()),
            _ => None,
        },
        "one beat written twice by two overlapping reads of one run must answer once",
    );
}

/// The limit is honoured, and defaults to twenty.
#[tokio::test]
async fn the_limit_caps_the_list_and_defaults_to_twenty() {
    let facts: Vec<Fact> = (1..=30)
        .map(|n| {
            fact(
                "person:alpha",
                &format!("f{n}"),
                "repeated claim",
                date(2026, 1, 1),
            )
        })
        .collect();
    let index = index_of(vec![scan(
        "doc-1",
        Some(entity("person:alpha", "Alpha")),
        "",
        facts,
    )]);
    assert_eq!(
        index
            .search(&SearchQuery::text("repeated"))
            .expect("search ok")
            .len(),
        DEFAULT_LIMIT
    );
    assert_eq!(
        index
            .search(&SearchQuery {
                limit: 3,
                ..SearchQuery::text("repeated")
            })
            .expect("search ok")
            .len(),
        3
    );
}

/// A rebuild replaces the projection wholesale: what the store no longer says
/// is no longer findable. A projection that accumulates is a second, wrong
/// source of truth.
#[tokio::test]
async fn a_rebuild_drops_what_the_store_no_longer_says() {
    let index = FullTextIndex::open().expect("index opens");
    let before = alpha_scan("keeps a ferret");
    index
        .ingest_all(&[before], index.reading_begins(), &Default::default())
        .expect("ingest");
    assert_eq!(
        index
            .search(&SearchQuery::text("ferret"))
            .expect("search ok")
            .len(),
        1
    );

    let after = alpha_scan("keeps a tortoise");
    index
        .ingest_all(&[after], index.reading_begins(), &Default::default())
        .expect("re-ingest");
    assert!(
        index
            .search(&SearchQuery::text("ferret"))
            .expect("search ok")
            .is_empty(),
        "the old row must be gone from the index, not left beside the new one"
    );
    assert_eq!(
        index
            .search(&SearchQuery::text("tortoise"))
            .expect("search ok")
            .len(),
        1
    );
}

/// **A refresh that finds the runs unchanged rewrites nothing.**
///
/// The session half is refreshed before every answer, so an ingest that
/// rewrote the whole half regardless would take the writer lock, commit the
/// shared index and reload the reader once per search — work that grows
/// with every run every bot has ever had rather than with what changed.
/// It is the rule the memory half states forty lines away and applies.
///
/// Paired with the positives it rests on: the first ingest writes, a
/// changed run writes again, and a run the store no longer holds is
/// evicted. Without those, a build that ingested nothing at all would
/// satisfy the zero.
#[test]
fn a_session_ingest_that_changes_nothing_writes_nothing() {
    let index = FullTextIndex::open().expect("index opens");
    let corpus = |beat: &str| {
        vec![
            run("s-gamma", "bot:gamma", "the kiln slice", beat),
            run(
                "s-otto",
                "bot:otto",
                "the kiln slice",
                "the damper is hand-cut",
            ),
        ]
    };

    assert_eq!(
        index
            .ingest_sessions(&corpus("the damper is hand-cut"))
            .expect("sessions ingested"),
        2,
        "the first reading has both runs to write",
    );
    assert_eq!(
        index
            .ingest_sessions(&corpus("the damper is hand-cut"))
            .expect("sessions ingested"),
        0,
        "the same runs again are already held, so nothing is rewritten",
    );
    assert_eq!(
        index
            .ingest_sessions(&corpus("the damper is cut by hand"))
            .expect("sessions ingested"),
        1,
        "the run whose beat moved is rewritten, and only it",
    );

    // …and the run the store no longer holds goes with it, or a session
    // deleted anywhere would be served from this index for ever.
    let remaining = vec![run(
        "s-otto",
        "bot:otto",
        "the kiln slice",
        "the damper is hand-cut",
    )];
    assert_eq!(
        index
            .ingest_sessions(&remaining)
            .expect("sessions ingested"),
        1,
        "the run that left the store is evicted",
    );
    let gone = index
        .search(&SearchQuery {
            text: Some("damper".into()),
            asked_by: Some(EntityId("bot:gamma".into())),
            ..SearchQuery::default()
        })
        .expect("search ok");
    assert!(
        !gone.iter().any(|h| matches!(h, Hit::Session { .. })),
        "an evicted run is no longer served: {gone:?}",
    );
}

/// **A new beat writes one document and touches none of its siblings.**
///
/// Paired with a positive control: the same instrument, run over a run
/// evicted outright, moves by that run's whole entry count rather than by
/// one — proving the counter distinguishes the two rather than reading the
/// same number regardless of what happened.
#[test]
fn appending_one_beat_writes_only_that_beat_and_leaves_its_siblings_alone() {
    let index = FullTextIndex::open().expect("index opens");
    index
        .ingest_sessions(&[run_of(
            "s-gamma",
            "bot:gamma",
            &[
                ("e1", "the damper is hand-cut"),
                ("e2", "the flue draws clean"),
            ],
        )])
        .expect("sessions ingested");
    let written_before = index.session_entries_written();
    let deleted_before = index.session_entries_deleted();

    assert_eq!(
        index
            .ingest_sessions(&[run_of(
                "s-gamma",
                "bot:gamma",
                &[
                    ("e1", "the damper is hand-cut"),
                    ("e2", "the flue draws clean"),
                    ("e3", "the glaze is mixed"),
                ],
            )])
            .expect("sessions ingested"),
        1,
        "one run changed, so one run is reported rewritten",
    );

    assert_eq!(
        index.session_entries_written() - written_before,
        1,
        "only the new beat's own document should be written"
    );
    assert_eq!(
        index.session_entries_deleted() - deleted_before,
        0,
        "nothing existing changed or left, so nothing should be deleted"
    );
    assert!(
        finds(&index, "bot:gamma", "damper") && finds(&index, "bot:gamma", "flue"),
        "the untouched siblings must still be findable"
    );
    assert!(
        finds(&index, "bot:gamma", "glaze"),
        "the new beat must be findable"
    );
}

/// **Amending the newest beat replaces only its own document.**
///
/// The deleted count is the assertion that matters: two, not one, would
/// mean a sibling was rewritten it did not have to be; three would mean
/// the old whole-run wipe survived under a different name.
#[test]
fn amending_a_beat_replaces_only_its_own_document_and_leaves_its_siblings_alone() {
    let index = FullTextIndex::open().expect("index opens");
    index
        .ingest_sessions(&[run_of(
            "s-gamma",
            "bot:gamma",
            &[
                ("e1", "the damper is hand-cut"),
                ("e2", "the flue draws clean"),
                ("e3", "the glaze is mixed"),
            ],
        )])
        .expect("sessions ingested");
    let written_before = index.session_entries_written();
    let deleted_before = index.session_entries_deleted();

    assert_eq!(
        index
            .ingest_sessions(&[run_of(
                "s-gamma",
                "bot:gamma",
                &[
                    ("e1", "the damper is hand-cut"),
                    ("e2", "the flue draws hot"),
                    ("e3", "the glaze is mixed"),
                ],
            )])
            .expect("sessions ingested"),
        1,
        "one run changed, so one run is reported rewritten",
    );

    assert_eq!(
        index.session_entries_written() - written_before,
        1,
        "only the amended beat's replacement document should be written"
    );
    assert_eq!(
        index.session_entries_deleted() - deleted_before,
        1,
        "only the amended beat's stale document should be deleted"
    );
    assert!(
        !finds(&index, "bot:gamma", "clean"),
        "the beat's superseded wording must not still be found"
    );
    assert!(
        finds(&index, "bot:gamma", "hot"),
        "the beat's new wording must be found"
    );
    assert!(
        finds(&index, "bot:gamma", "damper") && finds(&index, "bot:gamma", "glaze"),
        "the untouched siblings must still be findable"
    );
}

/// **The positive control: a run evicted outright deletes every entry it
/// had**, moving the same counter the two cases above move by exactly one.
/// A counter that never moved would have passed both cases above for the
/// wrong reason.
#[test]
fn evicting_a_run_deletes_every_entry_it_held() {
    let index = FullTextIndex::open().expect("index opens");
    index
        .ingest_sessions(&[run_of(
            "s-gamma",
            "bot:gamma",
            &[
                ("e1", "the damper is hand-cut"),
                ("e2", "the flue draws clean"),
                ("e3", "the glaze is mixed"),
            ],
        )])
        .expect("sessions ingested");
    let deleted_before = index.session_entries_deleted();

    assert_eq!(
        index.ingest_sessions(&[]).expect("sessions ingested"),
        1,
        "the one run the store no longer holds is evicted",
    );
    assert_eq!(
        index.session_entries_deleted() - deleted_before,
        3,
        "an evicted run must account for every entry it held, not just one"
    );
}

/// The fault a write is made to hit, once it has staged the delete of the document it rewrites.
#[derive(Clone, Copy, Debug)]
enum Fault {
    /// The write of the new document fails.
    Write,
    /// The commit fails.
    Commit,
}

/// **One write path of the index, as the cases that fail it see it**: the call that writes
/// the original, the call that rewrites it, the unrelated call that follows, and what a
/// search finds.
struct WritePath {
    name: &'static str,
    /// The call of `add_document` that fails under [`Fault::Write`]: the one that writes
    /// the new document. `None` for a path that writes no document.
    write_at: Option<usize>,
    seed: fn(&FullTextIndex),
    /// The rewrite, which fails: the answer of the call, so the failure says what it was.
    rewrite: fn(&FullTextIndex) -> Result<(), jojobot_domain::memory::MemoryError>,
    /// An unrelated write that reports the original unchanged, beside a new document. A
    /// call that reads a whole board leaves the original out only when it is evicted, which
    /// is a different question from the one asked here.
    unrelated: fn(&FullTextIndex),
    /// Whether the original, the rewrite and the unrelated text are found.
    found: fn(&FullTextIndex) -> (bool, bool, bool),
    /// What a search finds for each of the three, for the failure message.
    shown: fn(&FullTextIndex) -> String,
    /// How many hits the whole result for the original holds, for a path whose result is
    /// more than its ids: exactly one before the fault.
    hits: Option<fn(&FullTextIndex) -> usize>,
}

fn mail_message(id: &str, body: &str) -> Message {
    message(id, "pm", "dev", None, body, MessageState::New)
}

fn mail_found(index: &FullTextIndex) -> (bool, bool, bool) {
    (
        mail_ids_for(index, "quokka") == ["1"],
        !mail_ids_for(index, "pangolin").is_empty(),
        mail_ids_for(index, "axolotl") == ["2"],
    )
}

fn mail_shown(index: &FullTextIndex) -> String {
    format!(
        "quokka {:?}, pangolin {:?}, axolotl {:?}",
        mail_ids_for(index, "quokka"),
        mail_ids_for(index, "pangolin"),
        mail_ids_for(index, "axolotl")
    )
}

fn gamma_run(beat: &str) -> super::RunDoc {
    run_of(
        "s-gamma",
        "bot:gamma",
        &[
            ("e1", "the damper is hand-cut"),
            ("e2", beat),
            ("e3", "the glaze is mixed"),
        ],
    )
}

fn doc_found(index: &FullTextIndex) -> (bool, bool, bool) {
    (
        fact_ids_for(index, "quokka") == ["f1"],
        !fact_ids_for(index, "pangolin").is_empty(),
        fact_ids_for(index, "axolotl") == ["f2"],
    )
}

fn doc_shown(index: &FullTextIndex) -> String {
    format!(
        "quokka {:?}, pangolin {:?}, axolotl {:?}",
        fact_ids_for(index, "quokka"),
        fact_ids_for(index, "pangolin"),
        fact_ids_for(index, "axolotl")
    )
}

fn doc_hits(index: &FullTextIndex) -> usize {
    index
        .search(&SearchQuery::text("quokka"))
        .expect("search ok")
        .len()
}

fn write_paths() -> Vec<WritePath> {
    vec![
        WritePath {
            name: "a mail batch",
            write_at: Some(1),
            seed: |index| {
                index
                    .ingest_mail(&[mail_message("1", "original quokka")])
                    .expect("the first ingest lands")
            },
            rewrite: |index| {
                index
                    .ingest_mail(&[mail_message("1", "rewritten pangolin")])
                    .map(|_| ())
            },
            unrelated: |index| {
                index
                    .ingest_mail(&[
                        mail_message("1", "original quokka"),
                        mail_message("2", "unrelated axolotl"),
                    ])
                    .expect("the unrelated ingest lands")
            },
            found: mail_found,
            shown: mail_shown,
            hits: None,
        },
        WritePath {
            name: "a single message",
            write_at: Some(1),
            seed: |index| {
                index
                    .ingest_message(&mail_message("1", "original quokka"))
                    .expect("the first write lands")
            },
            rewrite: |index| {
                index
                    .ingest_message(&mail_message("1", "rewritten pangolin"))
                    .map(|_| ())
            },
            unrelated: |index| {
                index
                    .ingest_message(&mail_message("2", "unrelated axolotl"))
                    .expect("the unrelated write lands")
            },
            found: mail_found,
            shown: mail_shown,
            hits: None,
        },
        WritePath {
            name: "a session run",
            write_at: Some(3),
            seed: |index| {
                index
                    .ingest_sessions(&[gamma_run("original quokka")])
                    .expect("the first ingest lands");
            },
            rewrite: |index| {
                index
                    .ingest_sessions(&[gamma_run("rewritten pangolin")])
                    .map(|_| ())
            },
            unrelated: |index| {
                index
                    .ingest_sessions(&[
                        gamma_run("original quokka"),
                        run_of("s-other", "bot:otto", &[("f1", "unrelated axolotl")]),
                    ])
                    .expect("the unrelated ingest lands");
            },
            found: |index| {
                (
                    finds(index, "bot:gamma", "quokka"),
                    finds(index, "bot:gamma", "pangolin"),
                    finds(index, "bot:otto", "axolotl"),
                )
            },
            shown: |index| {
                format!(
                    "gamma quokka {}, gamma pangolin {}, otto axolotl {}",
                    finds(index, "bot:gamma", "quokka"),
                    finds(index, "bot:gamma", "pangolin"),
                    finds(index, "bot:otto", "axolotl")
                )
            },
            hits: None,
        },
        WritePath {
            name: "a document batch",
            write_at: Some(2),
            seed: |index| {
                index
                    .ingest_all(
                        &[alpha_scan("original quokka")],
                        index.reading_begins(),
                        &Default::default(),
                    )
                    .expect("the first ingest lands")
            },
            rewrite: |index| {
                index
                    .ingest_all(
                        &[alpha_scan("rewritten pangolin")],
                        index.reading_begins(),
                        &Default::default(),
                    )
                    .map(|_| ())
            },
            unrelated: |index| {
                index
                    .ingest_all(
                        &[alpha_scan("original quokka"), beta_scan()],
                        index.reading_begins(),
                        &Default::default(),
                    )
                    .expect("the unrelated ingest lands")
            },
            found: doc_found,
            shown: doc_shown,
            hits: Some(doc_hits),
        },
        WritePath {
            name: "a single document",
            write_at: Some(2),
            seed: |index| {
                index
                    .ingest_doc(&alpha_scan("original quokka"), &FactHistoryTerms::new())
                    .expect("the first write lands")
            },
            rewrite: |index| {
                index
                    .ingest_doc(&alpha_scan("rewritten pangolin"), &FactHistoryTerms::new())
                    .map(|_| ())
            },
            unrelated: |index| {
                index
                    .ingest_doc(&beta_scan(), &FactHistoryTerms::new())
                    .expect("the unrelated write lands")
            },
            found: doc_found,
            shown: doc_shown,
            hits: Some(doc_hits),
        },
        // `forget` stages only a delete, so the leftover would drop the document the
        // failed call meant to evict from a commit that never named it. It writes no
        // document, so only the commit can fail.
        WritePath {
            name: "a forget",
            write_at: None,
            seed: |index| {
                index
                    .ingest_doc(&alpha_scan("original quokka"), &FactHistoryTerms::new())
                    .expect("the first write lands")
            },
            rewrite: |index| index.forget(&EntityId("person:alpha".into())),
            unrelated: |index| {
                index
                    .ingest_doc(&beta_scan(), &FactHistoryTerms::new())
                    .expect("the unrelated write lands")
            },
            found: doc_found,
            shown: doc_shown,
            hits: Some(doc_hits),
        },
    ]
}

/// **A write that fails must not leave its staged operations for a later, unrelated
/// commit.** A rewrite stages the delete of the old document before it writes the new one,
/// and both sit in the shared writer, uncommitted. Without a rollback the next successful
/// write commits them too, dropping a document neither call meant to touch out of search.
/// Every path is failed once on the write of its new document and once on its commit, then
/// followed by an unrelated write, and three things are asserted: the original survives,
/// the failed call's rewrite is absent, and the unrelated document is there, the last so
/// that the other two cannot pass over an empty index.
#[tokio::test]
async fn a_failed_write_leaves_nothing_for_a_later_commit() {
    for path in write_paths() {
        for fault in [Fault::Write, Fault::Commit] {
            let at = format!("{} under {fault:?}", path.name);
            let index = index_of(vec![]);
            (path.seed)(&index);
            assert_eq!(
                (path.found)(&index),
                (true, false, false),
                "findable before anything goes wrong: {at}: {}",
                (path.shown)(&index)
            );
            if let Some(hits) = path.hits {
                assert_eq!(
                    hits(&index),
                    1,
                    "exactly one hit before anything goes wrong: {at}: {}",
                    (path.shown)(&index)
                );
            }
            match (fault, path.write_at) {
                (Fault::Write, Some(call)) => index.fail_add_document_at(call),
                (Fault::Write, None) => continue,
                (Fault::Commit, _) => index.fail_next_commit(),
            }
            let failed = (path.rewrite)(&index);
            assert!(
                failed.is_err(),
                "the injected fault must surface: {at}: {failed:?}"
            );
            (path.unrelated)(&index);
            assert_eq!(
                (path.found)(&index),
                (true, false, true),
                "the failed call left nothing for the unrelated commit: {at}: {}",
                (path.shown)(&index)
            );
        }
    }
}

/// **The paired proof that commit and reload failures surface, rather
/// than being reported as a success.** Each is a stated failure the
/// caller can see — `ingest_mail_changes` returns `Err`, never `Ok` with
/// silently mangled state.
#[tokio::test]
async fn a_commit_failure_and_a_reload_failure_each_surface_as_an_error() {
    let index = index_of(vec![]);
    index.fail_next_commit();
    let commit_failed =
        index.ingest_mail(&[message("1", "pm", "dev", None, "body", MessageState::New)]);
    assert!(
        commit_failed.is_err(),
        "a commit failure must not read as success: {commit_failed:?}"
    );

    // The negative it rests on: with no fault armed, the same call lands.
    index
        .ingest_mail(&[message("1", "pm", "dev", None, "body", MessageState::New)])
        .expect("an ordinary ingest still lands");

    index.fail_next_reload();
    let reload_failed = index.ingest_mail(&[message(
        "2",
        "pm",
        "dev",
        None,
        "other body",
        MessageState::New,
    )]);
    assert!(
        reload_failed.is_err(),
        "a reload failure must not read as success: {reload_failed:?}"
    );
}

/// **A reload that failed after a catch-up is made up by the next one.** The
/// reader does not reload on its own, and the catch-up has already taken the
/// new documents into its mirror, so a retry of the same reading sees no change.
/// The retry must still reload the reader, or what the first call committed
/// stays out of every search until some other write happens to reload it.
/// Paired with the reading before the fault: the first text is found, and after
/// the retry the new text is found and the old one is not.
#[tokio::test]
async fn a_failed_reload_after_a_catch_up_is_made_up_by_the_retry() {
    let index = FullTextIndex::open().expect("index opens");
    let found = |index: &FullTextIndex, needle: &str| {
        !index
            .search(&SearchQuery::text(needle))
            .expect("search ok")
            .is_empty()
    };
    let doc = |text: &str| {
        scan(
            "doc-1",
            Some(entity("person:alpha", "Alpha")),
            "",
            vec![fact("person:alpha", "f1", text, date(2026, 1, 1))],
        )
    };
    index
        .ingest_all(
            &[doc("keeps a ferret ferretonly")],
            index.reading_begins(),
            &Default::default(),
        )
        .expect("the first ingest lands");
    assert!(
        found(&index, "ferretonly"),
        "findable before anything goes wrong",
    );

    index.fail_next_reload();
    let failed = index.ingest_changes(
        &[doc("keeps a tortoise tortoiseonly")],
        index.reading_begins(),
        &Default::default(),
    );
    assert!(failed.is_err(), "the reload fault must surface: {failed:?}");

    index
        .ingest_changes(
            &[doc("keeps a tortoise tortoiseonly")],
            index.reading_begins(),
            &Default::default(),
        )
        .expect("the retry lands");
    assert!(
        found(&index, "tortoiseonly"),
        "the retry saw no change and left the reader behind the commit",
    );
    assert!(!found(&index, "ferretonly"), "the old text is still served",);
}

/// **A reload that failed after a mail ingest is made up by the next one.** The
/// mail mirror takes the board's messages before the reader reloads, so a retry
/// of the same reading sees no change to commit. It must still reload, or the
/// message the first call committed stays out of every search. Paired with the
/// reading before the fault: the first message is found, and after the retry the
/// new one is found and the old one is not.
#[tokio::test]
async fn a_failed_reload_after_a_mail_ingest_is_made_up_by_the_retry() {
    let index = FullTextIndex::open().expect("index opens");
    let found = |needle: &str| {
        index
            .search(&asking_for_mail(needle))
            .expect("search ok")
            .iter()
            .any(|hit| matches!(hit, Hit::Message { .. }))
    };
    let board =
        |id: &str, body: &str| vec![message(id, "pm", "dev", None, body, MessageState::New)];
    index
        .ingest_mail_changes(
            &board("1", "the damper is hand cut ferretonly"),
            index.reading_begins(),
        )
        .expect("the first ingest lands");
    assert!(found("ferretonly"), "findable before anything goes wrong");

    index.fail_next_reload();
    let failed = index.ingest_mail_changes(
        &board("2", "the kiln is relined tortoiseonly"),
        index.reading_begins(),
    );
    assert!(failed.is_err(), "the reload fault must surface: {failed:?}");

    index
        .ingest_mail_changes(
            &board("2", "the kiln is relined tortoiseonly"),
            index.reading_begins(),
        )
        .expect("the retry lands");
    assert!(
        found("tortoiseonly"),
        "the retry saw no change and left the reader behind the commit",
    );
    assert!(!found("ferretonly"), "the old message is still served");
}

/// **A reload that failed after a session ingest is made up by the next one.**
/// The session mirror takes the board's runs before the reader reloads, so a
/// retry of the same reading finds no change to commit. It must still reload,
/// the rule the memory and mail halves already keep, or the beat the first call
/// committed stays out of every search. Paired with the reading before the
/// fault: the first beat is found, and after the retry the new one is found and
/// the old one is not.
#[tokio::test]
async fn a_failed_reload_after_a_session_ingest_is_made_up_by_the_retry() {
    let index = FullTextIndex::open().expect("index opens");
    let found = |needle: &str| {
        !index
            .search(&SearchQuery {
                text: Some(needle.into()),
                asked_by: Some(EntityId("bot:gamma".into())),
                ..SearchQuery::default()
            })
            .expect("search ok")
            .is_empty()
    };
    let board = |beat: &str| vec![run("s-gamma", "bot:gamma", "the kiln slice", beat)];
    index
        .ingest_sessions_changes(
            &board("the damper is hand cut ferretonly"),
            index.reading_begins(),
        )
        .expect("the first ingest lands");
    assert!(found("ferretonly"), "findable before anything goes wrong");

    index.fail_next_reload();
    let failed = index.ingest_sessions_changes(
        &board("the kiln is relined tortoiseonly"),
        index.reading_begins(),
    );
    assert!(failed.is_err(), "the reload fault must surface: {failed:?}");

    index
        .ingest_sessions_changes(
            &board("the kiln is relined tortoiseonly"),
            index.reading_begins(),
        )
        .expect("the retry lands");
    assert!(
        found("tortoiseonly"),
        "the retry saw no change and left the reader behind the commit",
    );
    assert!(!found("ferretonly"), "the old beat is still served");
}

/// **A reload that began before a commit cannot clear the debt that commit's
/// failed reload left.** The first reload yields where a real one waits on the
/// store; a write of another half commits in that gap, and its own reload fails.
/// When the first reload then succeeds it covers only what it began with, so the
/// debt stays and the next read of that half reloads. Paired with the quiet
/// start (nothing owed) and with the retry that clears the debt.
#[tokio::test]
async fn a_reload_begun_before_a_commit_does_not_clear_that_commits_failed_reload() {
    let index = std::sync::Arc::new(FullTextIndex::open().expect("index opens"));
    let board =
        |id: &str, body: &str| vec![message(id, "pm", "dev", None, body, MessageState::New)];
    let runs = || vec![run("s-gamma", "bot:gamma", "the kiln slice", "the damper")];
    assert!(!index.owes_a_reload(), "nothing is owed at the start");

    let other = index.clone();
    let board_runs = runs();
    index.during_next_reload(move || {
        other.fail_next_reload();
        let failed = other.ingest_sessions_changes(&board_runs, other.reading_begins());
        assert!(failed.is_err(), "the other half's reload must fail");
    });
    index
        .ingest_mail_changes(&board("1", "the kiln is relined"), index.reading_begins())
        .expect("the first reload succeeds");
    assert!(
        index.owes_a_reload(),
        "a reload that began before the commit cleared the commit's debt",
    );

    index
        .ingest_sessions_changes(&runs(), index.reading_begins())
        .expect("the retry reloads");
    assert!(!index.owes_a_reload(), "the retry covers the commit");
}

/// **A merge that loses its source segment to a commit logs tantivy's warning
/// and loses no document.** Tantivy merges small segments in the background. A
/// commit that deletes every document of a segment a merge is reading removes
/// that segment from the segment manager, so when the merge ends, the manager
/// cannot find the segments it merged. Tantivy then logs two warnings — the
/// segment ids it holds, then "couldn't find segment in SegmentManager" — and
/// drops the merged result. The segments it was made from are still there.
///
/// **This case is both halves of the question.** The warning has to appear, or
/// nothing was reproduced; and afterwards every document written is found, and
/// every document deleted is not, so the race is shown to cost no document. It
/// writes through the index's own mail path, which commits the way every write
/// here commits. The race is a matter of timing, so it writes rounds until the
/// warning shows, up to a bound.
#[test]
fn a_merge_that_loses_its_source_segment_logs_a_warning_and_loses_no_document() {
    use tantivy::collector::Count;
    use tantivy::query::TermQuery;
    use tantivy::schema::IndexRecordOption;

    const RACE: &str = "couldn't find segment in SegmentManager";
    const BATCH: usize = 1000;
    let logged = log_sink();
    let before = logged.text().matches(RACE).count();
    let index = FullTextIndex::open().expect("index opens");

    let mut live: Vec<Message> = Vec::new();
    let mut deleted: Vec<Message> = Vec::new();
    let mut rounds = 0;
    while logged.text().matches(RACE).count() == before {
        assert!(
            rounds < 30,
            "no merge lost its source segment in {rounds} rounds, so nothing was reproduced"
        );
        live.clear();
        for batch in 0..8 {
            for n in 0..BATCH {
                live.push(message(
                    &format!("{rounds}-{batch}-{n}"),
                    "pm",
                    "dev",
                    None,
                    "the kiln is relined and the damper is hand cut",
                    MessageState::New,
                ));
            }
            index
                .ingest_mail_changes(&live, index.reading_begins())
                .expect("ingest");
        }
        // The first batch goes, so its segment has no live document left.
        deleted = live.drain(0..BATCH).collect();
        index
            .ingest_mail_changes(&live, index.reading_begins())
            .expect("ingest");
        rounds += 1;
    }

    let text = logged.text();
    assert!(
        text.contains("segment_ids:"),
        "the warning comes after the list of segment ids tantivy holds: {text}"
    );
    let searcher = index.reader.searcher();
    let found = |message: &Message| {
        let term = Term::from_field_text(index.fields.message_id, message.id.as_str());
        searcher
            .search(&TermQuery::new(term, IndexRecordOption::Basic), &Count)
            .expect("search ok")
    };
    let missing: Vec<&str> = live
        .iter()
        .filter(|message| found(message) != 1)
        .map(|message| message.id.as_str())
        .take(5)
        .collect();
    assert!(
        missing.is_empty(),
        "documents written and not found after the race, first five: {missing:?}"
    );
    assert_eq!(
        searcher.num_docs(),
        live.len() as u64,
        "the index holds exactly the live documents"
    );
    assert!(
        deleted.iter().all(|message| found(message) == 0),
        "a document deleted before the race is not found after it"
    );
}

/// **A tantivy bump fails here until somebody has read the warnings again.**
/// The filter hides every warning from `tantivy::indexer::segment_manager`. A
/// newer tantivy may raise a warning there that is a fault, and the filter
/// would hide it. So this case reads the locked version from `Cargo.lock` and
/// fails on any other one. Before changing the expected version, re-read every
/// `warn!` in that version's `src/indexer/segment_manager.rs`: if there is any
/// besides the two about a merge that lost its source segments, narrow the
/// filter first.
#[test]
fn the_merge_warning_filter_is_checked_again_when_tantivy_is_bumped() {
    let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock"))
        .expect("the workspace lockfile");
    let lines: Vec<&str> = lock.lines().collect();
    let version = lines
        .windows(2)
        .find(|pair| pair[0] == "name = \"tantivy\"")
        .and_then(|pair| pair[1].strip_prefix("version = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("the lockfile locks tantivy");
    assert_eq!(
        version, TANTIVY_READ_AT,
        "tantivy is locked at {version}, and the filter for its merge warning was written \
         against {TANTIVY_READ_AT}. Re-read the warn! calls in that version's \
         src/indexer/segment_manager.rs. If there are more than the two about a merge that \
         lost its source segments, narrow is_the_benign_merge_race before you change \
         TANTIVY_READ_AT."
    );
}
