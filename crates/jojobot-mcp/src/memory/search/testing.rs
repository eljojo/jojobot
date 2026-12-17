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
    /// each note through [`mail_coverage`] rather than reading the string out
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

/// The next coverage state — [`MailExcluded::next`]'s job for the type this
/// module does not own.
pub(crate) fn next_coverage(coverage: Coverage) -> Option<Coverage> {
    match coverage {
        Coverage::Unread => Some(Coverage::Partial(Behind::Unscanned)),
        Coverage::Partial(Behind::Unscanned) => Some(Coverage::Partial(Behind::Stale)),
        Coverage::Partial(Behind::Stale) => Some(Coverage::Partial(Behind::Unsettled)),
        Coverage::Partial(Behind::Unsettled) => Some(Coverage::Loaded),
        Coverage::Loaded => None,
    }
}

/// **Every note these two functions can put in an answer**, each labelled with
/// the state that produces it — the input to the surface's checks on the words
/// an agent is handed.
///
/// Both axes are walked rather than listed (see [`walk`]), so a coverage state
/// or a query-driven exclusion added later fails to compile here instead of
/// quietly going unread.
pub(crate) fn coverage_notes() -> Vec<(String, String)> {
    let mut found = vec![(
        "search's unreadable token-saving setting".into(),
        crate::settings::SETTING_UNREADABLE.to_string(),
    )];
    // The query answers ahead of coverage, so these notes are the same whatever
    // the index holds. One pass, not one per coverage state.
    for left_out in walk(MailExcluded::NotAsked, MailExcluded::next) {
        found.push((
            format!("search's mail coverage note ({left_out:?})"),
            mail_coverage(&left_out.query(), Coverage::Loaded).to_string(),
        ));
    }
    for coverage in walk(Coverage::Unread, next_coverage) {
        found.push((
            format!("search's memory coverage note ({coverage:?})"),
            memory_coverage(coverage).to_string(),
        ));
        found.push((
            format!("search's mail coverage note ({coverage:?})"),
            mail_coverage(&asking_for_mail(), coverage).to_string(),
        ));
        found.push((
            format!("search's sessions coverage note ({coverage:?})"),
            session_coverage(coverage).to_string(),
        ));
    }
    found
}
