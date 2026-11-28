//! **Memory, as rows.**
//!
//! An entity is a row, a fact is a row under it, and the two tables that hang
//! off a fact carry its fields and its references. The rules are the
//! domain's and have not moved: what changed is that they are held in columns a
//! query can reach rather than in a page a person could edit.
//!
//! **The model is ported, not redesigned.** Every column here exists because
//! the domain has a field for it. Where the domain holds one optional edge,
//! this holds one; where it holds an open bag nothing interprets, this holds it
//! open. A schema that decided something the model leaves undecided would be a
//! change to the model wearing a storage decision's clothes.
//!
//! **A fact names ONE entity.** Whose claim it is and what it is about are the
//! same thing (rule 147); they only ever came apart in a store where a row's
//! page could say something the row's own cell did not, and two columns here
//! would carry that disagreement forward as though it were a concept. The
//! record's `home` and `subject` both read from that column, so nothing above
//! this adapter has to know the difference has gone.
//!
//! **A standing nobody declared is stored as the value its provenance
//! implies**, written when the claim is captured. A NULL cell, which an older
//! row can hold, is derived from the provenance when the row is read.
//!
//! **What this adapter does NOT carry** is the same list the mail rail's
//! header names: no read-back guard, no escaping, no linearization lock. A
//! transaction either commits or does not, and the store hands back the bytes
//! it was given.

use jiff::civil::Date;
use jojobot_domain::clock::Clock;
#[cfg(test)]
use jojobot_domain::memory::ClaimWrite;
use jojobot_domain::memory::claim_walk::FoldedInto;
#[cfg(any(test, feature = "testing"))]
use jojobot_domain::memory::claim_walk::{ClaimMove, MergeLoop, follow_claim, follow_thing};
use jojobot_domain::memory::merge::{MergeStep, apply_merges};
use jojobot_domain::memory::owned::Provisions;
#[cfg(any(test, feature = "testing"))]
use jojobot_domain::memory::{
    Archived, Edge, EdgeShape, Entity, EntityKind, Fact, FactAddress, Guarded, Merge, NewFact,
    Receipt,
    kinds::{self, KindSet, NotAKind},
    merge_account, standing_of,
};
use jojobot_domain::memory::{
    EntityId, FactId, FactStatus, FormerHandle, KeyWrite, MemoryError, Provenance, Standing,
    folded_fields,
    types::{DeclaredType, Field, Fold, Origin, ValueType},
};
use sqlx::{AssertSqlSafe, MySql, MySqlPool, Row, Transaction};

use super::ids::{self, Draw};
#[cfg(any(test, feature = "testing"))]
use super::ordinal;
use super::requests::commit_native;

/// **Which thing a folded row's forward means**, as
/// [`DoltMemory::wearer_of_folded_handle`] decides it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Wearer {
    /// The one thing the forward meant, by its key.
    Placed(String),
    /// No thing wears the handle, and none ever wore it.
    NeverWorn,
    /// More than one thing has worn the handle, and the order of the fold and
    /// the rename does not say which: the reason. The forward is left as it
    /// is and the path says so.
    Undecidable(String),
}

