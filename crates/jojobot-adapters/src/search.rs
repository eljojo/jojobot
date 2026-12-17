//! The search projection — jojobot's front door, kept current by the log's publication.
//!
//! Four pieces, deliberately separable:
//!
//! * [`FullTextIndex`] — an in-RAM tantivy index over **entities, facts, prose
//!   and messages at once**. Truth stays in the store; this is a projection, and
//!   it is allowed to be one only because it is rebuilt from a full re-scan and
//!   never written to directly. It is **not** the domain's [`Search`] port: it
//!   holds no store, so it cannot take the reading the port promises an answer
//!   is backed by.
//! * [`Retrieval`] — the [`Search`] port itself, over that index plus one
//!   [`Refresh`] half per store. It refreshes every half before it answers, so
//!   an answer is backed by a reading taken for it. A half whose store has not
//!   changed since the index last held it reads nothing: every write passes
//!   through jojobot, and the verbs that re-index their own change say so.
//! * [`IndexedMemory`] — the memory projection, built from Reads and the writer.
//!   A successful write publishes its touched documents, which are read through
//!   Reads and re-indexed so a fact captured a moment ago is findable. It is also
//!   the memory [`Refresh`] half, so the same scan runs before every answer.
//! * [`IndexedMailboxes`] — the mail half, and the same two jobs: every verb
//!   that changes a message re-indexes it, and a board read runs before every
//!   answer.
//!
//! Ranking uses query-term coverage, proximity, text score and recency ties,
//! with an entity whose handle or name the query matches pinned to the top
//! — pinned by the **write guard's own matcher**, so search and the guard can
//! never disagree about what "that's the same thing" means.

use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use tantivy::query::{BooleanQuery, Occur, Query, TermQuery};
use tantivy::schema::{FAST, Field, INDEXED, IndexRecordOption, STORED, STRING, Schema, Value};
use tantivy::{Index, IndexReader, IndexWriter, TantivyDocument, Term, doc};

use jojobot_domain::mailbox::visibility::MailScope;
use jojobot_domain::mailbox::{MailboxError, Message};
use std::collections::HashSet;

use jojobot_domain::log::claims::{Reads, State};
use jojobot_domain::memory::{
    Edge, EdgeShape, Entity, EntityId, Fact, FactAddress, FactId, FactStatus, MemoryError,
    guard::{self, MatchReason},
    kinds,
    search::{
        Behind, Coverage, DocScan, EntityRef, Hit, RankClock, RankedPage, Search, SearchQuery,
        SourceStanding, relevance,
    },
    types::DeclaredType,
};
#[cfg(test)]
use jojobot_domain::memory::{EntityKind, EntityPatch, FactPatch, Guarded};

mod decorators;
mod distinct;
mod passages;
mod ranked;
pub use decorators::{IndexedMailboxes, IndexedMemory, IndexedRuns, Refresh};
#[cfg(any(test, feature = "testing"))]
pub(crate) use decorators::{taken_of, taken_whole};

/// **A run as the index holds it**: what it ranks and shows of a run, and nothing else. Built
/// from the log's run in the refresh that feeds the index, and private to this module's
/// own halves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunDoc {
    pub id: jojobot_domain::session::SessionId,
    pub bot: jojobot_domain::memory::EntityId,
    pub focus: String,
    pub entries: Vec<RunEntry>,
}

/// One journal beat of a [`RunDoc`]: its id, and the words that are searched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunEntry {
    pub id: jojobot_domain::session::EntryId,
    pub text: String,
}

/// The bounded candidate page per class, before pins and type annotations combine.
fn candidate_depth(limit: usize) -> usize {
    limit.saturating_mul(3).saturating_add(10)
}

/// **One fact's earlier wordings, concatenated, keyed by the fact's local
/// id.** What [`FullTextIndex::put_doc`] adds to `history_text`. A fact nobody has
/// corrected has no entry — matching the concatenated string a query would
/// otherwise search over an empty field.
type FactHistoryTerms = std::collections::HashMap<FactId, String>;

/// One thing as the index takes it in: its document, and its claims' earlier wordings.
pub(crate) type Taken = (DocScan, FactHistoryTerms);

/// What the index stores per document. **An entity, a claim and a page are stored as the
/// handle or address they answer to, and nothing of what they say**: a hit is filled from
/// the State when a search answers ([`FullTextIndex::hit`]).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
enum Payload {
    Entity(EntityId),
    Fact(FactAddress),
    Prose(EntityId),
    Message {
        message: Message,
    },
    /// One beat of a session's chronology, with the run it belongs to and the
    /// bot that owns it. **The owner rides the payload as well as the index
    /// field**, because a hit has to say whose it is to a reader, not only to
    /// the query that found it.
    Session {
        session: jojobot_domain::session::SessionId,
        bot: EntityId,
        working_on: Option<String>,
        text: String,
    },
}

/// The hit-class token, indexed so a query can ask for one class of thing.
const CLASS_ENTITY: &str = "entity";
const CLASS_FACT: &str = "fact";
const CLASS_PROSE: &str = "prose";
const CLASS_MESSAGE: &str = "message";
/// A beat from a session's chronology. **Owner-scoped at query time**, never
/// at ingest: what a bot may read is a property of the asker, and an index that
/// held only one bot's runs could not serve the next one.
const CLASS_SESSION: &str = "session";

/// The index's fields. One schema for all three hit classes — a mixed ranked list
/// is the requirement, and one schema is what makes it one query.
struct Fields {
    /// Which class of thing this document is.
    class: Field,
    /// Domain answer priority, available before the bounded relevance cut.
    rank_priority: Field,
    /// The two caller-selectable recency clocks, available before the page cut.
    rank_recorded: Field,
    rank_happened: Field,
    /// Everything searchable, tokenized: handles, names, claims, details, prose.
    text: Field,
    /// **A fact's earlier wordings, tokenized like `text`.** Never in the
    /// unconditional match — gated at query time by `SearchQuery`'s
    /// `include_history` — because search's ordinary promise is over current
    /// content, and this field exists to widen a query past that promise on
    /// request, not to change what an ordinary query finds. Empty on every
    /// document that is not a fact, and on a fact nobody has ever corrected.
    history_text: Field,
    /// The store's doc id — the unit of incremental re-indexing.
    doc_id: Field,
    /// A message's id — the mail half's unit of incremental re-indexing. Its own
    /// field rather than `doc_id`: an entity's badge and a message's own id come
    /// from different tables and share no namespace, so one field would make
    /// them capable of evicting each other.
    message_id: Field,
    /// A message's box and sender, each as one exact term: a search asks for
    /// mail by box and by author, so its query follows the boxes it names.
    mail_box: Field,
    mail_sender: Field,
    /// The entity kind this document is filed under.
    kind: Field,
    /// A fact's subject handle.
    subject: Field,
    /// A fact's lifecycle state.
    status: Field,
    /// `yes` on an archived fact that a retraction record in its own doc takes
    /// back. Absent on every other fact: the default search leaves out what
    /// this marks, and `status: archived` reads it.
    retracted: Field,
    /// A fact's provenance.
    provenance: Field,
    /// A fact's standing — the other certainty axis.
    standing: Field,
    /// A fact's edge shape, and the handle its edge points at.
    edge_shape: Field,
    edge_object: Field,
    /// **One term per edge, shape and object together.**
    ///
    /// A fact can carry several edges now — its own, plus one per entity its
    /// fields point at — and the two fields above are independent, so
    /// `shape=location AND object=person:alpha` would match a fact holding a
    /// location edge to somewhere else and an unrelated link to alpha. Neither
    /// field is wrong; the pair is what the caller actually asked about.
    edge_pair: Field,
    /// **One term per key a fact carries — and, on an entity document, per key
    /// the THING carries across its records.**
    ///
    /// A type is a set of key names and a thing answers it by carrying at least
    /// one of them, so the question is set membership over strings — which is
    /// what a term index is. The values are deliberately not here: selecting
    /// asks which keys are held, never what is in them, and saying HOW a thing
    /// answers is done from the State, where the values live.
    meta_key: Field,
    /// A session's own id — its own namespace again, for the same reason
    /// `message_id` is not `doc_id`: three stores, three id spaces, and one
    /// shared field would let a page id evict a run.
    session_id: Field,
    /// Raw beat identity and text for query-specific passage grouping before the cut.
    session_passage: Field,
    /// **One journal entry's own id** — its own namespace again, for the same
    /// reason `session_id` is not `doc_id`. This is what lets an eviction
    /// target one beat instead of a whole run: without it, the only term a
    /// beat's document could be deleted by was the run it belonged to, so
    /// clearing one beat meant clearing all of them.
    entry_id: Field,
    /// **The bot a session belongs to**, and the only field any query scopes an
    /// answer by. Entities, facts and prose are the operator's and carry none.
    owner: Field,
    /// The stored [`Payload`], as JSON.
    payload: Field,
    /// **Every form of a name that names a thing outright** ([`name_forms`]), each whole, on
    /// the entity document.
    name: Field,
    /// **The fingerprint of everything else in the document** ([`stamp_of`]), on the memory
    /// classes: what says whether a document still reads as it did, with no copy of it kept.
    stamp: Field,
}

impl Fields {
    fn build() -> (Schema, Self) {
        let mut b = Schema::builder();
        let fields = Fields {
            class: b.add_text_field("class", STRING),
            rank_priority: b.add_u64_field("rank_priority", FAST),
            rank_recorded: b.add_u64_field("rank_recorded", FAST),
            rank_happened: b.add_u64_field("rank_happened", FAST),
            // **The two tokenized fields, and the only ones that stem.** Every
            // other field here is `STRING` — stored and matched whole — so a
            // handle, a kind and a status are untouched by any of this.
            text: b.add_text_field(
                "text",
                tantivy::schema::TextOptions::default().set_indexing_options(
                    tantivy::schema::TextFieldIndexing::default()
                        .set_tokenizer(ANALYZER)
                        .set_index_option(IndexRecordOption::WithFreqsAndPositions),
                ),
            ),
            history_text: b.add_text_field(
                "history_text",
                tantivy::schema::TextOptions::default().set_indexing_options(
                    tantivy::schema::TextFieldIndexing::default()
                        .set_tokenizer(ANALYZER)
                        .set_index_option(IndexRecordOption::WithFreqsAndPositions),
                ),
            ),
            doc_id: b.add_text_field("doc_id", STRING),
            message_id: b.add_text_field("message_id", STRING),
            mail_box: b.add_text_field("mail_box", STRING),
            mail_sender: b.add_text_field("mail_sender", STRING),
            kind: b.add_text_field("kind", STRING),
            subject: b.add_text_field("subject", STRING),
            status: b.add_text_field("status", STRING),
            retracted: b.add_text_field("retracted", STRING),
            provenance: b.add_text_field("provenance", STRING),
            standing: b.add_text_field("standing", STRING),
            edge_shape: b.add_text_field("edge_shape", STRING),
            edge_object: b.add_text_field("edge_object", STRING),
            edge_pair: b.add_text_field("edge_pair", STRING),
            meta_key: b.add_text_field("meta_key", STRING),
            session_id: b.add_text_field("session_id", STRING),
            session_passage: b.add_text_field(
                "session_passage",
                tantivy::schema::TextOptions::default().set_fast(None),
            ),
            entry_id: b.add_text_field("entry_id", STRING),
            owner: b.add_text_field("owner", STRING),
            payload: b.add_text_field("payload", STORED),
            name: b.add_text_field("name", STRING),
            stamp: b.add_u64_field("stamp", FAST | INDEXED),
        };
        (b.build(), fields)
    }
}

