//! The concrete mail handle. Reads borrow the writer's State; a command settles,
//! prepares and appends inside one job of that writer.

use std::sync::Arc;

use jiff::Timestamp;

use crate::clock::Clock;
use crate::log::LogError;
use crate::log::claims::{Serial, State as Claims, Written};
use crate::log::command::Log;
use crate::log::projection::{FamilyPort, FamilyView, Member};
use crate::log::sessions::Sessions;
use crate::mailbox::{
    Acting, Delivered, Delivery, Guarded, Mailbox, MailboxError, MailboxName, Message,
    MessageEvent, MessageId, MessageState, NewMessage, OwnerLookup, Quarantined, TakenBy,
};
use crate::memory::{EntityId, mention};
use crate::request::json_text;

use super::prepare::is_bot_box;
use super::{BoxId, Handles, Party, Posting, Prepared, Sender};

#[derive(Debug)]
pub struct Processing {
    pub messages: Vec<Message>,
    pub transitions: Vec<super::Transition>,
}

#[derive(Debug)]
pub enum PushStart {
    Send(Box<Message>),
    Over(super::PushEnd),
}

#[derive(Clone)]
pub struct Mail {
    log: Log,
    clock: Clock,
    draw: Arc<dyn Fn() -> String + Send + Sync>,
    pushing: bool,
}

/// **A message on its way into a box**, decided with whatever else its call saves.
pub struct Letter {
    pub message: NewMessage,
    owner: Option<(EntityId, BoxId)>,
    id: MessageId,
    pushing: bool,
}

impl Letter {
    /// Decide the post. A sender that `delivers` is handed its own waiting mail with it.
    pub fn decide(
        self,
        view: FamilyView<'_>,
        at: Timestamp,
        delivers: bool,
    ) -> Result<Prepared<Guarded<Posting>>, MailboxError> {
        let Letter {
            mut message,
            owner,
            id,
            pushing,
        } = self;
        let sender = sender(view.claims, message.sender.trim())?;
        let opening = match owner {
            None => None,
            Some((owner, new_box)) => match party(view.claims, &owner) {
                Some(party) => Some((party, new_box)),
                None => {
                    let candidates = match view.claims.unknown_entity(&owner) {
                        crate::memory::MemoryError::UnknownEntity { nearest, .. } => nearest,
                        _ => Vec::new(),
                    };
                    let unknown = Guarded::UnknownOwner {
                        attempted: owner,
                        candidates,
                    };
                    return Ok(Prepared::nothing(unknown));
                }
            },
        };
        let mine = match &sender {
            Sender::Object(id) => {
                let mut held = view.mail.boxes().filter(|(_, _, owner, _)| *owner == id);
                let one = held.next().map(|(id, _, _, counts)| (id, counts));
                if held.next().is_none() { one } else { None }
            }
            Sender::App(_) | Sender::Jojobot => None,
        }
        .filter(|(id, _)| is_bot_box(view.mail, view.claims, id));
        message.sender_mail_waiting_at_send = mine.as_ref().map(|(_, counts)| counts.new);
        let texts: Vec<_> = std::iter::once(message.body.as_str())
            .chain(message.subject.as_deref())
            .collect();
        refuse_forged(&texts)?;
        // The body and the subject are one write.
        let (body, subject) = (message.body.clone(), message.subject.clone());
        message.body = resolved_beside(view.claims, &body, subject.as_deref())?;
        message.subject = subject
            .as_deref()
            .map(|text| resolved_beside(view.claims, text, Some(&body)))
            .transpose()?;
        let post = super::Post {
            message: &message,
            id,
            caller_box: mine.map(|(id, _)| id).filter(|_| delivers),
            sender: &sender,
            handles: view.claims,
            kinds: &view.claims.kind_set(),
            at,
            push_at: pushing.then(jiff::Timestamp::now),
            open_for: opening
                .as_ref()
                .map(|(owner, new_box)| (owner, new_box.clone())),
        };
        let mut prepared = super::prepare_post(view.mail, post)?;
        if let Guarded::Written(posting) = &mut prepared.answer {
            render_messages(view.claims, std::iter::once(&mut posting.posted));
            let delivery = posting
                .delivery
                .iter_mut()
                .flat_map(|taken| &mut taken.messages);
            render_messages(view.claims, delivery.map(|taken| &mut taken.message));
        }
        Ok(prepared)
    }
}

