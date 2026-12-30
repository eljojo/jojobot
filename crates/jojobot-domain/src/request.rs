//! Request ids — a write the network may have dropped the answer to.
//!
//! **The problem this answers.** A caller sends a write and the answer never
//! arrives. The write may have landed or not, and sending it again may write it
//! twice. A caller that sends a `request_id` with the write can send the same
//! call again: if the first one landed, the second returns the first one's
//! receipt, marked as a repeat, and writes nothing.
//!
//! **The id is spent by a write, and by nothing else.** The event that spends it is
//! in the save it belongs to, so a write and the record that it happened land
//! together or not at all. A call that writes nothing (a refusal, a block, a no-op)
//! spends no id, and sending it again simply runs again.
//!
//! **The answer is kept after the save**, because a verb words it from what was
//! saved. A process that stops between the two leaves no answer. The event still
//! holds what the write landed, so a repeat can say that.
//!
//! **An id is kept by the permanent identity of the bot**, never its handle, so a
//! rename cannot hand one bot's receipt to another. The same id from another bot is
//! another id.
//!
//! **How a save learns that its call carries an id.** The dispatch runs the verb
//! [`within`] a [`Scope`], and the first save in it that writes anything spends the
//! id. A verb is one save.

use std::future::Future;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::log::claims::job::{self, CaptureJob};
use crate::memory::{EntityId, MemoryError};

pub mod events;
pub use crate::log::RequestId;

pub(crate) const INDETERMINATE_WRITE: &str = "the write outcome is indeterminate; if this call used a request_id, retry with that same id within 72 hours; otherwise read before writing again";

/// **How long a caller waits for its answer when the store says nothing.** The log refuses a write
/// after five seconds of that, so a call that takes longer waits behind another write, or for one
/// that was sent.
const ANSWERED_WITHIN: Duration = Duration::from_secs(6);

/// The longest id a caller may send, in bytes.
pub const MAX_ID_BYTES: usize = 128;

/// How long a spent id is kept. The retention is a day at least; an older one goes when the
/// ledger is next written.
pub const KEPT_FOR: jiff::SignedDuration = jiff::SignedDuration::from_hours(72);

impl RequestId {
    /// The id as the caller sent it.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Accept an id: one to [`MAX_ID_BYTES`] bytes of text with no control
    /// character and no edge space. What is kept is exactly what was sent, so
    /// two ids that differ in any byte are two ids.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let why = match raw {
            "" => "the id is empty".into(),
            raw if raw.len() > MAX_ID_BYTES => {
                format!(
                    "the id is {} bytes and the most it may be is {MAX_ID_BYTES}",
                    raw.len()
                )
            }
            raw if raw.trim() != raw => "the id begins or ends with a space".into(),
            raw if raw.chars().any(char::is_control) => "the id holds a control character".into(),
            raw => return Ok(Self(raw.to_string())),
        };
        Err(why)
    }
}

/// One call's claim on an id: who sent it, on which verb, and with which
/// arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The handle the bot answers to when the call arrives.
    pub bot: EntityId,
    pub id: RequestId,
    pub verb: String,
    /// [`digest_of`] the arguments, with `sid` and `request_id` left out.
    pub digest: String,
}

/// **`text` as a JSON string, quotes included.** A name or a reason
/// carries any character.
pub fn json_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The receipt of a write that landed a claim: its address.
pub fn claim_landed(address: &str) -> String {
    format!("{{\"address\":{}}}", json_text(address))
}

/// The first line of `landed` for a write that is held in parts. No save returns it.
const IN_PARTS: &str = "in-parts\n";

/// **What `landed` holds for a write that the build before this one saved in parts and did not
/// finish**: the part's name and what it returned, one line for each part. The ledger's codec
/// writes it, the ledger joins the parts of one id, and the door reads it and refuses the id.
pub fn left_in_parts(part: &str, landed: &str) -> String {
    format!("{IN_PARTS}{part}\t{landed}")
}

