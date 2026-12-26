//! **The mail reads as the port answers them, from the State alone.** A read changes
//! nothing and appends nothing. A message that was set aside is on no board: it is
//! counted apart and reported by its box, never listed with the mail that is.

use super::Handles;
use super::prepare::{mailbox_view, message_view, sender_name};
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
    rendered(state, handles, state.filed_in_order())
}

/// **The messages a reader may have**, in board order, and how many it may not. `keep`
/// judges box and authorship before a message is built; `in_box` bounds both.
pub fn select_messages(
    state: &State,
    handles: &dyn Handles,
    in_box: Option<&MailboxName>,
    author: Option<&str>,
    keep: impl Fn(&MailboxName, bool) -> bool,
) -> (Vec<Message>, usize) {
    let author = author
        .and_then(|held| handles.id_of(held))
        .map(Sender::Object);
    let mut left_out = 0;
    let mut wanted = state.filed_in_order();
    wanted.retain(|id| {
        let held = state.posted(id);
        let Some((posted, (name, _))) =
            held.and_then(|posted| Some((posted, state.box_of(&posted.box_id)?)))
        else {
            return false;
        };
        if in_box.is_some_and(|only| only != name) {
            return false;
        }
        let kept = keep(name, author.as_ref() == Some(&posted.sender));
        left_out += usize::from(!kept);
        kept
    });
    (rendered(state, handles, wanted), left_out)
}

/// The messages these ids name, in the order given.
fn rendered(state: &State, handles: &dyn Handles, ids: Vec<&MessageId>) -> Vec<Message> {
    ids.into_iter()
        .filter_map(|id| message_view(state, handles, id))
        .collect()
}

/// One message by id, or none when the State holds no readable message wearing it.
pub fn message_by_id(state: &State, handles: &dyn Handles, id: &MessageId) -> Option<Message> {
    message_view(state, handles, id)
}

/// The readable messages among these ids, in board order.
pub fn messages_by_id(state: &State, handles: &dyn Handles, ids: &[MessageId]) -> Vec<Message> {
    rendered(state, handles, state.in_filed_order(ids))
}

/// The served state of each of these ids that has one: no message is built for it. A
/// message set aside has none, as it is on no board.
pub fn states_by_id(state: &State, ids: &[MessageId]) -> Vec<(MessageId, MessageState)> {
    ids.iter()
        .filter_map(|id| Some((id.clone(), state.served_state(id)?)))
        .collect()
}

/// **What these senders sent**, in board order. Nobody asked for is nobody found.
pub fn sent_by(state: &State, handles: &dyn Handles, senders: &[&str]) -> Vec<Message> {
    let wanted = senders
        .iter()
        .filter_map(|handle| sender_of(handles, handle))
        .flat_map(|sender| state.sent_by(&sender).collect::<Vec<_>>());
    rendered(state, handles, state.in_filed_order(wanted))
}

/// **One sender's mail as ids and boxes**, in board order, with the name its messages
/// are served under: enough to narrow and count it without building any message.
pub fn sent_listing(
    state: &State,
    handles: &dyn Handles,
    sender: &str,
) -> (String, Vec<(MessageId, MailboxName)>) {
    let Some(found) = sender_of(handles, sender) else {
        return (sender.to_string(), Vec::new());
    };
    let listed = state
        .in_filed_order(state.sent_by(&found))
        .into_iter()
        .filter_map(|id| {
            let (name, _) = state.box_of(&state.posted(id)?.box_id)?;
            Some((id.clone(), name.clone()))
        })
        .collect();
    (sender_name(handles, &found), listed)
}

fn sender_of(handles: &dyn Handles, handle: &str) -> Option<Sender> {
    let handle = handle.trim();
    handles
        .id_of(handle)
        .map(Sender::Object)
        .or_else(|| {
            handle
                .strip_prefix("app/")
                .and_then(|name| crate::app::AppId::parse(name).ok())
                .map(Sender::App)
        })
        .or_else(|| (handle == "jojobot").then_some(Sender::Jojobot))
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
