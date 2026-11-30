//! The concrete mail handle. Reads borrow the writer's State; a command settles,
//! prepares and appends inside one job of that writer.

use std::sync::{Arc, Mutex};

use crate::clock::Clock;
use crate::log::claims::{Serial, State as Claims};
use crate::log::projection::{FamilyPort, FamilyView, Member};
use crate::log::{Event, LogError, RequestId, RunId};
use crate::mailbox::{
    Acting, Delivered, Delivery, Guarded, Mailbox, MailboxError, MailboxName, Message,
    MessageEvent, MessageId, NewMessage, OwnerLookup, Quarantined, TakenBy,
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
    port: Arc<dyn FamilyPort>,
    serial: Option<Serial>,
    clock: Clock,
    draw: Arc<dyn Fn() -> String + Send + Sync>,
    pushing: bool,
}

impl Mail {
    pub fn over_log(port: Arc<dyn FamilyPort>, clock: Clock) -> Self {
        Self {
            port,
            serial: None,
            clock,
            draw: Arc::new(|| crate::handle::draw(16)),
            pushing: false,
        }
    }

    pub fn serialised_by(mut self, serial: Serial) -> Self {
        self.serial = Some(serial);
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
        let mut read = Some(read);
        let mut answer = None;
        if !self.port.lend(&mut |view| {
            let claims = view.claims;
            answer = Some(
                read.take().expect("the State is lent once")(view)
                    .map_err(|error| render_error(claims, error)),
            );
        }) {
            return Err(MailboxError::Store(
                "the mail State is not available".into(),
            ));
        }
        answer.expect("the lender ran the read")
    }

    /// The log position, rather than a second count of mail writes.
    pub fn changes(&self) -> Option<u64> {
        self.read(|view| Ok(view.position.0)).ok()
    }

    pub async fn list_mailboxes(&self) -> Result<Vec<Mailbox>, MailboxError> {
        self.read(|view| Ok(super::list_mailboxes(view.mail, &Names(view.claims))))
    }

    pub async fn scan_messages(&self) -> Result<Vec<Message>, MailboxError> {
        self.read(|view| {
            let mut messages = super::scan_messages(view.mail, &Names(view.claims));
            render_messages(view.claims, messages.iter_mut());
            Ok(messages)
        })
    }

    pub async fn message_by_id(&self, id: &MessageId) -> Result<Option<Message>, MailboxError> {
        self.read(|view| {
            let mut message = super::message_by_id(view.mail, &Names(view.claims), id);
            render_messages(view.claims, message.iter_mut());
            Ok(message)
        })
    }

    pub async fn messages_by_id(&self, ids: &[MessageId]) -> Result<Vec<Message>, MailboxError> {
        self.read(|view| {
            let mut messages = super::messages_by_id(view.mail, &Names(view.claims), ids);
            render_messages(view.claims, messages.iter_mut());
            Ok(messages)
        })
    }

    pub async fn sent_by(&self, senders: &[&str]) -> Result<Vec<Message>, MailboxError> {
        self.read(|view| {
            let mut messages = super::sent_by(view.mail, &Names(view.claims), senders);
            render_messages(view.claims, messages.iter_mut());
            Ok(messages)
        })
    }

    pub async fn message_history(&self, id: &MessageId) -> Result<Vec<MessageEvent>, MailboxError> {
        self.read(|view| {
            let mut history = super::message_history(view.mail, id)?;
            render_history(view.claims, &mut history);
            Ok(history)
        })
    }

    pub async fn scan_message_events(
        &self,
    ) -> Result<Vec<(MessageId, Vec<MessageEvent>)>, MailboxError> {
        self.read(|view| Ok(super::scan_message_events(view.mail)))
    }

