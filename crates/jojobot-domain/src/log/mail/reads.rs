//! **The mail reads as the port answers them, from the State alone.** A read changes
//! nothing and appends nothing. A message that was set aside is on no board: it is
//! counted apart and reported by its box, never listed with the mail that is.

use super::Handles;
use super::prepare::{mailbox_view, message_view};
use super::{Sender, State, To};
use crate::mailbox::{
    Mailbox, MailboxError, MailboxName, Message, MessageEvent, MessageEventKind, MessageId,
    MessageState, validate_message_id,
};

/// **Every box, in the order the boxes were opened**, with its counts and the cards it
/// holds that are set aside or could not be read.
pub fn list_mailboxes(state: &State, handles: &dyn Handles) -> Vec<Mailbox> {
    state
        .boxes()
        .filter_map(|(id, ..)| mailbox_view(state, handles, id))
        .collect()
}

/// **Every readable message**, oldest first by the instant its sender declared, the order
/// the messages were filed in breaking a tie. A message set aside is not on the board.
pub fn scan_messages(state: &State, handles: &dyn Handles) -> Vec<Message> {
    board_where(state, handles, |_| true)
}

/// **The board's order, rendering only the messages `keep` names.** The order comes from
/// the ids alone, so a read that wants a few messages renders a few.
fn board_where(
    state: &State,
    handles: &dyn Handles,
    keep: impl Fn(&MessageId) -> bool,
) -> Vec<Message> {
    state
        .filed_in_order()
        .into_iter()
        .filter(|id| keep(id))
        .filter_map(|id| message_view(state, handles, id))
        .collect()
}

/// One message by id, or none when the State holds no readable message wearing it.
pub fn message_by_id(state: &State, handles: &dyn Handles, id: &MessageId) -> Option<Message> {
    message_view(state, handles, id)
}

/// The readable messages among these ids, in board order.
pub fn messages_by_id(state: &State, handles: &dyn Handles, ids: &[MessageId]) -> Vec<Message> {
    board_where(state, handles, |id| ids.contains(id))
}

/// **What these senders sent**, in board order. Nobody asked for is nobody found.
pub fn sent_by(state: &State, handles: &dyn Handles, senders: &[&str]) -> Vec<Message> {
    let wanted: std::collections::BTreeSet<&MessageId> = senders
        .iter()
        .filter_map(|handle| {
            handles
                .id_of(handle.trim())
                .map(Sender::Object)
                .or_else(|| {
                    handle
                        .trim()
                        .strip_prefix("app/")
                        .and_then(|name| crate::app::AppId::parse(name).ok())
                        .map(Sender::App)
                })
                .or_else(|| (handle.trim() == "jojobot").then_some(Sender::Jojobot))
        })
        .flat_map(|sender| state.sent_by(&sender).collect::<Vec<_>>())
        .collect();
    board_where(state, handles, |id| wanted.contains(id))
}

fn event_of(step: &super::Step) -> MessageEvent {
    MessageEvent {
        ordinal: step.ordinal as usize,
        kind: match step.to {
            To::Read => MessageEventKind::Read,
            To::Processed => MessageEventKind::Processed,
            To::Quarantined => MessageEventKind::Quarantined,
        },
        at: step.at,
        by_session: step.session.clone(),
        by_box: step.by_box.clone().map(MailboxName),
        prior_state: step.from.unwrap_or(MessageState::New),
        notes: step.notes.clone(),
        reason: step.reason.clone(),
    }
}

/// **Every change of state a message went through**, in the order they happened.
pub fn message_history(state: &State, id: &MessageId) -> Result<Vec<MessageEvent>, MailboxError> {
    validate_message_id(id)?;
    if state.posted(id).is_none() {
        return Err(MailboxError::UnknownMessage {
            attempted: id.to_string(),
        });
    }
    let mut events: Vec<MessageEvent> = state.history(id).iter().map(event_of).collect();
    events.sort_by_key(|event| event.ordinal);
    Ok(events)
}

/// Every message that went through a change, with its history, by id.
pub fn scan_message_events(state: &State) -> Vec<(MessageId, Vec<MessageEvent>)> {
    state
        .with_history()
        .map(|id| {
            let mut events: Vec<MessageEvent> = state.history(id).iter().map(event_of).collect();
            events.sort_by_key(|event| event.ordinal);
            (id.clone(), events)
        })
        .collect()
}
