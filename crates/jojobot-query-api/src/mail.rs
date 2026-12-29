//! **The operator's own mail, and what sits in a bot's, as a page sees it.** A look takes no
//! delivery. The two acts are the only writes a page can reach, and each moves the operator's own
//! mail and nobody else's.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jojobot_domain::actor::Actor;
use jojobot_domain::log::claims::{Moment, Reads, Writes};
use jojobot_domain::log::command::Prepared;
use jojobot_domain::log::mail::{MailEvent, Post};
use jojobot_domain::mailbox::{Mailbox, Message, MessageId, no_reader};
use jojobot_domain::memory::{EntityId, EntityKind, MemoryError, OPERATOR};
use jojobot_domain::request::in_time;

/// What the instance's record makes of its operator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperatorIs {
    /// The record or the key is absent.
    Nobody,
    /// The record holds a handle of another kind, so there is no operator yet.
    NotAPerson(EntityId),
    Person(EntityId),
}

impl OperatorIs {
    /// Who these fields of the instance's record name.
    pub fn of(fields: &BTreeMap<String, String>) -> OperatorIs {
        let held = fields.get(OPERATOR).map(|held| held.trim());
        let held = held.filter(|held| !held.is_empty());
        match held.map(|held| EntityId(held.into())) {
            None => OperatorIs::Nobody,
            Some(held) if held.kind() == Some(EntityKind::PERSON) => OperatorIs::Person(held),
            Some(held) => OperatorIs::NotAPerson(held),
        }
    }
}

/// **The operator, as the verbs and the window both read them.**
pub fn operator_of(reads: &Reads) -> OperatorIs {
    OperatorIs::of(&reads.instance_fields())
}

/// Why an act changed nothing. Each is a different repair, so a page says each apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    NoOperator,
    NotAPerson(EntityId),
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

    pub fn operator(&self) -> OperatorIs {
        operator_of(&self.reads)
    }

    /// The mail of one bot or person, oldest first, and how much there is in each state, as
    /// the page's moment holds it.
    pub fn of(now: &Moment, owner: &EntityId) -> Result<(Mailbox, Vec<Message>), MemoryError> {
        let post = Post::from(now.view());
        let owner = post.owner(owner).ok_or_else(|| no_reader(owner))?;
        let mail = post
            .mail_of(owner)
            .into_iter()
            .filter_map(|letter| post.message(letter));
        Ok((post.count(owner), mail.collect()))
    }

    /// Take delivery of one message of the operator's.
    pub async fn open(&self, id: &MessageId) -> Result<EntityId, Refused> {
        let (operator, id) = (self.theirs(id)?, id.clone());
        self.save(move |post, at| post.read_one(&id, at)).await?;
        Ok(operator)
    }

    /// Mark one message of the operator's processed, with a note where there is one.
    pub async fn finish(&self, id: &MessageId, note: Option<&str>) -> Result<EntityId, Refused> {
        let operator = self.theirs(id)?;
        let (owner, id, note) = (operator.clone(), id.clone(), note.map(str::to_string));
        let finish = move |post: Post<'_>, at| {
            post.finish(std::slice::from_ref(&id), &owner, note.as_deref(), at)
        };
        self.save(finish).await?;
        Ok(operator)
    }

    /// Save an act of the operator, whose page waits no longer than any other caller.
    async fn save<T: Send + 'static>(
        &self,
        act: impl Fn(Post<'_>, Timestamp) -> Result<Prepared<MailEvent, T>, MemoryError>
        + Send
        + 'static,
    ) -> Result<T, Refused> {
        let writes = self.writes.clone();
        let saved = in_time(async move { writes.mail(Actor::Operator, None, act).await }).await;
        saved
            .and_then(|saved| saved)
            .map_err(|e| Refused::Failed(e.to_string()))
    }

    /// The operator, once the message is theirs.
    fn theirs(&self, id: &MessageId) -> Result<EntityId, Refused> {
        let operator = match self.operator() {
            OperatorIs::Person(operator) => operator,
            OperatorIs::Nobody => return Err(Refused::NoOperator),
            OperatorIs::NotAPerson(held) => return Err(Refused::NotAPerson(held)),
        };
        let to = |post: Post<'_>| Some(post.message(post.mail.letter(id)?)?.to);
        match self.reads.mail(to) {
            Some(to) if to == operator => Ok(operator),
            _ => Err(Refused::NotTheirs),
        }
    }
}
