//! **The operator's own mail, and what sits in a bot's, as a page sees it.** A look takes no
//! delivery. The two acts are the only writes a page can reach, and each moves the operator's own
//! mail and nobody else's.

use jojobot_domain::actor::Actor;
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::mailbox::{Mailbox, MailboxError, Message, MessageId};
use jojobot_domain::memory::{EntityId, EntityKind, INSTANCE_RECORD, MemoryError, OPERATOR};

/// What the instance's record makes of its operator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperatorIs {
    /// The record or the key is absent.
    Nobody,
    /// The record holds a handle of another kind, so there is no operator yet.
    NotAPerson(EntityId),
    Person(EntityId),
}

/// **The operator, as the verbs and the window both read them.** A record that cannot be read is
/// an error and never "nobody" (rule 130).
pub fn operator_of(reads: &Reads) -> Result<OperatorIs, MemoryError> {
    let fields = match reads.fields(&EntityId(INSTANCE_RECORD.into())) {
        Err(MemoryError::UnknownEntity { .. }) => Default::default(),
        fields => fields?,
    };
    let held = fields
        .get(OPERATOR)
        .map(|held| held.trim())
        .filter(|held| !held.is_empty());
    let held = held.map(|held| EntityId(held.into()));
    Ok(match held {
        None => OperatorIs::Nobody,
        Some(held) if held.kind() == Some(EntityKind::PERSON) => OperatorIs::Person(held),
        Some(held) => OperatorIs::NotAPerson(held),
    })
}

/// Why an act changed nothing. Each is a different repair, so a page says each apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    NoOperator,
    NotAPerson(EntityId),
    /// The instance's record could not be read.
    RecordUnreadable(String),
    /// The message is not the operator's.
    NotTheirs,
    /// The write itself failed.
    Failed(String),
}

/// What a page holds for mail.
#[derive(Clone)]
pub struct MailPage {
    reads: Reads,
    writes: Writes,
}

impl MailPage {
    pub fn new(reads: Reads, writes: Writes) -> Self {
        Self { reads, writes }
    }

    pub fn operator(&self) -> Result<OperatorIs, MemoryError> {
        operator_of(&self.reads)
    }

    /// The mail of one bot or person, oldest first, and how much there is in each state.
    pub fn of(&self, owner: &EntityId) -> Result<(Mailbox, Vec<Message>), MailboxError> {
        self.reads.mail(|post| {
            let owner = post
                .owner(owner)
                .ok_or_else(|| MailboxError::NoReader(owner.clone()))?;
            let mail = post
                .mail_of(owner)
                .into_iter()
                .filter_map(|letter| post.message(letter));
            Ok((post.count(owner), mail.collect()))
        })?
    }

    /// Take delivery of one message of the operator's.
    pub async fn open(&self, id: &MessageId) -> Result<EntityId, Refused> {
        let (operator, id) = (self.theirs(id)?, id.clone());
        let opened = self.writes.mail(Actor::Operator, None, move |post, at| {
            post.read_one(&id, at)
        });
        opened.await.map_err(|e| Refused::Failed(e.to_string()))?;
        Ok(operator)
    }

    /// Mark one message of the operator's processed, with a note where there is one.
    pub async fn finish(&self, id: &MessageId, note: Option<&str>) -> Result<EntityId, Refused> {
        let operator = self.theirs(id)?;
        let (owner, id, note) = (operator.clone(), id.clone(), note.map(str::to_string));
        let finished = self.writes.mail(Actor::Operator, None, move |post, at| {
            post.finish(std::slice::from_ref(&id), &owner, note.as_deref(), at)
        });
        finished.await.map_err(|e| Refused::Failed(e.to_string()))?;
        Ok(operator)
    }

    /// The operator, once the message is theirs.
    fn theirs(&self, id: &MessageId) -> Result<EntityId, Refused> {
        let operator = match self.operator() {
            Ok(OperatorIs::Person(operator)) => operator,
            Ok(OperatorIs::Nobody) => return Err(Refused::NoOperator),
            Ok(OperatorIs::NotAPerson(held)) => return Err(Refused::NotAPerson(held)),
            Err(e) => return Err(Refused::RecordUnreadable(e.to_string())),
        };
        let held = self
            .reads
            .mail(|post| Some(post.message(post.mail.letter(id)?)?.to));
        match held {
            Ok(Some(to)) if to == operator => Ok(operator),
            Ok(_) => Err(Refused::NotTheirs),
            Err(e) => Err(Refused::Failed(e.to_string())),
        }
    }
}
