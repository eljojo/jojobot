//! Observations of calls to the persisted store interfaces, below their folds.
//!
//! Only closed operation names, outcomes and durations reach the observer.
//! No arguments or error text cross this boundary.

use std::sync::Arc;
use std::time::Duration;

macro_rules! operations {
    ($name:ident { $($variant:ident => $word:literal,)* }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($variant,)* }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$variant,)*];

            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $word,)* }
            }
        }
    };
}

operations!(MemoryOperation {
    AddEntity => "add_entity",
    AddEntityWithFirstClaim => "add_entity_with_first_claim",
    RecordAppEvent => "record_app_event",
    UpdateEntityWithClaim => "update_entity_with_claim",
    ListEntities => "list_entities",
    FormerHandles => "former_handles",
    Backing => "backing",
    BuiltOn => "built_on",
    KeysHolding => "keys_holding",
    OrderedFirstK => "ordered_first_k",
    ThoughtWriters => "thought_writers",
    ReferringTo => "referring_to",
    Children => "children",
    UpdateEntity => "update_entity",
    RenameEntity => "rename_entity",
    ArchiveEntity => "archive_entity",
    RestoreEntity => "restore_entity",
    Capture => "capture",
    Recall => "recall",
    UpdateFact => "update_fact",
    History => "history",
    ClaimHistory => "claim_history",
    EntityHistory => "entity_history",
    KeysKeptOffTheThing => "keys_kept_off_the_thing",
    ClaimHistories => "claim_histories",
    MergeEvents => "merge_events",
    MovedAddress => "moved_address",
    UnmappedClaims => "unmapped_claims",
    KeyTrails => "key_trails",
    Fields => "fields",
    FieldAges => "field_ages",
    EchoedDefaults => "echoed_defaults",
    Retract => "retract",
    RetractWithClaim => "retract_with_claim",
    UpdateFactWithClaim => "update_fact_with_claim",
    Merge => "merge",
    SetProse => "set_prose",
    Scan => "scan",
    ScanEntity => "scan_entity",
    WriteSummary => "write_summary",
    DeclareType => "declare_type",
    DeclaredTypes => "declared_types",
    DeclaredTypesShared => "declared_types_shared",
    DisplacedType => "displaced_type",
    DeclareKind => "declare_kind",
    ReclaimKind => "reclaim_kind",
    DeclaredKinds => "declared_kinds",
});

operations!(MailboxOperation {
    CreateMailbox => "create_mailbox",
    RepointOwner => "repoint_owner",
    ListMailboxes => "list_mailboxes",
    ScanMessages => "scan_messages",
    MessageById => "message_by_id",
    MessagesById => "messages_by_id",
    SentBy => "sent_by",
    PostMessage => "post_message",
    ReadMailbox => "read_mailbox",
    ReadMessage => "read_message",
    MarkProcessed => "mark_processed",
    Quarantine => "quarantine",
    MessageHistory => "message_history",
    ScanMessageEvents => "scan_message_events",
});

operations!(SessionOperation {
    SessionsOf => "sessions_of",
    SummariesOf => "summaries_of",
    AllSummaries => "all_summaries",
    SummaryOf => "summary_of",
    RunCounts => "run_counts",
    RunTotals => "run_totals",
    ServedDays => "served_days",
    CountCall => "count_call",
    RunCalls => "run_calls",
    CallCounts => "call_counts",
    AllSessions => "all_sessions",
    WriteSummary => "write_summary",
    ReadSession => "read_session",
    Begin => "begin",
    Append => "append",
    AmendLast => "amend_last",
    AmendBeat => "amend_beat",
    SetFocus => "set_focus",
    SetTimezone => "set_timezone",
    SetAgent => "set_agent",
    WrappedByAgent => "wrapped_by_agent",
    LiveByAgent => "live_by_agent",
    SetStatedDay => "set_stated_day",
    SetWrapWindow => "set_wrap_window",
    Close => "close",
    CloseDisplaced => "close_displaced",
    AddServed => "add_served",
    ResetServed => "reset_served",
    Reopen => "reopen",
    SetCharterTold => "set_charter_told",
    ScanSessionHistory => "scan_session_history",
    SessionHistory => "session_history",
    JournalHistory => "journal_history",
    SetKeyHash => "set_key_hash",
    NoteMinted => "note_minted",
    MintedWithoutACard => "minted_without_a_card",
    PruneMinted => "prune_minted",
    NoteCharterChange => "note_charter_change",
    CharterChangeOf => "charter_change_of",
    CharterChanges => "charter_changes",
});

operations!(TeachingOperation {
    FirstContact => "first_contact",
    HasContact => "has_contact",
    Forget => "forget",
    Taught => "taught",
});