/// Each part `landed` holds and what it returned, when the write was left in parts.
pub fn parts_left(landed: &str) -> Option<Vec<(&str, &str)>> {
    let lines = landed.strip_prefix(IN_PARTS)?;
    Some(
        lines
            .lines()
            .map(|line| line.split_once('\t').unwrap_or((line, "")))
            .collect(),
    )
}

/// `held` with the parts of `added` after its own, when both were left in parts.
pub(crate) fn joined_parts(held: &str, added: &str) -> Option<String> {
    let lines = added.strip_prefix(IN_PARTS)?;
    held.starts_with(IN_PARTS)
        .then(|| format!("{held}\n{lines}"))
}

/// A digest of the canonical text of a call's arguments.
pub fn digest_of(canonical: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonical.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The call in flight, and what its write spent the id as.
#[derive(Debug)]
pub struct Scope {
    request: Request,
    spent: OnceLock<events::RequestKey>,
}

impl Scope {
    pub fn new(request: Request) -> Arc<Self> {
        Arc::new(Self {
            request,
            spent: OnceLock::new(),
        })
    }

    pub fn request(&self) -> &Request {
        &self.request
    }

    /// What the id was spent as, once a save that spent it has landed.
    pub fn spent(&self) -> Option<&events::RequestKey> {
        self.spent.get()
    }

    pub(crate) fn spend(&self, key: events::RequestKey) {
        let _ = self.spent.set(key);
    }
}

tokio::task_local! {
    static CURRENT: Option<Arc<Scope>>;
    /// Whether a write of the call has begun, or false once none of them ever will.
    static BEGUN: Arc<OnceLock<bool>>;
    /// Set by a wrap: its caller waits for the answer once the write has begun.
    static AWAITED: Arc<OnceLock<()>>;
}

/// **What `call` answers, once its caller has waited no longer than it may.** A call that waits
/// behind other writes ends there: nothing of it is written, then or later. One whose write has
/// begun goes on without its caller, who is told that nobody knows yet how it ends.
pub async fn in_time<T: Send + 'static>(
    call: impl Future<Output = T> + Send + 'static,
) -> Result<T, MemoryError> {
    let begun = Arc::new(OnceLock::new());
    let awaited = Arc::new(OnceLock::new());
    let call = BEGUN.scope(begun.clone(), call);
    let mut call = Box::pin(AWAITED.scope(awaited.clone(), call));
    if let Ok(answer) = tokio::time::timeout(ANSWERED_WITHIN, &mut call).await {
        return Ok(answer);
    }
    if !begun.get_or_init(|| false) {
        let why = "the writes before this call did not end in time, so it did not begin";
        return Err(MemoryError::Store(why.into()));
    }
    if awaited.get().is_some() {
        return Ok(call.await);
    }
    tokio::spawn(call);
    Err(MemoryError::Indeterminate)
}

/// **The wrap in flight answers its caller however late, once its write has begun.** Its receipt
/// holds the only copy of the wrap code, and the wrap retires the key that could ask for it again.
/// Only `wrap_session` says this. A wrap that has not begun ends as any call does.
pub fn a_wrap_is_awaited() {
    // Outside `in_time` nothing limits the wait.
    let _ = AWAITED.try_with(|awaited| awaited.set(()));
}

/// Run `look`, a queued job that only reads, without it counting as the begun write of its
/// call. The call can then still be given up before its write.
pub(crate) async fn looking<F: Future>(look: F) -> F::Output {
    BEGUN.scope(Arc::new(OnceLock::new()), look).await
}

/// Run `work` with `scope` visible to every save it makes.
pub async fn within<F: Future>(scope: Arc<Scope>, work: F) -> F::Output {
    CURRENT.scope(Some(scope), work).await
}

/// Run `work` outside the call's id: what it saves is the server's own and spends no id.
pub async fn outside<F: Future>(work: F) -> F::Output {
    CURRENT.scope(None, work).await
}

/// The call in flight, while its id is not spent.
pub(crate) fn unspent() -> Option<Arc<Scope>> {
    CURRENT
        .try_with(Clone::clone)
        .ok()
        .flatten()
        .filter(|scope| scope.spent().is_none())
}

