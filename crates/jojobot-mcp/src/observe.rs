//! **What a call came to, told to whatever watches this process.**
//!
//! The handler counts every call it answers in the store, under the bot and the
//! day (see [`crate::calls`]). A process can also keep its own numbers, for a
//! scraper to read. Each answered request is observed, including a replay of a
//! stored receipt. Persisted usage counts the original call only; replaying it
//! spends no second accounting entry.
//!
//! What the observer is told is closed: the verb's name, which the router
//! bounds, a word from [`CallEnd`], and how long the call took. No argument, no
//! handle and no text a caller sent reaches it.

use std::time::Duration;

use jojobot_domain::usage::CallOutcome;

use crate::answer::FixBy;

/// **The crate's version**, which moves only when the crate does.
pub const VERSION: &str = crate::SERVER_VERSION;

/// **The build this process runs**: the identifier that tells one deployment
/// from the next, as `ping` serves it.
pub const BUILD: &str = env!("JOJOBOT_BUILD");

/// **How a call ended**, in the words a scraper's label holds: answered, or
/// refused with the word that says who fixes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CallEnd {
    /// The verb answered.
    Answered,
    /// Refused, and the same call may succeed.
    Retry,
    /// Refused, and the call itself must change.
    Change,
    /// Refused, and only a person can fix it.
    Person,
    /// Refused with no word, or with a word that is none of the three.
    Refused,
}

impl CallEnd {
    /// Every word a call can end with, so a reader can hold a label to the set.
    pub const ALL: [CallEnd; 5] = [
        CallEnd::Answered,
        CallEnd::Retry,
        CallEnd::Change,
        CallEnd::Person,
        CallEnd::Refused,
    ];

    /// The word on the label.
    pub fn as_str(self) -> &'static str {
        match self {
            CallEnd::Answered => "answered",
            CallEnd::Retry => FixBy::Retry.as_token(),
            CallEnd::Change => FixBy::Change.as_token(),
            CallEnd::Person => FixBy::Person.as_token(),
            CallEnd::Refused => "refused",
        }
    }

    /// **The end of a call as the store counts it.** The word a refusal carries
    /// is text in an answer, so it is matched against the three the build
    /// writes, and anything else is a plain refusal.
    pub(crate) fn of(outcome: &CallOutcome) -> Self {
        match outcome {
            CallOutcome::Landed => CallEnd::Answered,
            CallOutcome::Refused { fix_by, .. } => match fix_by.as_deref() {
                Some(word) if word == FixBy::Retry.as_token() => CallEnd::Retry,
                Some(word) if word == FixBy::Change.as_token() => CallEnd::Change,
                Some(word) if word == FixBy::Person.as_token() => CallEnd::Person,
                _ => CallEnd::Refused,
            },
        }
    }
}

/// The requested shape of recall. Argument values never become labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecallShape {
    Subject,
    SubjectFacts,
    Kind,
    View,
    Follow,
    Records,
    Selection,
}

impl RecallShape {
    pub(crate) fn of(args: Option<&serde_json::Map<String, serde_json::Value>>) -> Self {
        let present = |name| {
            args.and_then(|args| args.get(name))
                .is_some_and(|value| !value.is_null())
        };
        if present("follow") {
            Self::Follow
        } else if present("history_record") || present("records") {
            Self::Records
        } else if present("view") {
            Self::View
        } else if present("subject") {
            if args
                .and_then(|args| args.get("facts"))
                .and_then(serde_json::Value::as_bool)
                == Some(true)
            {
                Self::SubjectFacts
            } else {
                Self::Subject
            }
        } else if present("kind") {
            Self::Kind
        } else {
            Self::Selection
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Subject => "subject",
            Self::SubjectFacts => "subject_facts",
            Self::Kind => "kind",
            Self::View => "view",
            Self::Follow => "follow",
            Self::Records => "records",
            Self::Selection => "selection",
        }
    }
}

/// **Told once for every answered request**, including a stored receipt replay.
pub trait CallObserver: Send + Sync {
    /// `verb` is the name the call is counted under, which the router bounds:
    /// a name it serves, or `unserved`.
    fn call_answered(&self, verb: &str, end: CallEnd, refusal_code: &str, elapsed: Duration);

    /// The same duration sample, classified without any caller-selected text.
    fn recall_answered(&self, _shape: RecallShape, _elapsed: Duration) {}
}

/// The bounded label on the same event the weekly and run counts keep.
pub fn refusal_code(outcome: &CallOutcome) -> &str {
    match outcome {
        CallOutcome::Landed => "",
        CallOutcome::Refused { code: None, .. } => "",
        CallOutcome::Refused {
            code: Some(code), ..
        } => bounded_refusal_code(code),
    }
}

/// Only the served closed vocabulary can become a metric label.
pub fn bounded_refusal_code(code: &str) -> &str {
    if code.is_empty() || crate::answer::listed_refusal_code(code) {
        code
    } else {
        "unlisted"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_keeps_its_word_and_a_word_the_build_never_writes_is_a_plain_refusal() {
        let refused = |word: Option<&str>| {
            CallEnd::of(&CallOutcome::Refused {
                fix_by: word.map(str::to_string),
                code: None,
            })
        };
        assert_eq!(CallEnd::of(&CallOutcome::Landed), CallEnd::Answered);
        assert_eq!(refused(Some("retry")), CallEnd::Retry);
        assert_eq!(refused(Some("change")), CallEnd::Change);
        assert_eq!(refused(Some("person")), CallEnd::Person);
        assert_eq!(refused(None), CallEnd::Refused);
        assert_eq!(refused(Some("@person:milhouse")), CallEnd::Refused);
    }

    /// The words are what a scraper's label stores, and nothing outside this
    /// process declares them, so the literals are pinned here.
    #[test]
    fn the_words_on_the_label_are_pinned() {
        let words: Vec<&str> = CallEnd::ALL.iter().map(|end| end.as_str()).collect();
        assert_eq!(words, ["answered", "retry", "change", "person", "refused"]);
    }
}