impl Mail {
    pub fn over_log(port: Arc<dyn FamilyPort>, clock: Clock) -> Self {
        Self {
            log: Log::new(port, "mail"),
            clock,
            draw: Arc::new(|| crate::handle::draw(16)),
            pushing: false,
        }
    }

    /// The sessions handle over the port, the queue and the watcher of this one.
    pub fn sessions(&self) -> Sessions {
        Sessions::through(self.log.for_family("sessions"))
    }

    pub fn serialised_by(mut self, serial: Serial) -> Self {
        self.log = self.log.serialised_by(serial);
        self
    }

    /// Tell `watched` of each read and write of this handle and of every door it opens.
    pub fn watched_by(mut self, watched: crate::log::watch::Watched) -> Self {
        self.log = self.log.watched_by(watched);
        self
    }

    pub fn on_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn pushing(mut self) -> Self {
        self.pushing = true;
        self
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn drawing(mut self, draw: Arc<dyn Fn() -> String + Send + Sync>) -> Self {
        self.draw = draw;
        self
    }

    fn read<T>(
        &self,
        read: impl FnOnce(FamilyView<'_>) -> Result<T, MailboxError>,
    ) -> Result<T, MailboxError> {
        self.log
            .read(|view| {
                let claims = view.claims;
                read(view).map_err(|error| render_error(claims, error))
            })
            .unwrap_or_else(|| {
                Err(MailboxError::Store(
                    "the mail State is not available".into(),
                ))
            })
    }

    /// Probe availability before borrowing a view shared with other families.
    pub fn available(&self) -> bool {
        self.read(|_| Ok(())).is_ok()
    }

    /// The log position, rather than a second count of mail writes.
    pub fn changes(&self) -> Option<u64> {
        self.log.ask(|view| view.position.0)
    }

    pub async fn list_mailboxes(&self) -> Result<Vec<Mailbox>, MailboxError> {
        self.read(|view| Ok(super::list_mailboxes(view.mail, view.claims)))
    }

    /// Counts and age come from one State view; message bodies are not needed.
    pub async fn mailbox_counts(&self) -> Result<Vec<(Mailbox, Option<Timestamp>)>, MailboxError> {
        self.read(|view| {
            Ok(view
                .mail
                .boxes()
                .filter_map(|(id, ..)| {
                    super::mailbox_view(view.mail, view.claims, id)
                        .map(|mailbox| (mailbox, view.mail.oldest_new_sent_at(id)))
                })
                .collect())
        })
    }

    pub async fn scan_messages(&self) -> Result<Vec<Message>, MailboxError> {
        self.read(|view| {
            let mut messages = super::scan_messages(view.mail, view.claims);
            render_messages(view.claims, messages.iter_mut());
            Ok(messages)
        })
    }

    /// The [`select_messages`](super::select_messages) read, with its mentions written.
    pub async fn select_messages(
        &self,
        in_box: Option<&MailboxName>,
        author: Option<&str>,
        keep: impl Fn(&MailboxName, bool) -> bool + Send,
    ) -> Result<(Vec<Message>, usize), MailboxError> {
        self.read(|view| {
            let (mut messages, left_out) =
                super::select_messages(view.mail, view.claims, in_box, author, keep);
            render_messages(view.claims, messages.iter_mut());
            Ok((messages, left_out))
        })
    }

    pub async fn message_by_id(&self, id: &MessageId) -> Result<Option<Message>, MailboxError> {
        self.read(|view| {
            let mut message = super::message_by_id(view.mail, view.claims, id);
            render_messages(view.claims, message.iter_mut());
            Ok(message)
        })
    }

    pub async fn messages_by_id(&self, ids: &[MessageId]) -> Result<Vec<Message>, MailboxError> {
        self.read(|view| {
            let mut messages = super::messages_by_id(view.mail, view.claims, ids);
            render_messages(view.claims, messages.iter_mut());
            Ok(messages)
        })
    }

    pub async fn states_by_id(
        &self,
        ids: &[MessageId],
    ) -> Result<Vec<(MessageId, MessageState)>, MailboxError> {
        self.read(|view| Ok(super::states_by_id(view.mail, ids)))
    }

    pub async fn sent_by(&self, senders: &[&str]) -> Result<Vec<Message>, MailboxError> {
        self.read(|view| {
            let mut messages = super::sent_by(view.mail, view.claims, senders);
            render_messages(view.claims, messages.iter_mut());
            Ok(messages)
        })
    }

    pub async fn sent_listing(
        &self,
        sender: &str,
    ) -> Result<(String, Vec<(MessageId, MailboxName)>), MailboxError> {
        self.read(|view| Ok(super::sent_listing(view.mail, view.claims, sender)))
    }

    pub async fn message_history(&self, id: &MessageId) -> Result<Vec<MessageEvent>, MailboxError> {
        self.read(|view| {
            let mut history = super::message_history(view.mail, id)?;
            let kinds = view.claims.kind_set();
            let render = |text: &str| mention::rendered(&kinds, text, view.claims);
            for event in &mut history {
                event.notes = event.notes.as_deref().map(render);
                event.reason = event.reason.as_deref().map(render);
            }
            Ok(history)
        })
    }

    pub async fn create_mailbox(
        &self,
        name: &MailboxName,
        owner: &EntityId,
        override_token: Option<&str>,
    ) -> Result<Guarded<Mailbox>, MailboxError> {
        let name = name.clone();
        let owner = owner.clone();
        let token = override_token.map(str::to_string);
        let id = BoxId((self.draw)());
        self.execute(None, self.clock.now(), move |view| {
            crate::mailbox::validate_mailbox_name(&name)?;
            let kinds = view.claims.kind_set();
            crate::memory::validate_subject_in(&kinds, &owner)
                .map_err(|error| MailboxError::InvalidName(error.to_string()))?;
            let Some(found) = party(view.claims, &owner) else {
                let crate::memory::MemoryError::UnknownEntity { nearest, .. } =
                    view.claims.unknown_entity(&owner)
                else {
                    unreachable!()
                };
                return Ok(Prepared {
                    events: Vec::new(),
                    answer: (
                        Guarded::UnknownOwner {
                            attempted: owner,
                            candidates: nearest,
                        },
                        String::new(),
                    ),
                });
            };
            let prepared = super::prepare_create(
                view.mail,
                &kinds,
                &name,
                &found,
                &OwnerLookup::Known,
                token.as_deref(),
                id,
            )?;
            Ok(with_landed(
                prepared,
                format!("{{\"mailbox\":{}}}", json_text(name.as_str())),
            ))
        })
        .await
    }

    pub async fn repoint_owner(
        &self,
        from: &EntityId,
        to: &EntityId,
    ) -> Result<Option<Mailbox>, MailboxError> {
        let from = from.clone();
        let to = to.clone();
        self.execute(None, self.clock.now(), move |view| {
            let from = require_party(view.claims, &from)?;
            let to = require_party(view.claims, &to)?;
            let prepared = super::prepare_repoint(view.mail, view.claims, &from, &to)?;
            Ok(with_landed(
                prepared,
                format!("{{\"owner\":{}}}", json_text(to.handle.as_str())),
            ))
        })
        .await
    }

    /// The posted message, closures and sender delivery share one append.
    pub async fn post(
        &self,
        message: NewMessage,
        acting: Acting<'_>,
    ) -> Result<Guarded<Posting>, MailboxError> {
        self.post_inner(message, None, acting).await
    }

    /// Open an owner's first box in the post's own batch.
    pub async fn post_opening_box(
        &self,
        message: NewMessage,
        owner: &EntityId,
        acting: Acting<'_>,
    ) -> Result<Guarded<Posting>, MailboxError> {
        self.post_inner(message, Some(owner.clone()), acting).await
    }

    async fn post_inner(
        &self,
        message: NewMessage,
        owner: Option<EntityId>,
        acting: Acting<'_>,
    ) -> Result<Guarded<Posting>, MailboxError> {
        let letter = self.letter(message, owner);
        self.execute(acting.session.map(str::to_string), acting.at, move |view| {
            let prepared = letter.decide(view, acting.at, true)?;
            let landed = match &prepared.answer {
                Guarded::Written(posting) => format!(
                    "{{\"id\":{},\"answered\":{},\"older\":{},\"delivered\":{}}}",
                    json_text(posting.posted.id.as_str()),
                    posting
                        .answered
                        .as_ref()
                        .map_or_else(|| "null".into(), |id| json_text(id.as_str())),
                    ids_json(posting.older.iter()),
                    ids_json(posting.delivered.iter())
                ),
                _ => String::new(),
            };
            Ok(with_landed(prepared, landed))
        })
        .await
    }

    /// A message to leave in a box, or in the box of `owner`, which is opened when there is none.
    pub fn letter(&self, message: NewMessage, owner: Option<EntityId>) -> Letter {
        let id = MessageId((self.draw)());
        let owner = owner.map(|owner| (owner, BoxId((self.draw)())));
        Letter {
            message,
            owner,
            id,
            pushing: self.pushing,
        }
    }

    pub async fn post_message(
        &self,
        message: NewMessage,
    ) -> Result<Guarded<Message>, MailboxError> {
        let at = self.clock.now();
        let run = message.posted_by_session.clone();
        Ok(
            match self
                .post(
                    message,
                    Acting {
                        session: run.as_deref(),
                        at,
                    },
                )
                .await?
            {
                Guarded::Written(posting) => Guarded::Written(posting.posted),
                Guarded::Blocked {
                    attempted,
                    candidates,
                } => Guarded::Blocked {
                    attempted,
                    candidates,
                },
                Guarded::UnknownOwner {
                    attempted,
                    candidates,
                } => Guarded::UnknownOwner {
                    attempted,
                    candidates,
                },
            },
        )
    }

    pub async fn finish_post(
        &self,
        id: &MessageId,
        caller: &EntityId,
        already_delivered: Option<Vec<MessageId>>,
        acting: Acting<'_>,
    ) -> Result<Posting, MailboxError> {
        let id = id.clone();
        let caller = caller.clone();
        self.execute(acting.session.map(str::to_string), acting.at, move |view| {
            let mine = party(view.claims, &caller)
                .and_then(|party| {
                    let mut boxes = view
                        .mail
                        .boxes()
                        .filter(|(_, _, owner, _)| **owner == party.id);
                    let mine = boxes.next().map(|(id, ..)| id);
                    if boxes.next().is_none() { mine } else { None }
                })
                .filter(|id| is_bot_box(view.mail, view.claims, id));
            let mut prepared = super::prepare_finish_post(
                view.mail,
                view.claims,
                &id,
                mine,
                already_delivered.as_deref(),
                acting.at,
            )?;
            render_messages(view.claims, std::iter::once(&mut prepared.answer.posted));
            if let Some(delivery) = &mut prepared.answer.delivery {
                render_messages(
                    view.claims,
                    delivery.messages.iter_mut().map(|taken| &mut taken.message),
                );
            }
            let landed = format!("{{\"id\":{}}}", json_text(id.as_str()));
            Ok(with_landed(prepared, landed))
        })
        .await
    }

    pub async fn read_mailbox(
        &self,
        name: &MailboxName,
        taker: TakenBy,
        acting: Acting<'_>,
    ) -> Result<Guarded<Delivery>, MailboxError> {
        let name = name.clone();
        let at = acting.at;
        self.deliver(acting.session.map(str::to_string), at, move |view| {
            let mut prepared = super::prepare_read_box(view.mail, view.claims, &name, taker, at)?;
            let landed = match &mut prepared.answer {
                Guarded::Written(delivery) => {
                    render_messages(
                        view.claims,
                        delivery.messages.iter_mut().map(|taken| &mut taken.message),
                    );
                    format!(
                        "{{\"ids\":{}}}",
                        ids_json(
                            delivery
                                .messages
                                .iter()
                                .filter(|taken| !taken.seen_before)
                                .map(|taken| &taken.message.id)
                        )
                    )
                }
                _ => String::new(),
            };
            Ok(with_landed(prepared, landed))
        })
        .await
    }

    pub async fn read_message(
        &self,
        id: &MessageId,
        acting: Acting<'_>,
    ) -> Result<Delivered, MailboxError> {
        let id = id.clone();
        let at = acting.at;
        self.deliver(acting.session.map(str::to_string), at, move |view| {
            let mut prepared = super::prepare_read_message(view.mail, view.claims, &id, at)?;
            render_messages(view.claims, std::iter::once(&mut prepared.answer.message));
            Ok(with_landed(
                prepared,
                format!("{{\"id\":{}}}", json_text(id.as_str())),
            ))
        })
        .await
    }

    pub async fn process(
        &self,
        ids: &[MessageId],
        by: &MailboxName,
        notes: Option<&str>,
        acting: Acting<'_>,
    ) -> Result<Processing, MailboxError> {
        if ids.len() > 200 {
            return Err(MailboxError::InvalidMessage(
                "at most 200 messages can be processed in one call".into(),
            ));
        }
        let ids = ids.to_vec();
        let by = by.clone();
        let notes = notes.map(str::to_string);
        let at = acting.at;
        self.execute(acting.session.map(str::to_string), at, move |view| {
            let notes = notes
                .as_deref()
                .map(|text| {
                    refuse_forged(&[text])?;
                    resolved(view.claims, text)
                })
                .transpose()?;
            let mut prepared =
                super::prepare_process(view.mail, view.claims, &ids, &by, notes.as_deref(), at)?;
            render_messages(view.claims, prepared.answer.iter_mut());
            let transitions = prepared
                .events
                .iter()
                .filter_map(|event| match event {
                    super::MailEvent::MessageTransitioned(step) => Some(step.clone()),
                    _ => None,
                })
                .collect();
            Ok(Prepared {
                events: prepared.events,
                answer: (
                    Processing {
                        messages: prepared.answer,
                        transitions,
                    },
                    format!("{{\"processed\":{}}}", ids_json(ids.iter())),
                ),
            })
        })
        .await
    }

    pub async fn mark_processed(
        &self,
        id: &MessageId,
        by: &MailboxName,
        notes: Option<&str>,
        acting: Acting<'_>,
    ) -> Result<Message, MailboxError> {
        Ok(self
            .process(std::slice::from_ref(id), by, notes, acting)
            .await?
            .messages
            .remove(0))
    }

    pub async fn quarantine(
        &self,
        id: &MessageId,
        by: &MailboxName,
        reason: &str,
        acting: Acting<'_>,
    ) -> Result<Quarantined, MailboxError> {
        let id = id.clone();
        let by = by.clone();
        let reason = reason.to_string();
        let at = acting.at;
        self.execute(acting.session.map(str::to_string), at, move |view| {
            refuse_forged(&[&reason])?;
            let stored = resolved(view.claims, &reason)?;
            let mut prepared =
                super::prepare_quarantine(view.mail, view.claims, &id, &by, &stored, at)?;
            prepared.answer.reason = mention::rendered(
                &view.claims.kind_set(),
                &prepared.answer.reason,
                &Written(view.claims),
            );
            Ok(with_landed(
                prepared,
                format!("{{\"quarantined\":{}}}", json_text(id.as_str())),
            ))
        })
        .await
    }

    pub fn due_pushes(&self, at: jiff::Timestamp) -> Result<Vec<MessageId>, MailboxError> {
        self.read(|view| Ok(view.mail.due_pushes(at).map(|(_, id)| id.clone()).collect()))
    }

    pub fn next_push_due(&self) -> Result<Option<jiff::Timestamp>, MailboxError> {
        self.read(|view| {
            Ok(view
                .mail
                .due_pushes(jiff::Timestamp::MAX)
                .next()
                .map(|(at, _)| *at))
        })
    }

    pub async fn push_start(
        &self,
        id: &MessageId,
        at: jiff::Timestamp,
        policy: &crate::push::Policy,
    ) -> Result<Option<PushStart>, MailboxError> {
        let id = id.clone();
        let policy = *policy;
        self.execute(None, at, move |view| {
            let prepared = super::prepare_push_start(view.mail, &id, at, &policy);
            Ok(match prepared {
                Some(prepared) => {
                    let answer = match prepared.answer {
                        super::Due::Over(end) => PushStart::Over(end),
                        super::Due::Send => {
                            let mut message = super::message_view(view.mail, view.claims, &id)
                                .ok_or_else(|| MailboxError::UnknownMessage {
                                    attempted: id.to_string(),
                                })?;
                            render_messages(view.claims, std::iter::once(&mut message));
                            PushStart::Send(Box::new(message))
                        }
                    };
                    Prepared {
                        events: prepared.events,
                        answer: (Some(answer), String::new()),
                    }
                }
                None => Prepared {
                    events: Vec::new(),
                    answer: (None, String::new()),
                },
            })
        })
        .await
    }

    pub async fn push_result(
        &self,
        id: &MessageId,
        sent: bool,
        at: jiff::Timestamp,
        policy: &crate::push::Policy,
    ) -> Result<Option<jiff::Timestamp>, MailboxError> {
        let id = id.clone();
        let policy = *policy;
        self.execute(None, at, move |view| {
            Ok(
                super::prepare_push_result(view.mail, &id, sent, at, &policy)
                    .map(|prepared| with_landed(prepared, String::new()))
                    .unwrap_or(Prepared {
                        events: Vec::new(),
                        answer: (None, String::new()),
                    }),
            )
        })
        .await
    }

    /// A delivery without events can borrow State before entering the writer.
    async fn deliver<T: Send + 'static>(
        &self,
        run: Option<String>,
        at: jiff::Timestamp,
        prepare: impl Fn(FamilyView<'_>) -> Result<Prepared<(T, String)>, MailboxError> + Send + 'static,
    ) -> Result<T, MailboxError> {
        if let Some(answer) = self.log.read_or_write(|view| {
            if !view.mail.import_completed() {
                return None;
            }
            let claims = view.claims;
            match prepare(view) {
                Ok(prepared) => prepared.events.is_empty().then_some(Ok(prepared.answer.0)),
                Err(error) => Some(Err(render_error(claims, error))),
            }
        }) {
            return answer;
        }
        self.execute(run, at, prepare).await
    }

    async fn execute<T: Send + 'static>(
        &self,
        run: Option<String>,
        at: jiff::Timestamp,
        prepare: impl FnOnce(FamilyView<'_>) -> Result<Prepared<(T, String)>, MailboxError>
        + Send
        + 'static,
    ) -> Result<T, MailboxError> {
        self.log
            .execute(run, at, Member::Mail, |view| {
                let claims = view.claims;
                if !view.mail.import_completed() {
                    return Err(MailboxError::Store(
                        "mail writes wait until MailImportCompleted".into(),
                    ));
                }
                prepare(view).map_err(|error| render_error(claims, error))
            })
            .await
    }
}

impl Handles for Claims {
    fn handle_of(&self, id: &crate::log::ObjectId) -> Option<EntityId> {
        self.handle(id)
    }
    fn own_handle_of(&self, id: &crate::log::ObjectId) -> Option<EntityId> {
        self.own_handle(id)
    }
    fn id_of(&self, handle: &str) -> Option<crate::log::ObjectId> {
        self.address_object(handle).cloned()
    }
}

impl From<LogError> for MailboxError {
    fn from(error: LogError) -> Self {
        match error {
            LogError::Indeterminate => MailboxError::Indeterminate,
            LogError::Conflict => MailboxError::Conflict,
            LogError::Refused(reason) => MailboxError::Refused(reason),
            other => MailboxError::Store(other.to_string()),
        }
    }
}

fn render_error(claims: &Claims, mut error: MailboxError) -> MailboxError {
    if let MailboxError::QuarantinedOnPurpose { reason, .. } = &mut error {
        *reason = mention::rendered(&claims.kind_set(), reason, claims);
    }
    error
}

/// **The names mail is read with**: the State's, and `/N` also follows a spelling a
/// numbering collection gave up, so a missing member can follow the rename. A merged
/// collection keeps its typed numbered spelling, as other readers do.
struct MailNames<'a>(&'a Claims);

impl mention::Named for MailNames<'_> {
    fn wearer(&self, badge: &str) -> Option<EntityId> {
        self.0.wearer(badge)
    }

