//! Index ingestion, rollback, reload and session entry eviction.

use super::*;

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
        entity("person:alpha", "Alpha"),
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
    let index = index_of(vec![alpha_scan("keeps a ferret")]);
    assert_eq!(
        index
            .search(&SearchQuery::text("ferret"))
            .expect("search ok")
            .len(),
        1
    );

    index
        .hold(&[alpha_scan("keeps a tortoise")])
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
    seed: fn(&IndexOver),
    /// The rewrite, which fails: the answer of the call, so the failure says what it was.
    rewrite: fn(&IndexOver) -> Result<(), jojobot_domain::memory::MemoryError>,
    /// An unrelated write that reports the original unchanged, beside a new document. A
    /// call that reads a whole board leaves the original out only when it is evicted, which
    /// is a different question from the one asked here.
    unrelated: fn(&IndexOver),
    /// Whether the original, the rewrite and the unrelated text are found.
    found: fn(&IndexOver) -> (bool, bool, bool),
    /// What a search finds for each of the three, for the failure message.
    shown: fn(&IndexOver) -> String,
    /// How many hits the whole result for the original holds, for a path whose result is
    /// more than its ids: exactly one before the fault.
    hits: Option<fn(&IndexOver) -> usize>,
}

fn mail_message(id: &str, body: &str) -> Message {
    message(id, "pm", "dev", None, body, MessageState::New)
}

fn mail_found(index: &IndexOver) -> (bool, bool, bool) {
    (
        mail_ids_for(index, "quokka") == ["1"],
        !mail_ids_for(index, "pangolin").is_empty(),
        mail_ids_for(index, "axolotl") == ["2"],
    )
}

fn mail_shown(index: &IndexOver) -> String {
    format!(
        "quokka {:?}, pangolin {:?}, axolotl {:?}",
        mail_ids_for(index, "quokka"),
        mail_ids_for(index, "pangolin"),
        mail_ids_for(index, "axolotl")
    )
}