/// **What travels with a write onto the writer's own task**: the call's id, so an accepted write
/// keeps it after its caller is gone, whether its call still stands, and the job of a capture.
pub struct Context {
    current: Option<Arc<Scope>>,
    begun: Option<Arc<OnceLock<bool>>>,
    capture: Option<CaptureJob>,
}

impl Context {
    pub fn capture() -> Self {
        Self {
            current: CURRENT.try_with(Clone::clone).ok().flatten(),
            begun: BEGUN.try_with(Arc::clone).ok(),
            capture: job::current(),
        }
    }

    /// Whether the write runs: not when [`in_time`] gave up its call before it began.
    pub fn begins(&self) -> bool {
        let begun = self.begun.as_ref();
        begun.is_none_or(|begun| *begun.get_or_init(|| true))
    }

    pub async fn run<F: Future>(self, work: F) -> F::Output {
        // Boxed so the wrapper holds a pointer and not a second copy of `work`: a
        // future is held by value in debug builds, and a write's `work` can be large
        // enough that one more copy overflows a 2 MiB test stack.
        let work = Box::pin(job::carried(self.capture, work));
        match self.current {
            Some(current) => within(current, work).await,
            None => work.await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_one_to_the_limit_of_plain_text() {
        assert!(RequestId::parse("r1").is_ok());
        assert!(RequestId::parse(&"x".repeat(MAX_ID_BYTES)).is_ok());
        for bad in [
            "",
            " r1",
            "r1 ",
            "r\n1",
            "r\u{0}1",
            &"x".repeat(MAX_ID_BYTES + 1),
            // Fewer characters than the limit, and more bytes.
            &"é".repeat(MAX_ID_BYTES / 2 + 1),
        ] {
            assert!(RequestId::parse(bad).is_err(), "{bad:?} must be refused");
        }
    }

    /// The advice to send the same id again is good only while the id is kept.
    #[test]
    fn the_advice_to_reuse_an_id_names_how_long_it_is_kept() {
        let kept = format!("{} hours", KEPT_FOR.as_hours());
        assert!(INDETERMINATE_WRITE.contains(&kept), "{INDETERMINATE_WRITE}");
    }

    #[test]
    fn two_ids_that_differ_by_one_byte_are_two_ids() {
        assert_ne!(
            RequestId::parse("r1").unwrap(),
            RequestId::parse("R1").unwrap()
        );
        assert_eq!(RequestId::parse("r1").unwrap().as_str(), "r1");
    }

    #[test]
    fn a_text_is_written_as_a_json_string() {
        assert_eq!(json_text("plain"), "\"plain\"");
        assert_eq!(json_text("a \"b\" \\ c"), "\"a \\\"b\\\" \\\\ c\"");
        assert_eq!(json_text("one\ntwo\u{1}"), "\"one\\ntwo\\u0001\"");
    }

    #[test]
    fn a_digest_is_the_same_for_the_same_text_and_not_for_another() {
        assert_eq!(digest_of("a"), digest_of("a"));
        assert_ne!(digest_of("a"), digest_of("b"));
        assert_eq!(digest_of("a").len(), 64);
    }

    #[tokio::test]
    async fn the_first_save_that_lands_spends_the_id_and_a_later_one_finds_none() {
        assert!(unspent().is_none(), "a call with no id spends none");
        let request = Request {
            bot: EntityId("bot:milhouse".into()),
            id: RequestId::parse("r1").expect("a good id"),
            verb: "capture".into(),
            digest: digest_of("{}"),
        };
        let scope = Scope::new(request);
        within(Arc::clone(&scope), async {
            let first = unspent().expect("the id is free");
            assert!(
                unspent().is_some(),
                "a save that did not land leaves it free"
            );
            first.spend(events::RequestKey {
                actor: crate::log::ObjectId("milhouse".into()),
                id: first.request().id.clone(),
                generation: 1,
            });
            assert!(unspent().is_none());
        })
        .await;
        assert!(scope.spent().is_some());
    }
}
