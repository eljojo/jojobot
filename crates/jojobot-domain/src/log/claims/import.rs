//! **Today's claim, field and identity rows as events.** Pure: it maps decoded
//! row values, reads no store and runs no SQL. Identity resolution precedes it:
//! every [`ObjectId`] here is the permanent key a row is filed under, never a
//! handle (rule 268), and a pointer a row holds is already resolved.
//!
//! **Nothing is invented.** A moment is the row's own and stays the source's
//! (`imported_source_time`); a row with no moment has none, and a write with no
//! pointer to its claim write has no writer and no run. Rows an older build
//! repaired arrive repaired: the row repairs run before this mapping (rule 706).
//!
//! **A retained row is evidence of its state, not of a sequence of acts**, as in
//! `request::events`. The history a row keeps (the writes of a claim, the
//! writes of a key) maps one event for one row; a merge is not replayed, its
//! result is: the writes of a folded thing arrive on the survivor at the place
//! the merge ledger put them ([`merge::apply_merges`], the one rule), and
//! [`ClaimEvent::ObjectsMerged`] then carries only the redirect.
//!
//! Not mapped, because [`ClaimEvent`] has no kind for them: `type_write`,
//! `fact_event_metadata` and a claim's `event_kind`.

use std::collections::BTreeMap;

use jiff::Timestamp;

use super::{ClaimEvent, KindId, ObjectBody, State};
use crate::actor::Actor;
use crate::log::{Event, ObjectId, RecordId, RunId};
use crate::memory::types::{DeclaredType, Origin};

/// The envelope kind and meaning every imported claim event wears.
pub const EVENT_KIND: &str = "claim";
pub const MEANING_VERSION: u32 = 1;

/// **One `entity` row with its aliases.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityRow {
    pub key: ObjectId,
    /// The handle the row answers to now.
    pub handle: String,
    pub kind: String,
    pub name: String,
    pub source: String,
    pub boot: Option<String>,
    pub parent: Option<ObjectId>,
    pub aliases: Vec<String>,
    pub crm: Option<String>,
    pub prose: String,
    pub badge: Option<String>,
    pub archived: Option<(String, Timestamp)>,
    /// The thing this one was folded into, as the row marks it: the permanent key.
    /// A merge made before `merge_event` existed has this and no event row.
    pub merged_into: Option<ObjectId>,
    /// The moment of the row's first `entity_write`, when it has one.
    pub taken_in: Option<Timestamp>,
}
/// **A record the build supplies**, as the import is handed it. It is no row of
/// the store: the build owns it, and the reconcile writes its fields and prose to
/// the State beside its identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuppliedRow {
    /// The handle it answers at.
    pub handle: String,
    /// **The handle it was first supplied under**, which its identity derives
    /// from: the same as `handle` unless a later build renamed the record.
    pub first_handle: String,
    pub kind: String,
    pub name: String,
    pub source: String,
}

/// **The identity a supplied record has in the log.** Deterministic from its
/// handle, so the same handle gives the same key on every boot and every retry.
/// It carries a `/`, which no badge and no handle can hold, so no stored key can
/// take it. A handle is an address and may be renamed by a later build; this key
/// does not move with it.
pub fn supply_identity(handle: &str) -> ObjectId {
    ObjectId(format!("{SUPPLY_PREFIX}{handle}"))
}

/// **What every supply identity begins with.** The rows file a supplied record by
/// its handle, so a reader of a row that holds a State object turns this prefix
/// back into the handle.
pub const SUPPLY_PREFIX: &str = "supplied/";

/// **What a supplied record is in the log**: its identity. Its page and its
/// default fields are written beside it, on its defaults record and in the State's
/// streams, and are read from there.
fn supplied_body(row: &SuppliedRow) -> ObjectBody {
    ObjectBody {
        kind: KindId(row.kind.clone()),
        parent: None,
        name: row.name.clone(),
        source: row.source.clone(),
        aliases: Vec::new(),
        boot: None,
        metadata: BTreeMap::new(),
        archived: false,
        bound_to: None,
    }
}

/// **The event that ends an import**, after the `mapped` events the mapping made.
pub fn import_completed(mapped: usize) -> Event<ClaimEvent> {
    plain(ClaimEvent::ImportCompleted {
        events: mapped as u64,
    })
}