fn gamma_run(beat: &str) -> Told {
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

fn doc_found(index: &IndexOver) -> (bool, bool, bool) {
    (
        fact_ids_for(index, "quokka") == ["f1"],
        !fact_ids_for(index, "pangolin").is_empty(),
        fact_ids_for(index, "axolotl") == ["f2"],
    )
}

fn doc_shown(index: &IndexOver) -> String {
    format!(
        "quokka {:?}, pangolin {:?}, axolotl {:?}",
        fact_ids_for(index, "quokka"),
        fact_ids_for(index, "pangolin"),
        fact_ids_for(index, "axolotl")
    )
}

fn doc_hits(index: &IndexOver) -> usize {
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
                    .mail(&[mail_message("1", "original quokka")])
                    .expect("the first ingest lands")
            },
            rewrite: |index| index.mail(&[mail_message("1", "rewritten pangolin")]),
            unrelated: |index| {
                index
                    .mail(&[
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
                let original = [mail_message("1", "original quokka")];
                index
                    .post(&original, &original)
                    .expect("the first write lands")
            },
            rewrite: |index| {
                let rewritten = [mail_message("1", "rewritten pangolin")];
                index.post(&rewritten, &rewritten)
            },
            unrelated: |index| {
                let board = [
                    mail_message("1", "original quokka"),
                    mail_message("2", "unrelated axolotl"),
                ];
                index
                    .post(&board, &board[1..])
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
                    .runs(&[gamma_run("original quokka")])
                    .expect("the first ingest lands");
            },
            rewrite: |index| {
                let rewritten = gamma_run("rewritten pangolin");
                index.beat(std::slice::from_ref(&rewritten), &rewritten)
            },
            unrelated: |index| {
                let other = run_of("s-other", "bot:otto", &[("f1", "unrelated axolotl")]);
                index
                    .beat(&[gamma_run("original quokka"), other.clone()], &other)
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
            name: "a whole reading",
            write_at: Some(2),
            seed: |index| {
                index
                    .hold(&[alpha_scan("original quokka")])
                    .expect("the first reading lands")
            },
            rewrite: |index| index.hold(&[alpha_scan("rewritten pangolin")]),
            unrelated: |index| {
                index
                    .hold(&[alpha_scan("original quokka"), beta_scan()])
                    .expect("the unrelated reading lands")
            },
            found: doc_found,
            shown: doc_shown,
            hits: Some(doc_hits),
        },
        WritePath {
            name: "one thing",
            write_at: Some(2),
            seed: |index| {
                index
                    .write(&[alpha_scan("original quokka")], "person:alpha")
                    .expect("the first write lands")
            },
            rewrite: |index| index.write(&[alpha_scan("rewritten pangolin")], "person:alpha"),
            unrelated: |index| {
                index
                    .write(&[alpha_scan("original quokka"), beta_scan()], "person:beta")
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
/// caller can see — the reading returns `Err`, never `Ok` with
/// silently mangled state.
#[tokio::test]
async fn a_commit_failure_and_a_reload_failure_each_surface_as_an_error() {
    let index = index_of(vec![]);
    index.fail_next_commit();
    let commit_failed = index.mail(&[message("1", "pm", "dev", None, "body", MessageState::New)]);
    assert!(
        commit_failed.is_err(),
        "a commit failure must not read as success: {commit_failed:?}"
    );

    // The negative it rests on: with no fault armed, the same call lands.
    index
        .mail(&[message("1", "pm", "dev", None, "body", MessageState::New)])
        .expect("an ordinary ingest still lands");

    index.fail_next_reload();
    let reload_failed = index.mail(&[message(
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
    let index = index_of(vec![]);
    let found = |index: &FullTextIndex, needle: &str| {
        !index
            .search(&SearchQuery::text(needle))
            .expect("search ok")
            .is_empty()
    };
    let doc = |text: &str| {
        scan(
            "doc-1",
            entity("person:alpha", "Alpha"),
            "",
            vec![fact("person:alpha", "f1", text, date(2026, 1, 1))],
        )
    };
    index
        .hold(&[doc("keeps a ferret ferretonly")])
        .expect("the first ingest lands");
    assert!(
        found(&index, "ferretonly"),
        "findable before anything goes wrong",
    );

    index.fail_next_reload();
    let failed = index.hold(&[doc("keeps a tortoise tortoiseonly")]);
    assert!(failed.is_err(), "the reload fault must surface: {failed:?}");

    index
        .hold(&[doc("keeps a tortoise tortoiseonly")])
        .expect("the retry lands");
    assert!(
        found(&index, "tortoiseonly"),
        "the retry saw no change and left the reader behind the commit",
    );
    assert!(!found(&index, "ferretonly"), "the old text is still served",);
}

/// **A reload that failed after a mail ingest is made up by the next one.** The
/// index commits the board's messages before the reader reloads, and the reading
/// stays owed when the reload fails, or the message the first call committed
/// stays out of every search. Paired with the
/// reading before the fault: the first message is found, and after the retry the
/// new one is found and the old one is not.
#[tokio::test]
async fn a_failed_reload_after_a_mail_ingest_is_made_up_by_the_retry() {
    let index = index_of(vec![]);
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
        .mail(&board("1", "the damper is hand cut ferretonly"))
        .expect("the first ingest lands");
    assert!(found("ferretonly"), "findable before anything goes wrong");

    index.fail_next_reload();
    let failed = index.mail(&board("2", "the kiln is relined tortoiseonly"));
    assert!(failed.is_err(), "the reload fault must surface: {failed:?}");

    index
        .mail(&board("2", "the kiln is relined tortoiseonly"))
        .expect("the retry lands");
    assert!(
        found("tortoiseonly"),
        "the retry left the reader behind the commit",
    );
    assert!(!found("ferretonly"), "the old message is still served");
}

/// **A reload that failed after a session ingest is made up by the next one.**
/// The index commits the runs before the reader reloads, and the reading stays
/// owed when the reload fails, the rule the mail keeps too, or the beat the first
/// call committed stays out of every search. Paired with the reading before the
/// fault: the first beat is found, and after the retry the new one is found and
/// the old one is not.
#[tokio::test]
async fn a_failed_reload_after_a_session_ingest_is_made_up_by_the_retry() {
    let index = index_of(vec![]);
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
        .runs(&board("the damper is hand cut ferretonly"))
        .expect("the first ingest lands");
    assert!(found("ferretonly"), "findable before anything goes wrong");

    index.fail_next_reload();
    let failed = index.runs(&board("the kiln is relined tortoiseonly"));
    assert!(failed.is_err(), "the reload fault must surface: {failed:?}");

    index
        .runs(&board("the kiln is relined tortoiseonly"))
        .expect("the retry lands");
    assert!(
        found("tortoiseonly"),
        "the retry left the reader behind the commit",
    );
    assert!(!found("ferretonly"), "the old beat is still served");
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
    let index = index_of(vec![]);

    let mut live: Vec<Message> = Vec::new();
    let mut deleted: Vec<Message> = Vec::new();
    let mut rounds = 0;
    while logged.text().matches(RACE).count() == before {
        assert!(
            rounds < 30,
            "no merge lost its source segment in {rounds} rounds, so nothing was reproduced"
        );
        let last: Vec<Message> = std::mem::take(&mut live);
        index.post(&[], &last).expect("ingest");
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
                .post(&live, &live[live.len() - BATCH..])
                .expect("ingest");
        }
        // The first batch goes, so its segment has no live document left.
        deleted = live.drain(0..BATCH).collect();
        index.post(&live, &deleted).expect("ingest");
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
