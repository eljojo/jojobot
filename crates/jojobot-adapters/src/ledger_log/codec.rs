//! **The stored form of a ledger event**: the log envelope with a typed payload,
//! as bytes. `meaning_version` is fixed when an event is written; an unknown kind
//! or version is an error, never skipped (design section 3).

use jiff::Timestamp;
use jojobot_domain::log::{Event, ObjectId, RequestId};
use jojobot_domain::request::events::{
    AppAttempt, AppKey, Commit, LedgerEvent, Request, RequestKey,
};
use jojobot_domain::request::{KEPT_FOR, left_in_parts};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MEANING_VERSION: u32 = 1;
/// What every kind of this family starts with.
pub(crate) const FAMILY: &str = "Ledger";
const COMMITTED: &str = "LedgerRequestCommitted";
const RECEIPT_RECORDED: &str = "LedgerRequestReceiptRecorded";
const EXPIRED: &str = "LedgerRequestExpired";
const APP_ATTEMPT: &str = "LedgerAppAttemptCommitted";

/// Why stored bytes are not a ledger event this build understands.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("a ledger event could not be read: {0}")]
    Unreadable(String),
    #[error("a ledger event has a kind or meaning this build does not know: {0} v{1}")]
    Unknown(String, u32),
}

#[derive(Serialize, Deserialize)]
struct AppWire {
    app_id: String,
    event_key: String,
    digest: String,
    landed: String,
    written_at: Timestamp,
}

#[derive(Serialize, Deserialize)]
struct ReceiptWire {
    key: RequestKey,
    receipt: String,
}

#[derive(Serialize, Deserialize)]
struct ExpiredWire {
    key: RequestKey,
}

pub fn encode(event: &LedgerEvent) -> Vec<u8> {
    let plain = "a ledger event is plain data";
    let (kind, request, payload) = match event {
        LedgerEvent::RequestCommitted(commit) => (
            COMMITTED,
            Some(commit.request.key.id.clone()),
            serde_json::to_value(commit),
        ),
        LedgerEvent::RequestReceiptRecorded { key, receipt } => {
            let wire = ReceiptWire {
                key: key.clone(),
                receipt: receipt.clone(),
            };
            (
                RECEIPT_RECORDED,
                Some(key.id.clone()),
                serde_json::to_value(wire),
            )
        }
        LedgerEvent::RequestExpired { key } => (
            EXPIRED,
            Some(key.id.clone()),
            serde_json::to_value(ExpiredWire { key: key.clone() }),
        ),
        LedgerEvent::AppAttemptCommitted(attempt) => {
            let AppAttempt {
                key: AppKey { app_id, event_key },
                digest,
                landed,
                written_at,
            } = attempt.clone();
            let wire = AppWire {
                app_id,
                event_key,
                digest,
                landed,
                written_at,
            };
            (APP_ATTEMPT, None, serde_json::to_value(wire))
        }
    };
    let payload = payload.expect(plain);
    let envelope = Event {
        request,
        ..Event::new(kind, MEANING_VERSION, None, payload)
    };
    serde_json::to_vec(&envelope).expect(plain)
}

/// **The ledger's own events, out of a log that holds every family's.** The
/// family is the one the envelope's `event_kind` names: a kind that starts with
/// [`FAMILY`] is the ledger's and must decode (an unknown one is an error, never
/// skipped); any other kind belongs to another family's reader and gives `None`.
pub fn decode_own(bytes: &[u8]) -> Result<Option<LedgerEvent>, DecodeError> {
    if !crate::family_codec::is_of(bytes, FAMILY)
        .map_err(|e| DecodeError::Unreadable(e.to_string()))?
    {
        return Ok(None);
    }
    decode(bytes).map(Some)
}

fn payload<T: for<'de> Deserialize<'de>>(value: Value) -> Result<T, DecodeError> {
    serde_json::from_value(value).map_err(|e| DecodeError::Unreadable(e.to_string()))
}

pub fn decode(bytes: &[u8]) -> Result<LedgerEvent, DecodeError> {
    let Event {
        event_kind,
        meaning_version,
        payload: value,
        ..
    } = serde_json::from_slice::<Event<Value>>(bytes)
        .map_err(|e| DecodeError::Unreadable(e.to_string()))?;
    if meaning_version != MEANING_VERSION {
        return Err(DecodeError::Unknown(event_kind, meaning_version));
    }
    Ok(match event_kind.as_str() {
        COMMITTED => LedgerEvent::RequestCommitted(payload(value)?),
        RECEIPT_RECORDED => {
            let ReceiptWire { key, receipt } = payload(value)?;
            LedgerEvent::RequestReceiptRecorded { key, receipt }
        }
        EXPIRED => LedgerEvent::RequestExpired {
            key: payload::<ExpiredWire>(value)?.key,
        },
        APP_ATTEMPT => LedgerEvent::AppAttemptCommitted(attempt(payload(value)?)),
        _ => before::decode(&event_kind, value)?
            .ok_or(DecodeError::Unknown(event_kind, meaning_version))?,
    })
}

fn attempt(wire: AppWire) -> AppAttempt {
    let AppWire {
        app_id,
        event_key,
        digest,
        landed,
        written_at,
    } = wire;
    AppAttempt {
        key: AppKey { app_id, event_key },
        digest,
        landed,
        written_at,
    }
}

/// **What a log from before this build holds.** A write was saved in parts then, each under the
/// id, and a last event closed it. A part reads as a write that is held in parts; the event
/// that closed it, when there is one, comes after and takes its place.
mod before {
    use super::*;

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
        commit: Commit,
    }

    #[derive(Deserialize)]
    struct Imported {
        row: Row,
        generation: u64,
    }

    #[derive(Deserialize)]
    #[serde(tag = "shape")]
    enum Row {
        RequestReceipt(OfRequest),
        RequestPart(OfRequest),
        AppWrite(AppWire),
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

    pub(super) fn decode(kind: &str, value: Value) -> Result<Option<LedgerEvent>, DecodeError> {
        let commit = match kind {
            "LedgerRequestPartCommitted" => {
                let Part {
                    request,
                    name,
                    landed,
                    written_at,
                    expires_at,
                } = payload(value)?;
                let landed = left_in_parts(&name, &landed);
                Commit {
                    request,
                    landed,
                    receipt: None,
                    written_at,
                    expires_at,
                }
            }
            "LedgerRequestCompleted" => payload::<Completed>(value)?.commit,
            "LedgerImported" => {
                let Imported { row, generation } = payload(value)?;
                let row = match row {
                    Row::AppWrite(wire) => {
                        return Ok(Some(LedgerEvent::AppAttemptCommitted(attempt(wire))));
                    }
                    Row::RequestReceipt(row) | Row::RequestPart(row) => row,
                };
                let key = RequestKey {
                    actor: row.bot_key,
                    id: row.request_id,
                    generation,
                };
                Commit {
                    request: Request {
                        key,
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
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(LedgerEvent::RequestCommitted(commit)))
    }
}