/// **The comparison both halves of the index make before they write anything.**
///
/// Given what a scan holds and what the index holds, both keyed by the id their
/// postings were written under: the records to rewrite, and the keys to evict.
/// A record is rewritten when the scan and the index disagree about it, and
/// evicted when the scan no longer carries it at all — which is the same answer
/// for a record deleted by hand, one that became unreadable, and one that left
/// any other way. Nothing here asks which happened, so nothing has to be taught
/// a new way for a record to go missing.
///
/// One definition, two callers: the mail half keys on the message id and the
/// session half on the run id, and that is the whole of the difference
/// between them.
/// The rewrites come back **owned**, because the comparison reads the mirror
/// under its lock and the writing happens after that lock is dropped. The set
/// is empty on the ordinary read, so the clone is paid only when the store has
/// actually moved.
fn changed_and_gone<R: PartialEq + Clone>(
    arriving: &[(&str, &R)],
    held: &[(&str, &R)],
) -> (Vec<R>, Vec<String>) {
    use std::collections::{HashMap, HashSet};
    let held_by_key: HashMap<&str, &R> = held.iter().copied().collect();
    let arriving_keys: HashSet<&str> = arriving.iter().map(|(k, _)| *k).collect();
    (
        arriving
            .iter()
            .filter(|(k, r)| held_by_key.get(k) != Some(r))
            .map(|(_, r)| (*r).clone())
            .collect(),
        held.iter()
            .filter(|(k, _)| !arriving_keys.contains(k))
            .map(|(k, _)| (*k).to_string())
            .collect(),
    )
}

/// **When a reading of the store began**, as a position in the sequence of
/// behind marks.
///
/// A whole-corpus reading ends by saying "nothing is behind any more". That is
/// only ever true of the store **as the reading found it**, and a reading is
/// I/O: a write can commit, fail its own re-read and mark the index behind while
/// the reading is still in flight. Clearing every mark on arrival then vouches
/// for a write the reading never saw.
///
/// So the point is taken **before** the read and handed to the ingest after it,
/// which clears only the marks that were already there. A mark made in between
/// survives — the reading cannot speak for it either way, and over-reporting
/// `Stale` costs an answer that hedges, while under-reporting it is the answer
/// that vouches for a document the index does not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadingPoint(u64);

/// **Test-only fault injection for the write path.** Every knob defaults to
/// inert, and a production `FullTextIndex` never arms one — nothing outside
/// `#[cfg(any(test, feature = "testing"))]` code can reach the setters below.
/// `search()` never reads this: the fields it touches are `index` and
/// `reader`, and this struct is checked only from the write path
/// (`write_message`, and `ingest_mail_changes`'s own commit and reload),
/// which is what lets a real caller's real staging-then-commit order run
/// under an injected failure, rather than a stand-in replacing the whole
/// function.
#[derive(Debug, Default)]
struct WriteFault {
    /// Fail the Nth call to `add_document` (0-indexed) rather than let it
    /// reach tantivy. `None`: never fail.
    fail_add_document_at: RwLock<Option<usize>>,
    add_document_calls: std::sync::atomic::AtomicUsize,
    /// Fail the next `commit`, once, then go inert again.
    fail_commit: std::sync::atomic::AtomicBool,
    /// Fail the next `reload`, once, then go inert again.
    fail_reload: std::sync::atomic::AtomicBool,
}

/// **Whether a log event is tantivy's warning about a merge that lost its
/// source segments, which is benign.** Tantivy merges small segments in the
/// background. A commit that deletes every document of a segment the merge is
/// reading removes that segment from the segment manager, so when the merge
/// ends the manager cannot find what it merged. Tantivy then warns twice, with
/// the ids it holds and with "couldn't find segment in SegmentManager", and
/// drops the merged result; the segments it was made from are still there and
/// no document is lost. A case in this module's tests reproduces the race and
/// shows every written document found after it. Tantivy's own error text says
/// the same: the merge case "is not necessarily a bug".
///
/// **Those two are the only warnings the segment manager raises** in the
/// version this build locks (`segment_manager.rs`, in `segments_status` and in
/// `end_merge`), so the module and the level name them. A warning from any
/// other tantivy module, and an error from this one, is not matched.
pub fn is_the_benign_merge_race(metadata: &tracing::Metadata<'_>) -> bool {
    metadata.target() == "tantivy::indexer::segment_manager"
        && *metadata.level() == tracing::Level::WARN
}

/// The in-RAM full-text index over entities, facts and prose.
pub struct FullTextIndex {
    /// How many documents have been written, whichever half wrote them.
    #[cfg(test)]
    documents_written: std::sync::atomic::AtomicUsize,
    index: Index,
    reader: IndexReader,
    fields: Fields,
    /// The writer is single-instance per index in tantivy, so it is held and
    /// shared rather than reopened per write.
    writer: RwLock<IndexWriter>,
    /// Whether the mail half was ever loaded from a **board read**.
    ///
    /// **Not "are there messages in it".** An empty board that was read and a
    /// mailbox world that never answered look identical in the postings and are
    /// opposite answers to the caller — see [`Coverage`].
    mail_loaded: std::sync::atomic::AtomicBool,
    /// Whether any single message has been indexed since this index opened.
    ///
    /// Tracked apart from the board read because the two disagree exactly where
    /// it matters: after a failed boot scan, every message this process posts or
    /// delivers still lands in the index and still comes back as a hit, while
    /// no board was ever read. Reporting that as "no mail is searchable" made an
    /// answer carry message hits and deny having searched any.
    mail_touched: std::sync::atomic::AtomicBool,
    /// Whether the memory half holds every document of the State. A reading of one that
    /// failed takes it away, and the next whole reading gives it back.
    memory_loaded: std::sync::atomic::AtomicBool,
    /// **How many times something outside the sessions store changed what its
    /// runs read as** — an owner's rename or merge. A run's owner is rendered
    /// from the entity tree at read, so such a change moves the answer without
    /// moving the sessions store's own write signal. The session half compares
    /// this beside that signal, and a rename reaches it without a session write.
    names_epoch: std::sync::atomic::AtomicU64,
    /// **Whether a commit's reload failed**, so the reader does not show it yet. Every commit
    /// and its reload run under the writer's lock, so the next reload covers it.
    owes_a_reload: std::sync::atomic::AtomicBool,
    /// The serving writer owns the projections as well as their source writes.
    owner: crate::writer::Writer,
    /// The claims State every entity, claim and page of a hit is filled from.
    reads: jojobot_domain::log::claims::Reads,
    /// Counts the marks made, so each one can be placed in time against a
    /// reading of the store. Only ever compared, never displayed.
    mark_seq: std::sync::atomic::AtomicU64,
    /// The messages these postings were written from — the mail half's mirror:
    /// what a later board read is compared against so a refresh writes only
    /// where the store has moved.
    messages: RwLock<Vec<Message>>,
    /// Whether the last board read failed to reach the store, so the mail half
    /// holds an older version than the store.
    ///
    /// **Stamped in [`mark_seq`](Self::mark_seq) and cleared by comparison**:
    /// without it, a board read already in flight when another fails lands
    /// afterwards and clears a failure its own snapshot predates.
    mail_refresh_failed_at: std::sync::atomic::AtomicU64,
    /// The runs these postings were written from — the session half's mirror,
    /// and the same thing [`messages`](Self::messages) is for the mail half. This half is refreshed before every
    /// answer, so what it is compared against decides whether an ordinary
    /// search commits the shared index or touches nothing.
    sessions: RwLock<Vec<RunDoc>>,
    /// How many session-entry documents [`ingest_sessions`](Self::ingest_sessions)
    /// has written, test-only. Counts a write regardless of whether the entry
    /// was new or a replacement — see [`session_entries_deleted`](Self::session_entries_deleted)
    /// for the other half of that distinction.
    session_entries_written: std::sync::atomic::AtomicUsize,
    /// How many session-entry documents [`ingest_sessions`](Self::ingest_sessions)
    /// has deleted, test-only — one entry's own document replaced or removed
    /// counts once; a run evicted outright counts once per entry it held. What
    /// proves the eviction is scoped to what changed rather than to the whole
    /// run: siblings of a changed entry must not move this number.
    session_entries_deleted: std::sync::atomic::AtomicUsize,
    /// Whether the sessions half has ever been loaded from a real read of the
    /// store — [`mail_loaded`](Self::mail_loaded)'s question, asked of the
    /// third store. This half has no separate "touched" state: nothing writes
    /// a session document except [`ingest_sessions`](Self::ingest_sessions)
    /// itself, so there is no route to "partly filled by writes, never read
    /// whole" the way mail and memory each have one.
    session_loaded: std::sync::atomic::AtomicBool,
    /// Whether the last read behind the sessions half failed to reach the
    /// store — [`mail_refresh_failed_at`](Self::mail_refresh_failed_at)'s
    /// question, asked of the third store, and cleared the same way: stamped
    /// in [`mark_seq`](Self::mark_seq), zero when there is none, and cleared
    /// only by a reading whose own [`ReadingPoint`] began after the failure
    /// landed — never by one already in flight when it happened.
    session_refresh_failed_at: std::sync::atomic::AtomicU64,
    /// See [`WriteFault`]. Inert in every production index.
    write_fault: WriteFault,
}

