//! **The write executor**: the steps a write verb takes around its one domain call.
//!
//! [`Jojobot::writing`] opens the call and refuses a caller who may not write.
//! The verb then checks what is its own, makes its one domain call, and builds
//! its own body. [`Writing::landed`] and [`Writing::receipt`] do the rest, so a
//! verb cannot forget the beat, or say what changed in a shape of its own.

use super::reads_left::ReadsLeft;
use super::*;
use crate::answer::compose::{Layer, TeachingNote, Tier};
use crate::changed::Changed;
use jojobot_domain::memory::search::DocScan;

/// **A write that stopped before its receipt**: a refusal the caller reads as an
/// answer, or a protocol error. One type, so a verb leaves on either with `?`.
pub(crate) enum Halt {
    Refused(Answer),
    Failed(McpError),
}

impl From<Answer> for Halt {
    fn from(refused: Answer) -> Self {
        Self::Refused(refused)
    }
}

impl From<McpError> for Halt {
    fn from(failed: McpError) -> Self {
        Self::Failed(failed)
    }
}

/// The outcome of a function that words a refusal, or fails to.
impl From<Result<Answer, McpError>> for Halt {
    fn from(refused: Result<Answer, McpError>) -> Self {
        refused.map_or_else(Self::Failed, Self::Refused)
    }
}

impl Halt {
    /// What `verb` answers when the store or a check refused with `e`.
    pub(crate) fn declined(verb: &'static str, e: MemoryError) -> Self {
        memory_declined(verb, e).into()
    }

    /// The two channels a verb answers on, for a caller that keeps them apart.
    pub(crate) fn split<T>(outcome: Result<T, Self>) -> Result<Result<T, Answer>, McpError> {
        match outcome {
            Ok(done) => Ok(Ok(done)),
            Err(Self::Refused(refused)) => Ok(Err(refused)),
            Err(Self::Failed(failed)) => Err(failed),
        }
    }

    /// A verb's whole outcome as the surface answers it.
    pub(crate) fn settle(outcome: Result<Answer, Self>) -> Result<Answer, McpError> {
        Self::split(outcome).map(|answered| answered.unwrap_or_else(|refused| refused))
    }
}

/// **One write verb's call**, from its caller to its receipt.
pub(crate) struct Writing<'a> {
    server: &'a Jojobot,
    verb: &'static str,
    /// The key the caller sent, for a call made inside this one.
    pub(crate) key: Option<&'a str>,
    pub(crate) caller: crate::caller::Caller,
    /// What the answer could not work out because a read failed.
    pub(crate) reads: std::sync::Arc<ReadsLeft>,
    /// Each watched thing as it stood before the write.
    before: Vec<Result<Option<DocScan>, ()>>,
}

impl Jojobot {
    /// **The claim at `address`, as the store holds it now**; none when it cannot be
    /// read, which a call finishing an earlier write answers as unfinished.
    pub(crate) fn claim_at(&self, address: &FactAddress) -> Option<Fact> {
        let facts = self.reads.recall(&address.home).ok()?;
        facts.into_iter().find(|fact| fact.id == address.local)
    }

    /// **Open a write.** A missing key, a dead one and a wrapped run are refused
    /// here, before anything is written.
    pub(crate) async fn writing<'a>(
        &'a self,
        verb: &'static str,
        key: Option<&'a str>,
    ) -> Result<Writing<'a>, Halt> {
        Ok(Writing {
            server: self,
            verb,
            key,
            caller: self.identified_for_write(key).await?,
            reads: Default::default(),
            before: Vec::new(),
        })
    }
}

impl Writing<'_> {
    pub(crate) fn declined(&self, e: MemoryError) -> Halt {
        Halt::declined(self.verb, e)
    }

    /// The day this write is about, in the caller's frame.
    pub(crate) async fn day(&self, named: Option<&str>) -> Result<jiff::civil::Date, McpError> {
        self.server.dated_as(Some(&self.caller), named).await
    }

    /// **Read a thing before the write**, for the receipt's account of what the
    /// write changed on it. [`Self::landed`] names the things in the same order.
    pub(crate) async fn watch(&mut self, id: &EntityId) {
        self.before.push(self.server.as_it_stands(id).await);
    }

    /// **The write landed**: beat for it, then say what it changed.
    pub(crate) async fn landed(&self, example: &str, after: &[&EntityId]) -> Vec<Layer> {
        self.beat(example).await;
        self.changes(after).await
    }

    pub(crate) async fn beat(&self, example: &str) {
        self.server.beat(self.verb, example, self.key).await;
    }

    /// **What the write changed on each watched thing**, under the handle that thing
    /// has now. A call that finished a write an earlier call began cannot say what
    /// that call changed.
    pub(crate) async fn changes(&self, after: &[&EntityId]) -> Vec<Layer> {
        let mut layers = crate::request::resumed_layers();
        let changed = if layers.is_empty() {
            self.changed(after).await
        } else {
            Changed::not_read()
        };
        layers.extend(changed.layers());
        layers
    }

    /// The same account, for a receipt that places it itself.
    pub(crate) async fn changed(&self, after: &[&EntityId]) -> Changed {
        debug_assert_eq!(self.before.len(), after.len());
        let mut changed = Changed::default();
        for (before, after) in self.before.iter().zip(after) {
            changed = changed.and(self.server.changed_on(before, after).await);
        }
        changed
    }

    /// **One teaching, once a session**: nothing once the caller holds it.
    pub(crate) async fn taught(
        &self,
        domain: &'static str,
        text: impl Into<String>,
    ) -> Option<Layer> {
        let untaught = self.server.untaught(domain, &self.caller).await;
        untaught.then(|| TeachingNote::new(domain, domain, text, Tier::Medium).into_layer())
    }

    /// The teaching on claims, once a session, for a verb that writes one.
    pub(crate) async fn claims_taught(&self) -> Option<Layer> {
        use crate::teaching::{CLAIMS_DOMAIN, CLAIMS_TEACHING};
        let untaught = self.server.untaught(CLAIMS_DOMAIN, &self.caller).await;
        untaught.then(|| {
            Layer::core(CLAIMS_DOMAIN, CLAIMS_TEACHING.into())
                .in_slot("teaching")
                .taught_once(CLAIMS_DOMAIN)
        })
    }

    pub(crate) fn receipt(&self, mut body: serde_json::Value, layers: Vec<Layer>) -> Answer {
        self.reads.note(&mut body);
        super::receipt::composed_receipt(body, layers)
    }
}
