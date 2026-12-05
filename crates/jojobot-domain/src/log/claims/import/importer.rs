//! **The importer: today's rows mapped to events.** Gated behind `cfg(test)` and
//! the `testing` feature, so no production build holds it. Slice F of the memory
//! card deletes it with the cases that still drive it.

use std::collections::{BTreeMap, HashMap};

use jiff::Timestamp;

use super::super::{
    ClaimBody, ClaimEvent, FieldValue, KeyId, KindId, MovedRecord, ObjectBody, ObjectSnapshot,
};
use super::{SuppliedRow, envelope, plain, record_id, supplied_body, supply_identity};
use crate::log::{Event, ObjectId, RecordId};
use crate::memory::merge::{self, MergeStep, ServedWrite};
use crate::memory::types::DeclaredType;
use crate::memory::write_origin::{self, WriteOrigin};
use crate::memory::{EntityId, WriteClass};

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

/// **A row the log has no kind for.** The column and the table are unwritten
/// in production; a row that holds one is refused by name and never dropped.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    #[error("claim {home}/{local} holds an event_kind, which no event carries")]
    EventKindHeld { home: String, local: String },
    #[error("claim {home}/{local} holds a metadata row under {key}, which no event carries")]
    MetadataHeld {
        home: String,
        local: String,
        key: String,
    },
    #[error("merge numbers must run 1, 2, 3 without a gap: expected {expected}, found {found}")]
    MergeNumberGap { expected: i64, found: i64 },
    #[error("{count} key writes name a claim no row holds, the first {first}")]
    KeyWritesNameNoClaim { count: usize, first: String },
}

/// **One `type_write` row**, its declaration decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeWriteRow {
    pub ordinal: u32,
    pub session: Option<String>,
    pub written_at: Option<Timestamp>,
    pub declaration: DeclaredType,
}

/// **One `fact_event_metadata` row.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataRow {
    pub home: ObjectId,
    pub local: String,
    pub key: String,
    pub value: String,
}

/// **One `entity_write` row**: a write of an entity's own row. The thing is the
/// permanent key the write is attributed to (a thing folded into another keeps
/// its own), `filed_under` the handle the row was written under, and `snapshot`
/// what the write left, or `None` for a row an older build appended with no
/// snapshot. `written_at` is the stamp as stored, read once by the one parser;
/// a stamp that does not parse is `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityWriteRow {
    pub thing: ObjectId,
    pub filed_under: String,
    pub ordinal: u64,
    pub written_at: Option<Timestamp>,
    pub session: Option<String>,
    pub snapshot: Option<ObjectSnapshot>,
}

/// **One `entity_former_handle` row**: a handle the thing no longer wears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormerHandleRow {
    pub former: String,
    pub object: ObjectId,
    pub ordinal: u32,
    /// The day the handle stopped being current, as the row holds it.
    pub day: jiff::civil::Date,
}

/// **One `fact_write` row**: the claim as that write left it, and what the
/// write recorded about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactWriteRow {
    pub ordinal: u64,
    pub claim: ClaimBody,
    pub run: Option<String>,
    pub bot: Option<EntityId>,
    /// The bot behind `run`, when a session row answers to it.
    pub run_bot: Option<EntityId>,
    pub written_at: Option<Timestamp>,
}

/// **One `fact` row** with the writes behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactRow {
    pub home: ObjectId,
    /// The local id under the home.
    pub local: String,
    /// The row as it stands.
    pub head: ClaimBody,
    pub writes: Vec<FactWriteRow>,
    /// The `event_kind` column; `None` is the only value that imports.
    pub event_kind: Option<String>,
}

/// **One `field_write` row.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldWriteRow {
    pub entity: ObjectId,
    pub key: KeyId,
    pub ordinal: u64,
    pub class: WriteClass,
    pub write: FieldValue,
    /// The local id of the claim that carried it, under `fact_home`.
    pub fact_home: ObjectId,
    pub fact_local: String,
    /// The claim write that carried it (0118); `None` for an older build's.
    pub fact_write_ordinal: Option<u64>,
    pub written_at: Option<Timestamp>,
    pub targets: Vec<ObjectId>,
}

/// **One merge**, from its `merge_event` rows: the claims it gave a new local id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeRow {
    pub no: i64,
    pub folded: ObjectId,
    pub survivor: ObjectId,
    /// When the fold landed.
    pub merged_at: Timestamp,
    /// The run that made the merge, when it had one.
    pub session: Option<String>,
    /// Old local id under the folded thing, to the id under the survivor.
    pub claims: Vec<(String, String)>,
}

