//! **The one saved form of the log.** A member is the log's [`Event`]: the family's name and the
//! event's own name make its kind, and serde writes the rest. [`before`] turns the values a log
//! from an earlier build holds into today's.
//!
//! **A kind this build does not know, or a payload it cannot read, is an error and never
//! skipped**: skipping would drop a fact.

use jiff::Timestamp;
use jojobot_domain::log::claims::ClaimEvent;
use jojobot_domain::log::mail::MailEvent;
use jojobot_domain::log::projection::Member;
use jojobot_domain::log::sessions::SessionEvent;
use jojobot_domain::log::{Event, ObjectId, RequestId};
use jojobot_domain::request::events::{
    AppAttempt, AppKey, Commit, LedgerEvent, Request, RequestKey,
};
use jojobot_domain::request::{KEPT_FOR, left_in_parts};
use jojobot_domain::teaching::events::TeachingEvent;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The meaning version every event written today carries.
pub const MEANING_VERSION: u32 = 1;

const CLAIMS: &str = ClaimEvent::FAMILY;
const MAIL: &str = MailEvent::FAMILY;
const SESSIONS: &str = SessionEvent::FAMILY;
const LEDGER: &str = "Ledger";
const TEACHING: &str = "Teaching";

/// Why stored bytes are not an event this build understands.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CodecError {
    #[error("a {family} event of kind {kind} could not be read: {why}")]
    Unreadable {
        family: &'static str,
        kind: String,
        why: String,
    },
    #[error("an event has a kind or meaning this build does not know: {0} v{1}")]
    Unknown(String, u32),
}

/// A family whose payload is its own stored form.
pub trait FamilyEvent: Serialize + DeserializeOwned {
    /// What every kind of this family starts with.
    const FAMILY: &'static str;
    /// The variant name serde writes for this payload.
    fn kind(&self) -> &'static str;
    /// The member's event, when it is this family's.
    fn of(member: Member) -> Option<Event<Self>>;
}

macro_rules! family {
    ($payload:ty, $name:literal, $variant:ident) => {
        impl FamilyEvent for $payload {
            const FAMILY: &'static str = $name;
            fn kind(&self) -> &'static str {
                <$payload>::kind(self)
            }
            fn of(member: Member) -> Option<Event<Self>> {
                match member {
                    Member::$variant(event) => Some(event),
                    _ => None,
                }
            }
        }
    };
}
family!(ClaimEvent, "Claims", Claims);
family!(MailEvent, "Mail", Mail);
family!(SessionEvent, "Sessions", Sessions);

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Taught {
    Recorded {
        domain: String,
        taught_at: Timestamp,
    },
    Cleared {},
}

/// **The stored form of a member**, under the kind and the meaning version this build writes.
/// The envelope's own two are replaced, so no caller stores a kind the payload does not match.
pub fn encode(member: &Member) -> Vec<u8> {
    match member {
        Member::Claims(event) => encode_own(event),
        Member::Mail(event) => encode_own(event),
        Member::Sessions(event) => encode_own(event),
        Member::Ledger(event) => ledger(event),
        Member::Teaching(event) => teaching(event),
    }
}

fn bytes<P: Serialize>(event: &Event<P>) -> Vec<u8> {
    serde_json::to_vec(event).expect("an event is plain data")
}

/// The stored form of one family's event.
pub fn encode_own<P: FamilyEvent>(event: &Event<P>) -> Vec<u8> {
    let kind = format!("{}{}", P::FAMILY, event.payload.kind());
    bytes(&event.stored_as(&kind, MEANING_VERSION, &event.payload))
}

fn teaching(event: &TeachingEvent) -> Vec<u8> {
    let (name, run, payload, occurred_at) = match event {
        TeachingEvent::Recorded {
            run,
            domain,
            taught_at,
        } => (
            "Recorded",
            run,
            Taught::Recorded {
                domain: domain.clone(),
                taught_at: *taught_at,
            },
            Some(*taught_at),
        ),
        TeachingEvent::Cleared { run } => ("Cleared", run, Taught::Cleared {}, None),
    };
    let kind = format!("{TEACHING}{name}");
    bytes(&Event {
        run: Some(run.clone()),
        occurred_at,
        ..Event::new(&kind, MEANING_VERSION, None, payload)
    })
}