    pub async fn unchanged_delivery(
        &self,
        name: &MailboxName,
        taker: TakenBy,
    ) -> Result<Option<Delivery>, MailboxError> {
        self.read(|view| {
            let prepared = super::prepare_read_box(
                view.mail,
                &Names(view.claims),
                name,
                taker,
                self.clock.now(),
            )?;
            if !prepared.events.is_empty() {
                return Ok(None);
            }
            match prepared.answer {
                Guarded::Written(mut delivery) => {
                    render_messages(
                        view.claims,
                        delivery.messages.iter_mut().map(|taken| &mut taken.message),
                    );
                    Ok(Some(delivery))
                }
                _ => Ok(None),
            }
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
            let prepared = super::prepare_repoint(view.mail, &Names(view.claims), &from, &to)?;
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
        mut message: NewMessage,
        owner: Option<EntityId>,
        acting: Acting<'_>,
    ) -> Result<Guarded<Posting>, MailboxError> {
        let id = MessageId((self.draw)());
        let new_box = owner.as_ref().map(|_| BoxId((self.draw)()));
        let run = acting.session.map(str::to_string);
        let pushing = self.pushing;
        self.execute(run, acting.at, move |view| {
            let sender = sender(view.claims, message.sender.trim())?;
            let opening = match owner.as_ref() {
                Some(owner) => match party(view.claims, owner) {
                    Some(party) => Some(party),
                    None => {
                        let crate::memory::MemoryError::UnknownEntity { nearest, .. } =
                            view.claims.unknown_entity(owner)
                        else {
                            unreachable!()
                        };
                        return Ok(Prepared {
                            events: Vec::new(),
                            answer: (
                                Guarded::UnknownOwner {
                                    attempted: owner.clone(),
                                    candidates: nearest,
                                },
                                String::new(),
                            ),
                        });
                    }
                },
                None => None,
            };
            let mine = match &sender {
                Sender::Object(id) => {
                    let mut held = view.mail.boxes().filter(|(_, _, owner, _)| *owner == id);
                    let one = held.next().map(|(id, _, _, counts)| (id, counts));
                    if held.next().is_none() { one } else { None }
                }
                Sender::App(_) | Sender::Jojobot => None,
            }
            .filter(|(id, _)| is_bot_box(view.mail, &Names(view.claims), id));
            message.sender_mail_waiting_at_send = mine.as_ref().map(|(_, counts)| counts.new);
            let texts: Vec<_> = std::iter::once(message.body.as_str())
                .chain(message.subject.as_deref())
                .collect();
            refuse_forged(&texts)?;
            let roster = write_names(view.claims, &texts);
            message.body = resolved(&message.body, &roster)?;
            message.subject = message
                .subject
                .as_deref()
                .map(|text| resolved(text, &roster))
                .transpose()?;
            let mut prepared = super::prepare_post(
                view.mail,
                super::Post {
                    message: &message,
                    id,
                    caller_box: mine.map(|(id, _)| id),
                    sender: &sender,
                    handles: &Names(view.claims),
                    kinds: &view.claims.kind_set(),
                    at: acting.at,
                    push_at: pushing.then(jiff::Timestamp::now),
                    open_for: opening
                        .as_ref()
                        .map(|owner| (owner, new_box.expect("an opening has a drawn box id"))),
                },
            )?;
            let landed = match &mut prepared.answer {
                Guarded::Written(posting) => {
                    render_messages(view.claims, std::iter::once(&mut posting.posted));
                    if let Some(delivery) = &mut posting.delivery {
                        render_messages(
                            view.claims,
                            delivery.messages.iter_mut().map(|taken| &mut taken.message),
                        );
                    }
                    format!(
                        "{{\"id\":{},\"answered\":{},\"older\":{},\"delivered\":{}}}",
                        json_text(posting.posted.id.as_str()),
                        posting
                            .answered
                            .as_ref()
                            .map_or_else(|| "null".into(), |id| json_text(id.as_str())),
                        ids_json(posting.older.iter()),
                        ids_json(posting.delivered.iter())
                    )
                }
                _ => String::new(),
            };
            Ok(with_landed(prepared, landed))
        })
        .await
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
                .filter(|id| is_bot_box(view.mail, &Names(view.claims), id));
            let mut prepared = super::prepare_finish_post(
                view.mail,
                &Names(view.claims),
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
        if let Ok(Some(answer)) = self.read(|view| {
            if !view.mail.import_completed() {
                return Ok(None);
            }
            let mut prepared =
                super::prepare_read_box(view.mail, &Names(view.claims), name, taker, acting.at)?;
            if !prepared.events.is_empty() {
                return Ok(None);
            }
            if let Guarded::Written(delivery) = &mut prepared.answer {
                render_messages(
                    view.claims,
                    delivery.messages.iter_mut().map(|taken| &mut taken.message),
                );
            }
            Ok(Some(prepared.answer))
        }) {
            return Ok(answer);
        }
        let name = name.clone();
        let at = acting.at;
        self.execute(acting.session.map(str::to_string), at, move |view| {
            let mut prepared =
                super::prepare_read_box(view.mail, &Names(view.claims), &name, taker, at)?;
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
        self.execute(acting.session.map(str::to_string), at, move |view| {
            let mut prepared =
                super::prepare_read_message(view.mail, &Names(view.claims), &id, at)?;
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
                    resolved(text, &write_names(view.claims, &[text]))
                })
                .transpose()?;
            let mut prepared = super::prepare_process(
                view.mail,
                &Names(view.claims),
                &ids,
                &by,
                notes.as_deref(),
                at,
            )?;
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
            let roster = write_names(view.claims, &[&reason]);
            let stored = resolved(&reason, &roster)?;
            let mut prepared =
                super::prepare_quarantine(view.mail, &Names(view.claims), &id, &by, &stored, at)?;
            prepared.answer.reason =
                mention::rendered(&roster.kinds, &prepared.answer.reason, &roster);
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
                            let mut message =
                                super::message_view(view.mail, &Names(view.claims), &id)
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

    async fn execute<T: Send + 'static>(
        &self,
        run: Option<String>,
        at: jiff::Timestamp,
        prepare: impl FnOnce(FamilyView<'_>) -> Result<Prepared<(T, String)>, MailboxError>
        + Send
        + 'static,
    ) -> Result<T, MailboxError> {
        if self.serial.is_none() && self.port.needs_the_writer() {
            return Err(MailboxError::Store("the mail handle has no writer".into()));
        }
        let me = self.clone();
        let work = async move {
            me.port.settle().await.map_err(mail_error)?;
            let prepared = me.read(|view| {
                if !view.mail.import_completed() {
                    return Err(MailboxError::Store(
                        "mail writes wait until MailImportCompleted".into(),
                    ));
                }
                prepare(view)
            })?;
            let (answer, landed) = prepared.answer;
            if prepared.events.is_empty() {
                return Ok(answer);
            }
            let reservation = crate::request::take();
            let actor = Some(
                crate::log::claims::job::current()
                    .map(|job| job.actor)
                    .or_else(|| {
                        reservation
                            .as_ref()
                            .map(|held| crate::actor::Actor::Bot(held.request().bot.clone()))
                    })
                    .unwrap_or_else(|| crate::actor::Actor::System("jojobot".into())),
            );
            let request = reservation
                .as_ref()
                .map(|held| RequestId(held.request().id.as_str().to_string()));
            let part = reservation
                .as_ref()
                .and_then(|held| held.part().map(str::to_string));
            let members = prepared
                .events
                .into_iter()
                .map(|payload| {
                    Member::Mail(Event {
                        event_kind: String::new(),
                        meaning_version: 0,
                        actor: actor.clone(),
                        run: run.clone().map(RunId),
                        session_card: None,
                        request: request.clone(),
                        part: part.clone(),
                        occurred_at: None,
                        written_at: Some(at),
                        imported_source_time: None,
                        payload,
                    })
                })
                .collect();
            me.port
                .submit(reservation.map(|held| (held, landed)), members, at)
                .await
                .map_err(mail_error)?;
            Ok(answer)
        };
        let Some(serial) = &self.serial else {
            return work.await;
        };
        let slot = Arc::new(Mutex::new(None));
        let put = slot.clone();
        serial(Box::pin(async move {
            let answer = work.await;
            *put.lock().expect("the mail answer slot") = Some(answer);
        }))
        .await;
        slot.lock()
            .expect("the mail answer slot")
            .take()
            .expect("the writer ran the mail command")
    }
}

struct Names<'a>(&'a Claims);
impl Handles for Names<'_> {
    fn handle_of(&self, id: &crate::log::ObjectId) -> Option<EntityId> {
        self.0.handle(id)
    }
    fn own_handle_of(&self, id: &crate::log::ObjectId) -> Option<EntityId> {
        self.0.own_handle(id)
    }
    fn id_of(&self, handle: &str) -> Option<crate::log::ObjectId> {
        self.0.resolve(handle).cloned()
    }
}

fn mail_error(error: LogError) -> MailboxError {
    match error {
        LogError::Indeterminate => MailboxError::Indeterminate,
        LogError::Conflict => MailboxError::Conflict,
        LogError::Refused(reason) => MailboxError::Refused(reason),
        other => MailboxError::Store(other.to_string()),
    }
}

fn known(claims: &Claims, texts: &[&str]) -> mention::Roster {
    let kinds = claims.kind_set();
    let wanted = mention::wanted_by(&kinds, texts);
    mention::Roster {
        known: claims.names_read(&wanted).known,
        kinds,
        ..Default::default()
    }
}

fn render_error(claims: &Claims, mut error: MailboxError) -> MailboxError {
    if let MailboxError::QuarantinedOnPurpose { reason, .. } = &mut error {
        let roster = known(claims, &[reason]);
        *reason = mention::rendered(&roster.kinds, reason, &roster);
    }
    error
}

fn render_messages<'a>(claims: &Claims, messages: impl Iterator<Item = &'a mut Message>) {
    let mut messages: Vec<_> = messages.collect();
    let roster = {
        let texts: Vec<_> = messages
            .iter()
            .flat_map(|message| {
                std::iter::once(message.body.as_str())
                    .chain(message.subject.as_deref())
                    .chain(message.notes.as_deref())
            })
            .collect();
        known(claims, &texts)
    };
    for message in &mut messages {
        message.body = mention::rendered(&roster.kinds, &message.body, &roster);
        message.subject = message
            .subject
            .as_deref()
            .map(|text| mention::rendered(&roster.kinds, text, &roster));
        message.notes = message
            .notes
            .as_deref()
            .map(|text| mention::rendered(&roster.kinds, text, &roster));
    }
}

fn render_history(claims: &Claims, history: &mut [MessageEvent]) {
    let roster = {
        let texts: Vec<_> = history
            .iter()
            .flat_map(|event| {
                event
                    .notes
                    .as_deref()
                    .into_iter()
                    .chain(event.reason.as_deref())
            })
            .collect();
        known(claims, &texts)
    };
    for event in history {
        event.notes = event
            .notes
            .as_deref()
            .map(|text| mention::rendered(&roster.kinds, text, &roster));
        event.reason = event
            .reason
            .as_deref()
            .map(|text| mention::rendered(&roster.kinds, text, &roster));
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

fn write_names(claims: &Claims, texts: &[&str]) -> mention::Roster {
    let kinds = claims.kind_set();
    let names = claims.names_read(&mention::wanted_by(&kinds, texts));
    let mut known = names.known;
    known.extend(names.members);
    mention::Roster {
        known,
        offers: names.offers,
        kinds,
    }
}

fn resolved(text: &str, roster: &mention::Roster) -> Result<String, MailboxError> {
    mention::resolved(&roster.kinds, text, &roster.known)
        .map_err(|_| MailboxError::KindsNeverLoaded)
}

fn refuse_forged(texts: &[&str]) -> Result<(), MailboxError> {
    if texts.iter().any(|text| mention::forged_mark(text)) {
        return Err(MailboxError::InvalidMessage(format!(
            "the text carries '{}' followed by a badge, which is how jojobot stores a link to a thing, and only jojobot writes it. Write @kind:slug to link a thing, or leave the '{}' off.",
            mention::MARK,
            mention::MARK
        )));
    }
    Ok(())
}

fn ids_json<'a>(ids: impl Iterator<Item = &'a MessageId>) -> String {
    format!(
        "[{}]",
        ids.map(|id| json_text(id.as_str()))
            .collect::<Vec<_>>()
            .join(",")
    )
}
