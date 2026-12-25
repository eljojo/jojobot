//! Convert observed legacy rows into decided, lossless family images.

use super::{ImportError, RawRow, Rows};
use crate::mail_import::{Grouped, cell, grouped, optional, rows_of};
use jiff::{Timestamp, civil::Date};
use jojobot_domain::log::sessions::*;
use jojobot_domain::log::{ObjectId, RunId, SessionCardId};
use jojobot_domain::memory::{Entity, EntityId, FormerHandle, mention, resolve_handle};
use jojobot_domain::session::{EntryId, JournalEntry, RetiredBy, SessionState};
use std::collections::BTreeSet;
use std::str::FromStr;

fn text(row: &RawRow, name: &str) -> Result<String, ImportError> {
    optional(row, name).ok_or_else(|| ImportError::Row(format!("missing {name}")))
}
fn parsed<T: FromStr>(row: &RawRow, name: &str) -> Result<T, ImportError> {
    text(row, name)?
        .parse()
        .map_err(|_| ImportError::Row(format!("invalid {name}")))
}
fn maybe<T: FromStr>(row: &RawRow, name: &str) -> Result<Option<T>, ImportError> {
    cell(row, name)
        .map(|value| {
            value
                .parse()
                .map_err(|_| ImportError::Row(format!("invalid {name}")))
        })
        .transpose()
}
fn ordered<'a>(rows: impl Iterator<Item = &'a RawRow>) -> Result<Vec<&'a RawRow>, ImportError> {
    let mut ordered = rows
        .map(|row| Ok((parsed::<u64>(row, "ordinal")?, row)))
        .collect::<Result<Vec<_>, ImportError>>()?;
    ordered.sort_by_key(|(ordinal, _)| *ordinal);
    Ok(ordered.into_iter().map(|(_, row)| row).collect())
}

struct Names<'a> {
    known: &'a [Entity],
    former: &'a [FormerHandle],
    kinds: jojobot_domain::memory::kinds::KindSet,
}
impl Names<'_> {
    fn object(&self, raw: &str) -> Result<ObjectId, ImportError> {
        self.known
            .iter()
            .find(|entity| entity.badge.as_deref() == Some(raw))
            .or_else(|| resolve_handle(&EntityId(raw.into()), self.known, self.former))
            .and_then(|entity| entity.badge.clone())
            .map(ObjectId)
            .ok_or_else(|| ImportError::Row("an owner has no permanent identity".into()))
    }
    fn words(&self, value: &str) -> Result<String, ImportError> {
        mention::resolved(&self.kinds, value, self.known)
            .map_err(|_| ImportError::Row("mention kinds are not loaded".into()))
    }
}

fn window(row: &RawRow) -> Result<Window, ImportError> {
    use jojobot_domain::session::{WRAP_HASH_PREFIX, WrapWindow, hash_key};
    let Some(raw) = cell(row, "wrap_window") else {
        return Ok(Window::Closed);
    };
    let held = WrapWindow::from_stored(raw)
        .ok_or_else(|| ImportError::Row("invalid wrap window".into()))?;
    let hash = held
        .code()
        .strip_prefix(WRAP_HASH_PREFIX)
        .map(str::to_owned)
        .unwrap_or_else(|| hash_key(held.code()));
    let verifier = Verifier::try_from(hash).map_err(ImportError::Row)?;
    Ok(if held.is_open() {
        Window::Open(verifier)
    } else {
        Window::Offered(verifier)
    })
}

fn key(row: &RawRow) -> Result<Option<ImportedKey>, ImportError> {
    let retired = match (
        cell(row, "retired_key_hash"),
        cell(row, "retired_by"),
        cell(row, "retired_at"),
    ) {
        (None, None, None) => None,
        (Some(hash), Some(by), Some(at)) => Some((
            Verifier::try_from(hash.to_string()).map_err(ImportError::Row)?,
            RetiredBy::from_token(by)
                .ok_or_else(|| ImportError::Row("invalid key retirement".into()))?,
            at.parse()
                .map_err(|_| ImportError::Row("invalid retirement time".into()))?,
        )),
        _ => return Err(ImportError::Row("incomplete retired key".into())),
    };
    let verifier = cell(row, "key_hash")
        .filter(|hash| *hash != jojobot_domain::session::KEY_VOID)
        .map(|hash| Verifier::try_from(hash.to_string()).map_err(ImportError::Row))
        .transpose()?;
    let taken_at = maybe(row, "taken_at")?;
    Ok(
        (verifier.is_some() || retired.is_some() || taken_at.is_some()).then_some(ImportedKey {
            verifier,
            retired,
            taken_at,
        }),
    )
}