operations!(RequestOperation {
    Lookup => "lookup",
    Fill => "fill",
    Parts => "parts",
    Finish => "finish",
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Memory(MemoryOperation),
    Mailboxes(MailboxOperation),
    Sessions(SessionOperation),
    Teachings(TeachingOperation),
    Requests(RequestOperation),
}

impl Operation {
    pub fn rail(self) -> &'static str {
        match self {
            Self::Memory(_) => "memory",
            Self::Mailboxes(_) => "mailboxes",
            Self::Sessions(_) => "sessions",
            Self::Teachings(_) => "teachings",
            Self::Requests(_) => "requests",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Memory(operation) => operation.as_str(),
            Self::Mailboxes(operation) => operation.as_str(),
            Self::Sessions(operation) => operation.as_str(),
            Self::Teachings(operation) => operation.as_str(),
            Self::Requests(operation) => operation.as_str(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Refused,
    StoreError,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Refused => "refused",
            Self::StoreError => "store_error",
        }
    }
}

/// An observer cannot return a failure to the operation it watches, and must
/// perform no store calls of its own.
pub trait Observer: Send + Sync {
    fn finished(&self, operation: Operation, outcome: Outcome, elapsed: Duration);
}

/// **The observer follows a call that went through the log path.** A verb of the log path
/// never passes the observed store, so each call is counted here under the operation of its
/// name, with how it ended and the time it took, as the observed store counts the same
/// call: an answer is `Ok`, a store failure `StoreError`, any other error a refusal.
pub struct ObservedWrites(Arc<dyn Observer>);

#[async_trait::async_trait]
impl jojobot_domain::log::claims::AfterAppend for ObservedWrites {
    async fn finished(&self, finished: &jojobot_domain::log::claims::Finished) {
        use jojobot_domain::log::claims::CallOutcome;
        if let Some(operation) = operation_of(finished.verb) {
            let outcome = match finished.outcome {
                CallOutcome::Ok => Outcome::Ok,
                CallOutcome::Refused => Outcome::Refused,
                CallOutcome::StoreError => Outcome::StoreError,
            };
            self.0
                .finished(Operation::Memory(operation), outcome, finished.elapsed);
        }
    }
}

/// **The operation a verb of the log path is counted under.** A group of claims is counted
/// as a capture, as the observed store counts it. A verb of no operation is not counted.
fn operation_of(verb: &str) -> Option<MemoryOperation> {
    if verb == "capture_many" {
        return Some(MemoryOperation::Capture);
    }
    MemoryOperation::ALL
        .iter()
        .copied()
        .find(|operation| operation.as_str() == verb)
}

#[derive(Clone, Default)]
pub struct Observation(Option<Arc<dyn Observer>>);

impl Observation {
    pub fn new(observer: Arc<dyn Observer>) -> Self {
        Self(Some(observer))
    }

    /// The hook that counts a write of the log path, when an observer is watching.
    pub fn after_append(&self) -> Option<Arc<dyn jojobot_domain::log::claims::AfterAppend>> {
        self.0
            .clone()
            .map(|observer| Arc::new(ObservedWrites(observer)) as _)
    }

    pub fn memory(
        &self,
        inner: Arc<dyn jojobot_domain::memory::Memory>,
    ) -> Arc<dyn jojobot_domain::memory::Memory> {
        match &self.0 {
            Some(observer) => Arc::new(Observed {
                inner,
                observer: observer.clone(),
            }),
            None => inner,
        }
    }

    pub fn mailboxes(
        &self,
        inner: Arc<dyn jojobot_domain::mailbox::Mailboxes>,
    ) -> Arc<dyn jojobot_domain::mailbox::Mailboxes> {
        match &self.0 {
            Some(observer) => Arc::new(Observed {
                inner,
                observer: observer.clone(),
            }),
            None => inner,
        }
    }

    pub fn sessions(
        &self,
        inner: Arc<dyn jojobot_domain::session::Sessions>,
    ) -> Arc<dyn jojobot_domain::session::Sessions> {
        match &self.0 {
            Some(observer) => Arc::new(Observed {
                inner,
                observer: observer.clone(),
            }),
            None => inner,
        }
    }

    pub fn teachings(
        &self,
        inner: Arc<dyn jojobot_domain::teaching::Teachings>,
    ) -> Arc<dyn jojobot_domain::teaching::Teachings> {
        match &self.0 {
            Some(observer) => Arc::new(Observed {
                inner,
                observer: observer.clone(),
            }),
            None => inner,
        }
    }

    pub fn requests(
        &self,
        inner: Arc<dyn jojobot_domain::request::Requests>,
    ) -> Arc<dyn jojobot_domain::request::Requests> {
        match &self.0 {
            Some(observer) => Arc::new(Observed {
                inner,
                observer: observer.clone(),
            }),
            None => inner,
        }
    }
}

mod mailboxes;
mod memory;
mod requests;
mod sessions;
mod teachings;

struct Observed<T: ?Sized> {
    inner: Arc<T>,
    observer: Arc<dyn Observer>,
}

trait StoreFailure {
    fn is_store_error(&self) -> bool;
}

macro_rules! store_failures {
    ($($error:ty),* $(,)?) => {
        $(impl StoreFailure for $error {
            fn is_store_error(&self) -> bool {
                matches!(self, Self::Store(_))
            }
        })*
    };
}

store_failures!(
    jojobot_domain::memory::MemoryError,
    jojobot_domain::mailbox::MailboxError,
    jojobot_domain::session::SessionError,
    jojobot_domain::teaching::TeachingError,
    jojobot_domain::request::RequestError,
);

impl<T: ?Sized> Observed<T> {
    async fn result<R, E: StoreFailure>(
        &self,
        operation: Operation,
        future: impl std::future::Future<Output = Result<R, E>>,
    ) -> Result<R, E> {
        let started = std::time::Instant::now();
        let result = future.await;
        let outcome = match &result {
            Ok(_) => Outcome::Ok,
            Err(error) if error.is_store_error() => Outcome::StoreError,
            Err(_) => Outcome::Refused,
        };
        self.observer
            .finished(operation, outcome, started.elapsed());
        result
    }

    async fn answer<R>(
        &self,
        operation: Operation,
        future: impl std::future::Future<Output = R>,
    ) -> R {
        let started = std::time::Instant::now();
        let result = future.await;
        self.observer
            .finished(operation, Outcome::Ok, started.elapsed());
        result
    }
}

#[cfg(test)]
mod writes_tests {
    use super::*;
    use jojobot_domain::log::claims::{CallOutcome, Finished};
    use std::sync::Mutex;

    #[derive(Default)]
    struct Seen(Mutex<Vec<(Operation, Outcome, Duration)>>);

    impl Observer for Seen {
        fn finished(&self, operation: Operation, outcome: Outcome, elapsed: Duration) {
            self.0
                .lock()
                .expect("seen")
                .push((operation, outcome, elapsed));
        }
    }

    fn finished(verb: &'static str, outcome: CallOutcome) -> Finished {
        Finished {
            verb,
            outcome,
            elapsed: Duration::from_millis(7),
        }
    }

    /// **A call is counted under the operation its verb names**, with how it ended and the
    /// time it took; a name that is no operation is not counted.
    #[tokio::test]
    async fn a_landed_write_is_counted_under_its_operation() {
        let seen = Arc::new(Seen::default());
        let hook = Observation::new(seen.clone())
            .after_append()
            .expect("an observer is watching");

        hook.finished(&finished("capture", CallOutcome::Ok)).await;
        hook.finished(&finished("add_entity", CallOutcome::Refused))
            .await;
        hook.finished(&finished("not_a_verb", CallOutcome::Ok))
            .await;

        let told = seen.0.lock().expect("seen").clone();
        assert_eq!(
            told,
            vec![
                (
                    Operation::Memory(MemoryOperation::Capture),
                    Outcome::Ok,
                    Duration::from_millis(7)
                ),
                (
                    Operation::Memory(MemoryOperation::AddEntity),
                    Outcome::Refused,
                    Duration::from_millis(7)
                ),
            ]
        );
    }

    /// **A group of claims is counted as a capture**, as the observed store counts it.
    #[tokio::test]
    async fn a_group_of_claims_is_counted_as_a_capture() {
        let seen = Arc::new(Seen::default());
        let hook = Observation::new(seen.clone())
            .after_append()
            .expect("an observer is watching");

        hook.finished(&finished("capture_many", CallOutcome::Ok))
            .await;

        let told = seen.0.lock().expect("seen").clone();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0].0, Operation::Memory(MemoryOperation::Capture));
    }

    /// Verbs of the log path that are deliberately not counted: none today.
    const UNOBSERVED: [&str; 0] = [];

    /// **Every verb the log path counts calls under is an operation, or is named here as one
    /// that is not.** The verbs are read from the domain's own source,
    /// so a verb added there without an operation fails here and is not dropped silently.
    #[test]
    fn every_verb_of_the_log_path_is_counted_or_named_as_not() {
        let source = include_str!("../../jojobot-domain/src/log/claims/writes_handle.rs");
        // The formatter may put the name on the line after the call.
        let mut verbs: Vec<&str> = [".counted(", ".counted_serially("]
            .into_iter()
            .flat_map(|pattern| source.match_indices(pattern))
            .filter_map(|(at, found)| {
                let rest = source[at + found.len()..].trim_start().strip_prefix('"')?;
                Some(&rest[..rest.find('"').expect("a verb name ends")])
            })
            .collect();
        verbs.sort_unstable();
        verbs.dedup();
        assert!(verbs.len() >= 14, "the scan finds the verbs: {verbs:?}");
        for verb in verbs {
            assert!(
                operation_of(verb).is_some() || UNOBSERVED.contains(&verb),
                "the log path names {verb}, which no operation counts"
            );
        }
    }

    #[test]
    fn no_observer_leaves_no_hook() {
        assert!(Observation::default().after_append().is_none());
    }
}
