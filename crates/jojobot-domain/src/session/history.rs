//! **What the history of a run reads as**: one [`SessionChange`] for each change
//! of the run, and every [`Wording`] of each journal entry, with the order and
//! the cut a read of them takes.

use jiff::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// **Which change a record is of.** The token is what the store keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ChangeKind {
    /// The run began. Its value is the focus it began with.
    Begin,
    /// An entry was appended. Its value is the entry's id.
    Entry,
    /// The newest entry was rewritten. Its value is the entry's id.
    AmendLast,
    /// An automatic beat was rewritten. Its value is the entry's id.
    AmendBeat,
    /// The focus was set. Its value is the new focus.
    Focus,
    /// The zone was set or cleared. A cleared zone has no value.
    Timezone,
    /// The runtime agent hosting the run was recorded.
    Agent,
    /// The day the run states was set or cleared. A cleared day has no value.
    StatedDay,
    /// The wrap window was opened, offered or cleared. Its value is `offered` or
    /// `open`, never the code.
    WrapWindow,
    /// The run was closed or walked back. Its value is the state it moved to.
    State,
    /// What the run has been served was set back to nothing. Its value is the
    /// total it held at the reset. An answer served adds to the total and is
    /// not a change of its own.
    ServedReset,
    /// The key the run works through changed. It never has a value.
    Key,
    /// The charter was told. Its value is the moment.
    CharterTold,
}

impl ChangeKind {
    /// Every kind, in the order the run can first meet them.
    pub const ALL: [ChangeKind; 13] = [
        ChangeKind::Begin,
        ChangeKind::Entry,
        ChangeKind::AmendLast,
        ChangeKind::AmendBeat,
        ChangeKind::Focus,
        ChangeKind::Timezone,
        ChangeKind::Agent,
        ChangeKind::StatedDay,
        ChangeKind::WrapWindow,
        ChangeKind::State,
        ChangeKind::ServedReset,
        ChangeKind::Key,
        ChangeKind::CharterTold,
    ];

    /// The token the store keeps.
    pub fn as_token(self) -> &'static str {
        match self {
            ChangeKind::Begin => "begin",
            ChangeKind::Entry => "entry",
            ChangeKind::AmendLast => "amend_last",
            ChangeKind::AmendBeat => "amend_beat",
            ChangeKind::Focus => "focus",
            ChangeKind::Timezone => "timezone",
            ChangeKind::Agent => "agent",
            ChangeKind::StatedDay => "stated_day",
            ChangeKind::WrapWindow => "wrap_window",
            ChangeKind::State => "state",
            ChangeKind::ServedReset => "served_reset",
            ChangeKind::Key => "key",
            ChangeKind::CharterTold => "charter_told",
        }
    }

    /// Parse a stored token; `None` for one this build does not know.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_token() == token)
    }

    /// **The field of the run this change is a change of**, which is the name
    /// `history` takes on a session. A run's starting focus is a change of its
    /// focus, and the three that write a journal entry are changes of the
    /// journal.
    pub fn field(self) -> &'static str {
        match self {
            ChangeKind::Begin | ChangeKind::Focus => "focus",
            ChangeKind::Entry | ChangeKind::AmendLast | ChangeKind::AmendBeat => JOURNAL,
            ChangeKind::Timezone => "timezone",
            ChangeKind::Agent => "agent",
            ChangeKind::StatedDay => "stated_day",
            ChangeKind::WrapWindow => "wrap_window",
            ChangeKind::State => "state",
            ChangeKind::ServedReset => "served_chars",
            ChangeKind::Key => "key",
            ChangeKind::CharterTold => "charter_told",
        }
    }
}

/// The name `history` takes on a session to trace the wordings of its journal
/// entries rather than one field.
pub const JOURNAL: &str = "journal";

/// **One change of a run, as it happened.**
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionChange {
    /// Which change this is for the run, counting from one.
    pub ordinal: usize,
    /// What changed. `None` for a record an older build appended, which said
    /// only that the run was written.
    pub changed: Option<ChangeKind>,
    /// What was kept of it, which not every change has.
    pub value: Option<String>,
    /// When the store made the record. `None` for a record an older build
    /// appended, which kept no moment.
    pub written_at: Option<Timestamp>,
}

/// **One wording of a journal entry.**
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Wording {
    /// The number the log stores it under. An imported entry keeps the old store's numbers, so
    /// they need not start at 1.
    pub revision: u64,
    /// The text the entry held.
    pub text: String,
    /// The moment the entry was marked as moved, for a wording that moved it.
    pub touched: Option<Timestamp>,
    /// When the store made the record.
    pub written_at: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A change belongs to the field a caller names it by**, and the journal
    /// entries' three kinds are changes of the journal.
    #[test]
    fn a_change_belongs_to_the_field_a_caller_names_it_by() {
        let fields: Vec<&str> = ChangeKind::ALL.into_iter().map(ChangeKind::field).collect();
        assert_eq!(
            fields,
            [
                "focus",
                "journal",
                "journal",
                "journal",
                "focus",
                "timezone",
                "agent",
                "stated_day",
                "wrap_window",
                "state",
                "served_chars",
                "key",
                "charter_told"
            ]
        );
    }

    /// **A token round-trips**, and a token no kind wears names none.
    #[test]
    fn a_token_round_trips() {
        for kind in ChangeKind::ALL {
            assert_eq!(ChangeKind::from_token(kind.as_token()), Some(kind));
        }
        assert_eq!(ChangeKind::from_token("nonesuch"), None);
    }
}