/// **A handle the build stopped supplying, with writes filed under its text and
/// no row**, as the import is handed it. Nothing else of the record survived: its
/// kind is the handle's, and its name the slug as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptedRow {
    pub handle: String,
}

/// Every row family this mapping reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rows {
    pub entities: Vec<EntityRow>,
    /// The records the build supplies.
    pub supplied: Vec<SuppliedRow>,
    /// Handles the build stopped supplying that claims are still filed under.
    pub adopted: Vec<AdoptedRow>,
    pub entity_writes: Vec<EntityWriteRow>,
    pub former_handles: Vec<FormerHandleRow>,
    pub facts: Vec<FactRow>,
    pub field_writes: Vec<FieldWriteRow>,
    pub merges: Vec<MergeRow>,
    pub type_writes: Vec<TypeWriteRow>,
    pub metadata: Vec<MetadataRow>,
}

/// What the claim write that carried a key write kept.
pub(super) fn origin_of(write: &FactWriteRow) -> WriteOrigin {
    WriteOrigin {
        bot: write.bot.clone(),
        run: write.run.clone(),
        run_bot: write.run_bot.clone(),
        app_stamp: write.claim.app.clone(),
    }
}

/// A stored key write, placed by the merge ledger like any other.
#[derive(Debug, Clone)]
struct Placed {
    row: usize,
    key: String,
    ordinal: i64,
    written_at: Option<Timestamp>,
    fact: String,
}

impl ServedWrite for Placed {
    fn at(&self) -> (&str, i64, Option<Timestamp>, &str) {
        (&self.key, self.ordinal, self.written_at, &self.fact)
    }
    fn place(&mut self, ordinal: i64, fact: Option<&str>) {
        self.ordinal = ordinal;
        if let Some(fact) = fact {
            self.fact = fact.to_string();
        }
    }
}

/// **Where each stored key write sits once every merge is applied**: the thing
/// it belongs to now, its place in the key's order, and the local id of its
/// claim under that thing. A write the merges left out has no entry.
fn placed_by_merges(rows: &Rows) -> HashMap<usize, (ObjectId, u64, String)> {
    let mut held: HashMap<String, Vec<Placed>> = HashMap::new();
    for (row, write) in rows.field_writes.iter().enumerate() {
        held.entry(write.entity.0.clone())
            .or_default()
            .push(Placed {
                row,
                key: write.key.0.clone(),
                ordinal: write.ordinal as i64,
                written_at: write.written_at,
                fact: write.fact_local.clone(),
            });
    }
    let mut steps: Vec<&MergeRow> = rows.merges.iter().collect();
    steps.sort_by_key(|step| step.no);
    let steps: Vec<MergeStep> = steps
        .into_iter()
        .map(|step| MergeStep {
            merge_no: step.no,
            folded: step.folded.0.clone(),
            survivor: step.survivor.0.clone(),
            claims: step.claims.iter().cloned().collect(),
        })
        .collect();
    merge::apply_merges(&mut held, &steps);
    let mut out = HashMap::new();
    for (owner, writes) in held {
        for placed in writes {
            out.insert(
                placed.row,
                (ObjectId(owner.clone()), placed.ordinal as u64, placed.fact),
            );
        }
    }
    out
}

/// The claim rows by the place they are filed at.
fn fact_rows(rows: &Rows) -> HashMap<(&ObjectId, &str), &FactRow> {
    rows.facts
        .iter()
        .map(|fact| ((&fact.home, fact.local.as_str()), fact))
        .collect()
}

/// **The claim row a stored key write belongs to**, or none. The row it names by
/// its own address; else, for a claim a merge physically moved (a store made before
/// `merge_event` existed), the row filed where the merge put the claim: the
/// survivor and the label the merge gave it. A write neither finds belongs to no
/// claim, and the import never makes one for it. **A write of a claim no merge maps
/// is not placed at all** ([`placed_by_merges`] leaves it out, as it leaves the
/// claim), so the survivor's own claim under the same label cannot take it.
fn claim_row_of<'a>(
    facts: &HashMap<(&ObjectId, &str), &'a FactRow>,
    write: &FieldWriteRow,
    placed_on: &ObjectId,
    placed_as: &str,
) -> Option<&'a FactRow> {
    facts
        .get(&(&write.fact_home, write.fact_local.as_str()))
        .or_else(|| facts.get(&(placed_on, placed_as)))
        .copied()
}