impl FullTextIndex {
    /// The handle this index reads the State through.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn reads(&self) -> &Reads {
        &self.reads
    }

    /// **An index over a State that holds nothing**, for a case about mail or runs. It holds
    /// that State whole.
    #[cfg(any(test, feature = "testing"))]
    pub fn open() -> Result<Self, MemoryError> {
        let index = Self::over(
            jojobot_domain::log::claims::Reads::new(
                Arc::new(std::sync::Mutex::new(
                    jojobot_domain::log::claims::State::default(),
                )),
                Arc::new(|| Ok(())),
            ),
            crate::writer::Writer::default(),
        )?;
        index
            .memory_loaded
            .store(true, std::sync::atomic::Ordering::Release);
        Ok(index)
    }

    /// An empty index whose hits are filled through `reads`, ready to be filled by a scan.
    pub(crate) fn over(
        reads: jojobot_domain::log::claims::Reads,
        owner: crate::writer::Writer,
    ) -> Result<Self, MemoryError> {
        let (schema, fields) = Fields::build();
        let index = Index::create_in_ram(schema);
        // **Registered before anything is written**, because a document indexed
        // under one analyzer and queried under another matches nothing, and the
        // two would drift apart silently.
        index.tokenizers().register(
            ANALYZER,
            tantivy::tokenizer::TextAnalyzer::builder(
                tantivy::tokenizer::SimpleTokenizer::default(),
            )
            .filter(tantivy::tokenizer::RemoveLongFilter::limit(40))
            .filter(tantivy::tokenizer::LowerCaser)
            .filter(tantivy::tokenizer::Stemmer::new(
                tantivy::tokenizer::Language::English,
            ))
            .build(),
        );
        let writer = index.writer(15_000_000).map_err(store_err)?;
        // **The reader reloads when jojobot tells it to and never by itself.** Left
        // to its default it reloads in the background after every commit, takes
        // the index's meta lock to do it, and meets the reload each write path
        // makes by hand; the one that loses sleeps 100 ms before it tries again.
        // Every path that commits reloads through [`Self::publish`].
        let reader = index
            .reader_builder()
            .reload_policy(tantivy::ReloadPolicy::Manual)
            .try_into()
            .map_err(store_err)?;
        Ok(FullTextIndex {
            #[cfg(test)]
            documents_written: std::sync::atomic::AtomicUsize::new(0),
            index,
            reader,
            fields,
            writer: RwLock::new(writer),
            mail_loaded: std::sync::atomic::AtomicBool::new(false),
            mail_touched: std::sync::atomic::AtomicBool::new(false),
            memory_loaded: std::sync::atomic::AtomicBool::new(false),
            names_epoch: std::sync::atomic::AtomicU64::new(0),
            owes_a_reload: std::sync::atomic::AtomicBool::new(false),
            owner,
            reads,
            mark_seq: std::sync::atomic::AtomicU64::new(0),
            messages: RwLock::new(Vec::new()),
            mail_refresh_failed_at: std::sync::atomic::AtomicU64::new(0),
            sessions: RwLock::new(Vec::new()),
            session_entries_written: std::sync::atomic::AtomicUsize::new(0),
            session_entries_deleted: std::sync::atomic::AtomicUsize::new(0),
            session_loaded: std::sync::atomic::AtomicBool::new(false),
            session_refresh_failed_at: std::sync::atomic::AtomicU64::new(0),
            write_fault: WriteFault::default(),
        })
    }

    /// How many session-entry documents have been written. Test-only.
    #[cfg(any(test, feature = "testing"))]
    pub fn session_entries_written(&self) -> usize {
        self.session_entries_written
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// How many session-entry documents have been deleted. Test-only.
    #[cfg(any(test, feature = "testing"))]
    pub fn session_entries_deleted(&self) -> usize {
        self.session_entries_deleted
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// **Fail the Nth call to `add_document` (0-indexed), instead of letting
    /// it reach tantivy.** Test-only — reached only from a test or the
    /// `testing` feature, never from production code. Checked from inside
    /// `write_message`, on the real write path, so a real caller's real
    /// staging-then-commit order runs under the injected failure.
    #[cfg(any(test, feature = "testing"))]
    pub fn fail_add_document_at(&self, n: usize) {
        *self
            .write_fault
            .fail_add_document_at
            .write()
            .expect("write fault poisoned") = Some(n);
    }

    /// **Fail the next `commit`, once.** Test-only, see
    /// [`fail_add_document_at`](Self::fail_add_document_at).
    #[cfg(any(test, feature = "testing"))]
    pub fn fail_next_commit(&self) {
        self.write_fault
            .fail_commit
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// **Fail the next `reload`, once.** Test-only, see
    /// [`fail_add_document_at`](Self::fail_add_document_at).
    #[cfg(any(test, feature = "testing"))]
    pub fn fail_next_reload(&self) {
        self.write_fault
            .fail_reload
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// Record that the board read behind this answer could not reach the store,
    /// so the mail half is a version behind. Cleared by the next board read that
    /// lands.
    pub fn mail_refresh_failed(&self) {
        let at = self
            .mark_seq
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            + 1;
        self.mail_refresh_failed_at
            .store(at, std::sync::atomic::Ordering::Release);
    }

    /// Record that the read behind this answer could not reach the sessions
    /// store, so the sessions half is serving whatever it last read.
    ///
    /// **Stamped in [`mark_seq`](Self::mark_seq), like the other two halves'
    /// own failure marks** — see [`ingest_sessions_changes`](Self::ingest_sessions_changes)
    /// for how that is what lets a reading already in flight survive a
    /// failure that lands after it, rather than being wiped out by a success
    /// that started before the failure and knows nothing of it.
    pub fn session_refresh_failed(&self) {
        let at = self
            .mark_seq
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            + 1;
        self.session_refresh_failed_at
            .store(at, std::sync::atomic::Ordering::Release);
    }

    /// Say that what the sessions store's runs read as has changed without a
    /// session write — see the `names_epoch` field.
    pub fn names_changed(&self) {
        self.names_epoch
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// Every decorator of this index shares the process writer.
    pub(crate) fn owner(&self) -> crate::writer::Writer {
        self.owner.clone()
    }

    /// The count [`names_changed`](Self::names_changed) advances.
    pub fn names_epoch(&self) -> u64 {
        self.names_epoch.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// **Where the mark sequence stands right now.** Take this BEFORE reading the
    /// store and hand it to the ingest that follows, so the ingest clears what
    /// its own reading covered and nothing newer.
    pub fn reading_begins(&self) -> ReadingPoint {
        ReadingPoint(self.mark_seq.load(std::sync::atomic::Ordering::Acquire))
    }

    /// Whether a whole-corpus refresh has failed and nothing has cleared it
    /// yet.
    ///
    /// **A caller about to skip a real read checks this first.** Only a real
    /// [`ingest_mail_changes`](Self::ingest_mail_changes) clears the mark, so
    /// skipping while one is on record would leave it stuck — every later answer
    /// reporting the mail half stale even after the store is reachable again and
    /// nothing has changed on it.
    pub(crate) fn mail_refresh_pending(&self) -> bool {
        self.mail_refresh_failed_at
            .load(std::sync::atomic::Ordering::Acquire)
            != 0
    }

    /// Whether the mail half has had a whole board read: until it has, a refresh
    /// makes the attempt again.
    pub(crate) fn mail_is_loaded(&self) -> bool {
        self.mail_loaded.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Whether the memory half holds every document of the State: until it does, a
    /// refresh makes the whole reading again.
    pub(crate) fn memory_is_loaded(&self) -> bool {
        self.memory_loaded
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// Say that a reading of the memory half failed, so it holds less than the State until a
    /// whole reading lands.
    pub(crate) fn memory_is_short(&self) {
        self.memory_loaded
            .store(false, std::sync::atomic::Ordering::Release);
    }

    /// Replace the whole **mail** half of the index from a board read — the
    /// boot path for messages, as [`take`](Self::take) is for the memory half.
    ///
    /// The two halves are replaced independently on purpose: they come from two
    /// stores, either one can be down while the other is fine, and a rebuild of
    /// one must never evict the other's hits.
    /// **Test-only, because it takes its own reading point.** A caller that
    /// has just read the board must take the point BEFORE that read and hand
    /// it to [`ingest_mail_changes`](Self::ingest_mail_changes); this one is
    /// handed its messages directly, so there is no read for a point to
    /// precede.
    #[cfg(test)]
    pub fn ingest_mail(&self, messages: &[Message]) -> Result<(), MemoryError> {
        let began = self.reading_begins();
        self.ingest_mail_changes(messages, began).map(|_| ())
    }

    /// Bring the mail half to what this board read says the board is, writing
    /// only where the two differ.
    ///
    /// A message the board read no longer carries leaves the index: removed by
    /// hand, or on a card that has become unreadable and so is absent from
    /// every board read. Both are the same absence and get the same answer.
    /// `began` is where the mark sequence stood **before** the board read that
    /// produced `messages` — see [`ReadingPoint`]. It is what lets this clear a
    /// failure it began after and leave one that happened while it was reading.
    ///
    /// **Assumes `messages` never carries one id twice, and does not check
    /// it.** It holds today because every real
    /// caller builds `messages` from one plain board read —
    /// `Mailboxes::scan_messages`, one row per message id — never from
    /// concatenating two reads.
    pub fn ingest_mail_changes(
        &self,
        messages: &[Message],
        began: ReadingPoint,
    ) -> Result<usize, MemoryError> {
        let (rewrite, evict) = {
            let mirror = self.messages.read().expect("mail mirror poisoned");
            changed_and_gone(
                &messages
                    .iter()
                    .map(|m| (m.id.as_str(), m))
                    .collect::<Vec<_>>(),
                &mirror
                    .iter()
                    .map(|m| (m.id.as_str(), m))
                    .collect::<Vec<_>>(),
            )
        };
        let changed = rewrite.len() + evict.len();

        if changed > 0 {
            let mut writer = self.writer.write().expect("index writer poisoned");
            for id in evict.iter().chain(rewrite.iter().map(|m| &m.id.0)) {
                writer.delete_term(Term::from_field_text(self.fields.message_id, id));
            }
            // **No staged operation outlives a failed ingest** — see
            // [`Self::rollback_on_err`]. A delete staged above, or a document
            // written by an earlier iteration of this same loop, is
            // uncommitted tantivy state sitting in the shared writer, and
            // the next commit from ANYWHERE, mail or memory, would otherwise
            // apply it alongside whatever that unrelated call actually
            // meant to write.
            for message in &rewrite {
                let wrote = self.write_message(&writer, message);
                Self::rollback_on_err(&mut writer, wrote)?;
            }
            // **Set before the commit, deliberately.** Whichever side of the
            // commit this lands on, a concurrent searcher can see one and not
            // the other — but the two orders are not equally wrong. Claiming
            // coverage a moment early costs an answer that says it searched mail
            // and returns nothing yet; claiming it a moment late is the one
            // shape the invariant forbids, an answer carrying message hits while
            // denying it searched any.
            self.mail_loaded
                .store(true, std::sync::atomic::Ordering::Release);
            self.commit_or_rollback(&mut writer)?;
            *self.messages.write().expect("mail mirror poisoned") = messages.to_vec();
            self.reload_reader(&writer)?;
        }
        // Again for the path that wrote nothing: the read still reached the
        // board, which is the only thing this flag reports.
        self.mail_loaded
            .store(true, std::sync::atomic::Ordering::Release);
        // The memory half's rule, on the other half's flag: this read clears a
        // failure it began after and leaves one that landed while it was in
        // flight. Exchanged against the value just read, so a failure arriving
        // in between is kept rather than overwritten.
        let failed_at = self
            .mail_refresh_failed_at
            .load(std::sync::atomic::Ordering::Acquire);
        if failed_at != 0 && failed_at <= began.0 {
            let _ = self.mail_refresh_failed_at.compare_exchange(
                failed_at,
                0,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            );
        }
        self.reload_if_owed()?;
        Ok(changed)
    }

    /// Re-index one message, replacing whatever was indexed under its id. What
    /// makes a posted message findable on the next call rather than after a
    /// restart — and what keeps a hit's `state` honest, since every verb that
    /// moves a message re-indexes it.
    ///
    /// **The mirror is written with the postings.** The mirror is
    /// what a later board read is compared against, so a message that reached
    /// the postings by this path and not the mirror is one the board can lose
    /// without the index noticing.
    pub fn ingest_message(&self, message: &Message) -> Result<(), MemoryError> {
        self.ingest_mail_batch(
            std::slice::from_ref(&message.id),
            std::slice::from_ref(message),
        )
    }

    /// Replace the named messages in one index commit. A partial read cannot clear
    /// a failure left by another batch; only a whole board read can do that.
    fn ingest_mail_batch(
        &self,
        ids: &[jojobot_domain::mailbox::MessageId],
        messages: &[Message],
    ) -> Result<(), MemoryError> {
        let mut writer = self.writer.write().expect("index writer poisoned");
        for id in ids {
            writer.delete_term(Term::from_field_text(self.fields.message_id, id.as_str()));
        }
        for message in messages {
            let wrote = self.write_message(&writer, message);
            Self::rollback_on_err(&mut writer, wrote)?;
        }
        // Before the commit, for the reason `ingest_mail` sets its flag early.
        self.mail_touched
            .store(true, std::sync::atomic::Ordering::Release);
        self.commit_or_rollback(&mut writer)?;

        let mut mirror = self.messages.write().expect("mail mirror poisoned");
        mirror.retain(|m| !ids.contains(&m.id));
        mirror.extend_from_slice(messages);
        drop(mirror);
        self.reload_reader(&writer)
    }

    /// One message as the index holds it. **Everything on the envelope is
    /// searchable**, not only the body: the box and the sender are how a reader
    /// asks "what did the pm box say about the kiln" in one query, and a subject
    /// is a title precisely so it can be found by.
    /// **The one fault check every write in the index shares** —
    /// `write_message`, [`Settling::put`] and `write_session_entry` all ask this
    /// before their own `add_document`, so the Nth call counted is the Nth
    /// document the index tries to add, whichever of the three is making
    /// it. Always inert outside a test that has armed it.
    fn should_fail_this_write(&self) -> bool {
        let called = self
            .write_fault
            .add_document_calls
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        *self
            .write_fault
            .fail_add_document_at
            .read()
            .expect("write fault poisoned")
            == Some(called)
    }

    /// **The one place every ingest rolls back.** If `result` is an error,
    /// the writer is rolled back to its last commit before the error is
    /// returned — so nothing this call staged before the failing write (a
    /// `delete_term`, a document an earlier iteration of its own loop
    /// already added) survives it to be picked up by a later, unrelated
    /// commit from anywhere else. `IndexWriter::rollback` replaces the
    /// writer in place (`*self = new_index_writer`), so the same instance
    /// stays usable for the caller's next real write.
    fn rollback_on_err<T>(
        writer: &mut IndexWriter,
        result: Result<T, MemoryError>,
    ) -> Result<T, MemoryError> {
        if result.is_err() {
            let _ = writer.rollback();
        }
        result
    }

    /// **The one place the reader is reloaded.** Every path that commits to the
    /// index calls it after the commit and before it answers, so a search made
    /// straight after a write finds what the write put there. The reader does not
    /// reload on its own (see [`FullTextIndex::over`]), so a path that commits
    /// and does not call this serves the index as it was.
    ///
    /// It takes the writer the caller holds: no commit can land while it runs, so a
    /// reload that succeeds shows every commit there is.
    fn reload_reader(&self, _held: &IndexWriter) -> Result<(), MemoryError> {
        let reloaded = if self
            .write_fault
            .fail_reload
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            Err(store_err("test fault: reload"))
        } else {
            self.reader.reload().map_err(store_err)
        };
        self.owes_a_reload
            .store(reloaded.is_err(), std::sync::atomic::Ordering::Release);
        reloaded
    }

    /// Show a commit whose reload failed, when there is one.
    fn reload_if_owed(&self) -> Result<(), MemoryError> {
        if !self
            .owes_a_reload
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Ok(());
        }
        self.reload_reader(&self.writer.write().expect("index writer poisoned"))
    }

    /// **The one place every ingest commits.** A commit that errors leaves
    /// its staged deletes and documents in the shared writer, so the writer
    /// is rolled back before the error returns — the same guarantee
    /// [`Self::rollback_on_err`] gives a staging error. The injected fault
    /// stands in for a failed `commit` and does NOT roll back itself, so a
    /// site that skipped this helper would leave its staging behind under
    /// test exactly as it would in production.
    fn commit_or_rollback(&self, writer: &mut IndexWriter) -> Result<(), MemoryError> {
        let committed = if self
            .write_fault
            .fail_commit
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            Err(store_err("test fault: commit"))
        } else {
            writer.commit().map(|_| ()).map_err(store_err)
        };
        Self::rollback_on_err(writer, committed)
    }

    fn write_message(&self, writer: &IndexWriter, message: &Message) -> Result<(), MemoryError> {
        if self.should_fail_this_write() {
            return Err(store_err("test fault: add_document"));
        }
        let f = &self.fields;
        writer
            .add_document(doc!(
                f.class => CLASS_MESSAGE,
                f.rank_priority => relevance::CURRENT,
                f.text => format!(
                    "{} {} {} {}",
                    message.subject.clone().unwrap_or_default(),
                    message.body,
                    message.sender,
                    message.mailbox,
                ),
                f.message_id => message.id.as_str(),
                f.mail_box => message.mailbox.as_str(),
                f.mail_sender => message.sender.as_str(),
                f.payload => payload_json(&Payload::Message { message: message.clone() })?,
            ))
            .map_err(store_err)?;
        Ok(())
    }

    /// Bring the **session** half of the index to what this read of the runs
    /// says, and return how many runs had to be written or evicted.
    ///
    /// Every bot's runs go in. **The scoping is at query time and nowhere
    /// else**: an index holding only the asker's runs would have to be rebuilt
    /// per caller, and the first bot to search would decide what the second one
    /// could find.
    ///
    /// **Incremental.** This half is refreshed before every answer, so an ingest that
    /// rewrote it wholesale would take the writer lock, commit the shared index
    /// and reload the reader once per search — work that grows with every run
    /// every bot has ever had rather than with what changed. When nothing
    /// moved, which is the ordinary case, no lock is taken and nothing is
    /// committed.
    ///
    /// The comparison is of two full readings, keyed by run: a run is rewritten
    /// when this reading and the mirror disagree about it, and evicted when the
    /// reading no longer holds it at all.
    ///
    /// **A rewritten run is not rewritten whole.** Which run changed is still
    /// decided by comparing the whole record — that is the detection cost, and
    /// it is unchanged here. What changed is what happens next: each of that
    /// run's own beats is compared against what it held before, by the beat's
    /// own id, so a run with one new beat writes one document rather than
    /// deleting and re-adding every beat it has ever had. A run evicted
    /// outright still goes by its own id — the whole run is gone, so nothing
    /// is left for a beat-level comparison to save.
    ///
    /// **Test-only, because it takes its own reading point.** A caller that
    /// has just read the sessions store must take the point BEFORE that read
    /// and hand it to
    /// [`ingest_sessions_changes`](Self::ingest_sessions_changes); this one is
    /// handed its sessions directly, so there is no read for a point to
    /// precede — [`ingest_mail`](Self::ingest_mail)'s own reason.
    #[cfg(test)]
    pub(crate) fn ingest_sessions(&self, sessions: &[RunDoc]) -> Result<usize, MemoryError> {
        let began = self.reading_begins();
        self.ingest_sessions_changes(sessions, began)
    }

    /// Bring the sessions half to what this read of the runs says, and return
    /// how many runs had to be written or evicted — [`ingest_sessions`]'s own
    /// work, given the [`ReadingPoint`] its caller took before reading the
    /// store, so a failure that lands while this reading is still in flight
    /// survives it rather than being cleared by a reading that never saw it.
    ///
    /// **Assumes `sessions` never carries one run id twice, and does not
    /// check it**: each session in
    /// `rewrite` diffs its own beats against the mirror independently, so two
    /// entries sharing a run id would each re-add every beat they hold,
    /// including one the other already added — a search test in this module
    /// builds exactly that batch by hand to prove the read-side dedupe
    /// survives it. It holds in production because every real caller builds
    /// `sessions` from one plain read of the store — `Sessions::all_sessions`,
    /// one row per run id — never from concatenating two reads.
    pub(crate) fn ingest_sessions_changes(
        &self,
        sessions: &[RunDoc],
        began: ReadingPoint,
    ) -> Result<usize, MemoryError> {
        use std::collections::{HashMap, HashSet};

        enum EntryChange {
            Add(RunEntry),
            Replace(RunEntry),
            Remove(String),
        }

        let (rewrite, evict, evicted_entry_counts, entry_changes) = {
            let mirror = self.sessions.read().expect("session mirror poisoned");
            let (rewrite, evict) = changed_and_gone(
                &sessions
                    .iter()
                    .map(|s| (s.id.0.as_str(), s))
                    .collect::<Vec<_>>(),
                &mirror
                    .iter()
                    .map(|s| (s.id.0.as_str(), s))
                    .collect::<Vec<_>>(),
            );
            let old_by_id: HashMap<&str, &RunDoc> =
                mirror.iter().map(|s| (s.id.0.as_str(), s)).collect();
            let evicted_entry_counts: Vec<usize> = evict
                .iter()
                .map(|id| old_by_id.get(id.as_str()).map_or(0, |s| s.entries.len()))
                .collect();
            let entry_changes: Vec<(RunDoc, Vec<EntryChange>)> = rewrite
                .iter()
                .map(|session| {
                    let old_entries: HashMap<&str, &RunEntry> = old_by_id
                        .get(session.id.0.as_str())
                        .map(|s| s.entries.iter().map(|e| (e.id.0.as_str(), e)).collect())
                        .unwrap_or_default();
                    let new_ids: HashSet<&str> =
                        session.entries.iter().map(|e| e.id.0.as_str()).collect();
                    // **A run that changed owner has every entry rewritten**:
                    // each entry's document carries its owner, so an entry that
                    // is unchanged as text still has to move with the run, or
                    // the renamed bot finds none of what it wrote.
                    let owner_moved = old_by_id
                        .get(session.id.0.as_str())
                        .is_some_and(|old| old.bot != session.bot);
                    let mut changes = Vec::new();
                    for entry in &session.entries {
                        match old_entries.get(entry.id.0.as_str()) {
                            Some(old) if **old == *entry && !owner_moved => {}
                            Some(_) => changes.push(EntryChange::Replace(entry.clone())),
                            None => changes.push(EntryChange::Add(entry.clone())),
                        }
                    }
                    for id in old_entries.keys() {
                        if !new_ids.contains(id) {
                            changes.push(EntryChange::Remove((*id).to_string()));
                        }
                    }
                    (session.clone(), changes)
                })
                .collect();
            (rewrite, evict, evicted_entry_counts, entry_changes)
        };
        let changed = rewrite.len() + evict.len();
        // **Set whether or not anything changed**, the mail half's own rule:
        // reaching the store is what this reports, and a read that
        // found nothing new still reached it.
        self.session_loaded
            .store(true, std::sync::atomic::Ordering::Release);
        // The mail half's own rule, on this half's flag: this reading
        // clears a failure it began after and leaves one that landed while it
        // was in flight. Exchanged against the value just read, so a failure
        // arriving in between is kept rather than overwritten.
        let failed_at = self
            .session_refresh_failed_at
            .load(std::sync::atomic::Ordering::Acquire);
        if failed_at != 0 && failed_at <= began.0 {
            let _ = self.session_refresh_failed_at.compare_exchange(
                failed_at,
                0,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            );
        }
        if changed == 0 {
            return Ok(0);
        }

        let mut writer = self.writer.write().expect("index writer poisoned");
        // **A whole run gone deletes by the run's own id**, the one term every
        // one of its beats carries — nothing survives a run's own eviction for
        // a beat-level comparison to save.
        for (id, held) in evict.iter().zip(evicted_entry_counts) {
            writer.delete_term(Term::from_field_text(self.fields.session_id, id));
            self.session_entries_deleted
                .fetch_add(held, std::sync::atomic::Ordering::AcqRel);
        }
        // **A changed run touches only the beats that moved**, by each beat's
        // own id — an unrelated sibling keeps the document it already has.
        for (session, changes) in &entry_changes {
            for change in changes {
                match change {
                    EntryChange::Add(entry) => {
                        let wrote = self.write_session_entry(&writer, session, entry);
                        Self::rollback_on_err(&mut writer, wrote)?;
                    }
                    EntryChange::Replace(entry) => {
                        writer.delete_term(Term::from_field_text(
                            self.fields.entry_id,
                            entry.id.0.as_str(),
                        ));
                        self.session_entries_deleted
                            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                        let wrote = self.write_session_entry(&writer, session, entry);
                        Self::rollback_on_err(&mut writer, wrote)?;
                    }
                    EntryChange::Remove(id) => {
                        writer.delete_term(Term::from_field_text(self.fields.entry_id, id));
                        self.session_entries_deleted
                            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                    }
                }
            }
        }
        self.commit_or_rollback(&mut writer)?;
        *self.sessions.write().expect("session mirror poisoned") = sessions.to_vec();
        self.reload_reader(&writer)?;
        Ok(changed)
    }

    /// **Bring the memory documents level with the State**, and hand back what `read` read:
    /// every thing when `whole`, else the things it names. A document that still reads as it
    /// did is left alone, and one the reading does not bring again leaves the index.
    ///
    /// **`read` runs with the writer held**, so of two readings the later one lands last and
    /// the index never ends behind the State it was read from. A half that is not loaded
    /// takes no part of it: the whole reading it is owed brings that part too.
    ///
    /// **Scoped to the memory classes.** Mail and runs share the index and come from
    /// their own halves.
    pub(crate) fn take(
        &self,
        whole: bool,
        read: impl FnOnce() -> Result<Vec<Taken>, MemoryError>,
    ) -> Result<Vec<Taken>, MemoryError> {
        use std::sync::atomic::Ordering::{Acquire, Release};
        let mut writer = self.writer.write().expect("index writer poisoned");
        if !whole && !self.memory_loaded.load(Acquire) {
            return Ok(Vec::new());
        }
        let taken = read()?;
        let f = &self.fields;
        let scope = if whole {
            [CLASS_ENTITY, CLASS_FACT, CLASS_PROSE]
                .map(|class| Term::from_field_text(f.class, class))
                .to_vec()
        } else {
            taken
                .iter()
                .map(|(doc, _)| Term::from_field_text(f.doc_id, &doc.doc_id))
                .collect()
        };
        let mut settling = Settling::begin(self, &mut writer, scope)?;
        for (doc, history) in &taken {
            self.put_doc(&mut settling, doc, history)?;
        }
        settling.finish()?;
        if whole {
            self.memory_loaded.store(true, Release);
        }
        Ok(taken)
    }

    /// Every tantivy document one scanned doc produces: the entity it is, each
    /// fact in its table, and its prose — three classes, one index.
    ///
    /// `history` carries this doc's facts' earlier wordings, when the caller
    /// fetched any — empty for a scan that skipped it (a hand-built fixture,
    /// most tests) or found none.
    fn put_doc(
        &self,
        settling: &mut Settling<'_>,
        scan: &DocScan,
        history: &FactHistoryTerms,
    ) -> Result<(), MemoryError> {
        let f = &self.fields;
        // Every name the doc's entity answers to, indexed as one string: the
        // nickname the user actually says has to find the thing, or the aliases
        // are a field nobody can reach.
        let owner_labels = scan
            .entity
            .as_ref()
            .map(|e| e.labels().join(" "))
            .unwrap_or_default();

        // **Out of the ordinary browse, mirroring `list_entities`'s own
        // default read.** An archived entity gets no ENTITY-class document,
        // so a query can never surface it — the same broad-door/direct-door
        // split its own field declares. Its facts are indexed regardless,
        // below: archiving is the SUBJECT's state, never a claim about it.
        if let Some(entity) = scan.entity.as_ref().filter(|e| e.browsable()) {
            let mut document = doc!(
                f.class => CLASS_ENTITY,
                f.rank_priority => relevance::CURRENT,
                f.text => format!("{} {} {}", entity.id, owner_labels, entity.kind),
                f.doc_id => scan.doc_id.clone(),
                f.kind => entity.kind.as_token(),
                f.payload => payload_json(&Payload::Entity(entity.id.clone()))?,
            );
            // **Every key this THING carries**, so a type filter is a clause
            // over things rather than a pass over a ranked page. A thing is
            // described a piece at a time, so the keys that answer a type are
            // spread across its rows and no one row's postings can stand in for
            // them.
            //
            // Taken from what the scan says the thing holds, never folded from
            // the rows beside it: a key the store has taken off the thing must
            // stop being a posting, and a row still carrying it does not say so.
            for key in scan.fields.keys() {
                document.add_text(f.meta_key, key.trim());
            }
            for form in std::iter::once(entity.id.as_str())
                .chain(entity.labels())
                .flat_map(name_forms)
            {
                document.add_text(f.name, form);
            }
            settling.put(document)?;
        }

        // The ids in this doc a retraction record takes back. A retraction is
        // homed with its target, and the address it carries names the home by
        // handle, which a rename moves — so only the local id is compared.
        let taken_back: HashSet<&str> = scan
            .facts
            .iter()
            .filter_map(Fact::retracts)
            .filter_map(|address| address.rsplit_once('#').map(|(_, local)| local))
            .collect();
        for fact in &scan.facts {
            // A fact carries the names of the entity whose page it sits on, so
            // asking by nickname reaches the claims and not only the entity
            // record. Only the home doc's labels: a fact about someone else,
            // written here, keeps their handle and not their nickname — the doc
            // does not know it, and looking it up would mean a global pass on
            // every write.
            //
            // **A section of a document carries its own words only.** The
            // document's name is on the document, which is found by it; a section
            // that holds nothing asked for is not a hit because it sits on a page
            // with that name.
            let subject_labels = if scan.entity.as_ref().is_some_and(|e| e.id == fact.subject)
                && !jojobot_domain::memory::entries::is_placed(fact)
            {
                owner_labels.as_str()
            } else {
                ""
            };
            let mut document = doc!(
                f.class => CLASS_FACT,
                f.rank_priority => relevance::fact_priority(fact),
                f.rank_recorded => relevance::day(fact, RankClock::RecordedAt),
                f.rank_happened => relevance::day(fact, RankClock::HappenedAt),
                f.text => format!(
                    "{} {} {} {}",
                    fact.content,
                    fact.details.clone().unwrap_or_default(),
                    fact.subject,
                    subject_labels
                ),
                f.doc_id => scan.doc_id.clone(),
                f.subject => fact.subject.to_string(),
                f.status => fact.status.as_token(),
                f.provenance => fact.provenance.as_token(),
                f.standing => fact.standing.as_token(),
                f.payload => payload_json(&Payload::Fact(fact.address()))?,
            );
            if fact.status == FactStatus::Archived && taken_back.contains(fact.id.as_str()) {
                document.add_text(f.retracted, "yes");
            }
            // **Only when there is one.** An empty field and an absent one are
            // the same to a query that never asks for `history_text`, and
            // writing one on every fact would cost every reindex for a field
            // most documents never carry anything in.
            if let Some(terms) = history.get(&fact.id) {
                document.add_text(f.history_text, terms);
            }
            // Home-doc membership counts alongside the subject column, exactly as
            // `recall` counts it: a row is reachable under the id its doc
            // declares, so a mistyped subject cell cannot hide a doc's own facts
            // from a subject filter for that doc's entity.
            if fact.home != fact.subject {
                document.add_text(f.subject, fact.home.as_str());
            }
            // A fact is filed under its SUBJECT's kind, not its home's: that is
            // what makes `kind=person` + an edge filter answer "which people".
            if let Some(kind) = fact.subject.kind() {
                document.add_text(f.kind, kind.as_token());
            }
            // **Every edge this fact draws**, its own and the ones its fields
            // point with. A field's link is a `connection`: the pointer is
            // real, and what the link MEANS is deliberately unrecorded rather
            // than guessed.
            //
            // The stored field-link metadata says whether a link exists. The key
            // supplies relation meaning and does not decide it.
            let linked = fact
                .linked()
                .into_iter()
                .map(|object| Edge::new(EdgeShape::Connection, object));
            for edge in fact.edge.iter().cloned().chain(linked) {
                document.add_text(f.edge_shape, edge.shape.as_token());
                document.add_text(f.edge_object, edge.object.as_str());
                document.add_text(
                    f.edge_pair,
                    format!("{}={}", edge.shape.as_token(), edge.object),
                );
            }
            // **Every key the record carries, so a type filter is a clause.**
            // A type is answered by the keys a record holds, and holding one is
            // the whole of the match — so the question the caller asks is
            // answerable from postings, and asking it here means the answer is
            // drawn from the whole corpus rather than from the page the limit
            // happened to buy.
            for key in fact.fields.keys() {
                document.add_text(f.meta_key, key.trim());
            }
            settling.put(document)?;
        }

        if let Some(entity) = scan.entity.as_ref()
            && !scan.prose.trim().is_empty()
        {
            let document = doc!(
                f.class => CLASS_PROSE,
                f.rank_priority => relevance::CURRENT,
                f.text => format!("{} {}", scan.title, scan.prose),
                f.doc_id => scan.doc_id.clone(),
                f.kind => entity.kind.as_token(),
                f.payload => payload_json(&Payload::Prose(entity.id.clone()))?,
            );
            settling.put(document)?;
        }
        Ok(())
    }

    /// The query's text, split the way the index split its own — via the index's
    /// tokenizer, so a query term and an indexed term are the same string.
    ///
    /// Deliberately **not** tantivy's `QueryParser`: our handles are `kind:slug`,
    /// and the parser reads `person:` as a field name and errors. Matching term
    /// by term also means no query syntax to escape and none to be surprised by.
    fn terms_of(&self, text: &str) -> Vec<String> {
        let Some(mut analyzer) = self.index.tokenizers().get(ANALYZER) else {
            return Vec::new();
        };
        let mut tokens = Vec::new();
        let mut stream = analyzer.token_stream(text);
        while stream.advance() {
            tokens.push(stream.token().text.clone());
        }
        tokens
    }

    /// **Most of the query's terms, not all of them** — one clause, so the
    /// looseness stays inside the text half and the filters beside it stay
    /// absolute.
    ///
    /// Every term had to appear. That is right for a phrase somebody quotes and
    /// wrong for the way a question is actually typed: a caller writing two
    /// words they half-remember got nothing at all, because no one document
    /// held both. **Nothing is worse than something ranked low** — the ranking
    /// already puts a document matching every term above one matching half.
    ///
    /// **A majority, rounded up**, so one term still means that term and two
    /// unrelated words do not pull in the whole corpus. ⚠️ **This is the other
    /// half of what makes matching approximate**, and it is why an answer says
    /// a miss is possible.
    fn text_clauses(&self, query: &SearchQuery) -> Vec<(Occur, Box<dyn Query>)> {
        let Some(text) = query.terms() else {
            return Vec::new();
        };
        let terms = self.terms_of(text);
        if terms.is_empty() {
            return Vec::new();
        }
        // 🚨 **A handle is an address, not a description, so it stays
        // strict.** `kind:slug` tokenizes to two terms and the KIND half is
        // shared by every entity of that kind — so a majority of two would let
        // a handle nobody holds match every person in the store. Measured: it
        // did, and the case below is what caught it.
        let wanted = if EntityId(text.trim().to_string()).kind().is_some() {
            terms.len()
        } else {
            terms.len().div_ceil(2)
        };
        let any_of: Vec<Box<dyn Query>> = terms
            .into_iter()
            .map(|term| self.term_in_text_or_history(&term, query.include_history))
            .collect();
        let q: Box<dyn Query> = Box::new(BooleanQuery::with_minimum_required_clauses(
            any_of.into_iter().map(|q| (Occur::Should, q)).collect(),
            wanted,
        ));
        vec![(Occur::Must, q)]
    }

    /// **One term's clause — the current wording alone, or widened to a
    /// fact's earlier wordings too.**
    ///
    /// The widening is an OR on the term, not a second pass: a document
    /// satisfies this one term by matching it in `text` OR in
    /// `history_text`, and the surrounding minimum-required-clauses count in
    /// [`text_clauses`](Self::text_clauses) is unaffected — this only
    /// changes where ONE term is allowed to be found, never how many have
    /// to be.
    fn term_in_text_or_history(&self, term: &str, include_history: bool) -> Box<dyn Query> {
        let current: Box<dyn Query> = Box::new(TermQuery::new(
            Term::from_field_text(self.fields.text, term),
            IndexRecordOption::WithFreqs,
        ));
        if !include_history {
            return current;
        }
        let historical: Box<dyn Query> = Box::new(TermQuery::new(
            Term::from_field_text(self.fields.history_text, term),
            IndexRecordOption::WithFreqs,
        ));
        Box::new(BooleanQuery::new(vec![
            (Occur::Should, current),
            (Occur::Should, historical),
        ]))
    }

    fn must_term(&self, field: Field, value: &str) -> (Occur, Box<dyn Query>) {
        let q: Box<dyn Query> = Box::new(TermQuery::new(
            Term::from_field_text(field, value),
            IndexRecordOption::Basic,
        ));
        (Occur::Must, q)
    }

    /// The clauses that select **facts**: the hit class, the status default
    /// (active only, unless a status was named), and every filter the caller gave.
    fn fact_clauses(&self, query: &SearchQuery) -> Vec<(Occur, Box<dyn Query>)> {
        let f = &self.fields;
        let mut clauses = self.text_clauses(query);
        clauses.push(self.must_term(f.class, CLASS_FACT));
        // **The default is the mailbox's, not the current truth's.** An
        // archived claim that was true once is in the answer, ranked below
        // every active one; one that was taken back as never true is left out.
        // `status: active` narrows to current truth and `status: archived`
        // reads every archived claim, the taken-back ones too.
        match query.status {
            Some(status) => clauses.push(self.must_term(f.status, status.as_token())),
            None => clauses.push((
                Occur::MustNot,
                Box::new(TermQuery::new(
                    Term::from_field_text(f.retracted, "yes"),
                    IndexRecordOption::Basic,
                )),
            )),
        }
        // **The review mark is defrag's bookkeeping**, left out unless asked for.
        // It is a clause, not a filter on the page, so the page is cut after the
        // mark is gone. The key is the one `is_review_mark` reads.
        if !query.include_review_marks {
            clauses.push((
                Occur::MustNot,
                Box::new(TermQuery::new(
                    Term::from_field_text(f.meta_key, jojobot_domain::memory::review::REVIEW_MARK),
                    IndexRecordOption::Basic,
                )),
            ));
            // So is the record of the release notes a bot was told.
            clauses.push((
                Occur::MustNot,
                Box::new(TermQuery::new(
                    Term::from_field_text(f.meta_key, jojobot_domain::memory::RELEASE_NOTES_TOLD),
                    IndexRecordOption::Basic,
                )),
            ));
        }
        if let Some(kind) = query.kind {
            clauses.push(self.must_term(f.kind, kind.as_token()));
        }
        if let Some(provenance) = query.provenance {
            clauses.push(self.must_term(f.provenance, provenance.as_token()));
        }
        if let Some(standing) = query.standing {
            clauses.push(self.must_term(f.standing, standing.as_token()));
        }
        if let Some(subject) = &query.subject {
            clauses.push(self.must_term(f.subject, subject.as_str()));
        }
        if let Some(edge) = &query.edge {
            // **The PAIR when a shape is named**, because the two halves are
            // independent fields and a fact can carry several edges: matching
            // them separately would answer "has a location edge, and separately
            // touches alpha" to a caller who asked "is located at alpha".
            match edge.shape {
                Some(shape) => clauses.push(self.must_term(
                    f.edge_pair,
                    &format!("{}={}", shape.as_token(), edge.object),
                )),
                None => clauses.push(self.must_term(f.edge_object, edge.object.as_str())),
            }
        }
        clauses
    }

    /// **The type filter, as a clause.** A thing answers a type by carrying at
    /// least one of its keys, so the clause is a disjunction over the key names
    /// and the index narrows to the things that answer before the depth cut
    /// ever applies. Filtering the ranked page instead would drop every answer
    /// that did not happen to rank in the top few — and for a type-only query
    /// nothing ranks, so which things survived would be an arbitrary tie-break
    /// reported as "nothing answers this type".
    ///
    /// **The strict question selects on every key.** A thing fits a type only
    /// if it carries all of them, so the clause is a conjunction and the depth
    /// cut keeps the best of the things that can fit rather than the best of
    /// everything carrying one key. What the clause cannot see is a key held
    /// with a value of the wrong kind; [`whole`] still drops those after the
    /// cut.
    fn type_clause(&self, declared: &DeclaredType, strictly: bool) -> (Occur, Box<dyn Query>) {
        let occur = if strictly { Occur::Must } else { Occur::Should };
        let keys: Vec<(Occur, Box<dyn Query>)> = declared
            .fields
            .iter()
            .map(|field| {
                let q: Box<dyn Query> = Box::new(TermQuery::new(
                    Term::from_field_text(self.fields.meta_key, field.key.trim()),
                    IndexRecordOption::Basic,
                ));
                (occur, q)
            })
            .collect();
        (Occur::Must, Box::new(BooleanQuery::new(keys)))
    }

    /// **The messages a caller reads, asked for by box and by author**, from the
    /// domain's one rule ([`VisibleBoxes::mail_scope`]). The terms number the
    /// boxes, not the messages; this decides nothing about who reads what.
    /// `None` when the caller reads no mail at all.
    fn mail_clause(&self, query: &SearchQuery) -> Option<Box<dyn Query>> {
        let f = &self.fields;
        let term = |field: Field, value: &str| -> Box<dyn Query> {
            Box::new(TermQuery::new(
                Term::from_field_text(field, value),
                IndexRecordOption::Basic,
            ))
        };
        let mut clauses = vec![self.must_term(f.class, CLASS_MESSAGE)];
        match query.mail_visibility.mail_scope() {
            MailScope::EveryBoxBut(receipts_only) => {
                clauses.extend(
                    receipts_only
                        .iter()
                        .map(|name| (Occur::MustNot, term(f.mail_box, name.as_str()))),
                );
            }
            MailScope::Boxes {
                read,
                author,
                author_boxes,
            } => {
                let mut admitted: Vec<(Occur, Box<dyn Query>)> = read
                    .iter()
                    .map(|name| (Occur::Should, term(f.mail_box, name.as_str())))
                    .collect();
                if let Some(author) = author.filter(|_| !author_boxes.is_empty()) {
                    let boxes = author_boxes
                        .iter()
                        .map(|name| (Occur::Should, term(f.mail_box, name.as_str())))
                        .collect();
                    admitted.push((
                        Occur::Should,
                        Box::new(BooleanQuery::new(vec![
                            (Occur::Must, term(f.mail_sender, &author)),
                            (Occur::Must, Box::new(BooleanQuery::new(boxes))),
                        ])),
                    ));
                }
                if admitted.is_empty() {
                    return None;
                }
                clauses.push((Occur::Must, Box::new(BooleanQuery::new(admitted))));
            }
        }
        Some(Box::new(BooleanQuery::new(clauses)))
    }

    /// The clauses that select **entities, prose and messages**. Run as a second
    /// query rather than folded into the first: a fact-only filter (a status, an
    /// edge) would otherwise exclude every non-fact hit as a side effect of the
    /// `MUST` it adds, which is not the same thing as the caller asking for facts.
    fn other_clauses(&self, query: &SearchQuery) -> Vec<(Occur, Box<dyn Query>)> {
        let f = &self.fields;
        let mut clauses = self.text_clauses(query);
        // A message is admitted by the domain predicate before counting and
        // ranking. The existing mirror avoids a second store read or a copied
        // sender-or-box rule in this query builder.
        let mut classes: Vec<(Occur, Box<dyn Query>)> = [CLASS_ENTITY, CLASS_PROSE]
            .into_iter()
            .map(|class| {
                let q: Box<dyn Query> = Box::new(TermQuery::new(
                    Term::from_field_text(f.class, class),
                    IndexRecordOption::Basic,
                ));
                (Occur::Should, q)
            })
            .collect();
        if query.include_mail
            && let Some(messages) = self.mail_clause(query)
        {
            classes.push((Occur::Should, messages));
        }
        // **Sessions come in only for a caller that says who it is, and only
        // that caller's own.** The owner term is MUST *inside* this class's
        // clause rather than beside it: a global one would demand an owner of
        // entities and prose, which carry none, and quietly empty the answer.
        //
        // No `asked_by` means no session hit — not every session. A caller
        // with no identity is not everybody.
        if let Some(asker) = query.asked_by.as_ref() {
            let mine: Box<dyn Query> = Box::new(BooleanQuery::new(vec![
                (
                    Occur::Must,
                    Box::new(TermQuery::new(
                        Term::from_field_text(f.class, CLASS_SESSION),
                        IndexRecordOption::Basic,
                    )) as Box<dyn Query>,
                ),
                (
                    Occur::Must,
                    Box::new(TermQuery::new(
                        Term::from_field_text(f.owner, &asker.to_string()),
                        IndexRecordOption::Basic,
                    )) as Box<dyn Query>,
                ),
            ]));
            classes.push((Occur::Should, mine));
        }
        clauses.push((Occur::Must, Box::new(BooleanQuery::new(classes))));
        if let Some(kind) = query.kind {
            // Prose in a doc that is nobody's entity has no kind, so a kind
            // filter excludes it — asking for one kind is asking about entities.
            clauses.push(self.must_term(f.kind, kind.as_token()));
        }
        // **A type narrows this half**, because a type is answered by a thing.
        // Prose and messages carry no keys, so the same clause that selects the
        // things that answer excludes them — which is the honest answer to "is
        // a message one of my services".
        if let Some((declared, strictly)) = query.typed() {
            clauses.push(self.type_clause(declared, strictly));
        }
        clauses
    }

    /// **The things that may wear the name the query gives**, by the forms of it. Whether one
    /// does is [`named_outright`]'s to say. An archived thing has no entity document, so it is
    /// out of a search by this path as it is by the other.
    fn bearing_the_name(&self, query: &SearchQuery) -> Result<Vec<EntityId>, MemoryError> {
        // A fact-only filter says the caller wants facts; pinning an entity into
        // that answer would be noise.
        let Some(text) = query.terms().filter(|_| !query.is_fact_scoped()) else {
            return Ok(Vec::new());
        };
        let forms = name_forms(text).map(|form| Term::from_field_text(self.fields.name, &form));
        let searcher = self.reader.searcher();
        searcher
            .search(
                &tantivy::query::TermSetQuery::new(forms),
                &tantivy::collector::DocSetCollector,
            )
            .map_err(store_err)?
            .into_iter()
            .map(|at| match self.payload_at(&searcher, at)? {
                Payload::Entity(handle) => Ok(handle),
                other => Err(store_err(format!("a name on another class: {other:?}"))),
            })
            .collect()
    }

    fn payload_at(
        &self,
        searcher: &tantivy::Searcher,
        at: tantivy::DocAddress,
    ) -> Result<Payload, MemoryError> {
        let document: TantivyDocument = searcher.doc(at).map_err(store_err)?;
        let raw = document
            .get_first(self.fields.payload)
            .and_then(|value| value.as_str())
            .ok_or_else(|| store_err("a document with no payload"))?;
        serde_json::from_str(raw).map_err(|e| store_err(format!("indexed payload: {e}")))
    }
}

/// **The forms two names are compared in**, as the write guard compares them: the words as
/// written, the slug of a handle, the folded name and the handle that name would be given.
fn name_forms(name: &str) -> impl Iterator<Item = String> + use<> {
    let folded = guard::normalize_name(name);
    [
        name.to_string(),
        EntityId(name.to_string()).slug().to_string(),
        guard::slugify(&folded),
        folded,
    ]
    .into_iter()
    .filter(|form| !form.is_empty())
}

/// **The candidates the query names outright**, screened by the **write guard's** matcher, so
/// "close enough to be the same thing" means one thing in this system, not two. Strongest
/// match first. Only a real naming counts: a typo'd name inside a longer query is a text
/// match, not a claim about identity.
fn named_outright(state: &State, query: &SearchQuery, candidates: &[EntityId]) -> Vec<EntityId> {
    let Some(text) = query.terms() else {
        return Vec::new();
    };
    let rows: Vec<Entity> = candidates
        .iter()
        .filter_map(|handle| state.entity(handle))
        .filter(Entity::browsable)
        .collect();
    guard::screen(&EntityId(text.to_string()), &[text], &rows)
        .into_iter()
        .filter(|m| {
            matches!(
                m.reason,
                MatchReason::ExactHandle | MatchReason::SameName | MatchReason::SameNameOtherKind
            )
        })
        .filter(|m| query.kind.is_none_or(|k| k == m.kind))
        .map(|m| m.handle)
        .collect()
}

/// **Documents on their way in under one scope**, each written only when the index does not
/// already hold it as it reads now. Ending without [`finish`](Settling::finish) takes back
/// what was staged, so nothing a failed ingest left is in a later commit.
struct Settling<'a> {
    index: &'a FullTextIndex,
    writer: &'a mut IndexWriter,
    /// The fingerprints the index holds under the scope that nothing has brought again.
    held: HashSet<u64>,
    staged: bool,
}

impl<'a> Settling<'a> {
    fn begin(
        index: &'a FullTextIndex,
        writer: &'a mut IndexWriter,
        scope: Vec<Term>,
    ) -> Result<Self, MemoryError> {
        // What is compared against is what the reader shows, so it shows every commit first.
        index.reload_reader(writer)?;
        let searcher = index.reader.searcher();
        let stamps = searcher
            .segment_readers()
            .iter()
            .map(|segment| segment.fast_fields().u64("stamp"))
            .collect::<Result<Vec<_>, _>>()
            .map_err(store_err)?;
        let held = searcher
            .search(
                &tantivy::query::TermSetQuery::new(scope),
                &tantivy::collector::DocSetCollector,
            )
            .map_err(store_err)?
            .into_iter()
            .filter_map(|at| stamps[at.segment_ord as usize].first(at.doc_id))
            .collect();
        Ok(Settling {
            index,
            writer,
            held,
            staged: false,
        })
    }

    fn put(&mut self, mut document: TantivyDocument) -> Result<(), MemoryError> {
        let stamp = stamp_of(&document);
        if self.held.remove(&stamp) {
            return Ok(());
        }
        document.add_u64(self.index.fields.stamp, stamp);
        self.staged = true;
        if self.index.should_fail_this_write() {
            return Err(store_err("test fault: add_document"));
        }
        self.writer.add_document(document).map_err(store_err)?;
        #[cfg(test)]
        self.index
            .documents_written
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    fn finish(mut self) -> Result<(), MemoryError> {
        for gone in std::mem::take(&mut self.held) {
            self.staged = true;
            self.writer
                .delete_term(Term::from_field_u64(self.index.fields.stamp, gone));
        }
        if std::mem::take(&mut self.staged) {
            self.index.commit_or_rollback(self.writer)?;
            self.index.reload_reader(self.writer)?;
        }
        Ok(())
    }
}

impl Drop for Settling<'_> {
    fn drop(&mut self) {
        if self.staged {
            let _ = self.writer.rollback();
        }
    }
}

/// **A fingerprint of every term and value a document carries**, its payload included, so
/// two documents share one only when they are the same document.
fn stamp_of(document: &TantivyDocument) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    for (field, value) in document.field_values() {
        field.field_id().hash(&mut hasher);
        value.as_str().hash(&mut hasher);
        value.as_u64().hash(&mut hasher);
    }
    hasher.finish()
}

/// **An entity hit, as the State holds the thing now.** `None` for a thing no longer served
/// under the handle, and for one that does not answer the type asked.
///
/// The type is asked of what the thing holds, never of what it was declared to be. A thing
/// carrying none of its keys is no match. One carrying some is kept and says which it lacks,
/// unless the strict question was asked: hiding partial matches would hide exactly the
/// things worth finding.
fn entity_hit(
    state: &State,
    handle: &EntityId,
    query: &SearchQuery,
) -> Result<Option<Hit>, MemoryError> {
    // A thing is read from its row and what it holds, so its claims are not walked. A
    // handle a merge took is served as the forwarding page it keeps.
    let (entity, doc_id, fields) = match state.entity(handle).zip(state.resolve(&handle.0)) {
        Some((entity, object)) => (entity, object.0.clone(), Reads::fields_from(state, handle)?),
        None => {
            let Some(page) = Reads::page_from(state, handle)? else {
                return Ok(None);
            };
            let Some(entity) = page.entity else {
                return Ok(None);
            };
            (entity, page.doc_id, page.fields)
        }
    };
    let answers = query.typed().map(|(declared, strictly)| {
        declared
            .matched_by(&fields)
            .filter(|found| !strictly || found.complete())
    });
    if matches!(answers, Some(None)) {
        return Ok(None);
    }
    Ok(Some(Hit::Entity {
        edges: links(state, handle, query),
        entity,
        doc_id,
        answers: answers.flatten().map(Box::new),
    }))
}

/// The edges the claims of a thing draw, for a query that asked for them.
fn links(state: &State, handle: &EntityId, query: &SearchQuery) -> Vec<Edge> {
    if query.include_links {
        state.edges_drawn_by(handle)
    } else {
        Vec::new()
    }
}

/// **A claim hit, as the State holds the claim now**, with what became of the claim it was
/// worked out from and the claim that took its place. `None` for an address no claim is
/// served at.
fn fact_hit(state: &State, address: &FactAddress) -> Result<Option<Hit>, MemoryError> {
    let Some(fact) = Reads::claim_from(state, address)? else {
        return Ok(None);
    };
    let home = state.entity(&fact.home).as_ref().map_or_else(
        || EntityRef::unresolved(fact.home.clone()),
        EntityRef::resolved,
    );
    // ⚠️ **A source the State does not hold is `Unreadable` and never `Stands`**: vouching
    // for a record nobody read is the one thing this marker exists to stop.
    let source = fact.derived_from.as_ref().map(|source| {
        state
            .claim_at(&source.to_string())
            .and_then(|at| state.record(&at.record))
            .map_or(SourceStanding::Unreadable, |held| match held.claim.status {
                FactStatus::Archived => SourceStanding::Archived,
                FactStatus::Active => SourceStanding::Stands,
            })
    });
    // An active claim that names it before an archived one. An active claim was not replaced.
    let superseded_by = match fact.status {
        FactStatus::Active => None,
        FactStatus::Archived => state
            .built_on(address)
            .iter()
            .max_by_key(|later| later.status == FactStatus::Active)
            .map(Fact::address),
    };
    Ok(Some(Hit::Fact {
        subject: home.clone(),
        home,
        source,
        superseded_by,
        fact: Box::new(fact),
    }))
}

/// The projection's own reads.
///
/// **Deliberately not the [`Search`] port.** The port promises an answer backed
/// by a scan taken for it, and this type holds no store to take one from — only
/// [`Retrieval`] does, which is why the port lives there and holds one
/// [`Refresh`] half per store. Leaving these as the index's own methods makes
/// that a compile error rather than a convention: nothing can be wired to the
/// bare projection and quietly serve whatever it last saw.
impl FullTextIndex {
    /// A failed board read or a failed re-read after publication leaves mail
    /// stale. A later partial update cannot account for the missed messages.
    pub fn mail_coverage(&self) -> Coverage {
        use std::sync::atomic::Ordering::Acquire;
        match (
            self.mail_loaded.load(Acquire),
            self.mail_touched.load(Acquire),
        ) {
            (true, _) if self.mail_refresh_failed_at.load(Acquire) != 0 => {
                Coverage::Partial(Behind::Stale)
            }
            (true, _) => Coverage::Loaded,
            (false, true) => Coverage::Partial(Behind::Unscanned),
            (false, false) => Coverage::Unread,
        }
    }

    /// The mail half's question, asked of the memory half. A search refuses when this half
    /// cannot be brought level with the State, so it is whole or it is not read.
    pub fn memory_coverage(&self) -> Coverage {
        if !self.memory_is_loaded() {
            return Coverage::Unread;
        }
        // **A log whose last commit has an unknown outcome** may hold what the State does
        // not, and the State answers every read (rule 130).
        if self.owner.behind() {
            return Coverage::Partial(Behind::Unsettled);
        }
        Coverage::Loaded
    }

    /// The sessions half's question, asked the simpler way: this half has
    /// only one route in and one route behind, so there is no `touched` case
    /// to fold in the way [`mail_coverage`](Self::mail_coverage) has one.
    pub fn session_coverage(&self) -> Coverage {
        use std::sync::atomic::Ordering::Acquire;
        match (
            self.session_loaded.load(Acquire),
            self.session_refresh_failed_at.load(Acquire) != 0,
        ) {
            (false, _) => Coverage::Unread,
            (true, true) => Coverage::Partial(Behind::Stale),
            (true, false) => Coverage::Loaded,
        }
    }
}

impl FullTextIndex {
    /// **The hit a ranked document stands for, as the State holds it now.** `None` for a thing
    /// the State no longer serves there, which is a write between the State and the index,
    /// and for one that does not answer the type the query named.
    fn hit(
        &self,
        state: &State,
        payload: Payload,
        query: &SearchQuery,
        terms: &[String],
    ) -> Result<Option<Hit>, MemoryError> {
        Ok(match payload {
            Payload::Entity(handle) => entity_hit(state, &handle, query)?,
            // A claim, a page, a message and a beat are not things and answer no type.
            _ if query.typed().is_some() => None,
            Payload::Fact(address) => fact_hit(state, &address)?,
            Payload::Prose(handle) => Reads::page_from(state, &handle)?.map(|page| Hit::Prose {
                edges: links(state, &handle, query),
                snippet: self.snippet(&page.prose, terms),
                entity: page.entity,
                doc_id: page.doc_id,
                title: page.title,
            }),
            // Nothing to resolve: a message's surroundings are its own envelope,
            // which it already carries. Mail draws no edges and names no
            // entities — the contexts stay apart everywhere but in this list.
            Payload::Message { message } => Some(Hit::Message {
                snippet: self.snippet(&message.body, terms),
                message,
            }),
            // A run's own beat. Like mail it resolves nothing: what surrounds
            // it is its own run, which it carries.
            Payload::Session {
                session,
                bot,
                working_on,
                text,
            } => Some(Hit::Session {
                snippet: self.snippet(&text, terms),
                session,
                bot,
                working_on,
            }),
        })
    }
}

/// **Which thing a hit is about** — its class and what names it, and nothing
/// that was computed for this answer.
///
/// What makes two hits the same hit is that they name the same thing, not that
/// every field on them agrees: the type answer is written onto a hit after it
/// was built, so two copies of one entity can differ in it while still being
/// one entity. The class is in the key because the addresses are drawn from
/// different spaces — a doc id and a handle are free to collide, and two hits
/// of different classes are never the same hit.
///
/// Identity is separate from the collector's positional sort key: a run's id
/// alone cannot tell its beats apart.
fn identity(hit: &Hit) -> (&'static str, String) {
    match hit {
        Hit::Entity { entity, .. } => (CLASS_ENTITY, entity.id.to_string()),
        Hit::Fact { fact, .. } => (CLASS_FACT, fact.address().to_string()),
        Hit::Prose { doc_id, .. } => (CLASS_PROSE, doc_id.clone()),
        Hit::Message { message, .. } => {
            (CLASS_MESSAGE, format!("{}/{}", message.mailbox, message.id))
        }
        // **A beat has no address of its own** — the id on it names the run,
        // and a run is many beats — so what tells two apart is what they say.
        // Keying on the run alone made a whole chronology read as one line.
        Hit::Session {
            session,
            bot,
            snippet,
            ..
        } => (CLASS_SESSION, format!("{bot}/{}/{snippet}", session.0)),
    }
}

/// **The one analyzer, named once.** Indexing and querying both read it by this
/// name: a document written under one analyzer and asked for under another
/// matches nothing, and nothing would report the mismatch.
///
/// It stems, so a question in the singular finds a claim in the plural. **That
/// makes matching approximate rather than exact, which is why an answer says a
/// miss is possible** — an empty answer must not read as *nobody ever said
/// this*.
const ANALYZER: &str = "jojobot";

fn payload_json(payload: &Payload) -> Result<String, MemoryError> {
    serde_json::to_string(payload).map_err(|e| MemoryError::Store(format!("indexing payload: {e}")))
}

fn store_err(e: impl std::fmt::Display) -> MemoryError {
    MemoryError::Store(format!("search index: {e}"))
}

/// The [`Search`] port: the index, and every half that can refresh itself.
///
/// **The port lives here rather than on either decorator**, because an answer
/// spans both halves and neither decorator can reach the other's store. Putting
/// it on the Memory decorator and handing that a mailbox store would be the
/// wrong object holding a second store to make a port reachable; putting the
/// refresh in the caller would move the port's own promise out of the port.
pub struct Retrieval {
    index: Arc<FullTextIndex>,
    halves: Vec<Arc<dyn Refresh>>,
}

impl Retrieval {
    /// The port over an index, refreshed by each half before it answers.
    pub fn new(index: Arc<FullTextIndex>, halves: Vec<Arc<dyn Refresh>>) -> Self {
        Retrieval { index, halves }
    }
}

#[async_trait]
impl Search for Retrieval {
    fn excerpt(&self, fact: &Fact, query: &str) -> String {
        self.index.fact_excerpt(fact, query)
    }
    /// **Refresh every half, then answer.** A memory half that cannot be read whole refuses
    /// the search: an answer over part of it would read as "nothing says that".
    async fn search_page(&self, query: &SearchQuery) -> Result<RankedPage, MemoryError> {
        for half in &self.halves {
            half.refresh().await?;
        }
        self.index.search_page(query)
    }

    fn mail_coverage(&self) -> Coverage {
        self.index.mail_coverage()
    }

    fn memory_coverage(&self) -> Coverage {
        self.index.memory_coverage()
    }

    fn session_coverage(&self) -> Coverage {
        self.index.session_coverage()
    }
}

/// **Search one store through the real port**, for tests that hold only the
/// Memory decorator.
///
/// The decorator is not the port and must not become one: a search spans both
/// halves of the index, and a port over the memory half alone would answer
/// without ever refreshing mail. So a test that wants to search builds the
/// [`Retrieval`] a caller builds, rather than calling a method the production
/// path does not have.
#[cfg(test)]
#[async_trait]
pub(crate) trait SearchViaPort {
    async fn search_via_port(&self, query: &SearchQuery) -> Result<Vec<Hit>, MemoryError>;

    /// **The coverage the port reports, not the coverage the projection holds.**
    /// [`Retrieval`] is the object `main.rs` hands the MCP layer, so an
    /// assertion that reads [`FullTextIndex::memory_coverage`] straight off the
    /// projection holds identically on a port that answers something else
    /// entirely. The word a caller acts on is this one.
    fn memory_coverage_via_port(&self) -> Coverage;
}

#[cfg(test)]
#[async_trait]
impl SearchViaPort for Arc<IndexedMemory> {
    async fn search_via_port(&self, query: &SearchQuery) -> Result<Vec<Hit>, MemoryError> {
        Retrieval::new(self.index(), vec![self.clone()])
            .search(query)
            .await
    }

    fn memory_coverage_via_port(&self) -> Coverage {
        Retrieval::new(self.index(), vec![self.clone()]).memory_coverage()
    }
}

#[cfg(test)]
mod mail_fixtures;
#[cfg(test)]
mod mail_state;
#[cfg(test)]
mod reload_tests;
#[cfg(test)]
mod runs_state_tests;
#[cfg(test)]
mod scope_tests;
#[cfg(test)]
mod subscription_tests;
#[cfg(test)]
mod tests;