/// **The events a later boot appends so the log holds the build's supply list.**
/// The import made the supply identity of every record the build supplied at its
/// boot; a later build can supply more. Each record the log holds no object for is
/// created, and a handle nothing answers to yet is bound to it. **Where a stored
/// row wears the handle, that row holds the binding** (rule 508) and the supplied
/// object stays unbound. A list the log already holds gives no event, so an
/// unchanged list appends nothing.
pub fn reconcile_supply_list(
    state: &State,
    supplied: &[SuppliedRow],
    day: jiff::civil::Date,
) -> Vec<Event<ClaimEvent>> {
    // **Every retirement is decided before any binding.** One build can move a
    // record into the address another record leaves, so a binding is judged
    // against the addresses the batch retires, not against the State before it.
    let mut created = Vec::new();
    let mut retired = Vec::new();
    for row in supplied {
        let identity = supply_identity(&row.first_handle);
        if state.object(&identity).is_none() {
            created.push(plain(ClaimEvent::ObjectCreated {
                object: identity.clone(),
                body: supplied_body(row),
            }));
        }
        // **A renamed record keeps its identity**: the address it answered at is
        // retired, with the day, and the new one is bound.
        for held in state.addresses_of(&identity) {
            if held != row.handle {
                retired.push((identity.clone(), held));
            }
        }
    }
    let mut bound = Vec::new();
    for row in supplied {
        let identity = supply_identity(&row.first_handle);
        // A handle a stored row wears stays that row's: only an address nothing
        // answers to, or one this batch retires from a supplied record, is bound.
        let free = match state.resolve(&row.handle) {
            None => true,
            Some(holder) => retired
                .iter()
                .any(|(object, address)| object == holder && *address == row.handle),
        };
        if free {
            bound.push(plain(ClaimEvent::AddressBound {
                object: identity,
                address: row.handle.clone(),
            }));
        }
    }
    let mut events = created;
    events.extend(retired.into_iter().map(|(object, address)| {
        plain(ClaimEvent::AddressRetired {
            object,
            address,
            day,
        })
    }));
    events.extend(bound);
    events
}

/// **What every kind object's identity begins with.** It carries a `/`, which no
/// badge and no handle can hold, and it is neither the supply prefix nor the adopted
/// one, so no record the build supplies can ever share a kind object's identity,
/// whatever handle it is first supplied under.
pub const KIND_PREFIX: &str = "kinds/";

/// **The identity of a kind's object in the log**, minted here and nowhere else.
/// It is never bound to an address.
pub fn kind_identity(token: &str) -> ObjectId {
    ObjectId(format!("{KIND_PREFIX}{token}"))
}

fn kind_body(token: &str, origin: Origin, archived: bool) -> ObjectBody {
    ObjectBody {
        kind: KindId(super::KIND_OBJECT.to_string()),
        parent: None,
        name: token.to_string(),
        source: String::new(),
        aliases: Vec::new(),
        boot: None,
        metadata: BTreeMap::from([(
            super::KIND_ORIGIN_KEY.to_string(),
            origin.as_token().to_string(),
        )]),
        archived,
        bound_to: None,
    }
}

/// **The events a boot appends so the State holds an object for each kind.** Each
/// shipped kind the State lacks, or holds archived, gets a live object. A shipped
/// kind the build stopped shipping has its object archived, never deleted, so what
/// wears it stays readable (rule 508). `stored` is the kind table, read once: it
/// counts only while the State holds no kind object at all, and then every
/// caller's kind in it is created too. A list the State already holds gives no event.
pub fn reconcile_kinds(
    state: &State,
    ships: &[&str],
    stored: &[(String, Origin)],
) -> Vec<Event<ClaimEvent>> {
    let first = state.kind_objects().next().is_none();
    let mut wanted: BTreeMap<&str, Origin> = ships
        .iter()
        .map(|token| (*token, Origin::Shipped))
        .collect();
    if first {
        for (token, origin) in stored {
            if *origin == Origin::Declared {
                wanted.entry(token.as_str()).or_insert(Origin::Declared);
            }
        }
    }
    let mut events = Vec::new();
    for (token, origin) in &wanted {
        let identity = kind_identity(token);
        match state.object(&identity) {
            None => events.push(plain(ClaimEvent::ObjectCreated {
                object: identity,
                body: kind_body(token, *origin, false),
            })),
            Some(body) if body.archived => events.push(plain(ClaimEvent::ObjectRevised {
                object: identity,
                body: kind_body(token, *origin, false),
            })),
            Some(_) => {}
        }
    }
    for (token, body) in state.kind_objects() {
        let shipped = body
            .metadata
            .get(super::KIND_ORIGIN_KEY)
            .map(String::as_str)
            == Some(Origin::Shipped.as_token());
        if shipped && !body.archived && !wanted.contains_key(token) {
            events.push(plain(ClaimEvent::ObjectRevised {
                object: kind_identity(token),
                body: kind_body(token, Origin::Shipped, true),
            }));
        }
    }
    events
}

