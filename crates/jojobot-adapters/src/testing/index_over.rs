//! **An index over a State a case states by its documents**: the events those documents
//! stand for are replayed into a State, and the index is filled from it as the serving
//! index is.

use std::sync::Arc;

use jojobot_domain::log::claims::emit::{Served, claim_body};
use jojobot_domain::log::claims::import::live;
use jojobot_domain::log::claims::{
    ClaimEvent, FieldValue, KeyId, KindId, ObjectBody, Reads, State,
};
use jojobot_domain::log::mail::{BoxId, Imported, ImportedState, MailEvent, Posted, Sender};
use jojobot_domain::log::projection::{self, FamilyLender, FamilyView, Member};
use jojobot_domain::log::sessions::{SessionEvent, Started};
use jojobot_domain::log::{Event, ObjectId, Position, RecordId, RunId, SessionCardId};
use jojobot_domain::mailbox::{Message, MessageState};
use jojobot_domain::memory::search::DocScan;
use jojobot_domain::memory::{Boot, Entity, EntityId, FactAddress, MemoryError, WriteClass};

use crate::search::{FullTextIndex, taken_of, taken_whole};

/// **The State a log of these things and claims replays to.** A document's id is the
/// permanent key of its thing. A handle a claim names and no document holds is a thing of
/// its own, with its slug for a name, because an event names what exists.
fn state_of(docs: &[DocScan]) -> State {
    let at = jiff::Timestamp::UNIX_EPOCH;
    let things: Vec<&Entity> = docs.iter().filter_map(|doc| doc.entity.as_ref()).collect();
    let key = |handle: &EntityId| {
        ObjectId(
            docs.iter()
                .find(|doc| doc.entity.as_ref().is_some_and(|held| held.id == *handle))
                .map_or_else(|| handle.to_string(), |doc| doc.doc_id.clone()),
        )
    };
    // The id the import files a claim under, so a source no document holds is still an address.
    let record = |claim: &FactAddress| RecordId(format!("{}/{}", claim.home, claim.local));
    let mut events = Vec::new();
    let mut create = |thing: &Entity, prose: &str| {
        let mut metadata: std::collections::BTreeMap<String, String> =
            [("prose".to_string(), prose.to_string())].into();
        if let Some(archived) = &thing.archived {
            metadata.insert("archived_reason".into(), archived.reason.clone());
            metadata.insert("archived_at".into(), archived.at.to_string());
        }
        events.push(ClaimEvent::ObjectCreated {
            object: key(&thing.id),
            body: ObjectBody {
                kind: KindId(thing.kind.as_token().to_string()),
                parent: thing.parent.as_ref().map(key),
                name: thing.name.clone(),
                source: thing.source.clone(),
                aliases: thing.aliases.clone(),
                boot: None,
                metadata,
                archived: thing.archived.is_some(),
                bound_to: None,
            },
        });
        events.push(ClaimEvent::AddressBound {
            object: key(&thing.id),
            address: thing.id.to_string(),
        });
    };
    for (doc, thing) in docs.iter().zip(&things) {
        create(thing, &doc.prose);
    }
    let claims = || docs.iter().flat_map(|doc| &doc.facts);
    let mut named: Vec<EntityId> = claims()
        .flat_map(|fact| {
            let links = fact.field_links.values().flatten();
            let edge = fact.edge.iter().map(|edge| &edge.object);
            fact.refs.iter().chain(links).chain(edge)
        })
        .filter(|handle| things.iter().all(|thing| thing.id != **handle))
        .cloned()
        .collect();
    named.sort();
    named.dedup();
    for handle in &named {
        let slug = handle.as_str().split(':').next_back().unwrap_or_default();
        create(
            &Entity {
                folded_names: Vec::new(),
                kind: handle.kind().expect("a claim names a well-formed handle"),
                id: handle.clone(),
                name: slug.to_string(),
                aliases: Vec::new(),
                source: "user-named".into(),
                crm: None,
                parent: None,
                boot: Boot::OnDemand,
                merged_into: None,
                badge: None,
                archived: None,
            },
            "",
        );
    }
    let mut ordinals: std::collections::BTreeMap<(ObjectId, String), u64> = Default::default();
    for fact in claims() {
        let home = key(&fact.home);
        events.push(ClaimEvent::RecordCreated {
            record: record(&fact.address()),
            claim: claim_body(
                fact,
                Served {
                    home: home.clone(),
                    label: fact.id.0.clone(),
                    edge: fact
                        .edge
                        .as_ref()
                        .map(|edge| (edge.shape.as_token().to_string(), key(&edge.object))),
                    derived_from: fact.derived_from.as_ref().map(record),
                    refs: fact.refs.iter().map(key).collect(),
                    stands_for: fact.stands_for.iter().map(record).collect(),
                },
            ),
        });
        for (field, value) in &fact.fields {
            let ordinal = ordinals.entry((home.clone(), field.clone())).or_default();
            *ordinal += 1;
            events.push(ClaimEvent::FieldWritten {
                record: record(&fact.address()),
                subject: home.clone(),
                key: KeyId(field.clone()),
                ordinal: *ordinal,
                class: if fact.sets.contains(field) {
                    WriteClass::Sets
                } else {
                    WriteClass::Stays
                },
                write: FieldValue::Set(value.clone()),
                targets: fact
                    .field_links
                    .get(field)
                    .into_iter()
                    .flatten()
                    .map(key)
                    .collect(),
            });
        }
    }
    let events: Vec<_> = events
        .into_iter()
        .map(|event| live(event, at, None))
        .collect();
    State::replay(&events)
}

