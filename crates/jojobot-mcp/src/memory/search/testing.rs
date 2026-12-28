//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl MailExcluded {
    /// The next reason, so the note gathering walks every one of them — see
    /// [`walk`].
    pub(crate) fn next(self) -> Option<Self> {
        match self {
            MailExcluded::NotAsked => Some(MailExcluded::FactScoped),
            MailExcluded::FactScoped => Some(MailExcluded::TypeFiltered),
            MailExcluded::TypeFiltered => Some(MailExcluded::KindFiltered),
            MailExcluded::KindFiltered => None,
        }
    }

    /// A query that this reason answers for, so the gathering below reaches
    /// each note through [`mail_searched`] rather than reading the string out
    /// of [`note`](Self::note) and calling that the served text.
    pub(crate) fn query(self) -> SearchQuery {
        match self {
            MailExcluded::NotAsked => SearchQuery {
                include_mail: false,
                ..SearchQuery::default()
            },
            // These two ask for mail, or they never reach their own reason:
            // not-asked answers first, and it is the default.
            MailExcluded::FactScoped => SearchQuery {
                status: Some(FactStatus::Active),
                ..asking_for_mail()
            },
            MailExcluded::TypeFiltered => SearchQuery {
                answers_type: Some(DeclaredType::new("kiln-firing", Vec::new())),
                ..asking_for_mail()
            },
            MailExcluded::KindFiltered => SearchQuery {
                kind: Some(EntityKind::PERSON),
                ..asking_for_mail()
            },
        }
    }
}

/// **Every state of a kind, walked rather than listed.**
///
/// Each state names its successor in a `match`, so a state added to the enum
/// fails to compile at that `match` and has to be placed in the walk. A list
/// literal has no such relationship to its enum: it accepts a new state's
/// absence silently, which for the gathering below means a note no check ever
/// reads.
pub(crate) fn walk<T: Copy>(first: T, next: impl Fn(T) -> Option<T>) -> Vec<T> {
    let mut walked = vec![first];
    while let Some(state) = next(*walked.last().expect("the walk starts with one")) {
        walked.push(state);
    }
    walked
}

/// A query that asks for mail and narrows nothing else — the one shape whose
/// mail coverage is decided by the INDEX rather than by the query, so it is
/// what the coverage notes below are gathered through. `SearchQuery::default()`
/// leaves mail out, which would gather the not-asked note four times over.
pub(crate) fn asking_for_mail() -> SearchQuery {
    SearchQuery {
        include_mail: true,
        ..SearchQuery::default()
    }
}

/// **Every note a search can put in an answer about what it looked through**, each labelled
/// with the state that produces it — the input to the surface's checks on the words an agent
/// is handed.
///
/// The query-driven exclusions are walked rather than listed (see [`walk`]), so one added
/// later fails to compile here instead of quietly going unread.
pub(crate) fn coverage_notes() -> Vec<(String, String)> {
    let mut found = vec![(
        "search's unreadable token-saving setting".into(),
        crate::settings::SETTING_UNREADABLE.to_string(),
    )];
    for left_out in walk(MailExcluded::NotAsked, MailExcluded::next) {
        found.push((
            format!("search's mail note ({left_out:?})"),
            mail_searched(&left_out.query()).to_string(),
        ));
    }
    found.push((
        "search's mail note (searched)".into(),
        mail_searched(&asking_for_mail()).to_string(),
    ));
    found.push((
        "search's memory note (unsettled)".into(),
        memory_searched(true).to_string(),
    ));
    found
}
