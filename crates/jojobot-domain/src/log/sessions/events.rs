use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

use crate::log::ObjectId;
use crate::log::{RunId, SessionCardId};
use crate::session::{EntryId, RetiredBy, SessionState};

/// A verifier is a hash, never a key or a wrap code. Serde uses the same admission.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct Verifier(String);

impl Verifier {
    /// What the log keeps of `secret`, a key or a wrap code.
    pub fn of(secret: &str) -> Self {
        Self(crate::session::hash_key(secret))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Verifier {
    type Error = String;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() == 64
            && value
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            Ok(Self(value))
        } else {
            Err("a verifier must be a lowercase SHA-256 hash".into())
        }
    }
}

impl From<Verifier> for String {
    fn from(value: Verifier) -> Self {
        value.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Started {
    pub run: RunId,
    pub card: SessionCardId,
    pub bot: ObjectId,
    pub focus: String,
    pub started_at: Timestamp,
    pub timezone: Option<String>,
    pub started_on: Option<Date>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub enum Window {
    Offered(Verifier),
    Open(Verifier),
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub enum Change {
    Focus(String),
    Timezone(Option<String>),
    StatedDay(Option<Date>),
    /// The day a resume stated when it took the run back: the run's beat day from then on.
    TakenOn(Date),
    Agent(String),
    WrapWindow(Window),
    CharterTold(Timestamp),
    State {
        state: SessionState,
        by: Option<RunId>,
        displaced_by: Option<RunId>,
    },
}

/// Counts retain the permanent bot id and the caller's day, never a server day.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct UsageKey {
    pub bot: Option<ObjectId>,
    pub run: Option<RunId>,
    pub day: Date,
    pub verb: String,
    pub outcome: String,
    pub fix_by: Option<String>,
    pub code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RawCell {
    pub column: String,
    pub value: Option<String>,
}

/// The import keeps observations whose old NULL values cannot be reconstructed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Unreadable {
    pub run: RunId,
    pub ordinal: u64,
    pub at: Option<Timestamp>,
    pub raw: Vec<RawCell>,
    pub why: String,
}

/// The enum is its serde wire form. Times are passed in by the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub enum SessionEvent {
    SessionKeyIssued {
        run: RunId,
        bot: ObjectId,
        verifier: Verifier,
        minted_at: Timestamp,
    },
    SessionKeyRetired {
        run: RunId,
        verifier: Verifier,
        by: RetiredBy,
        at: Timestamp,
        replaced_by: Option<Verifier>,
    },
    SessionStarted(Started),
    SessionChanged {
        run: RunId,
        change: Change,
        at: Timestamp,
    },
    JournalEntryWritten {
        run: RunId,
        entry: EntryId,
        ordinal: u64,
        at: Timestamp,
        on: Option<Date>,
        text: String,
        beat: Option<String>,
        closing: bool,
        closing_focus: Option<String>,
    },
    JournalEntryRevised {
        run: RunId,
        entry: EntryId,
        wording_ordinal: u64,
        text: String,
        touched: Option<Timestamp>,
        at: Timestamp,
    },
    CharterChangeNoted {
        bot: ObjectId,
        by: ObjectId,
        at: Timestamp,
    },
    UsageCounted {
        key: UsageKey,
        increments: u64,
    },
    ServedCounted {
        run: RunId,
        day: Date,
        chars: u64,
    },
    ServedReset {
        run: RunId,
        previous_total: u64,
        at: Timestamp,
    },
    /// An old total not explained by stored days remains a baseline, not invented days.
    ServedBaselineImported {
        run: RunId,
        chars: u64,
    },
    UnreadableSessionImported(Unreadable),
    SessionImported(Box<super::Imported>),
    RunUsageImported(super::ImportedRunUsage),
    CharterImported(super::ImportedCharter),
    SessionsImportCompleted,
}

impl SessionEvent {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::SessionKeyIssued { .. } => "SessionKeyIssued",
            Self::SessionKeyRetired { .. } => "SessionKeyRetired",
            Self::SessionStarted(_) => "SessionStarted",
            Self::SessionChanged { .. } => "SessionChanged",
            Self::JournalEntryWritten { .. } => "JournalEntryWritten",
            Self::JournalEntryRevised { .. } => "JournalEntryRevised",
            Self::CharterChangeNoted { .. } => "CharterChangeNoted",
            Self::UsageCounted { .. } => "UsageCounted",
            Self::ServedCounted { .. } => "ServedCounted",
            Self::ServedReset { .. } => "ServedReset",
            Self::ServedBaselineImported { .. } => "ServedBaselineImported",
            Self::UnreadableSessionImported(_) => "UnreadableSessionImported",
            Self::SessionImported(_) => "SessionImported",
            Self::RunUsageImported(_) => "RunUsageImported",
            Self::CharterImported(_) => "CharterImported",
            Self::SessionsImportCompleted => "SessionsImportCompleted",
        }
    }
}