/// **The events a board of these messages stands for.** A box is opened for a bot of its own
/// name, and a sender is the object whose id is the text the message names it by.
fn mail_events(board: &[Message]) -> Vec<MailEvent> {
    let owner = |message: &Message| ObjectId(format!("bot:{}", message.mailbox));
    let boxes: std::collections::BTreeMap<_, _> = board
        .iter()
        .map(|message| (message.mailbox.to_string(), message))
        .collect();
    let opened = boxes.values().map(|message| MailEvent::MailboxCreated {
        box_id: BoxId(message.mailbox.to_string()),
        name: message.mailbox.clone(),
        owner: owner(message),
    });
    let told = board.iter().map(|message| {
        MailEvent::MessageImported(Box::new(Imported {
            posted: Posted {
                message: message.id.clone(),
                box_id: BoxId(message.mailbox.to_string()),
                sender: Sender::Object(ObjectId(message.sender.clone())),
                recipient: owner(message),
                subject: message.subject.clone(),
                body: message.body.clone(),
                in_reply_to: None,
                thread_root: message.id.clone(),
                supersedes: None,
                sent_at: message.sent_at,
                sender_mail_waiting_at_send: None,
                posted_by_session: None,
            },
            state: match message.state {
                MessageState::New => ImportedState::New,
                MessageState::Read => ImportedState::Read,
                MessageState::Processed => ImportedState::Processed,
                MessageState::Superseded => panic!("a replacement makes a message superseded"),
            },
            taken_by: None,
            notes: None,
            history: Vec::new(),
        }))
    });
    opened.chain(told).collect()
}

/// A run as a case states it: its bot's handle, its focus and its beats, each with its id.
#[derive(Clone)]
pub struct Told {
    pub id: String,
    pub bot: String,
    pub focus: String,
    pub beats: Vec<(String, String)>,
}

/// The events a run stands for.
fn run_events(told: &Told) -> Vec<SessionEvent> {
    let run = RunId(told.id.clone());
    let at = jiff::Timestamp::UNIX_EPOCH;
    let started = SessionEvent::SessionStarted(Started {
        run: run.clone(),
        card: SessionCardId(told.id.clone()),
        bot: ObjectId(told.bot.clone()),
        focus: told.focus.clone(),
        started_at: at,
        timezone: None,
        started_on: None,
    });
    let beats =
        (1..)
            .zip(&told.beats)
            .map(|(ordinal, (id, text))| SessionEvent::JournalEntryWritten {
                run: run.clone(),
                entry: jojobot_domain::session::EntryId(id.clone()),
                ordinal,
                at,
                on: None,
                text: text.clone(),
                beat: None,
                closing: false,
                closing_focus: None,
            });
    std::iter::once(started).chain(beats).collect()
}

