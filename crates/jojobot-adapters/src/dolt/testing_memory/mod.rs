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

#[cfg(any(test, feature = "testing"))]
use jiff::civil::Date;
use jojobot_domain::clock::Clock;
#[cfg(any(test, feature = "testing"))]
use jojobot_domain::memory::claim_walk::FoldedInto;
#[cfg(any(test, feature = "testing"))]
use jojobot_domain::memory::merge::{MergeStep, apply_merges};
use jojobot_domain::memory::owned::Provisions;
#[cfg(any(test, feature = "testing"))]
use jojobot_domain::memory::{
    Edge, Fact, FactAddress, Guarded, NewFact, Receipt, kinds::KindSet, standing_of,
};
use jojobot_domain::memory::{EntityId, MemoryError, types::DeclaredType};
#[cfg(any(test, feature = "testing"))]
use jojobot_domain::memory::{
    FactId, FactStatus, FormerHandle, KeyWrite, Provenance, Standing, folded_fields,
};
use sqlx::{AssertSqlSafe, MySql, MySqlPool, Row, Transaction};

pub use super::lease_note;
use super::memory_boot::gather_types;
pub use super::memory_boot::type_field_rows_by_key;
#[cfg(any(test, feature = "testing"))]
use super::ordinal;
use crate::writer::requests::commit_native;

/// **Which thing a folded row's forward means**, as
/// [`DoltMemory::wearer_of_folded_handle`] decides it.
#[cfg(any(test, feature = "testing"))]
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
    /// **What the build supplies over this store**, for the one question the
    /// existence guard asks: does this handle name something that exists?
    ///
    /// Nothing here is written and nothing is listed to a caller. It is read
    /// where a guard would otherwise see only the stored rows and refuse a
    /// claim pointing at a record every read answers for.
    supplied: Provisions,
    /// **The clock the store stamps with.** A value rather than a call: an
    /// instance acting out a day has to stamp *when jojobot took this in* with
    /// that day, and a store reaching for the wall clock could never be told
    /// about it.
    clock: Clock,
    /// **The rows this process has already warned about, with how many times
    /// each was met after that.** A row the store cannot place is met on every
    /// read and write that touches it, and a log that repeats it hides the
    /// warning that is new. Shared across a clone, like the pool.
    #[cfg(any(test, feature = "testing"))]
    warned: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, u64>>>,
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
            supplied: Provisions::default(),
            clock: Clock::default(),
            #[cfg(any(test, feature = "testing"))]
            warned: Default::default(),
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

    /// Retained fixture builder; writes already use the test log.
    #[must_use]
    pub fn journaled(self) -> Self {
        self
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

    /// **The heartbeat home as the write bodies ask of it** (rule 743): the same rows
    /// this store keeps them in, written outside any write's transaction.
    /// **The renewals the heartbeat home holds**. The State
    /// has them laid over it at the boot, and again when a read of a role finds them missing
    /// (rule 743).
    pub async fn lease_renewal_rows(
        &self,
    ) -> Result<Vec<jojobot_domain::session::LeaseRenewal>, MemoryError> {
        let mut tx = self.pool.begin().await.map_err(store)?;
        let rows: Vec<(String, String, String)> =
            sqlx::query_as("SELECT role, moment, written_at FROM role_lease_heartbeat")
                .fetch_all(&mut *tx)
                .await
                .map_err(store)?;
        let mut renewals = Vec::with_capacity(rows.len());
        for (role, moment, written_at) in rows {
            let role = EntityId(role);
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

mod ages;
mod claim_events;
mod entity_admit;
#[cfg(test)]
mod entity_events_tests;
mod fold_reads;
mod key_trails;
mod link_rule;
#[cfg(any(test, feature = "testing"))]
#[path = "seed_numbered.rs"]
mod numbered;
mod rename_rows;
#[cfg(test)]
mod rename_rows_tests;
#[cfg(test)]
mod row_writer_tests;
mod scans;
#[cfg(any(test, feature = "testing"))]
mod seed_rows;
#[cfg(test)]
mod serial_tests;
#[cfg(test)]
mod serial_verbs_tests;
#[cfg(any(test, feature = "testing"))]
pub(super) use walks::Moment;

#[cfg(any(test, feature = "testing"))]
mod seed_write_origin;
#[cfg(test)]
mod tests;
#[cfg(any(test, feature = "testing"))]
#[path = "seed_walks.rs"]
mod walks;
mod write_origin;
mod writer;

impl DoltMemory {}

#[cfg(any(test, feature = "testing"))]
mod seed_readers;
#[cfg(any(test, feature = "testing"))]
use seed_readers::*;
