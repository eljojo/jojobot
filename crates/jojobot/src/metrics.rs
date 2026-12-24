//! **The numbers a scraper reads**, served on a listener of their own.
//!
//! The main listener sits behind the public proxy, so a route there would be
//! reachable from outside. These numbers are bound to a second address that the
//! operator turns on (`JOJOBOT_METRICS_BIND`), and the main router has no
//! `/metrics` route at all.
//!
//! **Every label value comes from a closed set**: a route's template, a verb the
//! router serves, a word a call ends with, a kind, a bot's box name, an app's
//! name, a status code, the name of a read. Never a handle of a stored thing, a
//! message id, a session id or text a caller sent, so the series stay bounded
//! and no life data reaches the scraper.
//!
//! What it counts is kept in memory or read when scraped. A scrape writes
//! nothing to the store; a gauge that needs a store read reads it once, with a
//! timeout, and a read that fails or runs out of time is a metric saying so.

use jojobot_adapters::observe::SEAM_LOCK_HISTOGRAMS;
use jojobot_domain::log::mail::Mail;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{MatchedPath, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use prometheus_client::encoding::EncodeLabelSet;
use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::gauge::Gauge;
use prometheus_client::metrics::histogram::{Histogram, exponential_buckets};
use prometheus_client::metrics::info::Info;
use prometheus_client::registry::Registry;

use jojobot_domain::app::AppPrincipal;
use jojobot_domain::mailbox::{Mailbox, MailboxName};
use jojobot_domain::memory::{EntityId, kinds};
use jojobot_domain::session::SessionState;
use jojobot_mcp::observe::{CallEnd, CallObserver};

/// The one path the metrics listener serves.
pub const PATH: &str = "/metrics";

/// **How long a scrape waits for one store read.** A scraper times out on its
/// own clock, and a scrape that hangs on the store would read as jojobot being
/// down when only one gauge is.
const READ_TIMEOUT: Duration = Duration::from_secs(2);

/// The text format the encoder writes, which Prometheus and VictoriaMetrics
/// both read.
const CONTENT_TYPE: &str = "application/openmetrics-text; version=1.0.0; charset=utf-8";

/// **The label a route carries when the router matched none.** Such a path is
/// text a caller chose.
const UNMATCHED: &str = "unmatched";

/// **The box name a person's box is counted under.** A person's box is named
/// for the person, and a person's name never reaches the scraper.
const PERSON_BOX: &str = "operator";

/// **The label of everything a caller made**: a kind a caller declared, or the
/// box of a bot a caller created. Their names are text a caller chose, and a
/// label per name would grow with every one.
const OTHER: &str = "other";

/// **How often a scrape reads the store for its gauges.** A scraper that asks
/// more often is answered with the gauges of the last read, so no scrape
/// interval can drive the store harder than this.
const REFRESH_EVERY: Duration = Duration::from_secs(30);

/// RSS is the resident-page column of this process's statm, in bytes.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn resident_bytes() -> Option<u64> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages = statm.split_whitespace().nth(1)?.parse::<u64>().ok()?;
    // SAFETY: sysconf reads the process's fixed page-size setting.
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    (size > 0).then(|| pages.saturating_mul(size as u64))
}

/// **What the allocator holds, as its own statistics say it**, read by the binary that
/// installs the allocator and handed to the registry. `None` when the allocator cannot
/// answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllocatorBytes {
    /// Bytes the program has allocated and not freed (jemalloc's `stats.allocated`).
    pub allocated: u64,
    /// Bytes in the pages the allocator holds resident (jemalloc's `stats.resident`),
    /// which count the free space inside them.
    pub resident: u64,
}

/// A reader of the allocator's statistics. A scrape calls it once, under the scrape lock.
/// jemalloc's reader advances the statistics epoch, which merges every arena's counters: a
/// global operation, cheap beside the store reads of the same scrape and not free.
pub type AllocatorReader = fn() -> Option<AllocatorBytes>;

/// The kind a thing is counted under: its own when the build ships it.
fn kind_label(token: &str) -> String {
    if kinds::SHIPPED.contains(&token) {
        token.to_string()
    } else {
        OTHER.to_string()
    }
}

/// The box a box's mail is counted under: a shipped bot's own name, the
/// operator's for a person's box, and [`OTHER`] for the rest.
fn box_label(held: &Mailbox) -> String {
    if held.is_private() {
        PERSON_BOX.to_string()
    } else if let Some((handle, _)) = jojobot_mcp::seed::SHIPPED_BOTS
        .iter()
        .find(|(handle, _)| held.owner.as_str() == *handle)
    {
        MailboxName::named_for(&EntityId((*handle).to_string())).0
    } else {
        OTHER.to_string()
    }
}