/// The State of a case, lent to the index.
#[derive(Default)]
struct Held(std::sync::Mutex<projection::State>);

impl FamilyLender for Held {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        read(self.0.lock().expect("the State").family_view(Position(0)));
        true
    }
}

/// **An index over a State a case states by its documents.** It reads as the index.
pub struct IndexOver {
    state: Arc<Held>,
    index: Arc<FullTextIndex>,
}

impl std::ops::Deref for IndexOver {
    type Target = FullTextIndex;
    fn deref(&self) -> &FullTextIndex {
        &self.index
    }
}

impl IndexOver {
    pub fn new(docs: &[DocScan]) -> IndexOver {
        let state = Arc::new(Held::default());
        let reads = Reads::new(state.clone(), Arc::new(|| Ok(())));
        let index = FullTextIndex::over(reads, Default::default()).expect("index opens");
        let over = IndexOver {
            state,
            index: Arc::new(index),
        };
        over.hold(docs).expect("the State is taken in");
        over
    }

    /// The index itself, to change before anything else holds it.
    pub fn index_mut(&mut self) -> &mut FullTextIndex {
        Arc::get_mut(&mut self.index).expect("nothing else holds the index yet")
    }

    /// The index, for a search port over it.
    pub fn index(&self) -> Arc<FullTextIndex> {
        self.index.clone()
    }

    /// The State moves on, and nothing tells the index.
    pub fn moves_to(&self, docs: &[DocScan]) {
        self.state.0.lock().expect("the State").claims = state_of(docs);
    }

    /// The State holds these and nothing else, and the index reads the whole of it.
    pub fn hold(&self, docs: &[DocScan]) -> Result<(), MemoryError> {
        self.moves_to(docs);
        self.index
            .take(true, || self.index.reads().at(taken_whole)?)
            .map(drop)
    }

    /// The State holds these, and the index reads the one thing that was written.
    pub fn write(&self, docs: &[DocScan], touched: &str) -> Result<(), MemoryError> {
        self.moves_to(docs);
        let touched = [EntityId(touched.into())];
        self.index
            .take(false, || {
                self.index.reads().at(|state| taken_of(state, &touched))?
            })
            .map(drop)
    }

    /// The board holds these messages and nothing else, and the index reads the whole of it.
    pub fn mail(&self, board: &[Message]) -> Result<(), MemoryError> {
        self.board_is(board);
        self.index.owe(|owed| owed.every = true);
        self.index.read_words()
    }

    /// The board holds these messages, and the index reads only the ones a write touched.
    pub fn post(&self, board: &[Message], touched: &[Message]) -> Result<(), MemoryError> {
        self.board_is(board);
        self.index.owe(|owed| {
            for event in mail_events(touched) {
                owed.note(&Member::Mail(Event::new("", 0, None, event)));
            }
        });
        self.index.read_words()
    }

    fn board_is(&self, board: &[Message]) {
        self.state.0.lock().expect("the State").mail =
            jojobot_domain::log::mail::State::replay(&mail_events(board)).expect("a board");
    }

    /// These runs and no other have been worked, and the index reads the whole of them.
    pub fn runs(&self, worked: &[Told]) -> Result<(), MemoryError> {
        self.worked_are(worked);
        self.index.owe(|owed| owed.every = true);
        self.index.read_words()
    }

    /// These runs have been worked, and the index reads only the one a write touched.
    pub fn beat(&self, worked: &[Told], touched: &Told) -> Result<(), MemoryError> {
        self.worked_are(worked);
        self.index.owe(|owed| {
            for event in run_events(touched) {
                owed.note(&Member::Sessions(Event::new("", 0, None, event)));
            }
        });
        self.index.read_words()
    }

    fn worked_are(&self, worked: &[Told]) {
        let mut sessions = jojobot_domain::log::sessions::State::default();
        for event in worked.iter().flat_map(run_events) {
            sessions.apply(&event).expect("a run");
        }
        self.state.0.lock().expect("the State").sessions = sessions;
    }
}