/// **The events one kind write leaves in the State's kind objects.** `held` is the
/// origin the kind's row holds after the write, or `None` once the row is gone. A State
/// that holds no kind object yet gets none: the boot's reconcile reads the table then.
pub fn kind_object_events(
    state: &State,
    token: &str,
    held: Option<Origin>,
) -> Vec<Event<ClaimEvent>> {
    if state.kind_objects().next().is_none() {
        return Vec::new();
    }
    let identity = kind_identity(token);
    let current = state.object(&identity);
    match (held, current) {
        (Some(origin), None) => vec![plain(ClaimEvent::ObjectCreated {
            object: identity,
            body: kind_body(token, origin, false),
        })],
        (Some(origin), Some(body))
            if body.archived
                || body
                    .metadata
                    .get(super::KIND_ORIGIN_KEY)
                    .map(String::as_str)
                    != Some(origin.as_token()) =>
        {
            vec![plain(ClaimEvent::ObjectRevised {
                object: identity,
                body: kind_body(token, origin, false),
            })]
        }
        (None, Some(body)) if !body.archived => {
            let mut archived = body.clone();
            archived.archived = true;
            vec![plain(ClaimEvent::ObjectRevised {
                object: identity,
                body: archived,
            })]
        }
        _ => Vec::new(),
    }
}

/// **The events that make the State's kind objects exactly `held`**, for a store double
/// whose kinds change after its boot: each kind missing is created, a live object of
/// a kind no longer held is archived, an archived one held again is made live.
pub fn kind_objects_of(state: &State, held: &[(String, Origin)]) -> Vec<Event<ClaimEvent>> {
    let mut events = Vec::new();
    for (token, origin) in held {
        let identity = kind_identity(token);
        match state.object(&identity) {
            Some(body)
                if !body.archived
                    && body
                        .metadata
                        .get(super::KIND_ORIGIN_KEY)
                        .map(String::as_str)
                        == Some(origin.as_token()) => {}
            _ => events.push(plain(ClaimEvent::ObjectRevised {
                object: identity.clone(),
                body: kind_body(token, *origin, false),
            })),
        }
    }
    for (token, body) in state.kind_objects() {
        if !body.archived && !held.iter().any(|(held, _)| held == token) {
            events.push(plain(ClaimEvent::ObjectRevised {
                object: kind_identity(token),
                body: kind_body(token, Origin::Shipped, true),
            }));
        }
    }
    events
}

/// **The declarations a later boot appends so the State holds what the build ships.**
/// A release can change a shipped kind or type, and no import runs for it. Each
/// shipped declaration the State does not hold as it is, or does not hold at all,
/// is declared again, so the newest in force is the build's. The shipped list is
/// authoritative for the names it carries; a declaration already held appends
/// nothing. **Each event carries `at`, the boot's moment**, so a shipped declaration
/// that lands on a caller's leaves the day it did so in the State.
pub fn reconcile_shipped_declarations(
    state: &State,
    shipped: &[DeclaredType],
    at: Timestamp,
) -> Vec<Event<ClaimEvent>> {
    shipped
        .iter()
        .filter(|declaration| {
            state.declared(&ObjectId(declaration.name.clone())) != Some(*declaration)
        })
        .map(|declaration| {
            live(
                ClaimEvent::TypeDeclared {
                    kind: ObjectId(declaration.name.clone()),
                    declaration: declaration.clone(),
                },
                at,
                None,
            )
        })
        .collect()
}

/// **What a later boot takes back of the declarations the build stopped shipping.**
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Withdrawals {
    /// One `TypeWithdrawn` for each declaration the build shipped once and no
    /// longer ships, whose kind no object wears.
    pub events: Vec<Event<ClaimEvent>>,
    /// The kinds the build no longer ships that an object still wears. They are
    /// not withdrawn, so no object is left with a kind nothing declares (rule 508);
    /// the boot names each.
    pub held_back: Vec<ObjectId>,
}

