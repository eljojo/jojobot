//! The receipt of the closures committed with a post in the shared State.

use super::*;

#[derive(Default)]
pub(super) struct Closed {
    pub(super) answered: Option<MessageId>,
    pub(super) older: Vec<MessageId>,
    changed: crate::changed::Changed,
}

impl Closed {
    pub(super) fn of(posting: &jojobot_domain::log::mail::Posting) -> Self {
        let mut changed = crate::changed::Changed::default();
        for step in &posting.transitions {
            if step.to == jojobot_domain::log::mail::To::Processed {
                changed = changed.and(crate::changed::Changed::value(
                    step.message.as_str(),
                    crate::changed::STATE,
                    Some(step.from.as_token()),
                    Some(mailbox::MessageState::Processed.as_token()),
                ));
            }
        }
        Self {
            answered: posting.answered.clone(),
            older: posting.older.clone(),
            changed,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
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
    let moved = if closed.is_empty() {
        "Nothing else in that box moved"
    } else {
        "What it closed is named under closed, each processed with a note naming this \
         message, and nothing else in that box moved"
    };
    format!(
        "The message is in {}'s box, waiting. {moved}, and nobody is obliged to read it before \
         they next open the box.{replaces}",
        message.mailbox.as_str(),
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