/// How a key write is named in a finding: its thing, its key and its place.
pub fn key_write_name(write: &FieldWriteRow) -> String {
    format!("{}/{}#{}", write.entity.0, write.key.0, write.ordinal)
}

/// **The key writes whose claim no row holds**, by their place among the rows. The
/// one decision of which writes the import cannot place on a claim: the reader of
/// the stored rows leaves them out and names them, and [`import`] refuses any that
/// reach it.
pub fn unexplained_key_writes(rows: &Rows) -> Vec<usize> {
    let placed = placed_by_merges(rows);
    let facts = fact_rows(rows);
    rows.field_writes
        .iter()
        .enumerate()
        .filter(|(at, write)| {
            placed
                .get(at)
                .is_some_and(|(on, _, local)| claim_row_of(&facts, write, on, local).is_none())
        })
        .map(|(at, _)| at)
        .collect()
}

/// **The merge numbers the rows hold**: the folded things that have a merge row,
/// the things marked merged with no row, and every number below the highest that
/// no row holds. **The stored numbers are kept as they are, gap and all.** A
/// number held twice, or out of order, cannot be told apart from a damaged
/// store, so it is refused by name.
fn merge_numbers(
    rows: &Rows,
) -> Result<(std::collections::HashSet<&ObjectId>, usize, Vec<i64>), ImportError> {
    let with_event: std::collections::HashSet<&ObjectId> =
        rows.merges.iter().map(|step| &step.folded).collect();
    let marked_without_row = rows
        .entities
        .iter()
        .filter(|row| row.merged_into.is_some() && !with_event.contains(&row.key))
        .count();
    let mut numbers: Vec<i64> = rows.merges.iter().map(|step| step.no).collect();
    numbers.sort_unstable();
    let (mut expected, mut holes) = (1_i64, Vec::new());
    for found in numbers {
        if found < expected {
            return Err(ImportError::MergeNumberGap { expected, found });
        }
        holes.extend(expected..found);
        expected = found + 1;
    }
    Ok((with_event, marked_without_row, holes))
}

/// **The merge numbers no row holds and no marked thing accounts for.** The boot
/// names them once; they are never reissued.
pub fn unexplained_merge_numbers(rows: &Rows) -> Result<Vec<i64>, ImportError> {
    let (_, marked, holes) = merge_numbers(rows)?;
    let explained = marked.min(holes.len());
    Ok(holes[explained..].to_vec())
}