    fn holds(&self, handle: &EntityId) -> bool {
        self.0.holds(handle)
            || handle
                .as_str()
                .strip_suffix("/#")
                .map(|spelling| EntityId(spelling.into()))
                .is_some_and(|spelling| {
                    !self.0.is_folded_handle(&spelling) && self.0.numbers_at(&spelling)
                })
    }
}

/// Write each mention in these messages as the handle its thing wears now.
pub fn render_messages<'a>(claims: &Claims, messages: impl Iterator<Item = &'a mut Message>) {
    let kinds = claims.kind_set();
    let names = MailNames(claims);
    let render = |text: &str| {
        let (mut served, pieces) = mention::rendered_mapped(&kinds, text, &names);
        // Missing members have no badge. Follow the collection's rename without
        // writing the reader's unresolved marker into the stored message.
        for piece in pieces.into_iter().rev() {
            let handle = EntityId(text[piece.stored.start + 1..piece.stored.end].into());
            let Some((collection, number)) = crate::memory::numbered::numbered_handle(&handle)
            else {
                continue;
            };
            if let Some(current) = claims.own_handle_named(&collection) {
                let current = format!("@{current}/{number}");
                served.replace_range(piece.served, &mention::rendered(&kinds, &current, &names));
            }
        }
        served
    };
    for message in messages {
        message.body = render(&message.body);
        message.subject = message.subject.as_deref().map(render);
        message.notes = message.notes.as_deref().map(render);
    }
}