/// The reads a scrape makes, each named on [`READ_OK`]'s label.
const READ_SESSIONS: &str = "sessions";
const READ_MAIL: &str = "mail";
const READ_THINGS: &str = "things";
const READ_PAYLOAD: &str = "payload";
const READ_ALLOCATOR: &str = "allocator";

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct RouteStatus {
    route: String,
    status: String,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct Route {
    route: String,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct VerbEnd {
    verb: String,
    outcome: &'static str,
    refusal_code: String,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct Verb {
    verb: String,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct RecallShape {
    shape: &'static str,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct StoreEnd {
    rail: &'static str,
    operation: &'static str,
    outcome: &'static str,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct AppStatus {
    app: String,
    status: String,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct BoxState {
    mailbox: String,
    state: &'static str,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct Kind {
    kind: String,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct SnapshotSkip {
    reason: &'static str,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct Read {
    read: &'static str,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct Build {
    version: &'static str,
    build: &'static str,
}

/// The name of the gauge that says whether a scrape's read answered.
const READ_OK: &str = "jojobot_scrape_read_ok";

fn latency() -> Histogram {
    // 1 ms to about 33 s: a read answered from memory sits at the bottom, and a
    // write that waits on the store sits in the middle.
    Histogram::new(latency_edges())
}

fn latency_edges() -> impl Iterator<Item = f64> {
    exponential_buckets(0.001, 2.0, 16)
}

/// **The latency edges and one more at 0.1 s**, the target a tool call is held to (rule
/// 767), so the share of calls under it is one bucket. The other edges stay as they were,
/// and a series recorded before this edge compares with one recorded after it.
fn call_latency() -> Histogram {
    let mut edges: Vec<f64> = latency_edges().chain([0.1]).collect();
    // The histogram counts a value at the first edge that holds it, so the edges ascend.
    edges.sort_by(f64::total_cmp);
    Histogram::new(edges)
}

/// **What this process counts**, and the registry the scrape encodes.
pub struct Metrics {
    registry: Registry,
    started: Instant,
    http_requests: Family<RouteStatus, Counter>,
    http_duration: Family<Route, Histogram, fn() -> Histogram>,
    calls: Family<VerbEnd, Counter>,
    call_duration: Family<Verb, Histogram, fn() -> Histogram>,
    recall_duration: Family<RecallShape, Histogram, fn() -> Histogram>,
    store_errors: Family<StoreEnd, Counter>,
    store_duration: Family<StoreEnd, Histogram, fn() -> Histogram>,
    app_writes: Family<AppStatus, Counter>,
    uptime: Gauge<f64, AtomicU64>,
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    process_resident: Gauge,
    /// The bytes of text the claims State holds for the data it serves, and the
    /// records that hold it: the State's own count, read with the store's gauges.
    payload_bytes: Gauge,
    payload_records: Gauge,
    history_payload_bytes: Gauge,
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    resident_to_payload: Gauge<f64, AtomicU64>,
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    resident_per_record: Gauge<f64, AtomicU64>,
    /// The two heap series and the reader that fills them, present only when the
    /// binary that installs an allocator handed one ([`Metrics::with_allocator`]).
    allocator: Option<(Gauge, Gauge, AllocatorReader)>,
    sessions_live: Family<[(&'static str, &'static str); 0], Gauge>,
    mail: Family<BoxState, Gauge>,
    things: Family<Kind, Gauge>,
    snapshot_skips: Family<SnapshotSkip, Gauge>,
    read_ok: Family<Read, Gauge>,
    /// The reads over the State a scrape counts the entities and the payload of, set once
    /// the store is wired.
    reads: std::sync::OnceLock<jojobot_domain::log::claims::Reads>,
    /// **One scrape at a time**, holding when the gauges were last read: a
    /// scrape clears and refills them, and two at once would encode each
    /// other's half-filled families.
    scraping: tokio::sync::Mutex<Option<Instant>>,
    /// How long the gauges of one read are served.
    refresh_every: Duration,
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

impl Metrics {
    pub fn new() -> Self {
        let mut registry = Registry::default();
        registry.register(
            "jojobot_writer_queue_wait_seconds",
            "Time from writer submission to job execution",
            jojobot_adapters::writer::QUEUE_WAIT_SECONDS.clone(),
        );
        for (name, histogram) in ["wait", "hold"].into_iter().zip(&*SEAM_LOCK_HISTOGRAMS) {
            registry.register(
                format!("jojobot_seam_lock_{name}_seconds"),
                "Seam lock duration by caller site",
                histogram.clone(),
            );
        }
        let http_requests = Family::<RouteStatus, Counter>::default();
        registry.register(
            "jojobot_http_requests",
            "HTTP requests on the main listener, by route template and status",
            http_requests.clone(),
        );
        let http_duration: Family<Route, Histogram, fn() -> Histogram> =
            Family::new_with_constructor(latency);
        registry.register(
            "jojobot_http_request_duration_seconds",
            "Time to the response head on the main listener, by route template",
            http_duration.clone(),
        );
        let calls = Family::<VerbEnd, Counter>::default();
        registry.register(
            "jojobot_mcp_calls",
            "MCP tool calls by verb and how they ended: answered, or refused with who fixes it",
            calls.clone(),
        );
        let call_duration: Family<Verb, Histogram, fn() -> Histogram> =
            Family::new_with_constructor(call_latency);
        registry.register(
            "jojobot_mcp_call_duration_seconds",
            "Time an MCP tool call took to answer, by verb",
            call_duration.clone(),
        );
        let recall_duration: Family<RecallShape, Histogram, fn() -> Histogram> =
            Family::new_with_constructor(call_latency);
        registry.register(
            "jojobot_mcp_recall_duration_seconds",
            "Time to answer recall by requested shape",
            recall_duration.clone(),
        );
        let app_writes = Family::<AppStatus, Counter>::default();
        let store_errors = Family::<StoreEnd, Counter>::default();
        registry.register(
            "jojobot_store_operation_errors",
            "Store errors by persisted interface and operation; domain refusals are excluded",
            store_errors.clone(),
        );
        let store_duration: Family<StoreEnd, Histogram, fn() -> Histogram> =
            Family::new_with_constructor(latency);
        registry.register(
            "jojobot_store_operation_duration_seconds",
            "Time a persisted store operation took to answer, by interface, operation and outcome",
            store_duration.clone(),
        );
        registry.register(
            "jojobot_app_writes",
            "Writes an app sent, by app and the status it was answered with",
            app_writes.clone(),
        );
        let uptime = Gauge::<f64, AtomicU64>::default();
        registry.register(
            "jojobot_uptime_seconds",
            "Seconds since this process started",
            uptime.clone(),
        );
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        let process_resident = {
            let resident = Gauge::default();
            registry.register(
                "process_resident_memory_bytes",
                "Resident bytes of this process",
                resident.clone(),
            );
            resident
        };
        let payload_bytes = Gauge::default();
        registry.register(
            "jojobot_payload_bytes",
            "Bytes of text the claims State serves now: the name, source, aliases, boot text and metadata of each object, and the content, details and current key and value writes of each claim, at any status. A claim's earlier wording and replaced writes are history and are not counted",
            payload_bytes.clone(),
        );
        let history_payload_bytes = Gauge::default();
        registry.register(
            "jojobot_history_payload_bytes",
            "Bytes of revision content/details, object bodies, observed snapshots and field-write values in claims State history, excluding the newest revision body and counting each stream key once; excludes skeletons, allocation overhead, declarations, displaced payload, receipts, app stamps, retirement and merge history",
            history_payload_bytes.clone(),
        );
        let payload_records = Gauge::default();
        registry.register(
            "jojobot_payload_records",
            "Objects and claims that hold the payload, each counted once and alike",
            payload_records.clone(),
        );
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        let resident_to_payload = Gauge::<f64, AtomicU64>::default();
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        registry.register(
            "jojobot_resident_to_payload_ratio",
            "Resident bytes of this scrape over the payload bytes of the last read, which can be one read interval older; 0 while the payload is unread or empty",
            resident_to_payload.clone(),
        );
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        let resident_per_record = Gauge::<f64, AtomicU64>::default();
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        registry.register(
            "jojobot_resident_bytes_per_record",
            "Resident bytes of this scrape over the payload records of the last read, which can be one read interval older; 0 while the payload is unread or empty",
            resident_per_record.clone(),
        );
        let sessions_live = Family::<[(&'static str, &'static str); 0], Gauge>::default();
        registry.register(
            "jojobot_sessions_live",
            "Runs that are active: begun and neither wrapped nor gone quiet",
            sessions_live.clone(),
        );
        let mail = Family::<BoxState, Gauge>::default();
        registry.register(
            "jojobot_mail_messages",
            "Messages in each box by state: a shipped bot's box by name, a person's as operator, every other as other",
            mail.clone(),
        );
        let things = Family::<Kind, Gauge>::default();
        registry.register(
            "jojobot_things",
            "Things that are not archived or folded into another, by kind: a shipped kind by name, every other as other",
            things.clone(),
        );
        let snapshot_skips = Family::<SnapshotSkip, Gauge>::default();
        registry.register(
            "jojobot_snapshot_skips",
            "Boots of this process that did not use the snapshot the log held, by reason; a boot that skipped one replayed the log and was not a fast boot",
            snapshot_skips.clone(),
        );
        let read_ok = Family::<Read, Gauge>::default();
        registry.register(
            READ_OK,
            "1 when the store read a scrape makes for its gauges answered in time, else 0",
            read_ok.clone(),
        );
        registry.register(
            "jojobot_build",
            "The build this process runs",
            Info::new(Build {
                version: jojobot_mcp::observe::VERSION,
                build: jojobot_mcp::observe::BUILD,
            }),
        );
        Metrics {
            registry,
            started: Instant::now(),
            http_requests,
            http_duration,
            calls,
            call_duration,
            recall_duration,
            store_errors,
            store_duration,
            app_writes,
            uptime,
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            process_resident,
            payload_bytes,
            payload_records,
            history_payload_bytes,
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            resident_to_payload,
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            resident_per_record,
            allocator: None,
            sessions_live,
            mail,
            things,
            snapshot_skips,
            read_ok,
            reads: std::sync::OnceLock::new(),
            scraping: tokio::sync::Mutex::new(None),
            refresh_every: REFRESH_EVERY,
        }
    }

    /// **Report the allocator's own heap statistics.** The binary that installs an
    /// allocator hands its reader here, and two series appear: the bytes in use
    /// (`stats.allocated`) and the bytes the allocator holds beyond them
    /// (`stats.resident` less it). A process that hands none, such as a test binary or a
    /// build on another allocator, registers neither: a library that read the statistics
    /// of an allocator the process does not run would report a near-zero heap as fact.
    #[must_use]
    pub fn with_allocator(mut self, reader: AllocatorReader) -> Self {
        let in_use = Gauge::default();
        self.registry.register(
            "process_heap_in_use_bytes",
            "Bytes the program has allocated and not freed, from the allocator's own statistics",
            in_use.clone(),
        );
        let retained = Gauge::default();
        self.registry.register(
            "process_allocator_retained_bytes",
            "Resident bytes the allocator holds beyond what is allocated, from its own statistics",
            retained.clone(),
        );
        self.allocator = Some((in_use, retained, reader));
        self
    }

    /// **The same, reading the store at most once per `every`**, for a case
    /// that has to see a read happen or not happen.
    #[must_use]
    pub fn refreshing_every(self, every: Duration) -> Self {
        Self {
            refresh_every: every,
            ..self
        }
    }

    /// **Count the entities and the payload of this State on every read of the
    /// gauges.** Set once, when the store is wired; a second call changes nothing. A
    /// scrape before it has no sample for either.
    pub fn watch_reads(&self, reads: jojobot_domain::log::claims::Reads) {
        let _ = self.reads.set(reads);
    }

    fn http(&self, route: String, status: StatusCode, elapsed: Duration) {
        self.http_requests
            .get_or_create(&RouteStatus {
                route: route.clone(),
                status: status.as_u16().to_string(),
            })
            .inc();
        self.http_duration
            .get_or_create(&Route { route })
            .observe(elapsed.as_secs_f64());
    }

    fn app_write(&self, app: String, status: StatusCode) {
        self.app_writes
            .get_or_create(&AppStatus {
                app,
                status: status.as_u16().to_string(),
            })
            .inc();
    }

    /// **Fill the gauges a scrape reads, then encode everything.** Each read is
    /// made once; only the mailbox read runs under [`READ_TIMEOUT`], because the
    /// others read the in-memory State and have nothing to time out. A read that
    /// fails leaves its gauges empty and says so on [`READ_OK`].
    async fn scrape(&self, ports: &Ports) -> String {
        let mut last_read = self.scraping.lock().await;
        self.uptime.set(self.started.elapsed().as_secs_f64());
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            self.process_resident.set(
                resident_bytes()
                    .and_then(|bytes| i64::try_from(bytes).ok())
                    .unwrap_or_default(),
            );
        }
        if let Some((in_use, retained, reader)) = &self.allocator {
            // A failed read leaves both series at their last value and says so on the
            // read gauge: a zero here would read as a healthy heap.
            let held = reader();
            if let Some(held) = held {
                in_use.set(i64::try_from(held.allocated).unwrap_or(i64::MAX));
                retained.set(
                    i64::try_from(held.resident.saturating_sub(held.allocated)).unwrap_or(i64::MAX),
                );
            }
            self.answered(READ_ALLOCATOR, held.is_some());
        }
        // Read from the process, not the store: every scrape serves them.
        for (reason, count) in jojobot_adapters::log_snapshot::skip_counts() {
            self.snapshot_skips
                .get_or_create(&SnapshotSkip { reason })
                .set(i64::try_from(count).unwrap_or(i64::MAX));
        }
        if last_read.is_none_or(|at| at.elapsed() >= self.refresh_every) {
            self.read_gauges(ports).await;
            *last_read = Some(Instant::now());
        }
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            let resident = self.process_resident.get() as f64;
            let over = |of: i64| if of > 0 { resident / of as f64 } else { 0.0 };
            self.resident_to_payload.set(over(self.payload_bytes.get()));
            self.resident_per_record
                .set(over(self.payload_records.get()));
        }
        let mut text = String::new();
        // Writing into a String cannot fail.
        let _ = prometheus_client::encoding::text::encode(&mut text, &self.registry);
        text
    }

    /// **Read the store once for every gauge a scrape serves.**
    async fn read_gauges(&self, ports: &Ports) {
        self.sessions_live.clear();
        // The runs the sessions State holds; a State the writer cannot lend gives no sample.
        let now = ports.clock.now();
        let read = match ports
            .sessions
            .read(|view| jojobot_domain::log::sessions::run_starts(view.sessions, None))
        {
            Some(runs) => {
                let live = runs
                    .iter()
                    .filter(|run| {
                        jojobot_domain::session::read_state(
                            run.state,
                            run.last_beat,
                            run.last_beat_on,
                            run.stated_day,
                            now,
                        ) == SessionState::Active
                    })
                    .count();
                self.sessions_live
                    .get_or_create(&[])
                    .set(i64::try_from(live).unwrap_or(i64::MAX));
                true
            }
            None => false,
        };
        self.answered(READ_SESSIONS, read);

        self.mail.clear();
        let boxes = tokio::time::timeout(READ_TIMEOUT, ports.mailboxes.list_mailboxes()).await;
        let read = match boxes {
            Ok(Ok(boxes)) => {
                for held in &boxes {
                    let mailbox = box_label(held);
                    let counts = held.counts;
                    for (state, count) in [
                        ("new", counts.new),
                        ("read", counts.read),
                        ("processed", counts.processed),
                    ] {
                        self.mail
                            .get_or_create(&BoxState {
                                mailbox: mailbox.clone(),
                                state,
                            })
                            .inc_by(i64::try_from(count).unwrap_or(i64::MAX));
                    }
                }
                true
            }
            _ => false,
        };
        self.answered(READ_MAIL, read);

        self.things.clear();
        // **A State that cannot answer gives the gauge no sample**, never a failed
        // scrape: the read is `Reads`', which answers an error when the fold is not
        // filled or is behind the log. The lend, the listing and its sort run in one
        // poll over an in-memory State, so no timeout bounds it.
        let things = self.reads.get().map(|reads| reads.list_entities(None));
        let read = match things {
            Some(Ok(things)) => {
                for thing in things.iter().filter(|thing| thing.browsable()) {
                    self.things
                        .get_or_create(&Kind {
                            kind: kind_label(thing.id.kind_token()),
                        })
                        .inc();
                }
                true
            }
            _ => false,
        };
        self.answered(READ_THINGS, read);

        let payload = self
            .reads
            .get()
            .and_then(|reads| reads.claims_lender())
            .and_then(|lender| Self::payload_of(lender.as_ref()));
        self.payload_bytes
            .set(payload.map_or(0, |held| i64::try_from(held.0.bytes).unwrap_or(i64::MAX)));
        self.payload_records
            .set(payload.map_or(0, |held| i64::try_from(held.0.records).unwrap_or(i64::MAX)));
        self.history_payload_bytes
            .set(payload.map_or(0, |held| i64::try_from(held.1).unwrap_or(i64::MAX)));
        self.answered(READ_PAYLOAD, payload.is_some());
    }

    /// **The State's own count of what it holds**, or `None` when it cannot answer:
    /// a store with no State to lend, or one that is behind the log.
    fn payload_of(
        lender: &dyn jojobot_domain::log::projection::FamilyLender,
    ) -> Option<(jojobot_domain::log::claims::Payload, u64)> {
        let mut payload = None;
        lender
            .lend_claims(&mut |state| {
                payload = Some((state.payload(), state.history_payload_bytes()))
            })
            .then_some(payload)
            .flatten()
    }

    fn answered(&self, read: &'static str, ok: bool) {
        self.read_ok
            .get_or_create(&Read { read })
            .set(i64::from(ok));
    }
}

impl CallObserver for Metrics {
    fn call_answered(&self, verb: &str, end: CallEnd, refusal_code: &str, elapsed: Duration) {
        self.calls
            .get_or_create(&VerbEnd {
                verb: verb.to_string(),
                outcome: end.as_str(),
                refusal_code: if end == CallEnd::Answered {
                    ""
                } else {
                    jojobot_mcp::observe::bounded_refusal_code(refusal_code)
                }
                .to_string(),
            })
            .inc();
        self.call_duration
            .get_or_create(&Verb {
                verb: verb.to_string(),
            })
            .observe(elapsed.as_secs_f64());
    }
    fn recall_answered(&self, shape: jojobot_mcp::observe::RecallShape, elapsed: Duration) {
        self.recall_duration
            .get_or_create(&RecallShape {
                shape: shape.as_str(),
            })
            .observe(elapsed.as_secs_f64());
    }
}

impl jojobot_domain::log::watch::Watch for Metrics {
    fn ended(
        &self,
        rail: jojobot_domain::log::watch::Rail,
        operation: jojobot_domain::log::watch::Operation,
        outcome: jojobot_domain::log::watch::End,
        elapsed: Duration,
    ) {
        let labels = StoreEnd {
            rail: rail.as_str(),
            operation: operation.as_str(),
            outcome: match outcome {
                jojobot_domain::log::watch::End::Ok => "ok",
                jojobot_domain::log::watch::End::Refused => "refused",
                jojobot_domain::log::watch::End::StoreError => "store_error",
            },
        };
        if outcome == jojobot_domain::log::watch::End::StoreError {
            self.store_errors.get_or_create(&labels).inc();
        }
        self.store_duration
            .get_or_create(&labels)
            .observe(elapsed.as_secs_f64());
    }
}

/// **Count a request on the main listener**, under the route the router matched.
/// Mounted as a route layer, so it runs after routing and the template is known.
pub async fn track_request(
    State(metrics): State<Arc<Metrics>>,
    req: Request,
    next: Next,
) -> Response {
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| UNMATCHED.to_string(), |path| path.as_str().to_string());
    let started = Instant::now();
    let response = next.run(req).await;
    metrics.http(route, response.status(), started.elapsed());
    response
}

/// **Count an app's write under the app's name**, once the app is known.
/// Mounted inside the app gate, which is what puts the app in the request.
pub async fn track_app_write(
    State(metrics): State<Arc<Metrics>>,
    req: Request,
    next: Next,
) -> Response {
    let app = req
        .extensions()
        .get::<AppPrincipal>()
        .map(|app| app.id.as_str().to_string());
    let response = next.run(req).await;
    if let Some(app) = app {
        metrics.app_write(app, response.status());
    }
    response
}

/// The ports a scrape reads its gauges from.
#[derive(Clone)]
pub struct Ports {
    /// The clock the server runs on, which says when a run went quiet.
    pub clock: jojobot_domain::clock::Clock,
    pub sessions: jojobot_domain::log::sessions::Sessions,
    pub mailboxes: Arc<Mail>,
}

#[derive(Clone)]
struct Scrape {
    metrics: Arc<Metrics>,
    ports: Ports,
}

async fn serve_metrics(State(scrape): State<Scrape>) -> Response {
    let text = scrape.metrics.scrape(&scrape.ports).await;
    ([(header::CONTENT_TYPE, CONTENT_TYPE)], text).into_response()
}

/// **The metrics listener's router**: `/metrics`, and nothing else.
pub fn router(metrics: Arc<Metrics>, ports: Ports) -> Router {
    Router::new()
        .route(PATH, get(serve_metrics))
        .with_state(Scrape { metrics, ports })
}

/// **What the process holds beside what the State must hold**, read once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overhead {
    pub payload: jojobot_domain::log::claims::Payload,
    /// Zero where the platform gives no resident figure.
    pub resident_bytes: u64,
}

/// **The overhead now**, or `None` when the State cannot answer.
pub fn overhead(lender: &dyn jojobot_domain::log::projection::FamilyLender) -> Option<Overhead> {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    let resident_bytes = resident_bytes().unwrap_or_default();
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    let resident_bytes = 0;
    let (payload, _) = Metrics::payload_of(lender)?;
    Some(Overhead {
        payload,
        resident_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jojobot_adapters::testing::log_harness::LogHarness;
    use jojobot_domain::mailbox::{MailboxName, StateCounts};
    use jojobot_domain::memory::{EntityId, NewEntity};

    #[test]
    fn latency_writer_queue_wait_is_exported() {
        let metrics = Metrics::new();
        let mut text = String::new();
        prometheus_client::encoding::text::encode(&mut text, &metrics.registry).unwrap();
        assert!(
            text.lines()
                .any(|line| line.starts_with("jojobot_writer_queue_wait_seconds_count ")),
            "writer admission has a histogram in the served registry: {text}"
        );
    }

    #[test]
    fn latency_recall_shape_histogram_is_exported() {
        let metrics = Metrics::new();
        // A family with no series writes no descriptor, so one shape is observed first.
        metrics.recall_answered(
            jojobot_mcp::observe::RecallShape::Subject,
            Duration::from_millis(50),
        );
        let mut text = String::new();
        prometheus_client::encoding::text::encode(&mut text, &metrics.registry).unwrap();
        assert!(
            text.lines()
                .any(|line| line == "# TYPE jojobot_mcp_recall_duration_seconds histogram"),
            "recall shape timing has a histogram in the served registry: {text}"
        );
    }

    #[test]
    fn latency_recall_shapes_are_exported_with_closed_labels() {
        use jojobot_mcp::observe::RecallShape::*;
        let metrics = Metrics::new();
        for (shape, label) in [
            (Subject, "subject"),
            (SubjectFacts, "subject_facts"),
            (Kind, "kind"),
            (View, "view"),
            (Follow, "follow"),
            (Records, "records"),
            (Selection, "selection"),
        ] {
            metrics.recall_answered(shape, Duration::from_millis(50));
            let mut text = String::new();
            prometheus_client::encoding::text::encode(&mut text, &metrics.registry).unwrap();
            assert!(
                text.lines().any(|line| line
                    == format!("jojobot_mcp_recall_duration_seconds_count{{shape=\"{label}\"}} 1")),
                "{text}"
            );
        }
    }

    /// The reads over the State this log fixture serves.
    fn reads_of(memory: &LogHarness) -> jojobot_domain::log::claims::Reads {
        memory.reads.clone()
    }

    /// **A State that cannot answer gives the entity gauge no sample, and the scrape
    /// still answers** (rule 130). The read says so on `read_ok` for the entities; it
    /// neither fails the scrape nor serves a count from anywhere else. The payload is
    /// the State's own count, taken from its lender and not through the read gate, so
    /// it is unchanged. Paired with the same scrape over a State that answers.
    #[tokio::test]
    async fn a_scrape_over_a_state_that_cannot_answer_has_no_entity_sample() {
        let memory = LogHarness::boot(&Default::default(), &[]).await;
        memory
            .writes
            .add_entity(NewEntity::new(
                EntityId("person:milhouse".into()),
                "Milhouse",
                "fixture",
            ))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
        let ports = Ports {
            clock: jojobot_domain::clock::Clock::default(),
            sessions: memory.mail.sessions(),
            mailboxes: memory.mail.clone(),
        };
        let closed = Metrics::new();
        closed.watch_reads(jojobot_domain::log::claims::Reads::new(
            memory
                .reads
                .claims_lender()
                .expect("the fake lends its State"),
            Arc::new(|| {
                Err(jojobot_domain::memory::MemoryError::Store(
                    "the rail is uncertain".into(),
                ))
            }),
        ));
        let text = closed.scrape(&ports).await;
        assert!(
            !text.lines().any(|line| line.starts_with("jojobot_things{")),
            "{text}"
        );
        assert!(
            text.lines()
                .any(|line| line == "jojobot_scrape_read_ok{read=\"things\"} 0"),
            "{text}"
        );

        let open = Metrics::new();
        open.watch_reads(reads_of(&memory));
        let text = open.scrape(&ports).await;
        assert!(
            text.lines()
                .any(|line| line.starts_with(r#"jojobot_things{kind="person"}"#)),
            "{text}"
        );
    }

    #[tokio::test]
    async fn refusal_statistics_scrape_labels_the_reason_without_unbounded_values() {
        let memory = LogHarness::boot(&Default::default(), &[]).await;
        let metrics = Metrics::new();
        metrics.call_answered("capture", CallEnd::Change, "InvalidFact", Duration::ZERO);
        metrics.call_answered(
            "capture",
            CallEnd::Change,
            "caller-chose-this",
            Duration::ZERO,
        );
        metrics.call_answered("recall", CallEnd::Answered, "", Duration::ZERO);
        let ports = Ports {
            clock: jojobot_domain::clock::Clock::default(),
            sessions: memory.mail.sessions(),
            mailboxes: memory.mail.clone(),
        };
        let text = metrics.scrape(&ports).await;
        let lines: Vec<_> = text
            .lines()
            .filter(|line| line.starts_with("jojobot_mcp_calls_total{"))
            .collect();
        assert!(
            lines
                .iter()
                .any(|line| line.contains("refusal_code=\"InvalidFact\"")),
            "{text}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("refusal_code=\"unlisted\"")),
            "{text}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("outcome=\"answered\"")
                    && line.contains("refusal_code=\"\"")),
            "{text}"
        );
        assert!(!text.contains("caller-chose-this"), "{text}");
    }

    /// **The call histogram has a bucket edge at exactly 0.1 s** (rule 767: 95% of
    /// calls answer under 100 ms), so the share under 100 ms is a bucket count and not
    /// a bracket between two edges. A call of 0.05 s is counted at that edge and one of
    /// 0.15 s is not.
    #[tokio::test]
    async fn the_call_histogram_counts_calls_under_a_tenth_of_a_second_at_its_own_edge() {
        let memory = LogHarness::boot(&Default::default(), &[]).await;
        let metrics = Metrics::new();
        metrics.call_answered("capture", CallEnd::Answered, "", Duration::from_millis(50));
        metrics.call_answered("capture", CallEnd::Answered, "", Duration::from_millis(150));
        let ports = Ports {
            clock: jojobot_domain::clock::Clock::default(),
            sessions: memory.mail.sessions(),
            mailboxes: memory.mail.clone(),
        };
        let text = metrics.scrape(&ports).await;
        // The edges on each side are the ones the series had before.
        for (edge, calls) in [("0.064", "1"), ("0.1", "1"), ("0.128", "1"), ("0.256", "2")] {
            let label = format!("le=\"{edge}\"");
            let at_edge: Vec<_> = text
                .lines()
                .filter(|line| {
                    line.starts_with("jojobot_mcp_call_duration_seconds_bucket{")
                        && line.contains("verb=\"capture\"")
                        && line.contains(&label)
                })
                .collect();
            assert_eq!(at_edge.len(), 1, "the edge at {edge}: {text}");
            assert_eq!(
                at_edge[0].split_whitespace().nth(1),
                Some(calls),
                "the edge at {edge}: {text}"
            );
        }
    }

    /// A reader that answers once and then fails, as an allocator whose statistics
    /// cannot be read does.
    fn answers_once() -> Option<AllocatorBytes> {
        static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        (CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0).then_some(AllocatorBytes {
            allocated: 5000,
            resident: 9000,
        })
    }

    #[tokio::test]
    async fn a_failed_allocator_read_keeps_the_last_heap_and_says_so_on_the_read_gauge() {
        let memory = LogHarness::boot(&Default::default(), &[]).await;
        let metrics = Metrics::new().with_allocator(answers_once);
        let ports = Ports {
            clock: jojobot_domain::clock::Clock::default(),
            sessions: memory.mail.sessions(),
            mailboxes: memory.mail.clone(),
        };
        let line = |text: &str, name: &str| -> String {
            text.lines()
                .find(|line| line.starts_with(name))
                .unwrap_or_else(|| panic!("no {name} on the scrape:\n{text}"))
                .to_string()
        };
        let first = metrics.scrape(&ports).await;
        assert!(
            line(&first, "process_heap_in_use_bytes").ends_with(" 5000"),
            "{first}"
        );
        assert!(
            line(&first, "process_allocator_retained_bytes").ends_with(" 4000"),
            "{first}"
        );
        assert!(
            line(&first, "jojobot_scrape_read_ok{read=\"allocator\"}").ends_with(" 1"),
            "{first}"
        );
        let second = metrics.scrape(&ports).await;
        assert!(
            line(&second, "process_heap_in_use_bytes").ends_with(" 5000"),
            "a failed read left a zero as the heap: {second}"
        );
        assert!(
            line(&second, "process_allocator_retained_bytes").ends_with(" 4000"),
            "a failed read left a zero as the retained bytes: {second}"
        );
        assert!(
            line(&second, "jojobot_scrape_read_ok{read=\"allocator\"}").ends_with(" 0"),
            "{second}"
        );
    }

    #[test]
    fn a_kind_or_a_bot_a_caller_made_is_counted_as_other() {
        // A person's box is told by its owner's kind, which the process reads
        // from the kinds it loaded, as a booted process holds them.
        assert_eq!(kind_label("person"), "person");
        assert_eq!(kind_label("donut"), OTHER);
        let held = |owner: &str| Mailbox {
            name: MailboxName::named_for(&EntityId(owner.to_string())),
            owner: EntityId(owner.to_string()),
            counts: StateCounts::default(),
            quarantined: Vec::new(),
        };
        assert_eq!(box_label(&held("bot:assistant")), "assistant");
        assert_eq!(box_label(&held("bot:milhouse")), OTHER);
        assert_eq!(box_label(&held("person:milhouse")), PERSON_BOX);
    }

    #[tokio::test]
    async fn history_payload_bytes_are_read_from_the_gauge() {
        let memory = LogHarness::boot(&Default::default(), &[]).await;
        let subject = EntityId("thing:alpha".into());
        memory
            .writes
            .add_entity(NewEntity::new(subject.clone(), "Alpha", "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
        let mut metrics = Metrics::new();
        metrics.refresh_every = Duration::ZERO;
        metrics.watch_reads(reads_of(&memory));
        let ports = Ports {
            clock: jojobot_domain::clock::Clock::default(),
            sessions: memory.mail.sessions(),
            mailboxes: memory.mail.clone(),
        };
        let bytes = |text: &str| -> u64 {
            text.lines()
                .find_map(|line| line.strip_prefix("jojobot_history_payload_bytes "))
                .unwrap_or_else(|| panic!("history gauge missing: {text}"))
                .parse()
                .unwrap()
        };
        let baseline = bytes(&metrics.scrape(&ports).await);
        let fact = memory
            .writes
            .capture(jojobot_domain::memory::NewFact::about(
                subject.clone(),
                "first wording",
                jiff::civil::date(2026, 1, 1),
            ))
            .await
            .unwrap()
            .written()
            .unwrap();
        let before = bytes(&metrics.scrape(&ports).await);
        assert_eq!(
            before, baseline,
            "the newest wording reuses the current body"
        );
        memory
            .writes
            .update_fact(
                &fact.address(),
                jojobot_domain::memory::FactPatch {
                    content: Some("new wording".into()),
                    details: Some("more detail".into()),
                    ..Default::default()
                },
                &EntityId("bot:alpha".into()),
            )
            .await
            .unwrap()
            .written()
            .unwrap();
        let after = bytes(&metrics.scrape(&ports).await);
        assert_eq!(
            after - before,
            13,
            "the earlier wording joins retained history"
        );
        println!("history payload bytes: before={before}, after={after}");
    }

    #[tokio::test]
    async fn history_payload_bytes_count_stream_keys_once() {
        let memory = LogHarness::boot(&Default::default(), &[]).await;
        let subject = EntityId("thing:alpha".into());
        memory
            .writes
            .add_entity(NewEntity::new(subject.clone(), "Alpha", "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
        let mut metrics = Metrics::new();
        metrics.refresh_every = Duration::ZERO;
        metrics.watch_reads(reads_of(&memory));
        let ports = Ports {
            clock: jojobot_domain::clock::Clock::default(),
            sessions: memory.mail.sessions(),
            mailboxes: memory.mail.clone(),
        };
        let bytes = |text: &str| -> u64 {
            text.lines()
                .find_map(|line| line.strip_prefix("jojobot_history_payload_bytes "))
                .expect("history gauge")
                .parse()
                .unwrap()
        };
        let before = bytes(&metrics.scrape(&ports).await);
        for (wording, value) in [("a", "x"), ("b", "y")] {
            let mut fact = jojobot_domain::memory::NewFact::about(
                subject.clone(),
                wording,
                jiff::civil::date(2026, 1, 1),
            );
            fact.fields.insert("abc".into(), value.into());
            memory
                .writes
                .capture(fact)
                .await
                .unwrap()
                .written()
                .unwrap();
        }
        let after = bytes(&metrics.scrape(&ports).await);
        // New claims share their current bodies, so only field history adds bytes here.
        assert_eq!(after - before, 5, "one stream key and two values");
    }

    /// **The scrape says what the process holds against what the State must hold.**
    /// The payload and its records are the State's own count; the ratio and the
    /// bytes per record are the resident bytes of the same scrape over them.
    #[tokio::test]
    async fn a_scrape_says_the_payload_beside_the_resident_bytes() {
        let memory = Arc::new(LogHarness::boot(&Default::default(), &[]).await);
        let ports = Ports {
            clock: jojobot_domain::clock::Clock::default(),
            sessions: memory.mail.sessions(),
            mailboxes: memory.mail.clone(),
        };
        let subject = EntityId("person:milhouse".into());
        memory
            .writes
            .add_entity(NewEntity::new(subject.clone(), "Milhouse", "fixture"))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
        memory
            .writes
            .capture(jojobot_domain::memory::NewFact::about(
                subject,
                "plays the recorder",
                jiff::civil::date(2026, 1, 1),
            ))
            .await
            .expect("capture")
            .written()
            .expect("not blocked");
        let mut held = jojobot_domain::log::claims::Payload::default();
        memory
            .reads
            .claims_lender()
            .expect("the fake lends its State")
            .lend_claims(&mut |state| held = state.payload());
        assert!(held.bytes > 0 && held.records >= 2, "{held:?}");

        let metrics = Metrics::new();
        metrics.watch_reads(reads_of(&memory));
        let text = metrics.scrape(&ports).await;
        let value = |name: &str| -> f64 {
            text.lines()
                .find(|line| line.starts_with(&format!("{name} ")))
                .and_then(|line| line.rsplit(' ').next())
                .and_then(|number| number.parse().ok())
                .unwrap_or_else(|| panic!("no {name} on the scrape:\n{text}"))
        };
        assert_eq!(value("jojobot_payload_bytes"), held.bytes as f64, "{text}");
        assert_eq!(
            value("jojobot_payload_records"),
            held.records as f64,
            "{text}"
        );
        assert!(
            text.lines()
                .any(|line| line == "jojobot_scrape_read_ok{read=\"payload\"} 1"),
            "{text}"
        );
        let resident = value("process_resident_memory_bytes");
        let close = |got: f64, want: f64| (got - want).abs() <= want.abs() * 1e-9;
        assert!(
            close(
                value("jojobot_resident_to_payload_ratio"),
                resident / held.bytes as f64
            ),
            "{text}"
        );
        assert!(
            close(
                value("jojobot_resident_bytes_per_record"),
                resident / held.records as f64
            ),
            "{text}"
        );
    }

    /// **A State the process says it serves from is the one a scrape counts**, whatever
    /// the store lends: a served store lends none of its own, and its State is the
    /// writer's.
    #[tokio::test]
    async fn a_scrape_counts_the_state_the_process_watches() {
        let served = Arc::new(LogHarness::boot(&Default::default(), &[]).await);
        served
            .writes
            .add_entity(NewEntity::new(
                EntityId("person:milhouse".into()),
                "Milhouse",
                "fixture",
            ))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
        let ports = Ports {
            clock: jojobot_domain::clock::Clock::default(),
            sessions: served.mail.sessions(),
            mailboxes: served.mail.clone(),
        };
        let count = |lender: Arc<dyn jojobot_domain::log::projection::FamilyLender>| {
            let mut held = jojobot_domain::log::claims::Payload::default();
            lender.lend_claims(&mut |state| held = state.payload());
            held
        };
        let other = LogHarness::boot(&Default::default(), &[]).await;
        let watched = count(served.reads.claims_lender().expect("the fake lends"));
        let others = count(other.reads.claims_lender().expect("the fake lends"));
        assert_ne!(watched.records, others.records, "the two States differ");

        let metrics = Metrics::new();
        metrics.watch_reads(reads_of(&served));
        let text = metrics.scrape(&ports).await;
        assert!(
            text.lines()
                .any(|line| line == format!("jojobot_payload_records {}", watched.records)),
            "{text}"
        );
    }

    /// **The ready line carries the same measure the scrape does**: the State's
    /// payload and the resident bytes of the process, read when the server is ready.
    #[tokio::test]
    async fn memory_overhead_at_ready_is_the_states_payload_beside_the_resident_bytes() {
        let memory = Arc::new(LogHarness::boot(&Default::default(), &[]).await);
        memory
            .writes
            .add_entity(NewEntity::new(
                EntityId("person:milhouse".into()),
                "Milhouse",
                "fixture",
            ))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
        let mut held = jojobot_domain::log::claims::Payload::default();
        let lender = memory
            .reads
            .claims_lender()
            .expect("the fake lends its State");
        lender.lend_claims(&mut |state| held = state.payload());
        let overhead = overhead(lender.as_ref()).expect("the State answers");
        assert_eq!(overhead.payload, held);
        assert!(held.bytes > 0, "{held:?}");
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        assert!(overhead.resident_bytes > 0, "{overhead:?}");
    }

    /// **A scrape inside the interval reads nothing**: it serves the gauges of
    /// the last read, so a thing made since is not counted until the next one.
    #[tokio::test]
    async fn a_scrape_inside_the_interval_serves_the_last_read() {
        let memory = Arc::new(LogHarness::boot(&Default::default(), &[]).await);
        let ports = Ports {
            clock: jojobot_domain::clock::Clock::default(),
            sessions: memory.mail.sessions(),
            mailboxes: memory.mail.clone(),
        };
        let people = |text: &str| {
            text.lines()
                .any(|line| line.starts_with(r#"jojobot_things{kind="person"}"#))
        };
        let held = Metrics::new().refreshing_every(Duration::from_secs(3600));
        held.watch_reads(reads_of(&memory));
        let fresh = Metrics::new().refreshing_every(Duration::ZERO);
        fresh.watch_reads(reads_of(&memory));
        assert!(!people(&held.scrape(&ports).await));
        assert!(!people(&fresh.scrape(&ports).await));
        memory
            .writes
            .add_entity(NewEntity::new(
                EntityId("person:milhouse".into()),
                "Milhouse",
                "fixture",
            ))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
        assert!(
            !people(&held.scrape(&ports).await),
            "a scrape inside the interval read the store"
        );
        assert!(
            people(&fresh.scrape(&ports).await),
            "a scrape past the interval reads the store"
        );
    }
}