/// **The events that make the state today's rows serve.** Objects first, then
/// the claims, then the key writes, then the redirects of the merges.
pub fn import(rows: &Rows) -> Result<Vec<Event<ClaimEvent>>, ImportError> {
    if let Some(fact) = rows.facts.iter().find(|fact| fact.event_kind.is_some()) {
        return Err(ImportError::EventKindHeld {
            home: fact.home.0.clone(),
            local: fact.local.clone(),
        });
    }
    if let Some(row) = rows.metadata.first() {
        return Err(ImportError::MetadataHeld {
            home: row.home.0.clone(),
            local: row.local.clone(),
            key: row.key.clone(),
        });
    }
    let (with_event, _, hole_numbers) = merge_numbers(rows)?;
    let holes = hole_numbers.len();
    let mut events = Vec::new();
    for row in &rows.entities {
        events.push(envelope(
            None,
            None,
            row.taken_in,
            ClaimEvent::ObjectBaselined {
                object: row.key.clone(),
                body: object_body(row),
            },
        ));
    }
    // **Each record the build supplies is created under its own identity** and
    // answers to its handle, except where a stored row wears that handle: the
    // stored row holds the binding (rule 508) and the supplied object stays
    // unbound. Only its identity is created here; the reconcile writes its fields
    // and prose to the State beside it.
    for row in &rows.supplied {
        events.push(plain(ClaimEvent::ObjectCreated {
            object: supply_identity(&row.first_handle),
            body: supplied_body(row),
        }));
    }
    // **Each adopted handle is created once, under its own identity**, with the
    // kind its text names and the slug as its name.
    for row in &rows.adopted {
        let (kind, name) = row.handle.split_once(':').unwrap_or(("", &row.handle));
        events.push(plain(ClaimEvent::ObjectCreated {
            object: adopted_identity(&row.handle),
            body: ObjectBody {
                kind: KindId(kind.to_string()),
                parent: None,
                name: name.to_string(),
                source: "jojobot".to_string(),
                aliases: Vec::new(),
                boot: None,
                // **It wears its identity as its badge**, as every thing made on the log
                // does, so a rename of the adopted handle has a key to file the former
                // handle under.
                metadata: BTreeMap::from([("badge".to_string(), adopted_identity(&row.handle).0)]),
                archived: false,
                bound_to: None,
            },
        }));
    }
    // **Every write of an entity's own row is an observation, in the order the
    // store reads them**: a write nobody stamped first, then by moment. Rows of
    // equal moment fall in the order of their thing's key and ordinal, so the same
    // rows always give the same events. No moment is put in the place of a missing
    // one, and a row with no snapshot keeps none.
    let mut written: Vec<&EntityWriteRow> = rows.entity_writes.iter().collect();
    written.sort_by(|a, b| {
        (a.written_at, &a.thing, a.ordinal).cmp(&(b.written_at, &b.thing, b.ordinal))
    });
    for write in written {
        events.push(envelope(
            None,
            write.session.clone(),
            write.written_at,
            ClaimEvent::ObjectWriteObserved {
                object: write.thing.clone(),
                filed_under: write.filed_under.clone(),
                ordinal: write.ordinal,
                snapshot: write.snapshot.clone(),
            },
        ));
    }
    let mut formers: Vec<&FormerHandleRow> = rows.former_handles.iter().collect();
    formers.sort_by_key(|former| former.ordinal);
    for former in formers {
        for retire in [false, true] {
            let (object, address) = (former.object.clone(), former.former.clone());
            events.push(plain(if retire {
                ClaimEvent::AddressRetired {
                    object,
                    address,
                    day: former.day,
                }
            } else {
                ClaimEvent::AddressBound { object, address }
            }));
        }
    }
    for row in &rows.entities {
        events.push(plain(ClaimEvent::AddressBound {
            object: row.key.clone(),
            address: row.handle.clone(),
        }));
    }
    // **A supplied handle is bound last**, after the replay of every handle a
    // stored thing wore and left: that replay binds a handle and retires it, and
    // a supplied binding made before it would be taken away. A stored row that
    // wears the handle now holds the binding (rule 508), and the supplied object
    // stays unbound.
    for row in &rows.supplied {
        if !rows
            .entities
            .iter()
            .any(|entity| entity.handle == row.handle)
        {
            events.push(plain(ClaimEvent::AddressBound {
                object: supply_identity(&row.first_handle),
                address: row.handle.clone(),
            }));
        }
    }
    // An adopted handle has no row and no supplied record, so nothing else wears it.
    for row in &rows.adopted {
        events.push(plain(ClaimEvent::AddressBound {
            object: adopted_identity(&row.handle),
            address: row.handle.clone(),
        }));
    }
    let mut declared: Vec<&TypeWriteRow> = rows.type_writes.iter().collect();
    declared.sort_by_key(|row| (row.declaration.name.clone(), row.ordinal));
    for row in declared {
        events.push(envelope(
            None,
            row.session.clone(),
            row.written_at,
            ClaimEvent::TypeDeclared {
                kind: ObjectId(row.declaration.name.clone()),
                declaration: row.declaration.clone(),
            },
        ));
    }
    // **The merges are walked once**, for the records they move and for the
    // addresses they serve claims at.
    let (moves, before_the_merge) = merge_moves(rows);
    let served = served_addresses(&moves);
    for fact in &rows.facts {
        events.extend(claim_events(fact, &served, &before_the_merge));
    }
    let placed = placed_by_merges(rows);
    let facts = fact_rows(rows);
    let mut unexplained: Vec<(usize, &FieldWriteRow)> = Vec::new();
    // **The key writes are told in the order they happened**, a write nobody stamped
    // first. The store reads them by the key of the thing they are on, and a number
    // a member was given after its collection began to number is issued only when
    // the collection's write is told before it. A stream keeps its own order: a
    // write is never told before an earlier write of the same key on the same thing.
    let told = {
        let mut newest: HashMap<(&ObjectId, &KeyId), Option<Timestamp>> = HashMap::new();
        let mut by_moment: Vec<(Option<Timestamp>, usize)> = rows
            .field_writes
            .iter()
            .enumerate()
            .map(|(at, write)| {
                let held = newest.entry((&write.entity, &write.key)).or_default();
                *held = (*held).max(write.written_at);
                (*held, at)
            })
            .collect();
        by_moment.sort();
        by_moment
    };
    for (_, at) in told {
        let write = &rows.field_writes[at];
        let Some((subject, ordinal, local)) = placed.get(&at) else {
            continue;
        };
        // **A write whose claim no row holds is named, never given a record**:
        // the import invents no claim for it.
        let Some(created) = claim_row_of(&facts, write, subject, local) else {
            unexplained.push((at, write));
            continue;
        };
        let origin = created
            .writes
            .iter()
            .find(|held| Some(held.ordinal) == write.fact_write_ordinal);
        let (actor, run) = match origin {
            Some(held) => {
                let by = write_origin::written_by(Some(origin_of(held)), held.claim.app.as_ref());
                (by.writer, by.run)
            }
            None => (None, None),
        };
        events.push(envelope(actor, run, write.written_at, {
            // **The record the claim was created as**: a stored claim keeps its
            // key and its id whatever a merge has since called it.
            let record = record_id(&created.home, &created.local);
            match &write.write {
                // **Every stored clear took the key off the thing** (rule 677),
                // whichever claim held the value, so it keeps that meaning in
                // an event kind of its own.
                FieldValue::Clear | FieldValue::Removed => ClaimEvent::FieldRemoved {
                    record,
                    subject: subject.clone(),
                    key: write.key.clone(),
                    ordinal: *ordinal,
                    class: write.class,
                    targets: write.targets.clone(),
                },
                set => ClaimEvent::FieldWritten {
                    record,
                    subject: subject.clone(),
                    key: write.key.clone(),
                    ordinal: *ordinal,
                    class: write.class,
                    write: set.clone(),
                    targets: write.targets.clone(),
                },
            }
        }));
    }
    // The first is the first the store read, whatever order the writes were told in.
    if let Some((_, first)) = unexplained.iter().min_by_key(|(at, _)| *at) {
        return Err(ImportError::KeyWritesNameNoClaim {
            count: unexplained.len(),
            first: key_write_name(first),
        });
    }
    // A merge made before `merge_event` existed is told only by the mark on the
    // folded entity. It has no moment and no run. **The first as many as there are
    // holes in the numbers are counted merges, each holding a missing number**;
    // the rest are redirects the store never numbered, which the count leaves out.
    // A counted merge waits for the hole it fills.
    let mut counted = holes;
    let mut marked_merges = std::collections::VecDeque::new();
    for row in &rows.entities {
        let Some(survivor) = &row.merged_into else {
            continue;
        };
        if with_event.contains(&row.key) {
            continue;
        }
        if counted > 0 {
            counted -= 1;
            marked_merges.push_back(plain(ClaimEvent::ObjectsMerged {
                folded: row.key.clone(),
                survivor: survivor.clone(),
                records: Vec::new(),
                writes: Vec::new(),
            }));
        } else {
            events.push(plain(ClaimEvent::ObjectRedirected {
                folded: row.key.clone(),
                survivor: survivor.clone(),
            }));
        }
    }
    // **The numbers are told in order, so a number the store left empty sits
    // where the store left it.** A number no row holds is a hole: the marked
    // merges fill the first holes, in the order of the entity rows, and a hole
    // nothing explains stays empty (rule 677: the stored numbers are the record).
    // Empty numbers that follow one another are counted in one event.
    let mut number = 1_i64;
    let mut empty_run = 0_u64;
    let leave_empty = |run: &mut u64, events: &mut Vec<Event<ClaimEvent>>| {
        if *run > 0 {
            events.push(plain(ClaimEvent::MergeNumbersLeftEmpty { count: *run }));
            *run = 0;
        }
    };
    for (step, records) in moves {
        while number < step.no {
            // The marked merges fill the first holes, so no empty number comes
            // before one: the run is empty whenever a marked merge is told.
            match marked_merges.pop_front() {
                Some(marked) => events.push(marked),
                None => empty_run += 1,
            }
            number += 1;
        }
        leave_empty(&mut empty_run, &mut events);
        number = step.no + 1;
        events.push(envelope(
            None,
            step.session.clone(),
            Some(step.merged_at),
            ClaimEvent::ObjectsMerged {
                folded: step.folded.clone(),
                survivor: step.survivor.clone(),
                // The claims the merge gave a new id keep the label they now wear.
                records,
                writes: Vec::new(),
            },
        ));
    }
    Ok(events)
}

