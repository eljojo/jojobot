//! The receipt of the closures committed with a post in the shared State.

use super::*;
use jojobot_domain::log::mail::{NotClosed, To};

#[derive(Default)]
pub(super) struct Closed {
    pub(super) answered: Option<MessageId>,
    pub(super) older: Vec<MessageId>,
    not_closed: Option<(MessageId, NotClosed)>,
    changed: crate::changed::Changed,
}

impl Closed {
    pub(super) fn of(posting: &jojobot_domain::log::mail::Posting) -> Self {
        let mut changed = crate::changed::Changed::default();
        for step in &posting.changes {
            if step.to == To::Processed {
                changed = changed.and(crate::changed::Changed::value(
                    step.message.as_str(),
                    crate::changed::STATE,
                    Some(step.from.as_token()),
                    Some(mailbox::MessageState::Processed.as_token()),
                ));
            }
        }
        let closed = posting
            .changes
            .iter()
            .filter(|step| step.to == To::Processed);
        let closed = closed.map(|step| step.message.clone());
        Self {
            answered: posting.answered.clone(),
            older: closed
                .filter(|id| posting.answered.as_ref() != Some(id))
                .collect(),
            not_closed: posting.not_closed.clone(),
            changed,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.closed_nothing() && self.not_closed.is_none()
    }

    fn closed_nothing(&self) -> bool {
        self.answered.is_none() && self.older.is_empty()
    }

    pub(super) fn receipt(&self) -> serde_json::Value {
        let mut block = serde_json::Map::new();
        if let Some(answered) = &self.answered {
            block.insert("answered".into(), answered.as_str().into());
        }
        if !self.older.is_empty() {
            block.insert(
                "older_on_the_thread".into(),
                self.older
                    .iter()
                    .map(|id| serde_json::Value::from(id.as_str()))
                    .collect(),
            );
        }
        if let Some((answered, why)) = &self.not_closed {
            let why = match why {
                NotClosed::Unreadable => "jojobot cannot read it, so it cannot be closed",
                NotClosed::SetAside => "it is set aside, so it cannot be closed",
            };
            block.insert(
                "not_closed".into(),
                serde_json::json!({ "id": answered.as_str(), "why": why }),
            );
        }
        serde_json::Value::Object(block)
    }

    pub(super) fn into_changed(self) -> crate::changed::Changed {
        self.changed
    }
}

/// **What a post left standing**, from the message and what the post closed. The
/// mail the same call took delivery of is added by [`took`].
pub(super) fn what_a_post_left_standing(message: &Message, closed: &Closed) -> String {
    let replaces = match &message.supersedes {
        Some(replaced) => format!(
            " It replaces {replaced}: if that one is still unread, its reader is handed this \
             one instead and is told that {replaced} was replaced."
        ),
        None => String::new(),
    };
    let moved = if closed.closed_nothing() {
        "Nothing else in that box moved"
    } else {
        "What it closed is named under closed, each processed with a note naming this \
         message, and nothing else in that box moved"
    };
    let left_open = match &closed.not_closed {
        Some(_) => " The message it answers was not closed: closed.not_closed says why.",
        None => "",
    };
    format!(
        "The message is in {}'s box, waiting. {moved}, and nobody is obliged to read it before \
         they next open the box.{replaces}{left_open}",
        box_name(&message.to),
    )
}

/// **The mail the same call took delivery of**, for the postcondition.
pub(super) fn took(collected: u64) -> String {
    match collected {
        0 => String::new(),
        n => format!(
            " This call also took delivery of {n} of your own: they are out of new and yours to \
             finish with mark_processed."
        ),
    }
}