fn ledger(event: &LedgerEvent) -> Vec<u8> {
    let (name, request, payload) = match event {
        LedgerEvent::RequestCommitted(commit) => (
            "RequestCommitted",
            Some(&commit.request.key.id),
            json!(commit),
        ),
        LedgerEvent::RequestReceiptRecorded { key, receipt } => (
            "RequestReceiptRecorded",
            Some(&key.id),
            json!({"key": key, "receipt": receipt}),
        ),
        LedgerEvent::RequestExpired { key } => {
            ("RequestExpired", Some(&key.id), json!({"key": key}))
        }
        LedgerEvent::AppAttemptCommitted(AppAttempt {
            key: AppKey { app_id, event_key },
            digest,
            landed,
            written_at,
        }) => (
            "AppAttemptCommitted",
            None,
            json!({"app_id": app_id, "event_key": event_key, "digest": digest,
                "landed": landed, "written_at": written_at}),
        ),
    };
    let kind = format!("{LEDGER}{name}");
    bytes(&Event {
        request: request.cloned(),
        ..Event::new(&kind, MEANING_VERSION, None, payload)
    })
}

/// **The member these bytes hold.**
pub fn decode(bytes: &[u8]) -> Result<Member, CodecError> {
    #[derive(Deserialize)]
    struct Named {
        event_kind: String,
        // Absent reads as 0, so the refusal still names the kind.
        #[serde(default)]
        meaning_version: u32,
    }
    let Named {
        event_kind: kind,
        meaning_version,
    } = serde_json::from_slice(bytes).map_err(|error| unreadable("log", "unnamed", error))?;
    if meaning_version != MEANING_VERSION {
        return Err(CodecError::Unknown(kind, meaning_version));
    }
    let of = |family: &str| kind.starts_with(family);
    if of(CLAIMS) {
        read(bytes, &kind).map(Member::Claims)
    } else if of(MAIL) {
        read(bytes, &kind).map(Member::Mail)
    } else if of(SESSIONS) {
        read(bytes, &kind).map(Member::Sessions)
    } else if of(LEDGER) {
        read_ledger(bytes, &kind).map(Member::Ledger)
    } else if of(TEACHING) {
        read_teaching(bytes, &kind).map(Member::Teaching)
    } else {
        Err(CodecError::Unknown(kind, meaning_version))
    }
}

/// **One family's event, out of a log that holds every family's.** Another family's kind is
/// left to its own reader and gives `None`.
pub fn decode_own<P: FamilyEvent>(bytes: &[u8]) -> Result<Option<Event<P>>, CodecError> {
    #[derive(Deserialize)]
    struct Named {
        event_kind: String,
    }
    let named: Named =
        serde_json::from_slice(bytes).map_err(|error| unreadable(P::FAMILY, "unnamed", error))?;
    if !named.event_kind.starts_with(P::FAMILY) {
        return Ok(None);
    }
    Ok(P::of(decode(bytes)?))
}

fn unreadable(family: &'static str, kind: &str, why: impl std::fmt::Display) -> CodecError {
    CodecError::Unreadable {
        family,
        kind: kind.to_string(),
        why: why.to_string(),
    }
}

fn envelope<P: DeserializeOwned>(
    family: &'static str,
    bytes: &[u8],
    kind: &str,
) -> Result<Event<P>, CodecError> {
    serde_json::from_slice(bytes).map_err(|error| unreadable(family, kind, error))
}

/// The kind has to name the same event as the payload's own tag.
fn read<P: FamilyEvent>(bytes: &[u8], kind: &str) -> Result<Event<P>, CodecError> {
    let event: Event<P> = envelope(P::FAMILY, bytes, kind)?;
    if kind.strip_prefix(P::FAMILY) != Some(event.payload.kind()) {
        return Err(CodecError::Unknown(event.event_kind, event.meaning_version));
    }
    Ok(event)
}

fn read_teaching(bytes: &[u8], kind: &str) -> Result<TeachingEvent, CodecError> {
    let event: Event<Taught> = envelope(TEACHING, bytes, kind)?;
    let run = event
        .run
        .ok_or_else(|| unreadable(TEACHING, kind, "no run"))?;
    match (kind.strip_prefix(TEACHING), event.payload) {
        (Some("Recorded"), Taught::Recorded { domain, taught_at }) => Ok(TeachingEvent::Recorded {
            run,
            domain,
            taught_at,
        }),
        (Some("Cleared"), Taught::Cleared {}) => Ok(TeachingEvent::Cleared { run }),
        _ => Err(CodecError::Unknown(event.event_kind, event.meaning_version)),
    }
}