/// Memory kept in the SQL store jojobot runs.
///
/// Cloning shares the one pool rather than opening a second: a pool is the
/// connection budget, and two of them against one server is two budgets nobody
/// set.
#[derive(Clone)]
pub struct DoltMemory {
    pool: crate::writer::sql::Pool,
    /// **How many times [`index`](Self::index) has built the full listing** —
    /// the one raw query every path to it, [`known`](Self::known) included,
    /// runs through. Test-only instrumentation for the one property nothing
    /// else here can observe: whether a read paid for every entity in the
    /// store or only the one (or few) it actually needed. Shared across a
    /// clone, exactly as the pool it counts calls against is.
    #[cfg_attr(not(test), allow(dead_code))]
    index_listings: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// **How many times one of this store's own overrides of a defaulted
    /// read has run** — `backing`, `built_on`, `referring_to` and
    /// `claim_histories`. Test-only instrumentation for the one property a
    /// decorator stack hides: whether a call that entered at the top reached
    /// the store's targeted query or was answered, slowly, by the port's
    /// default body in a layer above it. Shared across a clone, like the
    /// listing count.
    #[cfg_attr(not(test), allow(dead_code))]
    targeted_reads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// **How many times the claims of one thing have been read and projected**
    /// (`facts_projected`, which `facts_of` and every claim read of a thing run
    /// through). Test-only instrumentation for the cost of a write: whether it
    /// reads every claim of its home only when a check on them applies. Shared
    /// across a clone, like the listing count.
    #[cfg_attr(not(test), allow(dead_code))]
    claim_projections: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// Where a badge comes from. **A value rather than a call**, so the
    /// collision path can be watched through the verb that mints: entropy will
    /// not produce a collision on demand.
    #[cfg_attr(not(test), allow(dead_code))]
    draw: Draw,
    /// **What the build supplies over this store**, for the one question the
    /// existence guard asks: does this handle name something that exists?
    ///
    /// Nothing here is written and nothing is listed to a caller. It is read
    /// where a guard would otherwise see only the stored rows and refuse a
    /// claim pointing at a record every read answers for.
    supplied: Provisions,
    /// **The clock the store stamps with.** A value rather than a call, for the
    /// same reason the draw is one: an instance acting out a day has to stamp
    /// *when jojobot took this in* with that day, and a store reaching for the
    /// wall clock could never be told about it.
    clock: Clock,
    /// **The rows this process has already warned about, with how many times
    /// each was met after that.** A row the store cannot place is met on every
    /// read and write that touches it, and a log that repeats it hides the
    /// warning that is new. Shared across a clone, like the pool.
    warned: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, u64>>>,
    /// **Whether this store takes part in the event log.** The one the server
    /// serves is [`journaled`](Self::journaled): its entity and type writers emit
    /// their claim events into the writer job's batch, and a write that reaches it
    /// with no job is refused. Every other store is bare: boot passes, seeds and
    /// direct-store cases write their rows and emit nothing. **Shared across a
    /// clone**, so the boot serves one store and turns the journal on for all of
    /// its clones in one step, after the passes that rewrite rows.
    journaled: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl DoltMemory {
    /// Open the store over an existing pool.
    ///
    /// **The schema is not this adapter's to create.** It arrives through the
    /// migrations the server applies on start — see [`crate::dolt::migrate`].
    /// **Opening a store is not booting one.** It loads no kinds: the set a
    /// process parses against is written and read by the boot's seed, and a
    /// load here would make every caller that happens to open a memory store
    /// look seeded while a caller that opens only the mail rail does not.
    /// That is a difference nobody can see from a handle's refusal, which is
    /// exactly the failure the two refusals exist to name.
    pub fn open(pool: MySqlPool) -> Self {
        DoltMemory {
            pool: pool.into(),
            index_listings: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            targeted_reads: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            claim_projections: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            draw: ids::drawing(),
            supplied: Provisions::default(),
            clock: Clock::default(),
            warned: Default::default(),
            journaled: Default::default(),
        }
    }

    #[cfg(any(test, feature = "testing"))]
    /// **The kinds this store declares**, from memory once an admission has read
    /// them. Not for a caller that holds a transaction: a cold read here asks
    /// the pool for a second connection ([`own_kinds_in`](Self::own_kinds_in)).
    async fn own_kinds(&self) -> Result<KindSet, MemoryError> {
        // **The claims State answers when the writer holds a seam**: it holds a kind
        // object for every kind the log declares, and a read of it asks the store
        // nothing. A State that declares none is a boot the kind step has not reached,
        // and a write refuses it as a boot not finished. A store whose writer holds no
        // seam has no State, and the kinds this build ships answer.
        let held = match crate::writer::Writer::current().and_then(|writer| writer.seam()) {
            Some(seam) => seam.read_claims(|state| state.kind_set().declared()),
            // The kind table is read by the boot alone. Without a State, the kinds this
            // build ships answer.
            None => KindSet::shipped().declared(),
        };
        Ok(KindSet::new(held))
    }

    /// **The same, for a caller that holds a transaction.** It asks the store
    /// nothing, so it takes no second connection from the pool.
    #[cfg(any(test, feature = "testing"))]
    async fn own_kinds_in(&self, _tx: &mut Transaction<'_, MySql>) -> Result<KindSet, MemoryError> {
        self.own_kinds().await
    }

    /// **How many times the full listing has been built, this instance's
    /// whole life.** Test-only: a caller measures a delta across the
    /// operation it is checking, since a store already used for setup has
    /// paid for listings this count includes.
    #[cfg(any(test, feature = "testing"))]
    pub fn index_listings(&self) -> usize {
        self.index_listings
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// **How many times this store's own `backing`, `built_on`,
    /// `referring_to` or `claim_histories` has run.** Test-only: a caller
    /// measures a delta across one call made through the layers above.
    #[cfg(any(test, feature = "testing"))]
    pub fn targeted_reads(&self) -> usize {
        self.targeted_reads
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// **The one way a warning about a row is logged.** The first time this
    /// process meets `row` it runs `warn`; every later time it only counts. A
    /// path that logs such a warning another way brings the repeats back.
    fn warn_once(&self, row: &str, warn: impl FnOnce()) {
        let mut warned = self.warned.lock().expect("the warned set is not poisoned");
        let met = warned.entry(row.to_string()).or_insert(0);
        if *met == 0 {
            warn();
        }
        *met += 1;
    }

    /// **How many times the claims of one thing have been read and projected.**
    /// Test-only: a caller measures a delta across one write.
    #[cfg(any(test, feature = "testing"))]
    pub fn claim_projections(&self) -> usize {
        self.claim_projections
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// **This store, taking part in the event log.** By value, so the store the
    /// server serves is one made on purpose. See the field.
    #[must_use]
    pub fn journaled(self) -> Self {
        self.start_journaling();
        self
    }

    /// **Turn the journal on for this store and every clone of it.** The boot
    /// calls it once, after the passes that rewrite rows and the claims import, and
    /// before anything serves.
    pub fn start_journaling(&self) {
        self.journaled
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Whether this store, or any clone of it, takes part in the event log.
    pub fn is_journaled(&self) -> bool {
        self.journaled.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// **The store, told what the build supplies over it.** Only the existence
    /// guard reads it: nothing is stored, nothing is listed, and a read still
    /// resolves supplied records in the layer above.
    ///
    /// A guard that consults what the store holds has to see what the build
    /// supplies as well, or the two halves disagree about what exists — a read
    /// answers for a record and a write pointing at it is refused as naming
    /// nothing.
    pub fn knowing(mut self, supplied: Provisions) -> Self {
        self.supplied = supplied;
        self
    }

    /// **The store, told which clock it stamps with.** The real one unless an
    /// operator stated a day for the whole run.
    #[must_use]
    pub fn on_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// The same store over a supplied draw, **so the collision path can be
    /// watched through the verb that mints**.
    pub fn open_drawing(pool: MySqlPool, draw: Draw) -> Self {
        DoltMemory {
            pool: pool.into(),
            index_listings: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            targeted_reads: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            claim_projections: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            draw,
            supplied: Provisions::default(),
            clock: Clock::default(),
            warned: Default::default(),
            journaled: Default::default(),
        }
    }

    /// **Which thing a folded row's forward means: the one decision every path
    /// that reads a forwarding handle makes.** A forwarding row names the handle
    /// its survivor wore at the fold, and a rename moves no other row. A handle
    /// the rename freed may since have been taken by a new thing, so the text
    /// names two things and says nothing about which.
    ///
    /// **One badge ever wore the handle: that thing. None: [`Wearer::NeverWorn`].**
    /// Two: the order of two moments decides. The survivor left the handle when
    /// its first write under the handle it wears now was made; the row was folded
    /// at its newest write. A row folded before the survivor left meant the
    /// survivor, and a row folded after meant the thing that wears the handle.
    /// Only that case is answered: one thing that wears the handle, one that wore
    /// it and wears one other handle now, and the two moments told apart.
    /// **Anything else is [`Wearer::Undecidable`], with the reason**, and the
    /// caller leaves the pointer where it is and says so. No path forwards a row
    /// this function cannot place.
    ///
    /// The moments are read through [`entity_writes_of`], so a write filed under
    /// a handle a thing no longer wears is still that thing's, and are compared as
    /// parsed instants, never as text: a stamp's fractional digits vary in length.
    /// A write with no readable stamp leaves its side unknown, and the case
    /// undecidable.
    ///
    /// `folded_handle` is the handle the folded row is filed under and
    /// `folded_key` its key (its badge, else its handle).
    pub(super) async fn wearer_of_folded_handle(
        tx: &mut Transaction<'_, MySql>,
        folded_handle: &str,
        folded_key: &str,
        forwarded: &str,
    ) -> Result<Wearer, MemoryError> {
        let folded = Moment::Folded(folded_handle, folded_key);
        Self::wearer_of_handle_at(tx, forwarded, folded).await
    }

    /// **The moments of the writes a thing owns**, parsed, or `None` when any
    /// of them has no readable stamp: the newest and the oldest of a list that
    /// hides one are not known. `under` keeps only the writes filed under that
    /// handle. Empty is `None` too.
    async fn write_moments(
        tx: &mut Transaction<'_, MySql>,
        handle: &str,
        key: &str,
        under: Option<&str>,
    ) -> Result<Option<Vec<jiff::Timestamp>>, MemoryError> {
        let rows = entity_writes_of(
            tx,
            &EntityId(handle.to_string()),
            &EntityId(key.to_string()),
            "written_at, entity",
        )
        .await?;
        let mut moments = Vec::new();
        for row in &rows {
            let filed: String = row.try_get("entity").map_err(store)?;
            if under.is_some_and(|under| filed != under) {
                continue;
            }
            let stamp: Option<String> = row.try_get("written_at").map_err(store)?;
            match stamp.and_then(|stamp| stamp.parse::<jiff::Timestamp>().ok()) {
                Some(at) => moments.push(at),
                None => return Ok(None),
            }
        }
        Ok((!moments.is_empty()).then_some(moments))
    }

    /// Every rename event, inside the transaction a caller is already in.
    ///
    /// **Newest event first, within a former handle.** A former handle may
    /// carry more than one event — reused after a rename vacated it, or
    /// renamed away and back — and [`jojobot_domain::memory::resolve_handle`]
    /// takes the first match in this list. Ordering by `ordinal DESC` here is
    /// what makes that the newest one, the same newest-write-wins rule every
    /// other repeated write in this store follows.
    async fn former_handles_in(
        tx: &mut Transaction<'_, MySql>,
    ) -> Result<Vec<FormerHandle>, MemoryError> {
        let rows = sqlx::query(
            "SELECT former_handle, badge, changed_at FROM entity_former_handle \
             ORDER BY former_handle, ordinal DESC",
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(store)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let former = EntityId(row.try_get::<String, _>("former_handle").map_err(store)?);
            let badge = row.try_get::<String, _>("badge").map_err(store)?;
            let changed_at: Date = row
                .try_get::<String, _>("changed_at")
                .map_err(store)?
                .parse()
                .map_err(|_| {
                    unreadable("a former handle's changed-on day cannot be read as a date")
                })?;
            out.push(FormerHandle {
                former,
                badge,
                changed_at,
            });
        }
        Ok(out)
    }

    /// **Whether a merge folded this key into another thing.** The events say
    /// so whether or not the rows were moved. **A key that was folded away holds
    /// nothing of its own because its survivor holds it**, so a key whose
    /// survivors lead back to it has nowhere to be held and is damage, never an
    /// empty thing: the walk to its survivor says so.
    async fn is_folded_key(
        &self,
        tx: &mut Transaction<'_, MySql>,
        key: &EntityId,
    ) -> Result<bool, MemoryError> {
        let found: Option<i64> = sqlx::query_scalar(
            "SELECT merge_no FROM merge_event WHERE ordinal = 0 AND folded = ? LIMIT 1",
        )
        .bind(key.as_str())
        .fetch_optional(&mut **tx)
        .await
        .map_err(store)?;
        if found.is_some() {
            self.forward_key(tx, key).await?;
        }
        Ok(found.is_some())
    }

    /// **The merges that folded things into a survivor, read from the merge
    /// events, in the order they were made**: every thing folded into it, and
    /// everything folded into those earlier. Each step names the two keys and,
    /// for each claim the merge gave a new id, the id it had and the id it was
    /// given. A merge made before events were kept has no event and no step.
    async fn merges_into(
        tx: &mut Transaction<'_, MySql>,
        survivor: &EntityId,
    ) -> Result<Vec<MergeStep>, MemoryError> {
        let mut walk = FoldedInto::new(survivor.as_str().to_string());
        let mut steps: Vec<(i64, String, String)> = Vec::new();
        while let Some(key) = walk.pending() {
            let rows = sqlx::query(
                "SELECT merge_no, folded FROM merge_event WHERE ordinal = 0 AND survivor = ?",
            )
            .bind(&key)
            .fetch_all(&mut **tx)
            .await
            .map_err(store)?;
            let mut folded: Vec<(i64, String)> = Vec::with_capacity(rows.len());
            for row in &rows {
                folded.push((
                    row.try_get("merge_no").map_err(store)?,
                    row.try_get("folded").map_err(store)?,
                ));
            }
            let reached = walk.reach(folded.iter().map(|(_, name)| name.clone()));
            for (merge_no, name) in folded {
                if reached.contains(&name) {
                    steps.push((merge_no, name, key.clone()));
                }
            }
        }
        if let Err(looped) = walk.finish() {
            return Err(Self::damage_of(tx, looped).await);
        }
        steps.sort();
        let mut out = Vec::with_capacity(steps.len());
        for (merge_no, folded, survivor) in steps {
            let rows = sqlx::query(
                "SELECT folded_id, survivor_id FROM merge_event
                 WHERE merge_no = ? AND ordinal > 0",
            )
            .bind(merge_no)
            .fetch_all(&mut **tx)
            .await
            .map_err(store)?;
            let mut claims = std::collections::HashMap::with_capacity(rows.len());
            for row in &rows {
                claims.insert(
                    row.try_get::<String, _>("folded_id").map_err(store)?,
                    row.try_get::<String, _>("survivor_id").map_err(store)?,
                );
            }
            out.push(MergeStep {
                merge_no,
                folded,
                survivor,
                claims,
            });
        }
        Ok(out)
    }

    #[cfg(any(test, feature = "testing"))]
    /// **The stored address a pointer to a claim is served as**: the claim
    /// itself, or where the merge events say it went, through a survivor that
    /// was merged later.
    async fn forward_address(
        tx: &mut Transaction<'_, MySql>,
        address: &FactAddress,
    ) -> Result<FactAddress, MemoryError> {
        Ok(Self::walk_claim(tx, address)
            .await?
            .unwrap_or_else(|| address.clone()))
    }

    #[cfg(any(test, feature = "testing"))]
    /// **The keys folded into a survivor, and the id each of their stored claims
    /// is served under on it.** A claim a merge moved is stored under the
    /// survivor already and is in no list here; one it left under the folded key
    /// is in `served`.
    async fn keys_folded_into(
        tx: &mut Transaction<'_, MySql>,
        survivor: &EntityId,
    ) -> Result<Vec<FoldedKey>, MemoryError> {
        let steps = Self::merges_into(tx, survivor).await?;
        // **Every event that gave a folded key's claim an address**, which the
        // claim-address walk chooses among: the newest counts, and a claim whose
        // walk does not end at the survivor is not served on it.
        let mut given: Vec<(i64, EntityId, FactId, EntityId, FactId)> = Vec::new();
        for step in &steps {
            let rows = sqlx::query(
                "SELECT merge_no, survivor, folded_id, survivor_id FROM merge_event
                 WHERE folded = ? AND ordinal > 0",
            )
            .bind(&step.folded)
            .fetch_all(&mut **tx)
            .await
            .map_err(store)?;
            for row in &rows {
                given.push((
                    row.try_get("merge_no").map_err(store)?,
                    EntityId(step.folded.clone()),
                    FactId(row.try_get("folded_id").map_err(store)?),
                    EntityId(row.try_get("survivor").map_err(store)?),
                    FactId(row.try_get("survivor_id").map_err(store)?),
                ));
            }
        }
        let mut out: Vec<FoldedKey> = Vec::with_capacity(steps.len());
        for step in &steps {
            let mut served = std::collections::HashMap::new();
            let ids: std::collections::BTreeSet<&FactId> = given
                .iter()
                .filter(|(_, folded, ..)| folded.as_str() == step.folded)
                .map(|(_, _, id, ..)| id)
                .collect();
            for id in ids {
                let end = follow_claim::<_, MergeLoop>(
                    EntityId(step.folded.clone()),
                    id.clone(),
                    |home, local| {
                        Ok(given
                            .iter()
                            .filter(|(_, folded, was, ..)| folded == home && was == local)
                            .map(|(order, _, _, to, now)| ClaimMove {
                                order: *order as u64,
                                survivor: to.clone(),
                                survivor_id: now.clone(),
                            })
                            .collect())
                    },
                );
                let end = match end {
                    Ok(end) => end,
                    Err(looped) => return Err(Self::damage_of(tx, looped).await),
                };
                if let Some((home, now)) = end
                    && home == *survivor
                {
                    served.insert(id.as_str().to_string(), now.as_str().to_string());
                }
            }
            out.push(FoldedKey {
                key: EntityId(step.folded.clone()),
                served,
            });
        }
        Ok(out)
    }

    /// **Every reference-typed field value, lowered from whatever handle a
    /// caller wrote to the permanent id the store keeps.** Each item was
    /// already checked to exist by the caller of this function, so
    /// `resolve` cannot miss on one; the fallback only covers a value that
    /// never looked like a handle in the first place.
    #[cfg(any(test, feature = "testing"))]
    async fn lower_reference_fields(
        &self,
        tx: &mut Transaction<'_, MySql>,
        fields: &mut std::collections::BTreeMap<String, String>,
    ) -> Result<(), MemoryError> {
        self.lower_marked_fields(tx, fields).await
    }

    /// **The writes [`Self::append_writes`] is about to persist, with every
    /// reference-typed value lowered to the permanent id it names** — the
    /// same treatment [`Self::lower_reference_fields`] gives a whole fields
    /// map, applied to the delta a patch produces instead of the thing's
    /// whole state. A clear carries no value to lower.
    #[cfg(any(test, feature = "testing"))]
    async fn lower_writes(
        &self,
        tx: &mut Transaction<'_, MySql>,
        writes: Vec<(String, Option<String>)>,
    ) -> Result<Vec<(String, Option<String>)>, MemoryError> {
        let mut out = Vec::with_capacity(writes.len());
        for (key, value) in writes {
            match value {
                None => out.push((key, None)),
                Some(value) => {
                    let mut one = std::collections::BTreeMap::new();
                    one.insert(key.clone(), value);
                    self.lower_reference_fields(tx, &mut one).await?;
                    out.push((key.clone(), one.remove(&key)));
                }
            }
        }
        Ok(out)
    }

    #[cfg(any(test, feature = "testing"))]
    async fn index(&self, tx: &mut Transaction<'_, MySql>) -> Result<Vec<Entity>, MemoryError> {
        self.index_listings
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let rows = sqlx::query(
            "SELECT id, kind, name, source, crm, parent, boot, merged_into, badge,
                    archived_reason, archived_at
             FROM entity ORDER BY id",
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(store)?;
        let aliases =
            sqlx::query("SELECT entity, alias FROM entity_alias ORDER BY entity, ordinal")
                .fetch_all(&mut **tx)
                .await
                .map_err(store)?;
        let kinds = self.own_kinds().await?;
        let mut entities = Vec::with_capacity(rows.len());
        for row in &rows {
            let id = EntityId(row.try_get::<String, _>("id").map_err(store)?);
            // **Joined on the badge, falling back to the handle for a row this
            // build has not badged yet** — the same tolerant join every other
            // badge-keyed lookup here makes, so an entity still waiting on
            // `badge_the_unbadged` reads its aliases exactly as it always
            // did, and one already badged reads them by the key its rows
            // actually carry.
            let key = row
                .try_get::<Option<String>, _>("badge")
                .map_err(store)?
                .unwrap_or_else(|| id.0.clone());
            let mine = aliases
                .iter()
                .filter(|a| a.get::<String, _>("entity") == key)
                .map(|a| a.get::<String, _>("alias"))
                .collect();
            entities.push(entity_from(&kinds, row, mine)?);
        }
        // **A parent pointer is badge-keyed exactly as `home` is** (rule
        // 268), resolved here on the way out. It names a DIFFERENT row, not
        // this one's own key, and nothing here queries by it: `children`
        // reads every entity and filters in memory. Resolved against a
        // snapshot taken before the loop mutates, since a row cannot lend
        // itself out while it is being written.
        //
        // **A parent a merge left naming the folded thing is served as the
        // survivor, and the survivor answers to the names the folded thing
        // had**, as it does when the merge rewrote the pointer and moved the
        // names. The merge events say which things were folded into which.
        let merges: Vec<(String, String)> = sqlx::query(
            "SELECT folded, survivor FROM merge_event WHERE ordinal = 0 ORDER BY merge_no",
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(store)?
        .iter()
        .map(|row| {
            Ok((
                row.try_get::<String, _>("folded").map_err(store)?,
                row.try_get::<String, _>("survivor").map_err(store)?,
            ))
        })
        .collect::<Result<_, MemoryError>>()?;
        // **A fold made before events were kept is found on its forwarding
        // row**, which names the handle the survivor wears: the same answer
        // [`Self::survivor_of`] gives a pointer, read here from the rows already
        // in hand. A thing an event names is left to the event.
        let mut merges = merges;
        for folded in &entities {
            let Some(into) = &folded.merged_into else {
                continue;
            };
            let key = folded
                .badge
                .clone()
                .unwrap_or_else(|| folded.id.as_str().to_string());
            if merges.iter().any(|(held, _)| *held == key) {
                continue;
            }
            // **The thing the handle meant is decided by the one function every
            // path asks**, so a handle a new thing took after the survivor
            // left it is not read as the new thing's.
            match Self::wearer_of_folded_handle(tx, folded.id.as_str(), &key, into.as_str()).await?
            {
                Wearer::Placed(survivor) if survivor != key => merges.push((key, survivor)),
                Wearer::Placed(_) | Wearer::NeverWorn => {}
                Wearer::Undecidable(why) => self.warn_once(folded.id.as_str(), || {
                    tracing::warn!(
                        handle = %folded.id,
                        "store: {} forwards to {into}: {why}; a pointer at it stays where it is",
                        folded.id
                    )
                }),
            }
        }
        // **Where a fold went is served as the handle the survivor wears now**
        // (rule 598). A forwarding row keeps the handle its survivor wore at the
        // fold, so a survivor renamed since is named by a handle that is no thing,
        // or by one a new thing took. The merges above say which thing the fold
        // meant, and the names are put on it the way a parent pointer's are below.
        // A fold the merges cannot place keeps the row as stored. It is placed
        // before the folded names are given to survivors, so a survivor answers to
        // the names of the things that were folded into it and of no others.
        let wearing = entities.clone();
        for entity in &mut entities {
            if entity.merged_into.is_none() {
                continue;
            }
            let key = entity
                .badge
                .clone()
                .unwrap_or_else(|| entity.id.as_str().to_string());
            if let Some((_, survivor)) = merges.iter().rev().find(|(folded, _)| *folded == key)
                && let Some(found) = jojobot_domain::memory::entity_wearing(survivor, &wearing)
            {
                entity.merged_into = Some(found.id.clone());
            }
        }
        jojobot_domain::memory::with_folded_names(&mut entities)?;
        let snapshot = entities.clone();
        for entity in &mut entities {
            if let Some(parent) = &entity.parent {
                let parent = follow_thing::<_, MergeLoop>(parent.clone(), |at| {
                    Ok(merges
                        .iter()
                        .rev()
                        .find(|(folded, _)| folded == at.as_str())
                        .map(|(_, survivor)| EntityId(survivor.clone())))
                });
                let parent = match parent {
                    Ok(parent) => parent,
                    Err(looped) => return Err(Self::damage_of(tx, looped).await),
                };
                entity.parent = Some(
                    jojobot_domain::memory::entity_wearing(parent.as_str(), &snapshot)
                        .map(|found| found.id.clone())
                        .unwrap_or(parent),
                );
            }
        }
        Ok(entities)
    }

    #[cfg(any(test, feature = "testing"))]
    /// **The same claims, projected from the substrate rather than read off
    /// the row** — the newest write of each claim on this thing.
    ///
    /// ⭐ **This is what a claim read answers from.** The claim's own row is
    /// still written and still current, but nothing reads it: what a caller
    /// gets is the newest write, which is the same value by construction and
    /// is the one the rulings say a fact IS.
    ///
    /// **The newest write IS the claim.** There is no fold to do beyond that: a
    /// key's writes are combined because a thing is described a piece at a
    /// time, and a claim is not — each write says the whole of what the claim
    /// is, so the last one said is what it says.
    ///
    /// The write table names its key `fact_id`, so it is aliased to what
    /// [`Self::assemble`] reads. **One row shape, one assembler**, rather than
    /// a second one that could drift from it.
    /// **`entity` must already be a storage key** — a badge, or an unrenamed
    /// handle stored as itself — never a raw handle a caller sent. A caller
    /// resolves it once, at the top of its own write or read, exactly as
    /// every other lookup here does.
    ///
    /// **A thing's claims include the ones merged into it that still sit under
    /// the key they were made under**, served under the survivor's handle and the
    /// id the merge event gave them, so a merge that left its rows in place
    /// reads like one that moved them. **A key that was merged away holds
    /// nothing of its own**: what it still stores is the survivor's now.
    async fn facts_projected(
        &self,
        tx: &mut Transaction<'_, MySql>,
        entity: &EntityId,
    ) -> Result<Vec<Fact>, MemoryError> {
        self.claim_projections
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.is_folded_key(tx, entity).await? {
            return Ok(Vec::new());
        }
        let mut facts = self.claims_stored_at(tx, entity).await?;
        let folded = Self::keys_folded_into(tx, entity).await?;
        if folded.is_empty() {
            jojobot_domain::memory::claims_in_label_order(&mut facts);
            return Ok(facts);
        }
        let handle = self.current_handle(tx, entity).await?;
        for folded in &folded {
            for mut fact in self.claims_stored_at(tx, &folded.key).await? {
                let Some(served) = folded.served.get(fact.id.as_str()) else {
                    continue;
                };
                // **Read against the survivor**: the folded thing's claims are
                // thoughts of the survivor's only if the survivor's bot wrote them.
                if jojobot_domain::memory::authorship::is_connection(fact.edge.as_ref()) {
                    fact.written_by_another = self
                        .another_bots_claim(tx, &folded.key, &fact.id, entity)
                        .await?;
                }
                fact.id = FactId(served.clone());
                fact.home = handle.clone();
                fact.subject = handle.clone();
                facts.push(fact);
            }
        }
        jojobot_domain::memory::claims_in_label_order(&mut facts);
        Ok(facts)
    }

    #[cfg(any(test, feature = "testing"))]
    /// The claims stored under one key, as they are stored: the newest write of
    /// each. [`Self::facts_projected`] is the read that answers for a thing.
    async fn claims_stored_at(
        &self,
        tx: &mut Transaction<'_, MySql>,
        entity: &EntityId,
    ) -> Result<Vec<Fact>, MemoryError> {
        let rows = sqlx::query(AssertSqlSafe(format!(
            "SELECT {FACT_WRITE_COLUMNS} FROM fact_write w
             JOIN (SELECT entity, fact_id, MAX(ordinal) AS newest FROM fact_write
                   WHERE entity = ? GROUP BY entity, fact_id) n
               ON n.entity = w.entity AND n.fact_id = w.fact_id AND n.newest = w.ordinal
             ORDER BY w.fact_id"
        )))
        .bind(entity.as_str())
        .fetch_all(&mut **tx)
        .await
        .map_err(store)?;
        self.assemble(tx, &rows).await
    }

    /// One addressed claim, projected from the substrate. **`address.home`
    /// must already be a storage key**, for the same reason `facts_projected`
    /// needs one.
    ///
    /// **A claim merged into this thing that still sits under the key it was
    /// made under answers at the address the merge event gave it**, exactly as
    /// [`Self::facts_projected`] lists it. A key that was merged away answers
    /// for nothing.
    #[cfg(test)]
    async fn fact_projected(
        &self,
        tx: &mut Transaction<'_, MySql>,
        address: &FactAddress,
    ) -> Result<Option<Fact>, MemoryError> {
        let Some(at) = self.stored_address_of(tx, address).await? else {
            return Ok(None);
        };
        let Some(mut fact) = self.claim_stored_at(tx, &at).await? else {
            return Ok(None);
        };
        if &at != address || self.is_folded_key(tx, &address.home).await? {
            let handle = self.current_handle(tx, &address.home).await?;
            fact.id = address.local.clone();
            fact.home = handle.clone();
            fact.subject = handle;
        }
        Ok(Some(fact))
    }

    #[cfg(test)]
    /// **Where the writes of the claim at an address are stored.** This is the
    /// walk the other way, from a served address back to the key and id the claim
    /// was made under, which [`claim_walk`](jojobot_domain::memory::claim_walk)
    /// does not do: that walk follows an old address forward to where a claim is
    /// served now, from the folded key and id a merge event names, and this one
    /// goes back along the same events to the one row that holds the writes. It is
    /// not a second copy of the forward rule.
    ///
    /// The address itself when the claim sits under the key it is addressed by. The key and
    /// id a merge took it from when the merge left it there, found by walking
    /// the merge events back to a claim that has writes. `None` for a key that
    /// was merged away, which holds nothing of its own, and for an address
    /// nothing stands at.
    async fn stored_address_of(
        &self,
        tx: &mut Transaction<'_, MySql>,
        address: &FactAddress,
    ) -> Result<Option<FactAddress>, MemoryError> {
        if self.is_folded_key(tx, &address.home).await? {
            // **A claim the merge event lists is served at the survivor and is
            // nothing here. One it does not list is read where it is stored**, so
            // the address that names it as left out reads it.
            let mapped: Option<i64> = sqlx::query_scalar(
                "SELECT merge_no FROM merge_event
                 WHERE folded = ? AND folded_id = ? AND ordinal > 0 LIMIT 1",
            )
            .bind(address.home.as_str())
            .bind(address.local.as_str())
            .fetch_optional(&mut **tx)
            .await
            .map_err(store)?;
            if mapped.is_some() {
                return Ok(None);
            }
            let held: Option<i64> = sqlx::query_scalar(
                "SELECT ordinal FROM fact_write WHERE entity = ? AND fact_id = ? LIMIT 1",
            )
            .bind(address.home.as_str())
            .bind(address.local.as_str())
            .fetch_optional(&mut **tx)
            .await
            .map_err(store)?;
            return Ok(held.map(|_| address.clone()));
        }
        Self::written_at_or_before(tx, address).await
    }

    /// One claim as it is stored at one address: its newest write.
    #[cfg(test)]
    async fn claim_stored_at(
        &self,
        tx: &mut Transaction<'_, MySql>,
        address: &FactAddress,
    ) -> Result<Option<Fact>, MemoryError> {
        // **The newest write is asked for by ordering, never by a correlated
        // `MAX`.** The correlated form is evaluated once per write the claim
        // has, so its cost grows with the square of that count: a claim
        // rewritten on every write by a role holder renewing its lease took
        // 2.5 s at 2,000 writes where this takes 3 ms.
        let rows = sqlx::query(AssertSqlSafe(format!(
            "SELECT {FACT_WRITE_COLUMNS} FROM fact_write w
             WHERE w.entity = ? AND w.fact_id = ?
             ORDER BY w.ordinal DESC LIMIT 1"
        )))
        .bind(address.home.as_str())
        .bind(address.local.as_str())
        .fetch_all(&mut **tx)
        .await
        .map_err(store)?;
        Ok(self.assemble(tx, &rows).await?.pop())
    }

    #[cfg(test)]
    /// **The bot each of these runs belongs to**, read off the session rows. A run
    /// no row answers to is absent. TEMPORARY(9.3.7), as the read above.
    async fn bots_of_the_runs(
        &self,
        asked: std::collections::BTreeSet<jojobot_domain::log::RunId>,
    ) -> Result<std::collections::BTreeMap<jojobot_domain::log::RunId, EntityId>, MemoryError> {
        bots_of_the_runs_in(&self.pool, asked).await
    }

    /// **The run lookup a handle over the log holds** (`Writes::with_run_bots`): the bot
    /// each run belongs to, read off the session rows as [`bots_of_the_runs`] reads
    /// them, where a sid that two runs share answers the active run, else the latest.
    /// A lookup that fails refuses the write: a run whose bot was never read is not a
    /// run with no bot, and the claim could be judged the thing's own (rule 130).
    /// TEMPORARY(9.3.7): sessions reach the log then, and the State answers this.
    pub fn run_bots(&self) -> std::sync::Arc<jojobot_domain::log::claims::job::RunBotsMeasure> {
        let pool = self.pool.clone();
        std::sync::Arc::new(move |runs| {
            let pool = pool.clone();
            Box::pin(async move { bots_of_the_runs_in(&pool, runs.into_iter().collect()).await })
        })
    }

    #[cfg(any(test, feature = "testing"))]
    /// **Whether the run that first wrote a claim belongs to a bot other than
    /// `against`.** The claim is addressed by the key it is stored under; `against`
    /// is the key of the thing the read serves it on, which is the same key except
    /// for a claim a merge brought in. The first write's session is the run's public
    /// name, and the session table says which bot that run is of. **A claim with no
    /// recorded session, and a session no row answers to, read `false`** and count
    /// as the bot's own ([`Fact::written_by_another`]). The bot is compared as the
    /// key the session stores and as the handle that key answers to, so a row that
    /// still holds a handle from before the keys moved does not read as another bot.
    async fn another_bots_claim(
        &self,
        tx: &mut Transaction<'_, MySql>,
        stored_home: &EntityId,
        id: &FactId,
        against: &EntityId,
    ) -> Result<bool, MemoryError> {
        // **The bot the first write recorded, else the bot behind its run** (the
        // domain's one rule, [`first_writer`]): a run that has written nothing is
        // behind no session row, so the write keeps the bot itself.
        let first: Option<(Option<String>, Option<String>)> =
            sqlx::query_as(AssertSqlSafe(format!(
                "SELECT w.bot, s.bot FROM fact_write w LEFT JOIN ({}) s ON s.sid = w.session
             WHERE w.entity = ? AND w.fact_id = ?
             ORDER BY w.ordinal ASC LIMIT 1",
                write_origin::RUN_BOTS
            )))
            .bind(stored_home.as_str())
            .bind(id.as_str())
            .fetch_optional(&mut **tx)
            .await
            .map_err(store)?;
        let Some((recorded, of_the_run)) = first else {
            return Ok(false);
        };
        let Some(bot) =
            jojobot_domain::memory::authorship::first_writer(recorded.map(EntityId), || {
                of_the_run.map(EntityId)
            })
        else {
            return Ok(false);
        };
        let bot = bot.as_str().to_string();
        self.bot_is_another(tx, &bot, against).await
    }

    #[cfg(any(test, feature = "testing"))]
    /// Whether a bot, as a session row stores it, is another bot's than the
    /// thing `against`. **The rule is the domain's** ([`another_bots_claim`]):
    /// this keeps only the key-or-handle comparison the session table needs.
    async fn bot_is_another(
        &self,
        tx: &mut Transaction<'_, MySql>,
        bot: &str,
        against: &EntityId,
    ) -> Result<bool, MemoryError> {
        let handle = self.current_handle(tx, against).await?;
        let bot = EntityId(bot.to_string());
        let names_home = self.writer_names(tx, &bot, against).await?;
        Ok(jojobot_domain::memory::authorship::another_bots_claim(
            &handle,
            Some(&bot),
            |_| names_home,
        ))
    }

    #[cfg(any(test, feature = "testing"))]
    /// Rows into facts, each with its fields and references read back beside
    /// it.
    ///
    /// **They are read per list rather than joined**, because a fact carrying no
    /// field must come back with an empty bag rather than with a row of NULLs a
    /// join invents for it. The rows beside the claims are read once for the whole
    /// list, and a pointer is resolved once however many claims hold it
    /// ([`assembly`]).
    async fn assemble(
        &self,
        tx: &mut Transaction<'_, MySql>,
        rows: &[sqlx::mysql::MySqlRow],
    ) -> Result<Vec<Fact>, MemoryError> {
        let mut beside = Self::read_beside(tx, rows).await?;
        let mut asked = assembly::Asked::default();
        let mut facts = Vec::with_capacity(rows.len());
        for row in rows {
            let entity = EntityId(row.try_get::<String, _>("entity").map_err(store)?);
            let id = FactId(row.try_get::<String, _>("id").map_err(store)?);
            let key = (entity.clone(), id.clone());
            let (fields, sets, reaching) = beside.fields(&key);
            let refs = beside.refs(&key);
            let stands_for = beside.stands_for(&key);
            // **Served under the handle this storage key answers to today**
            // — `entity` here is the badge (or an unrenamed handle stored as
            // itself), never what a reader is shown.
            let handle = self.current_handle_asked(tx, &mut asked, &entity).await?;
            let stored_key = entity.clone();
            let raw = fact_from(row, entity, id, fields, refs, stands_for)?;
            let mut served = raw;
            // **Whether another bot wrote this claim, looked up only for a claim
            // that could be a thought**: a claim drawing a `connection` edge. Every
            // other read costs nothing here.
            if jojobot_domain::memory::authorship::is_connection(served.edge.as_ref()) {
                served.written_by_another = self
                    .another_bots_claim_asked(
                        tx,
                        &mut asked,
                        beside.first_writer(&key),
                        &stored_key,
                    )
                    .await?;
            }
            served.sets = sets;
            served.reaching = reaching;
            served.home = handle.clone();
            served.subject = handle;
            if let Some(source) = &served.derived_from {
                served.derived_from =
                    Some(self.pointer_address_asked(tx, &mut asked, source).await?);
            }
            // **An edge and a ref are badge-keyed exactly as `home` is**
            // (rule 268), resolved here the same way, once, rather than a
            // reader chasing a handle's rename history on every use.
            if let Some(edge) = &served.edge {
                let resolved = self
                    .pointer_handle_asked(tx, &mut asked, &edge.object)
                    .await?;
                served.edge = Some(Edge {
                    shape: edge.shape,
                    object: resolved,
                });
            }
            let mut resolved_refs = Vec::with_capacity(served.refs.len());
            for object in &served.refs {
                resolved_refs.push(self.pointer_handle_asked(tx, &mut asked, object).await?);
            }
            served.refs = resolved_refs;
            // **A mark's addresses are badge-keyed exactly as `derived_from`
            // is**, resolved here the same way.
            let mut resolved_stands_for = Vec::with_capacity(served.stands_for.len());
            for named in &served.stands_for {
                resolved_stands_for.push(self.pointer_address_asked(tx, &mut asked, named).await?);
            }
            served.stands_for = resolved_stands_for;
            // **A reference-typed field value is a pointer like any
            // other** (rule 268), composed here too, the same way.
            served.field_links = self
                .marked_links_asked(tx, &mut asked, &served.fields)
                .await?;
            self.compose_reference_fields_asked(tx, &mut asked, &mut served.fields)
                .await?;
            facts.push(served);
        }
        Ok(facts)
    }

    /// **Every write on this thing, each with the standing of the record that
    /// carried it.**
    ///
    /// The substrate under [`Self::held_by`], read whole because that is what a
    /// write about to change a record's standing has to be weighed against. The
    /// status is joined in rather than assumed: a write inside a record
    /// somebody took back still happened and no longer counts.
    ///
    /// **A merge that left the folded thing's writes where they were made reads
    /// as one that moved them**: they are placed among the survivor's as the
    /// merge would have placed them. A key that was folded away holds none.
    async fn writes_on(
        &self,
        tx: &mut Transaction<'_, MySql>,
        entity: &EntityId,
    ) -> Result<Vec<KeyWrite>, MemoryError> {
        if self.is_folded_key(tx, entity).await? {
            return Ok(Vec::new());
        }
        let steps = Self::merges_into(tx, entity).await?;
        let mut held = std::collections::HashMap::new();
        held.insert(
            entity.as_str().to_string(),
            Self::writes_stored_at(tx, entity).await?,
        );
        for step in &steps {
            held.insert(
                step.folded.clone(),
                Self::writes_stored_at(tx, &EntityId(step.folded.clone())).await?,
            );
        }
        apply_merges(&mut held, &steps);
        Ok(held.remove(entity.as_str()).unwrap_or_default())
    }

    /// **One `field_write` row joined to its record, read as the write it is**, or
    /// nothing when the write does not reach its thing. The one reading shared by
    /// the read of a single thing and the batched read of a collection's members.
    fn key_write_of(
        row: &sqlx::mysql::MySqlRow,
        label: &str,
    ) -> Result<Option<KeyWrite>, MemoryError> {
        let class = jojobot_domain::memory::WriteClass::from_token(
            &row.try_get::<String, _>("write_class").map_err(store)?,
        );
        if !jojobot_domain::memory::reaches_the_thing(class) {
            return Ok(None);
        }
        // **The app mark off the joined record**, read as the claim's own
        // column is: NULL is a record no app wrote, and a cell that is not
        // what was written is damage.
        let claim_mark: Option<jojobot_domain::app::AppStamp> = match row
            .try_get::<Option<String>, _>("app_stamp")
            .map_err(store)?
        {
            None => None,
            Some(cell) => Some(
                serde_json::from_str(&cell)
                    .map_err(|_| unreadable("its app mark cannot be read"))?,
            ),
        };
        // **Writer, run and receipt off the one claim write the key write
        // points at**, so the three cannot disagree.
        let by = jojobot_domain::memory::write_origin::written_by(
            write_origin::origin_of(row)?,
            claim_mark.as_ref(),
        );
        let value: Option<String> = row.try_get("value").map_err(store)?;
        Ok(Some(KeyWrite {
            // **A row of no value is a stored removal unless the row writer marked
            // it a live clear** (migration 0124), the one reading of a stored clear
            // that the claims import also takes (rule 498).
            removed: value.is_none() && !row.try_get::<bool, _>("live_clear").map_err(store)?,
            recorded_by: by.recorded_by,
            writer: by.writer,
            run: by.run,
            key: row.try_get("key").map_err(store)?,
            ordinal: row.try_get::<i64, _>("ordinal").map_err(store)? as u64,
            value,
            fact: FactId(row.try_get::<String, _>("fact_id").map_err(store)?),
            // Read as tolerantly as a record's own status is read, and for
            // the same reason: a token this build does not know must not
            // make a thing unreadable.
            status: FactStatus::from_token(&row.try_get::<String, _>("status").map_err(store)?),
            // **Who backs the claim this write came from**, off the row the
            // status already comes from: a folded value that dropped this
            // handed back the user's own word and an assistant's guess in
            // the same shape.
            provenance: Provenance::from_token(
                &row.try_get::<String, _>("provenance").map_err(store)?,
            ),
            standing: Standing::parse(
                row.try_get::<Option<String>, _>("standing")
                    .map_err(store)?
                    .as_deref()
                    .unwrap_or(""),
                Provenance::from_token(&row.try_get::<String, _>("provenance").map_err(store)?),
            ),
            // **The note off the same row the standing comes from.** A
            // folded value that dropped it hands back an estimate and the
            // sentence saying it is an estimate stays on a record nothing
            // points at.
            note: row.try_get::<Option<String>, _>("details").map_err(store)?,
            // **The moment the store took this write in**, or nothing for a
            // write from before the column existed. A stamp that does not
            // parse reads as no stamp, as it does everywhere else here.
            written_at: parse_stamp(
                row.try_get::<Option<String>, _>("written_at")
                    .map_err(store)?,
                label,
            ),
        }))
    }

    /// The writes stored under one key, as they are stored.
    async fn writes_stored_at(
        tx: &mut Transaction<'_, MySql>,
        entity: &EntityId,
    ) -> Result<Vec<KeyWrite>, MemoryError> {
        let rows = sqlx::query(AssertSqlSafe(format!(
            "SELECT w.`key`, w.ordinal, w.value, w.fact_id, w.write_class, w.live_clear, w.written_at,
                     f.status, f.provenance, f.standing, f.details, f.app_stamp, {}
             FROM field_write w
             JOIN fact f ON f.entity = w.entity AND f.id = w.fact_id
             {}
             WHERE w.entity = ?",
            write_origin::ORIGIN_COLUMNS,
            write_origin::origin_joins(),
        )))
        .bind(entity.as_str())
        .fetch_all(&mut **tx)
        .await
        .map_err(store)?;
        let mut writes = Vec::with_capacity(rows.len());
        for row in &rows {
            if let Some(write) = Self::key_write_of(row, entity.as_str())? {
                writes.push(write);
            }
        }
        Ok(writes)
    }

    /// **A thing's fields, projected from every write on it.**
    ///
    /// The other read of this table: [`Self::fields_of`] asks what one record
    /// says, this asks what the thing holds — one value per key, the newest
    /// write of that key on this thing, wherever it landed. Which of them wins
    /// is decided by [`folded_fields`], the one fold both stores run.
    async fn held_by(
        &self,
        tx: &mut Transaction<'_, MySql>,
        entity: &EntityId,
    ) -> Result<std::collections::BTreeMap<String, String>, MemoryError> {
        let writes = self.writes_on(tx, entity).await?;
        // Read inside the same transaction the writes are, because a key's fold
        // is part of what its writes come to and a roster read beside the write
        // is one that may already have moved.
        let declared = Self::types_in(tx).await?;
        let ages = jojobot_domain::memory::folded_ages(&writes, &declared);
        Self::with_heartbeat(tx, entity, &ages, folded_fields(&writes, &declared)).await
    }

    /// **A thing's fields with its heartbeat laid over `claimed_at`**, when the
    /// heartbeat is the newer write of the moment than the write that holds it
    /// (see [`jojobot_domain::session::with_the_renewal_laid_over`]). `ages` is
    /// when each key's holding write was taken in, so a claim or a release made
    /// after the renewal, on whatever thing it landed, is not read past. A thing
    /// that holds no `claimed_at` reads nothing from the home.
    async fn with_heartbeat(
        tx: &mut Transaction<'_, MySql>,
        key: &EntityId,
        ages: &std::collections::BTreeMap<String, jiff::Timestamp>,
        fields: std::collections::BTreeMap<String, String>,
    ) -> Result<std::collections::BTreeMap<String, String>, MemoryError> {
        if !fields.contains_key(jojobot_domain::session::ROLE_CLAIMED_AT) {
            return Ok(fields);
        }
        let row = sqlx::query_as::<_, (String, String)>(
            "SELECT moment, written_at FROM role_lease_heartbeat WHERE role = ?",
        )
        .bind(key.as_str())
        .fetch_optional(&mut **tx)
        .await
        .map_err(store)?;
        let renewal = row.and_then(|(moment, kept_at)| {
            parse_stamp(Some(kept_at), key.as_str()).map(|kept_at| (moment, kept_at))
        });
        Ok(jojobot_domain::session::with_the_renewal_laid_over(
            fields,
            ages,
            renewal
                .as_ref()
                .map(|(moment, kept_at)| (moment.as_str(), *kept_at)),
        ))
    }

    #[cfg(any(test, feature = "testing"))]
    /// **Drop a folded thing's renewal.** A merge keeps the survivor's own renewal and
    /// nothing is compared between the two: the heartbeat home is keyed by the thing a
    /// lease belongs to, and a row left under the folded key would be read back at the
    /// next fill as the survivor's.
    async fn drop_the_renewal(
        tx: &mut Transaction<'_, MySql>,
        folded: &EntityId,
    ) -> Result<(), MemoryError> {
        sqlx::query("DELETE FROM role_lease_heartbeat WHERE role = ?")
            .bind(folded.as_str())
            .execute(&mut **tx)
            .await
            .map_err(store)?;
        Ok(())
    }

    /// **Keep a renewal's moment in the heartbeat home**, one row per role,
    /// replaced in place. Answers the instant the row was kept.
    async fn set_lease_heartbeat(
        tx: &mut Transaction<'_, MySql>,
        role: &EntityId,
        moment: &str,
        clock: &Clock,
    ) -> Result<jiff::Timestamp, MemoryError> {
        let kept_at = clock.now();
        sqlx::query(
            "REPLACE INTO role_lease_heartbeat (role, moment, written_at) VALUES (?, ?, ?)",
        )
        .bind(role.as_str())
        .bind(moment)
        .bind(kept_at.to_string())
        .execute(&mut **tx)
        .await
        .map_err(store)?;
        Ok(kept_at)
    }

    /// **The heartbeat home as the write bodies ask of it** (rule 743): the same rows
    /// this store keeps them in, written outside any write's transaction.
    /// **The renewals the heartbeat home holds**, of the role named or of every role. The State
    /// has them laid over it at the boot, and again when a read of a role finds them missing
    /// (rule 743).
    pub async fn lease_renewal_rows(
        &self,
        only: Option<&EntityId>,
    ) -> Result<Vec<jojobot_domain::session::LeaseRenewal>, MemoryError> {
        let mut tx = self.pool.begin().await.map_err(store)?;
        let wanted = match only {
            Some(role) => match self.resolve(&mut tx, role).await? {
                Some((key, _)) => Some(key),
                None => return Ok(Vec::new()),
            },
            None => None,
        };
        let rows: Vec<(String, String, String)> =
            sqlx::query_as("SELECT role, moment, written_at FROM role_lease_heartbeat")
                .fetch_all(&mut *tx)
                .await
                .map_err(store)?;
        let mut renewals = Vec::with_capacity(rows.len());
        for (role, moment, written_at) in rows {
            let role = EntityId(role);
            if wanted.as_ref().is_some_and(|wanted| *wanted != role) {
                continue;
            }
            let Some(kept_at) = parse_stamp(Some(written_at), role.as_str()) else {
                continue;
            };
            // **A renewal is a change of the role at the moment the home kept it.** The
            // role's other writes are the State's own, and the State orders this one
            // against them.
            renewals.push(jojobot_domain::session::LeaseRenewal {
                key: role,
                moment,
                kept_at,
                changed_at: Some(kept_at),
            });
        }
        commit_native(tx).await.map_err(store)?;
        Ok(renewals)
    }

    pub fn heartbeat_home(&self) -> lease_note::HeartbeatHome {
        lease_note::HeartbeatHome {
            pool: self.pool.clone(),
            clock: self.clock,
        }
    }

    /// **What a write of a role's `claimed_at` does to the heartbeat home.** A
    /// renewal that carries more than the lease keeps its moment there. A claim and
    /// a release write the field and clear the home, so the row never holds a
    /// previous claimant's moment.
    async fn note_lease_write(
        tx: &mut Transaction<'_, MySql>,
        role: &EntityId,
        kind: Option<jojobot_domain::session::RoleMoveKind>,
        moment: &str,
        clock: &Clock,
    ) -> Result<(), MemoryError> {
        match kind {
            Some(jojobot_domain::session::RoleMoveKind::Renew) => {
                Self::set_lease_heartbeat(tx, role, moment, clock)
                    .await
                    .map(|_| ())
            }
            _ => {
                sqlx::query("DELETE FROM role_lease_heartbeat WHERE role = ?")
                    .bind(role.as_str())
                    .execute(&mut **tx)
                    .await
                    .map_err(store)?;
                Ok(())
            }
        }
    }

    /// **Append what a write said about a record's keys**, each row taking the
    /// next ordinal for its own (thing, key).
    ///
    /// The ordinal is counted inside the transaction that writes it, so two
    /// writes of one key cannot come to share a place in its history. A value
    /// of `None` is a clear, and it is stored rather than acted on: nothing is
    /// removed from this table.
    #[cfg(any(test, feature = "testing"))]
    async fn append_writes(
        &self,
        tx: &mut Transaction<'_, MySql>,
        entity: &EntityId,
        fact: &FactId,
        wrote: Vec<(String, Option<String>)>,
        classes: &std::collections::BTreeMap<String, jojobot_domain::memory::WriteClass>,
        claim_write: i64,
    ) -> Result<(), MemoryError> {
        // **The link rows ride the write that made them**, in its transaction, so
        // a write and the question of who points at its targets never disagree.
        // **One moment for the whole write.** The keys of one record's write are
        // one act, so none is a later change than another: the review stamp rides
        // such a write and reads as reviewed only if it is not earlier than the
        // keys beside it.
        let moment = self.clock.now().to_string();
        for (key, value) in wrote {
            let ordinal = ordinal::next(
                tx,
                "field_write",
                &[("entity", entity.as_str()), ("key", &key)],
            )
            .await
            .map_err(store)?;
            // **The bag this write was made under**, stored by name. A key no
            // caller classed is an own field of its record.
            let class = classes
                .get(key.trim())
                .copied()
                .unwrap_or(jojobot_domain::memory::WriteClass::Own);
            Self::insert_field_write(
                tx,
                entity,
                fact,
                (&key, ordinal),
                &value,
                &moment,
                class,
                claim_write,
                value.is_none(),
            )
            .await?;
        }
        Ok(())
    }

    #[cfg(any(test, feature = "testing"))]
    /// **One key write and the link rows under it, at the place it is given.**
    /// Allocates nothing and emits nothing: [`Self::append_writes`] counts the
    /// place, a row writer is handed it.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn insert_field_write(
        tx: &mut Transaction<'_, MySql>,
        entity: &EntityId,
        fact: &FactId,
        (key, ordinal): (&str, i64),
        value: &Option<String>,
        moment: &str,
        class: jojobot_domain::memory::WriteClass,
        claim_write: i64,
        live_clear: bool,
    ) -> Result<(), MemoryError> {
        {
            sqlx::query(
                "INSERT INTO field_write (entity, `key`, ordinal, value, fact_id, written_at, write_class,
                                         fact_write_ordinal, live_clear)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(entity.as_str())
            .bind(key)
            .bind(ordinal)
            .bind(value.as_deref())
            .bind(fact.as_str())
            .bind(moment)
            .bind(class.as_token())
            // **The write of the claim that carried this key**, appended in the
            // same act: the one row that says who wrote the value and in which run.
            .bind(claim_write)
            // **A clear written now is one claim's write**, and a stored removal
            // is the default of the column: the row says which it is.
            .bind(live_clear)
            .execute(&mut **tx)
            .await
            .map_err(store)?;
            if let Some(value) = value {
                for target in jojobot_domain::memory::field_link_targets(value) {
                    sqlx::query(
                        "INSERT INTO field_link (entity, `key`, ordinal, target)
                         VALUES (?, ?, ?, ?)",
                    )
                    .bind(entity.as_str())
                    .bind(key)
                    .bind(ordinal)
                    .bind(&target)
                    .execute(&mut **tx)
                    .await
                    .map_err(store)?;
                }
            }
        }
        Ok(())
    }

    /// Write one whole fact — the row and the references under it — replacing
    /// whatever was there under the same address.
    ///
    /// **The fields are not written here.** They are writes, and a write is
    /// appended by the verb that made it: this rewrites the claim, which is
    /// what edit-in-place means at the surface, and the substrate under the
    /// keys is untouched by it.
    ///
    /// **The `event_kind` column is not written.** It held the free-text label
    /// that said what class a record was, and there are no classes: a record is
    /// its fields. The column stays in the table because dropping it is a
    /// migration and this writes NULL into it either way.
    ///
    /// **One writer for every verb that produces a fact**, so a capture, an
    /// edit and a retraction cannot come to write a record three different
    /// ways.
    #[cfg(any(test, feature = "testing"))]
    async fn write_fact(
        &self,
        tx: &mut Transaction<'_, MySql>,
        fact: &Fact,
        clock: &Clock,
        session: Option<&str>,
        bot: Option<&EntityId>,
    ) -> Result<i64, MemoryError> {
        Self::write_fact_row(tx, fact).await?;
        Self::append_fact_write(tx, fact, clock, session, bot).await
    }

    #[cfg(any(test, feature = "testing"))]
    /// **The rows of a claim as it now stands**: the claim, the refs under it and
    /// the claims it stands for, replacing whatever was there under the same
    /// address. It allocates nothing, refuses nothing and emits nothing: the half
    /// of a write that a row writer calls with what a decision already settled.
    pub(super) async fn write_fact_row(
        tx: &mut Transaction<'_, MySql>,
        fact: &Fact,
    ) -> Result<(), MemoryError> {
        sqlx::query(
            "REPLACE INTO fact (entity, id, content, details, provenance, standing, status,
                                recorded_at, happened_at, happened_through, edge_shape,
                                edge_object, derived_from, derived_from_id, inserted_at,
                                stale_after, receipt, app_stamp)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(fact.home.as_str())
        .bind(fact.id.as_str())
        .bind(&fact.content)
        .bind(fact.details.as_deref())
        .bind(fact.provenance.as_token())
        .bind(fact.standing.as_token())
        .bind(fact.status.as_token())
        .bind(fact.recorded_at.to_string())
        .bind(fact.happened_at.map(|d| d.to_string()))
        .bind(fact.happened_through.map(|d| d.to_string()))
        .bind(fact.edge.as_ref().map(|e| e.shape.as_token()))
        .bind(fact.edge.as_ref().map(|e| e.object.as_str()))
        .bind(fact.derived_from.as_ref().map(|d| d.home.as_str()))
        .bind(fact.derived_from.as_ref().map(|d| d.local.as_str()))
        // **Carried, never re-stamped.** One writer serves the capture, the
        // edit and the retraction, and only the first of those is the moment
        // this store took the record in: an edit that stamped again would say
        // jojobot learned the claim when somebody corrected its wording.
        .bind(fact.inserted_at.map(|at| at.to_string()))
        .bind(fact.stale_after.map(|day| day.to_string()))
        .bind(fact.receipt.as_ref().map(kept_receipt))
        .bind(fact.app_stamp.as_ref().map(kept_app_stamp))
        .execute(&mut **tx)
        .await
        .map_err(store)?;

        sqlx::query("DELETE FROM fact_event_ref WHERE fact_home = ? AND fact_id = ?")
            .bind(fact.home.as_str())
            .bind(fact.id.as_str())
            .execute(&mut **tx)
            .await
            .map_err(store)?;
        for (ordinal, object) in fact.refs.iter().enumerate() {
            sqlx::query(
                "INSERT INTO fact_event_ref (fact_home, fact_id, ordinal, entity)
                 VALUES (?, ?, ?, ?)",
            )
            .bind(fact.home.as_str())
            .bind(fact.id.as_str())
            .bind(ordinal as i64 + 1)
            .bind(object.as_str())
            .execute(&mut **tx)
            .await
            .map_err(store)?;
        }

        // **Replaced whole, exactly as the row above and the refs above it
        // are.** Current state only — see the migration's own doc — so a
        // write that carries no mark leaves this fact standing for nothing,
        // the same way it leaves a capture or a retraction with none.
        sqlx::query("DELETE FROM fact_stands_for WHERE fact_home = ? AND fact_id = ?")
            .bind(fact.home.as_str())
            .bind(fact.id.as_str())
            .execute(&mut **tx)
            .await
            .map_err(store)?;
        for (ordinal, named) in fact.stands_for.iter().enumerate() {
            sqlx::query(
                "INSERT INTO fact_stands_for (fact_home, fact_id, ordinal, source_home, source_id)
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(fact.home.as_str())
            .bind(fact.id.as_str())
            .bind(ordinal as i64 + 1)
            .bind(named.home.as_str())
            .bind(named.local.as_str())
            .execute(&mut **tx)
            .await
            .map_err(store)?;
        }
        Ok(())
    }

    /// **Keep this write of the claim, beside the row it just rewrote.**
    ///
    /// The row above is the claim as it now stands; this is the claim as it now
    /// stands KEPT, in the order its writes happened. A correction overwrote the
    /// row and left nothing behind, so a session could not tell a claim nobody
    /// ever made from one somebody made and corrected.
    ///
    /// **The whole claim, not its content and edge.** The fold that projects a
    /// thing's fields keeps only writes whose record is ACTIVE, so a status
    /// sitting in a column above a versioned content would be a filter reading
    /// the value it is meant to be deciding. Everything is versioned or nothing
    /// is (rule 201).
    ///
    /// **The write is stamped with the moment IT happened**, beside the claim's
    /// own first-recorded moment which it carries unchanged. A claim taken in
    /// last April and corrected in September has one of the first and two of
    /// the second, and a row copying the claim's would report both corrections
    /// at one instant.
    #[cfg(any(test, feature = "testing"))]
    async fn append_fact_write(
        tx: &mut Transaction<'_, MySql>,
        fact: &Fact,
        clock: &Clock,
        session: Option<&str>,
        bot: Option<&EntityId>,
    ) -> Result<i64, MemoryError> {
        let ordinal = ordinal::next(
            tx,
            "fact_write",
            &[
                ("entity", fact.home.as_str()),
                ("fact_id", fact.id.as_str()),
            ],
        )
        .await
        .map_err(store)?;
        Self::insert_fact_write(tx, fact, ordinal, &clock.now().to_string(), session, bot).await?;
        Ok(ordinal)
    }

    #[cfg(any(test, feature = "testing"))]
    /// **One kept write of a claim, at the place it is given and the moment it is
    /// given.** Allocates nothing: [`Self::append_fact_write`] counts the place, a
    /// row writer is handed it.
    pub(super) async fn insert_fact_write(
        tx: &mut Transaction<'_, MySql>,
        fact: &Fact,
        ordinal: i64,
        written_at: &str,
        session: Option<&str>,
        bot: Option<&EntityId>,
    ) -> Result<(), MemoryError> {
        sqlx::query(
            "INSERT INTO fact_write (entity, fact_id, ordinal, content, details, provenance,
                                     standing, status, recorded_at, happened_at,
                                     happened_through, edge_shape,
                                     edge_object,
                                     derived_from, derived_from_id, inserted_at, stale_after,
                                     written_at, session, refs, stands_for, receipt, app_stamp,
                                     bot)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(fact.home.as_str())
        .bind(fact.id.as_str())
        .bind(ordinal)
        .bind(&fact.content)
        .bind(fact.details.as_deref())
        .bind(fact.provenance.as_token())
        .bind(fact.standing.as_token())
        .bind(fact.status.as_token())
        .bind(fact.recorded_at.to_string())
        .bind(fact.happened_at.map(|d| d.to_string()))
        .bind(fact.happened_through.map(|d| d.to_string()))
        .bind(fact.edge.as_ref().map(|e| e.shape.as_token()))
        .bind(fact.edge.as_ref().map(|e| e.object.as_str()))
        .bind(fact.derived_from.as_ref().map(|d| d.home.as_str()))
        .bind(fact.derived_from.as_ref().map(|d| d.local.as_str()))
        .bind(fact.inserted_at.map(|t| t.to_string()))
        .bind(fact.stale_after.map(|d| d.to_string()))
        // **Stamped here and nowhere else.** The claim's own moment is carried
        // above, never re-stamped; this is the moment this write happened —
        // on the server's own clock, which is not the wall clock on an
        // instance acting out a day.
        .bind(written_at)
        .bind(session)
        // **What the claim pointed at and stood for at this write**, kept
        // because the tables behind a current read keep the newest set only.
        .bind(kept_refs(&fact.refs))
        .bind(kept_stands_for(&fact.stands_for))
        .bind(fact.receipt.as_ref().map(kept_receipt))
        .bind(fact.app_stamp.as_ref().map(kept_app_stamp))
        .bind(bot.map(EntityId::as_str))
        .execute(&mut **tx)
        .await
        .map_err(store)?;
        Ok(())
    }

    /// The next local id on this page: `f` and the highest number already
    /// there, plus one.
    ///
    /// **Counted rather than drawn, and that is the model being ported.** The
    /// shared contract pins the first claim on an entity at `f1` and calls that
    /// address the thing a link carries, so a drawn id here would not be this
    /// store answering the specification differently — it would be this store
    /// failing it. Every other id jojobot mints is drawn; this one is what the
    /// model says it is until the model says otherwise.
    ///
    /// **Free within its home**, which is the whole of this table's key: an
    /// address is the pair, so two pages may hold the same local id without
    /// either being reachable through the other.
    #[cfg(any(test, feature = "testing"))]
    async fn mint(tx: &mut Transaction<'_, MySql>, home: &EntityId) -> Result<FactId, MemoryError> {
        Ok(Self::mint_many(tx, home, 1).await?.remove(0))
    }

    /// **The next `count` ids free on a thing**, in order.
    #[cfg(any(test, feature = "testing"))]
    async fn mint_many(
        tx: &mut Transaction<'_, MySql>,
        home: &EntityId,
        count: usize,
    ) -> Result<Vec<FactId>, MemoryError> {
        let taken: Vec<String> = sqlx::query_scalar("SELECT id FROM fact WHERE entity = ?")
            .bind(home.as_str())
            .fetch_all(&mut **tx)
            .await
            .map_err(store)?;
        let highest = taken
            .iter()
            .filter_map(|id| id.strip_prefix('f')?.parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        Ok((1..=count as u64)
            .map(|offset| FactId(format!("f{}", highest + offset)))
            .collect())
    }

    /// The declared types, read inside the transaction that is about to write.
    ///
    /// **Inside it rather than beside it**, because a guard that read the
    /// declarations outside the write is a guard deciding against a roster that
    /// may already have moved.
    async fn types_in(tx: &mut Transaction<'_, MySql>) -> Result<Vec<DeclaredType>, MemoryError> {
        let rows = sqlx::query(
            "SELECT type_name, key_name, holds, folds, origin, required, one_of, must FROM type_field
             ORDER BY type_name, ordinal",
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(store)?;
        gather_types(&rows)
    }
}

/// **The writes a new record makes: every key it carries.** A capture and a
/// retraction both land a record whose keys have never been written before, so
/// each one is the first write of its key on that thing.
#[cfg(any(test, feature = "testing"))]
fn written_keys(fact: &Fact) -> Vec<(String, Option<String>)> {
    fact.fields
        .iter()
        .map(|(key, value)| (key.clone(), Some(value.clone())))
        .collect()
}

#[cfg(any(test, feature = "testing"))]
/// The columns a fact reads back from, in one place so every read takes the
/// same ones.
const FACT_COLUMNS: &str = "entity, id, content, details, provenance, standing, status, \
                            recorded_at, happened_at, happened_through, edge_shape, edge_object, \
                            derived_from, derived_from_id, \
                            inserted_at, stale_after, receipt, app_stamp";

#[cfg(any(test, feature = "testing"))]
/// The same columns off the write table, with its key aliased to what
/// [`DoltMemory::assemble`] reads. **The alias is the whole difference**: a
/// second assembler would be a second place for the row shape to drift.
const FACT_WRITE_COLUMNS: &str = "w.entity, w.fact_id AS id, w.content, w.details, w.provenance, \
                                  w.standing, w.status, w.recorded_at, w.happened_at, \
                                  w.happened_through, \
                                  w.edge_shape, \
                                  w.edge_object, w.derived_from, w.derived_from_id, \
                                  w.inserted_at, w.stale_after, w.receipt, w.app_stamp";

#[cfg(any(test, feature = "testing"))]
/// **A key a merge folded into a survivor**, and the id each of its stored
/// claims is served under on the survivor.
struct FoldedKey {
    key: EntityId,
    /// The id a claim is stored under here, to the id the survivor serves it as.
    served: std::collections::HashMap<String, String>,
}

/// A store failure, in the domain's own words. **The server's account never
/// crosses** — no SQL, no table names, no product (rule 53); it goes to the log
/// where an operator debugging a real failure wants it.
///
/// **A conflict is told apart from every other failure here, at the one seam
/// every write already passes through.** SQLSTATE `40001` is Dolt's own
/// optimistic concurrency catching two writes that landed on the same
/// instant — the store answered correctly and promptly, so folding it into
/// the same bucket as a store that could not be reached at all would tell a
/// caller to escalate the commonest, most self-healing case exactly as it
/// would a genuine outage.
///
/// **A write the store refused on a rule it enforces is told apart too.** A
/// duplicate key, a reference to nothing, a required value left out or a failed
/// check is the store answering promptly and correctly, so the words for an
/// outage would send a caller to retry a write that can never land. The answer
/// carries the kind of rule and nothing of the server's own account.
fn store(e: sqlx::Error) -> MemoryError {
    if e.as_database_error().and_then(|db| db.code()).as_deref() == Some("40001") {
        tracing::warn!(error = %e, "a write conflicted with another landing the same instant");
        return MemoryError::Conflict;
    }
    if let Some(rule) = super::refused_rule(&e) {
        tracing::error!(error = %e, rule, "the memory store refused a write on a rule it enforces");
        return MemoryError::Refused(rule.to_string());
    }
    tracing::error!(error = %e, "the memory store failed");
    crate::writer::sql::store_error(e)
}

/// A row jojobot cannot read as the record it must be. **Its own failure rather
/// than a guess**: a kind read as some default files an entity under a handle
/// nobody wrote.
fn unreadable(what: &str) -> MemoryError {
    MemoryError::Store(format!("a stored record could not be read: {what}"))
}

#[cfg(any(test, feature = "testing"))]
/// The kind a stored handle names, read off the handle itself.
///
/// **The two ways a stored handle fails to name a kind are not one failure**
/// (rule 68). A process that loaded no set cannot read the most ordinary
/// handle in the store, and reporting that as a damaged record sends a
/// reader after damage that is not there — and names a repair only a person
/// can perform, while the repair is a boot. So the never-loaded answer is
/// the same refusal the write half of this rail gives, in the same words.
fn kind_of_handle(kinds: &KindSet, id: &EntityId) -> Result<EntityKind, MemoryError> {
    // **A stored row decodes**: a kind the store no longer declares still reads
    // (rule 677). Only a store that holds no kind at all refuses, as unseeded.
    let decoded = if kinds.declared().is_empty() {
        kinds.resolve(id.kind_token())
    } else {
        kinds::parse(id.kind_token())
    };
    decoded.map_err(|why| match why {
        NotAKind::SetNeverLoaded => MemoryError::KindsNeverLoaded {
            attempted: Some(id.to_string()),
        },
        // A row whose kind nobody declares really is a record this process
        // cannot read, and it stays that. The sentence names no kinds: the set
        // is data (rule 213).
        NotAKind::NotDeclared { .. } => unreadable("its handle names no kind"),
    })
}

#[cfg(any(test, feature = "testing"))]
fn entity_from(
    kinds: &KindSet,
    row: &sqlx::mysql::MySqlRow,
    aliases: Vec<String>,
) -> Result<Entity, MemoryError> {
    let id = EntityId(row.try_get::<String, _>("id").map_err(store)?);
    let kind = kind_of_handle(kinds, &id)?;
    Ok(Entity {
        folded_names: Vec::new(),
        kind,
        id,
        name: row.try_get::<String, _>("name").map_err(store)?,
        aliases,
        source: row.try_get::<String, _>("source").map_err(store)?,
        crm: row.try_get::<Option<String>, _>("crm").map_err(store)?,
        parent: row
            .try_get::<Option<String>, _>("parent")
            .map_err(store)?
            .map(EntityId),
        boot: jojobot_domain::memory::Boot::from_token(
            &row.try_get::<String, _>("boot").map_err(store)?,
        ),
        merged_into: row
            .try_get::<Option<String>, _>("merged_into")
            .map_err(store)?
            .map(EntityId),
        // **Read, never written from here.** A badge is minted by
        // `project_entity_row` and carried across every rewrite; this is the read
        // that lets the layer above resolve a mention both ways.
        badge: row.try_get::<Option<String>, _>("badge").map_err(store)?,
        archived: {
            let reason = row
                .try_get::<Option<String>, _>("archived_reason")
                .map_err(store)?;
            let at = row
                .try_get::<Option<String>, _>("archived_at")
                .map_err(store)?
                .and_then(|stamp| stamp.parse().ok());
            // **Both halves or neither.** A row carrying one without the
            // other is damage no caller's write can produce — `project_entity_row`
            // always sets them together — so it reads as not archived rather
            // than inventing the missing half.
            reason.zip(at).map(|(reason, at)| Archived { reason, at })
        },
    })
}

#[cfg(any(test, feature = "testing"))]
/// **The references of a claim, as one write keeps them**: a JSON array of the
/// keys the entities are stored under, in the order they were named.
fn kept_refs(refs: &[EntityId]) -> String {
    serde_json::to_string(&refs.iter().map(EntityId::as_str).collect::<Vec<_>>())
        .expect("a list of strings is JSON")
}

#[cfg(any(test, feature = "testing"))]
/// **The mark of a claim, as one write keeps it**: a JSON array of
/// `[home key, claim id]` pairs, in the order they were named.
fn kept_stands_for(marked: &[FactAddress]) -> String {
    serde_json::to_string(
        &marked
            .iter()
            .map(|named| [named.home.as_str(), named.local.as_str()])
            .collect::<Vec<_>>(),
    )
    .expect("a list of string pairs is JSON")
}

#[cfg(any(test, feature = "testing"))]
/// **The receipt of a claim, as one write keeps it**: the JSON the domain type
/// serializes to, one key naming the shape.
fn kept_receipt(receipt: &Receipt) -> String {
    serde_json::to_string(receipt).expect("a receipt is strings and a day")
}

#[cfg(any(test, feature = "testing"))]
/// **The mark of the app that wrote a claim, as one write keeps it**: the JSON
/// the domain type serializes to.
fn kept_app_stamp(stamp: &jojobot_domain::app::AppStamp) -> String {
    serde_json::to_string(stamp).expect("an app mark is strings")
}

#[cfg(any(test, feature = "testing"))]
fn fact_from(
    row: &sqlx::mysql::MySqlRow,
    entity: EntityId,
    id: FactId,
    fields: std::collections::BTreeMap<String, String>,
    refs: Vec<EntityId>,
    stands_for: Vec<FactAddress>,
) -> Result<Fact, MemoryError> {
    let provenance =
        Provenance::from_token(&row.try_get::<String, _>("provenance").map_err(store)?);
    // **A NULL cell is derived from the provenance on the way out.** A capture
    // that declares no standing stores the one its provenance implies, so a NULL
    // is a row that was written without one.
    let standing = match row
        .try_get::<Option<String>, _>("standing")
        .map_err(store)?
    {
        Some(token) => Standing::parse(&token, provenance),
        None => Standing::parse("", provenance),
    };
    // **Read as tolerantly as the domain reads it**, retired spellings and all:
    // the status is a token, `from_token` is total, and a store that refused a
    // token this build does not know would refuse a row somebody wrote.
    let status = FactStatus::from_token(&row.try_get::<String, _>("status").map_err(store)?);
    let recorded_at: Date = row
        .try_get::<String, _>("recorded_at")
        .map_err(store)?
        .parse()
        .map_err(|_| unreadable("its recorded-on day cannot be read as a date"))?;
    let edge = match (
        row.try_get::<Option<String>, _>("edge_shape")
            .map_err(store)?,
        row.try_get::<Option<String>, _>("edge_object")
            .map_err(store)?,
    ) {
        (Some(shape), Some(object)) => EdgeShape::from_token(&shape).map(|shape| Edge {
            shape,
            object: EntityId(object),
        }),
        _ => None,
    };
    let derived_from = match (
        row.try_get::<Option<String>, _>("derived_from")
            .map_err(store)?,
        row.try_get::<Option<String>, _>("derived_from_id")
            .map_err(store)?,
    ) {
        (Some(home), Some(local)) => Some(FactAddress {
            home: EntityId(home),
            local: FactId(local),
        }),
        _ => None,
    };
    Ok(Fact {
        app_stamp: match row
            .try_get::<Option<String>, _>("app_stamp")
            .map_err(store)?
        {
            None => None,
            Some(cell) => Some(
                serde_json::from_str(&cell)
                    .map_err(|_| unreadable("its app mark cannot be read"))?,
            ),
        },
        written_by_another: false,
        sets: Default::default(),
        reaching: Default::default(),
        field_links: Default::default(),
        id,
        // **One column, read into both fields.** The record above this adapter
        // still has a home and a subject; here they are the same value, so
        // nothing that reads a `Fact` has to know the difference has gone.
        home: entity.clone(),
        subject: entity,
        content: row.try_get::<String, _>("content").map_err(store)?,
        details: row.try_get::<Option<String>, _>("details").map_err(store)?,
        provenance,
        standing,
        status,
        recorded_at,
        // **A day nothing can read is a day nobody set.** The claim then says
        // nothing about when the thing happened, which is the honest reading
        // and the one this column exists to make possible.
        happened_at: row
            .try_get::<Option<String>, _>("happened_at")
            .map_err(store)?
            .and_then(|day| day.parse().ok()),
        happened_through: row
            .try_get::<Option<String>, _>("happened_through")
            .map_err(store)?
            .and_then(|day| day.parse().ok()),
        edge,
        fields,
        refs,
        derived_from,
        stands_for,
        // **NULL is a row written before the store recorded this**, and it
        // reads back as nothing rather than as a guess.
        inserted_at: row
            .try_get::<Option<String>, _>("inserted_at")
            .map_err(store)?
            .and_then(|stamp| stamp.parse().ok()),
        // A day nothing can read is a day nobody set: the claim is ordinary
        // rather than stale, which is the safe branch for a value that only
        // ever makes a reader distrust something.
        stale_after: row
            .try_get::<Option<String>, _>("stale_after")
            .map_err(store)?
            .and_then(|day| day.parse().ok()),
        // **NULL is a claim nobody settled with a receipt**, and a cell that is
        // not what `kept_receipt` wrote is damage, named rather than read as
        // none: a settled claim whose receipt vanished would read as one
        // settled on nothing.
        receipt: match row.try_get::<Option<String>, _>("receipt").map_err(store)? {
            None => None,
            Some(cell) => Some(
                serde_json::from_str(&cell)
                    .map_err(|_| unreadable("its receipt cannot be read"))?,
            ),
        },
    })
}

/// **The type table, read and gathered back into the types it holds.** The boot's reconcile
/// reads it over the pool, as the store is the authority of the declarations until they are
/// events.
pub async fn type_field_rows(pool: &MySqlPool) -> Result<Vec<DeclaredType>, MemoryError> {
    let rows = sqlx::query(
        "SELECT type_name, key_name, holds, folds, origin, required, one_of, must FROM type_field
         ORDER BY type_name, ordinal",
    )
    .fetch_all(pool)
    .await
    .map_err(store)?;
    gather_types(&rows)
}

/// **The kind table, read.** The one reader of it: the boot reads it once, as the source
/// of the kinds a caller declared that the claims State does not hold yet.
pub async fn kind_table_rows(pool: &MySqlPool) -> Result<Vec<(String, Origin)>, MemoryError> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT token, origin FROM kind ORDER BY token")
            .fetch_all(pool)
            .await
            .map_err(store)?;
    Ok(rows.into_iter().map(kind_row).collect())
}

/// **A kind row as the port reports it.** A row whose origin names nothing this
/// build knows reads as a caller's, which is the weaker claim: it says the
/// software does not vouch for the kind rather than that it does.
fn kind_row((token, origin): (String, String)) -> (String, Origin) {
    (token, Origin::of_token(&origin).unwrap_or(Origin::Declared))
}

/// **One stored key, read back as the field it declares.**
fn field_of_row(row: &sqlx::mysql::MySqlRow) -> Result<Field, MemoryError> {
    field_of_cells(
        &row.get::<String, _>("key_name"),
        &row.get::<String, _>("holds"),
        &row.get::<String, _>("folds"),
        row.get::<bool, _>("required"),
        row.get::<Option<String>, _>("one_of").as_deref(),
    )
}

/// **A field out of the five cells a store keeps for it**, whether they sit in a
/// `type_field` row or in a `type_write` account of one: the one decoder of both.
fn field_of_cells(
    key: &str,
    holds_token: &str,
    folds: &str,
    required: bool,
    one_of: Option<&str>,
) -> Result<Field, MemoryError> {
    let held = Field::of_token(key, holds_token);
    Ok(Field {
        folds: Fold::of_token(folds).unwrap_or_default(),
        required,
        one_of: Field::one_of_from_cell(one_of),
        ..held.unwrap_or_else(|| Field::new(key, ValueType::Text))
    })
}

/// Rows into the types they are — **one reader**, so the roster a write is
/// screened against and the roster a caller lists cannot come to be assembled
/// two different ways.
///
/// **A row whose `holds` names no value type reads as text** rather than
/// dropping the key. Text holds anything, so the key still describes what a
/// writer should fill and still matches a record — where dropping it would
/// quietly shrink a type and report the key as one no record carries.
///
/// **A row whose `folds` names no fold reads as newest-wins**, which is the
/// unconfigured behaviour and the one every key had before there was a choice.
/// A token this build does not know must not turn a key into a counter.
///
/// **Refuses rather than retyping a reference this process cannot resolve
/// because it has loaded no kinds.** The fallback above is for a token that
/// is genuinely malformed; an unloaded set is a different failure; retyping
/// it to text would silently hand back a type's schema as something other
/// than what was declared, with nothing saying so.
fn gather_types(rows: &[sqlx::mysql::MySqlRow]) -> Result<Vec<DeclaredType>, MemoryError> {
    let mut types: Vec<DeclaredType> = Vec::new();
    for row in rows {
        let name: String = row.get("type_name");
        let field = field_of_row(row)?;
        match types.last_mut() {
            Some(last) if last.name == name => last.fields.push(field),
            _ => types.push(DeclaredType {
                origin: read_origin(&row.get::<String, _>("origin")),
                must: row.get::<Option<String>, _>("must"),
                ..DeclaredType::new(&name, vec![field])
            }),
        }
    }
    Ok(types)
}

#[cfg(test)]
/// Write one whole entity — the row and the aliases under it — replacing
/// whatever was there. One writer for the creation and the edit alike.
/// **A badge no entity wears**, drawn inside the caller's transaction — so the
/// answer to "is it free" covers the row this call is about to write.
async fn mint_badge(tx: &mut Transaction<'_, MySql>, draw: &Draw) -> Result<String, MemoryError> {
    ids::draw_free(tx, draw, "SELECT 1 FROM entity WHERE badge = ?", None)
        .await
        .map_err(store)?
        .ok_or_else(|| MemoryError::Store("no free entity badge could be drawn".into()))
}

/// **A stored stamp as a moment**, or nothing when there is none or it does not
/// parse. A write nobody stamped and a stamp nobody can read are the same answer
/// to the question "when was this taken in".
fn parse_stamp(stamp: Option<String>, entity: &str) -> Option<jiff::Timestamp> {
    let text = stamp?;
    match text.parse::<jiff::Timestamp>() {
        Ok(at) => Some(at),
        Err(e) => {
            tracing::warn!(error = %e, entity, "a write's stamp does not parse; it reads as unstamped");
            None
        }
    }
}

/// **Keep that this entity was written, when, and what it looked like
/// afterwards** — the signal [`DoltMemory::write_summary`] reads, and the version
/// a history read returns, mirroring [`DoltMemory::append_fact_write`]'s role for
/// facts.
///
/// **The row is read back from the table inside the transaction**, so the
/// version is what the write left and every call site keeps it the same way.
/// Each caller therefore writes the entity row, and its aliases, first. A row
/// that is not there leaves the snapshot columns NULL, which reads as "not
/// recorded", as every row written before the snapshot does.
/// **Which `entity_write` rows belong to this thing**, decided in one place for
/// the history, the version count and the age of its fields.
///
/// `entity_write` is filed under the handle the row was written under, so a thing
/// renamed since holds rows under every handle it wore, and a handle freed by a
/// rename and taken by a new thing holds rows of both. **A row that names a badge
/// belongs to that badge only.** A row from before the snapshot names none, so
/// the handle it was filed under decides: it belongs to a thing that wore that
/// handle and has since left it, as the former-handle table records by badge, and
/// not to a thing that wears the handle now when another thing left it. Only a
/// handle nobody left is read as belonging to its wearer.
///
/// `columns` is a list the caller writes, never input.
async fn entity_writes_of(
    tx: &mut Transaction<'_, MySql>,
    handle: &EntityId,
    key: &EntityId,
    columns: &str,
) -> Result<Vec<sqlx::mysql::MySqlRow>, MemoryError> {
    sqlx::query(AssertSqlSafe(format!(
        "SELECT {columns} FROM entity_write \
         WHERE (entity = ? OR entity = ? OR entity IN \
                (SELECT former_handle FROM entity_former_handle WHERE badge = ?)) \
           AND (badge = ? \
                OR (badge IS NULL \
                    AND (entity IN \
                           (SELECT former_handle FROM entity_former_handle WHERE badge = ?) \
                         OR NOT EXISTS \
                           (SELECT 1 FROM entity_former_handle left_it \
                            WHERE left_it.former_handle = entity_write.entity \
                              AND left_it.badge <> ?))))"
    )))
    .bind(handle.as_str())
    .bind(key.as_str())
    .bind(key.as_str())
    .bind(key.as_str())
    .bind(key.as_str())
    .bind(key.as_str())
    .fetch_all(&mut **tx)
    .await
    .map_err(store)
}

/// **The bot each of these runs belongs to**, read off the session rows. A run no row
/// answers to is absent.
async fn bots_of_the_runs_in(
    pool: &crate::writer::sql::Pool,
    asked: std::collections::BTreeSet<jojobot_domain::log::RunId>,
) -> Result<std::collections::BTreeMap<jojobot_domain::log::RunId, EntityId>, MemoryError> {
    let mut bots = std::collections::BTreeMap::new();
    if asked.is_empty() {
        return Ok(bots);
    }
    let marks = vec!["?"; asked.len()].join(", ");
    let mut asking = sqlx::query_as::<_, (String, String)>(AssertSqlSafe(format!(
        "SELECT sid, bot FROM ({}) r WHERE sid IN ({marks})",
        write_origin::RUN_BOTS
    )));
    for run in &asked {
        asking = asking.bind(run.0.clone());
    }
    for (sid, bot) in asking.fetch_all(&**pool).await.map_err(store)? {
        bots.insert(jojobot_domain::log::RunId(sid), EntityId(bot));
    }
    Ok(bots)
}

#[cfg(test)]
async fn append_entity_write(
    tx: &mut Transaction<'_, MySql>,
    entity: &EntityId,
    clock: &Clock,
    session: Option<&str>,
) -> Result<(), MemoryError> {
    append_entity_version(tx, entity, None, clock.now(), session).await
}

#[cfg(test)]
/// **The same version, naming `parent` when the row still holds the key of a
/// thing a merge folded.** A merge moves no row, so the row of a child keeps the
/// folded parent's key and the survivor is served in its place. The version a
/// merge appends for that child names the survivor, which is what a read of the
/// child says from then on.
async fn append_entity_version(
    tx: &mut Transaction<'_, MySql>,
    entity: &EntityId,
    parent_served: Option<&EntityId>,
    at: jiff::Timestamp,
    session: Option<&str>,
) -> Result<(), MemoryError> {
    append_entity_version_at(tx, entity, parent_served, at.to_string(), session).await
}

#[cfg(any(test, feature = "testing"))]
/// Versions made by one merge share the merge envelope's moment.
async fn append_entity_version_at(
    tx: &mut Transaction<'_, MySql>,
    entity: &EntityId,
    parent_served: Option<&EntityId>,
    at: String,
    session: Option<&str>,
) -> Result<(), MemoryError> {
    let ordinal = ordinal::next(tx, "entity_write", &[("entity", entity.as_str())])
        .await
        .map_err(store)?;
    type Row = (
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
    );
    let held: Option<Row> = sqlx::query_as(
        "SELECT kind, name, source, crm, parent, boot, archived_reason, archived_at, \
         merged_into, prose, badge FROM entity WHERE id = ?",
    )
    .bind(entity.as_str())
    .fetch_optional(&mut **tx)
    .await
    .map_err(store)?;
    let aliases: Option<String> = match held.as_ref().and_then(|row| row.10.as_ref()) {
        None => None,
        Some(badge) => {
            let aliases: Vec<String> = sqlx::query_scalar(
                "SELECT alias FROM entity_alias WHERE entity = ? ORDER BY ordinal",
            )
            .bind(badge)
            .fetch_all(&mut **tx)
            .await
            .map_err(store)?;
            Some(serde_json::to_string(&aliases).expect("a list of text is JSON"))
        }
    };
    let Some((
        kind,
        name,
        source,
        crm,
        mut parent,
        boot,
        archived_reason,
        archived_at,
        merged_into,
        prose,
        badge,
    )) = held
    else {
        sqlx::query("INSERT INTO entity_write (entity, ordinal, written_at) VALUES (?, ?, ?)")
            .bind(entity.as_str())
            .bind(ordinal)
            .bind(at)
            .execute(&mut **tx)
            .await
            .map_err(store)?;
        return Ok(());
    };
    if let Some(served) = parent_served {
        parent = Some(served.to_string());
    }
    sqlx::query(
        "INSERT INTO entity_write (entity, ordinal, written_at, kind, name, source, crm, parent, \
         boot, archived_reason, archived_at, merged_into, aliases, prose, badge, session) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(entity.as_str())
    .bind(ordinal)
    .bind(at)
    .bind(kind)
    .bind(name)
    .bind(source)
    .bind(crm)
    .bind(parent)
    .bind(boot)
    .bind(archived_reason)
    .bind(archived_at)
    .bind(merged_into)
    .bind(aliases)
    .bind(prose)
    .bind(badge)
    .bind(session)
    .execute(&mut **tx)
    .await
    .map_err(store)?;
    Ok(())
}

#[cfg(any(test, feature = "testing"))]
/// **Append one merge event and the map of the claims it moved** (card 2248).
/// The event is row zero and each claim follows from one, so a merge of an empty
/// duplicate is still an event.
async fn append_merge_event(
    tx: &mut Transaction<'_, MySql>,
    folded: &EntityId,
    survivor: &EntityId,
    at: String,
    session: Option<&str>,
    claims: &[(String, String)],
) -> Result<(), MemoryError> {
    // **Asked for optionally, and counted from zero.** This store answers an
    // aggregate over a table with no row in it with no row at all, so the first
    // merge ever made finds nothing to read a number from.
    let highest: Option<Option<i64>> = sqlx::query_scalar("SELECT MAX(merge_no) FROM merge_event")
        .fetch_optional(&mut **tx)
        .await
        .map_err(store)?;
    let event: i64 = highest.flatten().unwrap_or(0) + 1;
    let header = std::iter::once((None, None));
    let rows = claims
        .iter()
        .map(|(was, now)| (Some(was.as_str()), Some(now.as_str())));
    for (ordinal, (was, now)) in header.chain(rows).enumerate() {
        sqlx::query(
            "INSERT INTO merge_event
               (merge_no, ordinal, folded, survivor, merged_at, session, folded_id, survivor_id)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(event)
        .bind(ordinal as i64)
        .bind(folded.as_str())
        .bind(survivor.as_str())
        .bind(&at)
        .bind(session)
        .bind(was)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(store)?;
    }
    Ok(())
}

#[cfg(any(test, feature = "testing"))]
mod adopt;
mod ages;
mod assembly;
mod claim_events;
mod entity_admit;
#[cfg(test)]
mod entity_events_tests;
mod fold_reads;
#[cfg(any(test, feature = "testing"))]
pub mod import_rows;
mod key_trails;
pub mod lease_note;
mod link_rule;
mod numbered;
mod rename_rows;
#[cfg(test)]
mod rename_rows_tests;
#[cfg(test)]
mod row_writer_tests;
#[cfg(test)]
mod run_bots_tests;
mod scans;
#[cfg(any(test, feature = "testing"))]
mod seed_merge;
#[cfg(any(test, feature = "testing"))]
mod seed_rows;
#[cfg(test)]
mod serial_tests;
#[cfg(test)]
mod serial_verbs_tests;
pub(super) use walks::Moment;

mod origin;
use origin::read_origin;

#[cfg(test)]
#[cfg(test)]
mod tests;
mod walks;
mod write_origin;
mod writer;

impl DoltMemory {}