fn with_landed<T>(prepared: Prepared<T>, landed: String) -> Prepared<(T, String)> {
    Prepared {
        events: prepared.events,
        answer: (prepared.answer, landed),
    }
}

fn party(claims: &Claims, handle: &EntityId) -> Option<Party> {
    let found = claims.resolved_entity(handle)?;
    Some(Party {
        id: claims.resolve(&found.id.0)?.clone(),
        handle: found.id,
    })
}

fn require_party(claims: &Claims, handle: &EntityId) -> Result<Party, MailboxError> {
    party(claims, handle)
        .ok_or_else(|| MailboxError::InvalidMessage(format!("no object answers to {handle}")))
}

fn sender(claims: &Claims, spelling: &str) -> Result<Sender, MailboxError> {
    if let Some(found) = party(claims, &EntityId(spelling.to_string())) {
        return Ok(Sender::Object(found.id));
    }
    if let Some(name) = spelling.strip_prefix("app/") {
        return crate::app::AppId::parse(name)
            .map(Sender::App)
            .map_err(|error| MailboxError::InvalidMessage(error.to_string()));
    }
    if spelling == "jojobot" {
        return Ok(Sender::Jojobot);
    }
    Err(MailboxError::InvalidMessage(format!(
        "the sender {spelling:?} names no object or app"
    )))
}

fn resolved(claims: &Claims, text: &str) -> Result<String, MailboxError> {
    resolved_beside(claims, text, None)
}

fn resolved_beside(
    claims: &Claims,
    text: &str,
    beside: Option<&str>,
) -> Result<String, MailboxError> {
    mention::resolved_beside(
        &claims.kind_set(),
        text,
        beside.as_slice(),
        &Written(claims),
    )
    .map_err(|_| MailboxError::KindsNeverLoaded)
}

fn refuse_forged(texts: &[&str]) -> Result<(), MailboxError> {
    mention::forged_refusal(texts).map_or(Ok(()), |told| Err(MailboxError::InvalidMessage(told)))
}

fn ids_json<'a>(ids: impl Iterator<Item = &'a MessageId>) -> String {
    format!(
        "[{}]",
        ids.map(|id| json_text(id.as_str()))
            .collect::<Vec<_>>()
            .join(",")
    )
}