/// **The declarations the State holds that the build shipped once and now does not.**
/// A declaration in force whose origin is the software's and whose name the list
/// does not carry is withdrawn, unless an object wears the kind. `ships` is every name
/// the build ships, kept apart from the declarations the reconcile compares, so a
/// list that leaves a shipped name out of that comparison never reads as the build
/// having dropped it. A declaration a caller made is never the build's to take back.
pub fn reconcile_removed_declarations(state: &State, ships: &[String]) -> Withdrawals {
    let mut withdrawals = Withdrawals::default();
    for kind in state.declared_names() {
        let ours = state
            .declared(kind)
            .is_some_and(|declaration| declaration.origin == Origin::Shipped);
        if !ours || ships.contains(&kind.0) {
            continue;
        }
        if state.holds_object_of_kind(kind) {
            withdrawals.held_back.push(kind.clone());
        } else {
            withdrawals
                .events
                .push(plain(ClaimEvent::TypeWithdrawn { kind: kind.clone() }));
        }
    }
    withdrawals
}

/// **The identity a claim is filed under in the log**: the home and the local id
/// it was created under. A merge moves no row, so it keeps this identity and
/// only changes the label the claim is served under.
pub fn record_id(home: &ObjectId, local: &str) -> RecordId {
    RecordId(format!("{}/{}", home.0, local))
}

fn envelope(
    actor: Option<Actor>,
    run: Option<String>,
    at: Option<Timestamp>,
    payload: ClaimEvent,
) -> Event<ClaimEvent> {
    Event {
        event_kind: EVENT_KIND.into(),
        meaning_version: MEANING_VERSION,
        actor,
        run: run.map(RunId),
        session_card: None,
        request: None,
        part: None,
        occurred_at: None,
        written_at: None,
        imported_source_time: at,
        payload,
    }
}

fn plain(payload: ClaimEvent) -> Event<ClaimEvent> {
    envelope(None, None, None, payload)
}

/// **A claims event a writer emits when it writes, not when an import reads.**
/// The envelope carries the moment the store took the write in and the run that
/// made it; an import's events carry neither.
pub fn live(payload: ClaimEvent, at: Timestamp, run: Option<String>) -> Event<ClaimEvent> {
    let mut event = envelope(None, run, None, payload);
    event.written_at = Some(at);
    event
}

/// **The object a stored entity row says**, as the import reads it and as a writer
/// emits it, so the log cannot hold two readings of one row.
pub fn object_body(row: &EntityRow) -> ObjectBody {
    let mut metadata = BTreeMap::new();
    if let Some(crm) = &row.crm {
        metadata.insert("crm".to_string(), crm.clone());
    }
    if !row.prose.is_empty() {
        metadata.insert("prose".to_string(), row.prose.clone());
    }
    if let Some(badge) = &row.badge {
        metadata.insert("badge".to_string(), badge.clone());
    }
    if let Some((reason, at)) = &row.archived {
        metadata.insert("archived_reason".to_string(), reason.clone());
        metadata.insert("archived_at".to_string(), at.to_string());
    }
    ObjectBody {
        kind: KindId(row.kind.clone()),
        parent: row.parent.clone(),
        name: row.name.clone(),
        source: row.source.clone(),
        aliases: row.aliases.clone(),
        boot: row.boot.clone(),
        metadata,
        archived: row.archived.is_some(),
        // **Unbound, because no stored row binds an object to an app.** The
        // ownership rows come with the 9.3.3 to 9.3.5 build (rule 748); an app's
        // stamp on a claim says who wrote it and is not a binding. The build that
        // adds the rows reads them here.
        bound_to: None,
    }
}

/// **The identity an adopted handle has in the log.** Deterministic from the
/// handle, and spelled with a `/` so that no badge, no handle and no supply
/// identity can take it.
pub fn adopted_identity(handle: &str) -> ObjectId {
    ObjectId(format!("adopted/{handle}"))
}

/// The importer and the row types it reads. Only a test or the `testing` feature
/// builds it.
#[cfg(any(test, feature = "testing"))]
mod importer;
#[cfg(any(test, feature = "testing"))]
pub use importer::*;

#[cfg(test)]
mod tests;