/// The merges in order, each with the records it moves.
type MergeMoves<'a> = Vec<(&'a MergeRow, Vec<MovedRecord>)>;

/// **The records each merge moves, in merge order.** A merge moves no row: the
/// claim stays under the key it was made on with the local id it had, and each
/// merge gives it a label under its survivor. The record a (home, label) names is
/// the one the claim was created as, so a claim moved twice is still the record
/// it was created as.
fn merge_moves(rows: &Rows) -> (MergeMoves<'_>, HashMap<RecordId, String>) {
    let mut steps: Vec<&MergeRow> = rows.merges.iter().collect();
    steps.sort_by_key(|step| step.no);
    let mut created: HashMap<(ObjectId, String), RecordId> = rows
        .facts
        .iter()
        .map(|fact| {
            (
                (fact.home.clone(), fact.local.clone()),
                record_id(&fact.home, &fact.local),
            )
        })
        .collect();
    // **A claim the rows already hold at the address a merge gave it** was created as the
    // claim the merge moved, so it is created under the label the merge moved it from:
    // the merge then relabels it, and the address it had before the merge still answers.
    let mut before_the_merge: HashMap<RecordId, String> = HashMap::new();
    let moves = steps
        .into_iter()
        .map(|step| {
            let records = step
                .claims
                .iter()
                .map(|(old, new)| {
                    // The record is the one the claim was created as: at the address the
                    // merge moved it from, or, where the rows hold the claim already moved,
                    // at the address the merge gave it. Only a claim no row holds is named
                    // by the address it came from.
                    let record = match created.get(&(step.folded.clone(), old.clone())) {
                        Some(record) => record.clone(),
                        None => match created.get(&(step.survivor.clone(), new.clone())) {
                            Some(held) => {
                                before_the_merge
                                    .entry(held.clone())
                                    .or_insert_with(|| old.clone());
                                held.clone()
                            }
                            None => record_id(&step.folded, old),
                        },
                    };
                    created.insert((step.survivor.clone(), new.clone()), record.clone());
                    MovedRecord {
                        record,
                        label: new.clone(),
                    }
                })
                .collect();
            (step, records)
        })
        .collect();
    (moves, before_the_merge)
}

