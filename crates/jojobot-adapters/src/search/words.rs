//! **The mail and the runs in the index.** A write only notes which of them it changed, and
//! the next search reads those from the State, so a post or a beat waits for no index.

use super::*;
use jojobot_domain::log::mail::{self, MailEvent, To};
use jojobot_domain::log::projection::{FamilyView, Member};
use jojobot_domain::log::sessions::{self, SessionEvent};
use jojobot_domain::log::{ObjectId, RunId};
use jojobot_domain::mailbox::MessageId;
use jojobot_domain::memory::mention;
use std::collections::BTreeSet;

/// **What changed since the index last read it.**
#[derive(Debug, Default)]
pub(crate) struct Owed {
    /// Every message and run: nothing was read yet, or a name they mention moved.
    pub every: bool,
    /// The index has read them at least once.
    pub read: bool,
    messages: BTreeSet<MessageId>,
    runs: BTreeSet<RunId>,
}

impl Owed {
    /// Every message and every run.
    pub fn every() -> Self {
        Owed {
            every: true,
            ..Owed::default()
        }
    }

    /// Note what an event changed of the words the index holds. A message that moves between
    /// states keeps its words, unless it is set aside: then it is on no board.
    pub fn note(&mut self, member: &Member) {
        match member {
            Member::Mail(event) => match &event.payload {
                MailEvent::MessagePosted(posted) => {
                    self.messages.insert(posted.message.clone());
                }
                MailEvent::MessageTransitioned(step) if step.to == To::Quarantined => {
                    self.messages.insert(step.message.clone());
                }
                MailEvent::MessageImported(row) => {
                    self.messages.insert(row.posted.message.clone());
                }
                MailEvent::MailboxRepointed { .. } => self.every = true,
                _ => {}
            },
            Member::Sessions(event) => match &event.payload {
                SessionEvent::SessionChanged { run, .. }
                | SessionEvent::JournalEntryWritten { run, .. }
                | SessionEvent::JournalEntryRevised { run, .. } => {
                    self.runs.insert(run.clone());
                }
                SessionEvent::SessionImported(row) => {
                    self.runs.insert(row.started.run.clone());
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// The documents a reading of this replaces.
    fn scope(&self, f: &Fields) -> Vec<Term> {
        if self.every {
            return [CLASS_MESSAGE, CLASS_SESSION]
                .map(|class| Term::from_field_text(f.class, class))
                .to_vec();
        }
        self.messages
            .iter()
            .map(|id| Term::from_field_text(f.message_id, id.as_str()))
            .chain(
                self.runs
                    .iter()
                    .map(|run| Term::from_field_text(f.session_id, &run.0)),
            )
            .collect()
    }
}

/// The handle a run's bot wears now.
fn worn(view: FamilyView<'_>, bot: &ObjectId) -> EntityId {
    view.claims
        .handle(bot)
        .unwrap_or_else(|| EntityId(bot.0.clone()))
}

impl FullTextIndex {
    /// Say that a write changed what the mail or the runs say.
    pub(crate) fn owe(&self, note: impl FnOnce(&mut Owed)) {
        note(&mut self.owed.lock().expect("owed words poisoned"));
    }

    /// **Bring the mail and the runs level with the State.** It reads nothing when no write
    /// changed them. What is owed stays noted until it is in the index, and a second search
    /// waits for the first, so each one finds the write its caller was answered for.
    pub fn read_words(&self) -> Result<(), MemoryError> {
        let mut owed = self.owed.lock().expect("owed words poisoned");
        if !owed.every && owed.messages.is_empty() && owed.runs.is_empty() {
            return Ok(());
        }
        let documents = self.reads.over(|view| {
            let mut documents = self.mail_documents(view, &owed)?;
            documents.extend(self.run_documents(view, &owed)?);
            Ok::<_, MemoryError>(documents)
        })??;
        let mut writer = self.writer.write().expect("index writer poisoned");
        let mut settling = Settling::begin(self, &mut writer, owed.scope(&self.fields))?;
        for document in documents {
            settling.put(document)?;
        }
        settling.finish()?;
        *owed = Owed {
            read: true,
            ..Owed::default()
        };
        Ok(())
    }

    /// **The owed messages on the board, less those in a box a person owns**: that mail is
    /// read by nobody who speaks through search, so its text never enters the index.
    ///
    /// Everything on the envelope is searchable, and not only the body: the box and the
    /// sender are how a reader asks what one box said about the kiln.
    fn mail_documents(
        &self,
        view: FamilyView<'_>,
        owed: &Owed,
    ) -> Result<Vec<TantivyDocument>, MemoryError> {
        let mut messages = if owed.every {
            mail::scan_messages(view.mail, view.claims)
        } else {
            owed.messages
                .iter()
                .filter_map(|id| mail::message_by_id(view.mail, view.claims, id))
                .collect()
        };
        if messages.is_empty() {
            return Ok(Vec::new());
        }
        let public: HashSet<_> = mail::list_mailboxes(view.mail, view.claims)
            .into_iter()
            .filter(|held| !held.is_private())
            .map(|held| held.name)
            .collect();
        messages.retain(|message| public.contains(&message.mailbox));
        mail::render_messages(view.claims, messages.iter_mut());
        let f = &self.fields;
        messages
            .into_iter()
            .map(|message| {
                Ok(doc!(
                    f.class => CLASS_MESSAGE,
                    f.rank_priority => relevance::CURRENT,
                    f.text => format!(
                        "{} {} {} {}",
                        message.subject.unwrap_or_default(),
                        message.body,
                        message.sender,
                        message.mailbox,
                    ),
                    f.message_id => message.id.as_str(),
                    f.mail_box => message.mailbox.as_str(),
                    f.mail_sender => message.sender.as_str(),
                    f.payload => payload_json(&Payload::Message(message.id))?,
                ))
            })
            .collect()
    }

    /// **The beats of the owed runs, one document each**: a run is a list of beats, and a hit
    /// on the whole run would leave a reader to find the line.
    ///
    /// Every bot's runs are here. Who may read one is decided when a query asks.
    fn run_documents(
        &self,
        view: FamilyView<'_>,
        owed: &Owed,
    ) -> Result<Vec<TantivyDocument>, MemoryError> {
        let runs: Vec<_> = if owed.every {
            sessions::chronicles(view.sessions).collect()
        } else {
            owed.runs
                .iter()
                .filter_map(|run| sessions::chronicle(view.sessions, run))
                .collect()
        };
        let texts: Vec<_> = runs
            .iter()
            .flat_map(|run| std::iter::once(run.focus).chain(run.entries.iter().map(|e| &*e.text)))
            .collect();
        let roster = view.claims.roster_for(&texts);
        let render = |text: &str| mention::rendered(&roster.kinds, text, &roster);
        let f = &self.fields;
        let mut documents = Vec::new();
        for run in runs {
            let bot = worn(view, run.bot);
            let focus = render(run.focus);
            for entry in run.entries {
                let text = render(&entry.text);
                documents.push(doc!(
                    f.class => CLASS_SESSION,
                    f.rank_priority => relevance::SESSION,
                    f.text => format!("{text} {focus}"),
                    f.session_passage => serde_json::to_string(&(&bot.0, &run.card.0, &text))
                        .map_err(store_err)?,
                    f.session_id => run.run.0.as_str(),
                    f.owner => bot.0.as_str(),
                    f.payload => payload_json(&Payload::Beat {
                        run: run.run.clone(),
                        entry: entry.id.clone(),
                    })?,
                ));
            }
        }
        Ok(documents)
    }

    /// A message hit, as the State holds the message now. `None` for one set aside.
    pub(super) fn message_hit(
        &self,
        view: FamilyView<'_>,
        id: &MessageId,
        terms: &[String],
    ) -> Option<Hit> {
        let mut message = mail::message_by_id(view.mail, view.claims, id)?;
        mail::render_messages(view.claims, std::iter::once(&mut message));
        Some(Hit::Message {
            snippet: self.snippet(&message.body, terms),
            message,
        })
    }

    /// A hit on one beat, with the run it belongs to and the bot that owns the run.
    pub(super) fn beat_hit(
        &self,
        view: FamilyView<'_>,
        run: &RunId,
        entry: &jojobot_domain::session::EntryId,
        terms: &[String],
    ) -> Option<Hit> {
        let run = sessions::chronicle(view.sessions, run)?;
        let text = &run.entries.iter().find(|held| held.id == *entry)?.text;
        let roster = view.claims.roster_for(&[text, run.focus]);
        let render = |text: &str| mention::rendered(&roster.kinds, text, &roster);
        Some(Hit::Session {
            snippet: self.snippet(&render(text), terms),
            session: jojobot_domain::session::SessionId(run.card.0.clone()),
            bot: worn(view, run.bot),
            working_on: Some(render(run.focus)).filter(|focus| !focus.is_empty()),
        })
    }
}