#[derive(Deserialize)]
struct AppWire {
    app_id: String,
    event_key: String,
    digest: String,
    landed: String,
    written_at: Timestamp,
}

#[derive(Deserialize)]
struct ReceiptWire {
    key: RequestKey,
    receipt: String,
}

#[derive(Deserialize)]
struct ExpiredWire {
    key: RequestKey,
}

fn read_ledger(bytes: &[u8], kind: &str) -> Result<LedgerEvent, CodecError> {
    let failed = |error: serde_json::Error| unreadable(LEDGER, kind, error);
    let event: Event<Value> = envelope(LEDGER, bytes, kind)?;
    let (today, value) = before(kind, event.payload).map_err(failed)?;
    Ok(match today.strip_prefix(LEDGER) {
        Some("RequestCommitted") => {
            LedgerEvent::RequestCommitted(serde_json::from_value(value).map_err(failed)?)
        }
        Some("RequestReceiptRecorded") => {
            let ReceiptWire { key, receipt } = serde_json::from_value(value).map_err(failed)?;
            LedgerEvent::RequestReceiptRecorded { key, receipt }
        }
        Some("RequestExpired") => {
            let ExpiredWire { key } = serde_json::from_value(value).map_err(failed)?;
            LedgerEvent::RequestExpired { key }
        }
        Some("AppAttemptCommitted") => {
            let AppWire {
                app_id,
                event_key,
                digest,
                landed,
                written_at,
            } = serde_json::from_value(value).map_err(failed)?;
            LedgerEvent::AppAttemptCommitted(AppAttempt {
                key: AppKey { app_id, event_key },
                digest,
                landed,
                written_at,
            })
        }
        _ => return Err(CodecError::Unknown(event.event_kind, event.meaning_version)),
    })
}

/// **What a log from an earlier build holds, as today's kind and value.** A write was saved in
/// parts then, each under the id, and a last event closed it. A part reads as a write that says
/// it is not whole; the event that closed it, when there is one, comes after and takes its
/// place. Every other old shape lacks only keys that read as nothing when they are missing.
fn before(kind: &str, value: Value) -> Result<(&str, Value), serde_json::Error> {
    #[derive(Deserialize)]
    struct Part {
        request: Request,
        name: String,
        landed: String,
        written_at: Timestamp,
        expires_at: Timestamp,
    }
    #[derive(Deserialize)]
    struct Completed {
        commit: Value,
    }
    #[derive(Deserialize)]
    struct Imported {
        row: Value,
        generation: u64,
    }
    #[derive(Deserialize)]
    struct OfRequest {
        bot_key: ObjectId,
        request_id: RequestId,
        part: Option<String>,
        verb: String,
        args_digest: String,
        landed: String,
        receipt: Option<String>,
        written_at: Timestamp,
    }
    let commit = match kind {
        "LedgerRequestPartCommitted" => {
            let part: Part = serde_json::from_value(value)?;
            json!(Commit {
                request: part.request,
                landed: left_in_parts(&part.name, &part.landed),
                receipt: None,
                written_at: part.written_at,
                expires_at: part.expires_at,
            })
        }
        "LedgerRequestCompleted" => serde_json::from_value::<Completed>(value)?.commit,
        "LedgerImported" => {
            let Imported { row, generation } = serde_json::from_value(value)?;
            match row["shape"].as_str() {
                Some("AppWrite") => return Ok(("LedgerAppAttemptCommitted", row)),
                Some("RequestReceipt" | "RequestPart") => {}
                shape => {
                    return Err(serde::de::Error::custom(format!(
                        "an imported row of shape {shape:?}"
                    )));
                }
            }
            let row: OfRequest = serde_json::from_value(row)?;
            json!(Commit {
                request: Request {
                    key: RequestKey {
                        actor: row.bot_key,
                        id: row.request_id,
                        generation,
                    },
                    verb: row.verb,
                    digest: row.args_digest,
                },
                landed: match row.part {
                    Some(part) => left_in_parts(&part, &row.landed),
                    None => row.landed,
                },
                receipt: row.receipt,
                written_at: row.written_at,
                expires_at: row.written_at + KEPT_FOR,
            })
        }
        _ => return Ok((kind, value)),
    };
    Ok(("LedgerRequestCommitted", commit))
}

#[cfg(test)]
pub(crate) mod tests;