/// **Every address a merge has served a claim at, with the record the claim was
/// created as.** The store validates a later claim's pointer against the address
/// the merge serves (the survivor and the new label) and stores that address.
fn served_addresses(moves: &MergeMoves<'_>) -> HashMap<RecordId, RecordId> {
    let mut served = HashMap::new();
    for (step, records) in moves {
        for moved in records {
            served.insert(
                record_id(&step.survivor, &moved.label),
                moved.record.clone(),
            );
        }
    }
    served
}

/// A claim whose pointers name the record each cited claim was created as,
/// whatever address the store kept them under.
fn pointing_at_created(mut claim: ClaimBody, served: &HashMap<RecordId, RecordId>) -> ClaimBody {
    let created = |pointer: RecordId| served.get(&pointer).cloned().unwrap_or(pointer);
    claim.derived_from = claim.derived_from.take().map(created);
    claim.stands_for = claim.stands_for.drain(..).map(created).collect();
    claim
}

/// One event for each write of a claim, each in the envelope of its own write.
/// **The newest write carries the claim's head**: a head the row holds that no
/// write explains rides on that event, so the claim has as many revisions as the
/// store counts writes and its newest-write moment is that write's own.
fn claim_events(
    fact: &FactRow,
    served: &HashMap<RecordId, RecordId>,
    before_the_merge: &HashMap<RecordId, String>,
) -> Vec<Event<ClaimEvent>> {
    let record = record_id(&fact.home, &fact.local);
    let before = before_the_merge.get(&record).cloned();
    let labelled = |mut body: ClaimBody| {
        if let Some(label) = &before {
            body.label = label.clone();
        }
        body
    };
    let mut writes: Vec<&FactWriteRow> = fact.writes.iter().collect();
    writes.sort_by_key(|write| write.ordinal);
    let mut out = Vec::new();
    for (at, write) in writes.iter().enumerate() {
        let by = write_origin::written_by(Some(origin_of(write)), write.claim.app.as_ref());
        let newest = at + 1 == writes.len();
        let body = if newest { &fact.head } else { &write.claim };
        let (record, claim) = (
            record.clone(),
            labelled(pointing_at_created(body.clone(), served)),
        );
        out.push(envelope(
            by.writer,
            by.run,
            write.written_at,
            if at == 0 {
                ClaimEvent::RecordCreated { record, claim }
            } else {
                ClaimEvent::RecordRevised { record, claim }
            },
        ));
    }
    if writes.is_empty() {
        out.push(plain(ClaimEvent::RecordCreated {
            record,
            claim: labelled(pointing_at_created(fact.head.clone(), served)),
        }));
    }
    out
}