fn session(
    [changes, journal, wordings, served]: &[Grouped<'_>; 4],
    row: &RawRow,
    names: &Names<'_>,
) -> Result<Imported, ImportError> {
    let card = text(row, "id")?;
    let run = RunId(
        cell(row, "sid")
            .filter(|name| jojobot_domain::session::is_readable_sid(name))
            .unwrap_or(&card)
            .to_string(),
    );
    let mut history = Vec::new();
    let mut unreadable = Vec::new();
    for old in ordered(rows_of(changes, &card))? {
        let ordinal = parsed(old, "ordinal")?;
        // A row from before the kind, the value and the moment were kept holds none
        // of them. The source reads it as a change that is not recorded, not as damage.
        if ["changed", "value", "written_at"]
            .iter()
            .all(|column| cell(old, column).is_none())
            || cell(old, "changed")
                .and_then(jojobot_domain::session::history::ChangeKind::from_token)
                .is_some()
                && match cell(old, "changed") {
                    Some("key") => cell(old, "value").is_none(),
                    Some("wrap_window") => {
                        matches!(cell(old, "value"), None | Some("offered" | "open"))
                    }
                    _ => true,
                }
                && maybe::<Timestamp>(old, "written_at")
                    .ok()
                    .flatten()
                    .is_some()
        {
            history.push(ImportedHistory {
                ordinal,
                kind: optional(old, "changed"),
                value: optional(old, "value"),
                at: maybe(old, "written_at")?,
            });
        } else {
            unreadable.push(Unreadable {
                run: run.clone(),
                ordinal,
                at: maybe::<Timestamp>(old, "written_at").ok().flatten(),
                raw: old
                    .iter()
                    .map(|(column, value)| RawCell {
                        column: column.clone(),
                        value: value.clone(),
                    })
                    .collect(),
                why: "the legacy change has no readable kind and time".into(),
            });
        }
    }
    let mut entries = Vec::new();
    for old in ordered(rows_of(journal, &card))? {
        let entry = text(old, "id")?;
        let wordings = ordered(
            rows_of(wordings, &card)
                .filter(|wording| cell(wording, "entry") == Some(entry.as_str())),
        )?
        .into_iter()
        .map(|wording| {
            Ok(ImportedWording {
                ordinal: parsed(wording, "ordinal")?,
                text: text(wording, "text")?,
                touched: maybe(wording, "touched")?,
                at: parsed(wording, "written_at")?,
            })
        })
        .collect::<Result<Vec<_>, ImportError>>()?;
        entries.push(ImportedEntry {
            ordinal: parsed(old, "ordinal")?,
            entry: JournalEntry {
                id: EntryId(entry),
                at: parsed(old, "at")?,
                on: maybe(old, "happened_on")?,
                text: names.words(&text(old, "text")?)?,
                touched: maybe(old, "touched")?,
                beat: optional(old, "beat"),
                closing: match cell(old, "closing") {
                    Some("0") => false,
                    Some("1") => true,
                    _ => return Err(ImportError::Row("invalid journal closing flag".into())),
                },
                closing_focus: optional(old, "closing_focus"),
            },
            wordings,
        });
    }
    let served_days = rows_of(served, &card)
        .map(|day| Ok((parsed::<Date>(day, "day")?, parsed::<u64>(day, "chars")?)))
        .collect::<Result<Vec<_>, ImportError>>()?;
    let mut state = SessionState::from_token(&text(row, "state")?)
        .ok_or_else(|| ImportError::Row("invalid session state".into()))?;
    let mut window = window(row)?;
    let key = key(row)?;
    // The import cannot complete with a writable run that holds no key. The
    // source finished such a run at its bot's next boot.
    let writable = state == SessionState::Active
        || (state == SessionState::Wrapped && matches!(window, Window::Open(_)));
    if writable && key.as_ref().is_none_or(|held| held.verifier.is_none()) {
        if state == SessionState::Active {
            state = SessionState::Abandoned;
        }
        window = Window::Closed;
        tracing::info!(card, run = %run.0, "the import closed a session that holds no key");
    }
    Ok(Imported {
        stored_sid: optional(row, "sid"),
        started: Started {
            run,
            card: SessionCardId(card),
            bot: names.object(&text(row, "bot")?)?,
            focus: names.words(&text(row, "focus")?)?,
            started_at: parsed(row, "started_at")?,
            timezone: optional(row, "timezone"),
            started_on: maybe(row, "started_on")?,
        },
        state,
        agent: optional(row, "agent"),
        stated_day: maybe(row, "stated_day")?,
        window,
        charter_told: maybe(row, "charter_told_at")?,
        displaced_by: optional(row, "displaced_by").map(RunId),
        key,
        entries,
        history,
        unreadable,
        served_total: parsed(row, "served_chars")?,
        served_days,
    })
}

fn charter_events(rows: &Rows, names: &Names<'_>) -> Result<Vec<SessionEvent>, ImportError> {
    let bots: BTreeSet<_> = rows
        .charters
        .iter()
        .chain(&rows.charter_history)
        .map(|row| text(row, "bot"))
        .collect::<Result<_, _>>()?;
    let [notices, changes] =
        [&rows.charters, &rows.charter_history].map(|rows| grouped(rows, "bot"));
    let mut events = Vec::new();
    for bot in bots {
        let owner = names.object(&bot)?;
        let current = rows_of(&notices, &bot).collect::<Vec<_>>();
        if current.len() > 1 {
            return Err(ImportError::Row("duplicate charter notice".into()));
        }
        let current = current
            .first()
            .map(|row| {
                Ok::<_, ImportError>((
                    names.object(&text(row, "changed_by")?)?,
                    parsed(row, "changed_at")?,
                ))
            })
            .transpose()?;
        let history = ordered(rows_of(&changes, &bot))?
            .into_iter()
            .map(|row| {
                Ok(ImportedCharterChange {
                    ordinal: parsed(row, "ordinal")?,
                    by: names.object(&text(row, "changed_by")?)?,
                    run: optional(row, "changed_by_session").map(RunId),
                    at: parsed(row, "changed_at")?,
                })
            })
            .collect::<Result<Vec<_>, ImportError>>()?;
        events.push(SessionEvent::CharterImported(ImportedCharter {
            source: bot,
            bot: owner,
            current,
            history,
        }));
    }
    Ok(events)
}

/// The mapper completes permanent-id and mention repair; the source stays untouched.
pub fn map_rows(
    rows: &Rows,
    known: &[Entity],
    former: &[FormerHandle],
) -> Result<Vec<SessionEvent>, ImportError> {
    let mut kinds = jojobot_domain::memory::kinds::KindSet::shipped().declared();
    for entity in known {
        if !kinds.iter().any(|(kind, _)| kind == entity.id.kind_token()) {
            kinds.push((
                entity.id.kind_token().to_string(),
                jojobot_domain::memory::types::Origin::Declared,
            ));
        }
    }
    let names = Names {
        known,
        former,
        kinds: jojobot_domain::memory::kinds::KindSet::new(kinds),
    };
    let cards: BTreeSet<_> = rows
        .sessions
        .iter()
        .map(|row| text(row, "id"))
        .collect::<Result<_, _>>()?;
    for row in rows
        .history
        .iter()
        .chain(&rows.entries)
        .chain(&rows.wordings)
        .chain(&rows.served)
    {
        if !cards.contains(&text(row, "session")?) {
            return Err(ImportError::Row("a legacy child has no session".into()));
        }
    }
    let entry_ids: BTreeSet<_> = rows
        .entries
        .iter()
        .map(|row| Ok((text(row, "session")?, text(row, "id")?)))
        .collect::<Result<_, ImportError>>()?;
    for row in &rows.wordings {
        if !entry_ids.contains(&(text(row, "session")?, text(row, "entry")?)) {
            return Err(ImportError::Row("a wording has no journal entry".into()));
        }
    }
    let children = [&rows.history, &rows.entries, &rows.wordings, &rows.served]
        .map(|rows| grouped(rows, "session"));
    let mut events = Vec::new();
    let mut runs = BTreeSet::new();
    let mut sessions = rows.sessions.iter().collect::<Vec<_>>();
    sessions.sort_by(|a, b| cell(a, "id").cmp(&cell(b, "id")));
    for row in sessions {
        let image = session(&children, row, &names).map_err(|error| match error {
            ImportError::Row(why) => ImportError::Row(format!(
                "session {}: {why}",
                cell(row, "id").unwrap_or_default()
            )),
            other => other,
        })?;
        if !runs.insert(image.started.run.0.clone()) {
            return Err(ImportError::Row("duplicate public run name".into()));
        }
        events.push(SessionEvent::SessionImported(Box::new(image)));
    }
    let mut keys = rows.keys.iter().collect::<Vec<_>>();
    keys.sort_by(|a, b| cell(a, "name").cmp(&cell(b, "name")));
    for row in keys {
        let name = text(row, "name")?;
        if cards.contains(&name) || runs.contains(&name) {
            continue;
        }
        let run = RunId(name);
        let verifier = Verifier::try_from(text(row, "key_hash")?).map_err(ImportError::Row)?;
        events.push(SessionEvent::SessionKeyIssued {
            run: run.clone(),
            bot: names.object(&text(row, "bot")?)?,
            verifier,
            minted_at: parsed(row, "minted_at")?,
        });
        if let Some(zone) = optional(row, "zone") {
            events.push(SessionEvent::SessionChanged {
                run: run.clone(),
                change: Change::Timezone(Some(zone)),
                at: parsed(row, "minted_at")?,
            });
        }
        if let Some(day) = maybe::<Date>(row, "day")? {
            events.push(SessionEvent::SessionChanged {
                run,
                change: Change::StatedDay(Some(day)),
                at: parsed(row, "minted_at")?,
            });
        }
    }
    events.extend(charter_events(rows, &names)?);
    for row in &rows.calls {
        let raw_bot = text(row, "bot_key")?;
        let key = UsageKey {
            bot: if raw_bot.is_empty() {
                None
            } else {
                Some(names.object(&raw_bot)?)
            },
            run: None,
            day: parsed(row, "day")?,
            verb: text(row, "verb")?,
            outcome: text(row, "outcome")?,
            fix_by: optional(row, "fix_by").filter(|value| !value.is_empty()),
            code: optional(row, "code").filter(|value| !value.is_empty()),
        };
        if jojobot_domain::usage::CallOutcome::from_tokens(
            &key.outcome,
            key.fix_by.as_deref().unwrap_or(""),
            key.code.as_deref().unwrap_or(""),
        )
        .is_none()
        {
            return Err(ImportError::Row("invalid legacy call outcome".into()));
        }
        events.push(SessionEvent::UsageCounted {
            key,
            increments: parsed(row, "calls")?,
        });
    }
    for row in &rows.run_calls {
        events.push(SessionEvent::RunUsageImported(ImportedRunUsage {
            run: RunId(text(row, "run")?),
            verb: text(row, "verb")?,
            outcome: text(row, "outcome")?,
            fix_by: optional(row, "fix_by").filter(|value| !value.is_empty()),
            code: optional(row, "code").filter(|value| !value.is_empty()),
            calls: parsed(row, "calls")?,
        }));
    }
    let state = State::replay(&events).map_err(|error| ImportError::Row(error.to_string()))?;
    let completion =
        prepare_import_complete(&state).map_err(|error| ImportError::Row(error.to_string()))?;
    events.extend(completion.events);
    Ok(events)
}
