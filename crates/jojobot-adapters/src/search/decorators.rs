use super::*;

/// A State a case can make unable to answer: it lends what `inner` lends until the case turns
/// the flag on.
#[cfg(test)]
struct BlindableLender {
    inner: Arc<dyn jojobot_domain::log::projection::FamilyLender>,
    blind: Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(test)]
impl jojobot_domain::log::projection::FamilyLender for BlindableLender {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        if self.blind.load(std::sync::atomic::Ordering::SeqCst) {
            return false;
        }
        self.inner.lend(read)
    }
}

/// The memory half of the search projection.
///
/// It reads the changes the writer publishes after the State applies a write,
/// re-reads each document the change names, and re-indexes it. That is what makes
/// read-back cover search too: writing a fact that search can't find is the same
/// class of failure as writing one `recall` can't return.
///
/// **Every document is read through [`Reads`](jojobot_domain::log::claims::Reads)**,
/// the one place a stored mention is rendered as the handle a reader is served. The
/// index renders nothing itself.
#[derive(Clone)]
pub struct IndexedMemory {
    writer: crate::writer::Writer,
    /// How the index reads: the claims State, rendered for a reader.
    reads: jojobot_domain::log::claims::Reads,
    /// Shared with the lender behind `reads`: while on, the State cannot answer.
    #[cfg(test)]
    blind: Arc<std::sync::atomic::AtomicBool>,
    index: Arc<FullTextIndex>,
    /// **The one owner of the copy of this index that the writer delivers to.**
    /// Shared by every clone, so the copy is dropped with the last of them.
    delivery: Arc<std::sync::OnceLock<Arc<IndexedMemory>>>,
}

impl IndexedMemory {
    /// **An index over the claims State and nothing else.** It reads every document it
    /// indexes through `reads` and subscribes to the writer's publication, which is what a
    /// write of the log path tells it of the things it touched.
    pub fn over_reads(
        reads: jojobot_domain::log::claims::Reads,
        writer: crate::writer::Writer,
    ) -> Result<Self, MemoryError> {
        Self::built(
            reads,
            writer,
            #[cfg(test)]
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
    }

    /// **An index over the claims State of `reads` that a case can make unable to answer**
    /// ([`blind_reads`](IndexedMemory::blind_reads)): the reads it indexes from lend what
    /// `reads` lends until the case turns the flag on. The gate of `reads` is not carried.
    #[cfg(test)]
    pub(crate) fn over_reads_that_can_go_blind(
        reads: jojobot_domain::log::claims::Reads,
        writer: crate::writer::Writer,
    ) -> Result<Self, MemoryError> {
        let blind = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let lender = reads
            .claims_lender()
            .expect("a reads handle lends its State");
        let reads = jojobot_domain::log::claims::Reads::new(
            Arc::new(BlindableLender {
                inner: lender,
                blind: blind.clone(),
            }),
            Arc::new(|| Ok(())),
        );
        Self::built(reads, writer, blind)
    }

    fn built(
        reads: jojobot_domain::log::claims::Reads,
        writer: crate::writer::Writer,
        #[cfg(test)] blind: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Self, MemoryError> {
        let indexed = IndexedMemory {
            index: Arc::new(FullTextIndex::over(reads.clone(), writer.clone())?),
            writer: writer.clone(),
            reads,
            #[cfg(test)]
            blind,
            delivery: Arc::new(std::sync::OnceLock::new()),
        };
        // **The subscriber holds the writer, so the writer must not hold it.**
        // The publication gets a weak handle; every clone of the index shares the
        // one owner of the subscriber, so it lives exactly as long as they do.
        // The subscriber's own `delivery` is empty: it owns nothing of itself.
        let subscriber = Arc::new(IndexedMemory {
            delivery: Arc::new(std::sync::OnceLock::new()),
            ..indexed.clone()
        });
        writer.subscribe_borrowed(Arc::downgrade(&subscriber) as _);
        let _ = indexed.delivery.set(subscriber);
        Ok(indexed)
    }

    /// **Make the State unable to answer the index's reads, or able again.** The
    /// write handle still works: only what the index reads from is changed.
    #[cfg(test)]
    pub(crate) fn blind_reads(&self, on: bool) {
        self.blind.store(on, std::sync::atomic::Ordering::SeqCst);
    }

    /// The owner shared by the store, fold, and search publication.
    pub fn writer(&self) -> crate::writer::Writer {
        self.writer.clone()
    }

    /// Rebuild the whole index from a full read of the corpus through Reads — the
    /// boot path. Returns how many documents were indexed.
    ///
    pub async fn rebuild(&self) -> Result<usize, MemoryError> {
        self.rebuild_scanned().await.map(|scan| scan.len())
    }

    /// [`rebuild`](IndexedMemory::rebuild), handing back the scan it indexed, so
    /// the boot can ask more of the corpus it already holds in memory without
    /// reading the store again.
    pub async fn rebuild_scanned(&self) -> Result<Vec<DocScan>, MemoryError> {
        self.fill().await
    }

    /// **Bring the index level with the whole State**, and hand back what the read saw: the
    /// boot fill, and the retry of a reading that failed. Nothing else scans the corpus.
    async fn fill(&self) -> Result<Vec<DocScan>, MemoryError> {
        // **A process that loaded no kinds reads no thing, so its scan is empty by
        // that fault and not by the corpus.** Ingesting it would empty an intact
        // index; the refusal names the fault and the index stays as it was.
        if jojobot_domain::memory::kinds::all().is_empty() {
            return Err(MemoryError::KindsNeverLoaded { attempted: None });
        }
        // Every document is read, the roles among them.
        self.reads.reload_if_stale().await?;
        let started = std::time::Instant::now();
        let taken = self.index.take(true, || {
            let taken = self.reads.at(taken_whole)??;
            phase_finished("read", taken.len(), started);
            Ok(taken)
        })?;
        phase_finished("indexed", taken.len(), started);
        Ok(taken.into_iter().map(|(doc, _)| doc).collect())
    }

    /// The index, for handing to whatever serves the `search` verb.
    pub fn index(&self) -> Arc<FullTextIndex> {
        self.index.clone()
    }

    /// **Bring the documents of these things level with the State**, in one commit, each read
    /// through Reads. A handle a thing gave up names no document of its own, so it is left
    /// out: the thing that wore it is read under the handle it wears now.
    pub(crate) async fn reindex(&self, touched: &[EntityId]) -> Result<(), MemoryError> {
        for entity in touched {
            self.reads.leased(entity).await?;
        }
        self.index
            .take(false, || self.reads.at(|state| taken_of(state, touched))?)?;
        Ok(())
    }
}

/// Every thing of the State, as the index takes it in.
pub(crate) fn taken_whole(state: &State) -> Result<Vec<Taken>, MemoryError> {
    Reads::scan_from(state)?
        .into_iter()
        .map(|doc| taken_from(state, doc))
        .collect()
}

/// These things, as the index takes them in.
pub(crate) fn taken_of(state: &State, things: &[EntityId]) -> Result<Vec<Taken>, MemoryError> {
    things
        .iter()
        .filter_map(|thing| Reads::scan_entity_from(state, thing).transpose())
        .map(|doc| taken_from(state, doc?))
        .collect()
}

/// **A document with its claims' earlier wordings**, rendered as a reader is served them: a
/// claim nobody has corrected has none.
fn taken_from(state: &State, doc: DocScan) -> Result<Taken, MemoryError> {
    let Some(entity) = doc.entity.as_ref().filter(|_| !doc.facts.is_empty()) else {
        return Ok((doc, FactHistoryTerms::new()));
    };
    let earlier = Reads::claim_histories_from(state, &entity.id)?
        .into_iter()
        .filter(|(_, chain)| chain.len() > 1)
        .map(|(id, chain)| {
            let wordings: Vec<&str> = chain[..chain.len() - 1]
                .iter()
                .map(|write| write.content.as_str())
                .collect();
            (id, wordings.join(" "))
        })
        .collect();
    Ok((doc, earlier))
}

/// **One phase of the index's full scan, with what it handled and how long it took**,
/// as the fold's fill names its own, so a slow boot says which phase held it.
fn phase_finished(phase: &'static str, count: usize, started: std::time::Instant) {
    tracing::info!(
        phase,
        count,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "search scan phase finished"
    );
}

/// **The memory half of the index reads what the memory State changed.** For each
/// thing a change names, the index re-reads its document through Reads, so search
/// holds what a reader sees. A rename or a merge changes what other things'
/// documents say (a mention is served as the handle a thing wears now), so the
/// fold publishes with the things it names every thing the State's `holders_of`
/// names for them, and each is re-read.
///
/// **A failure to re-read is not the write failing**: the State took the write, and a
/// caller told otherwise records the same thing twice. The index is marked short, and the
/// next search reads the whole State again or refuses.
#[async_trait]
impl crate::writer::publish::Subscriber for IndexedMemory {
    async fn changed(&self, changes: &[crate::writer::publish::Change]) {
        use crate::writer::publish::Change;
        let mut things: Vec<EntityId> = Vec::new();
        // A thing two changes name is read and written once.
        let mut named = HashSet::new();
        let mut whole = false;
        for change in changes {
            let (touched, names_changed) = match change {
                Change::Appended(batch) => {
                    self.index.owe(|owed| {
                        batch
                            .members
                            .iter()
                            .for_each(|(_, member)| owed.note(member))
                    });
                    continue;
                }
                Change::Things {
                    touched,
                    names_changed,
                    ..
                } => (touched, names_changed),
            };
            if *names_changed {
                // Their words name things, so they are read again under the new names.
                self.index.owe(|owed| owed.every = true);
            }
            // **A change that names nothing and moved names is a change of unknown
            // reach**, so a filled index reads the whole corpus again.
            whole |= *names_changed && touched.is_empty();
            things.extend(touched.iter().filter(|thing| named.insert(*thing)).cloned());
        }
        if things.is_empty() && !whole {
            return;
        }
        let level = if whole && self.index.memory_is_loaded() {
            self.fill().await.map(drop)
        } else {
            self.reindex(&things).await
        };
        if let Err(e) = level {
            self.index.memory_is_short();
            tracing::warn!(
                error = %e,
                "SEARCH INDEX BEHIND — a write landed and the index could not read what it \
                 changed, so the next search reads the whole State again and refuses if it \
                 cannot. The write itself landed; the memory verbs are unaffected."
            );
        }
    }
}

/// What brings the index behind `search` level with the State before an answer.
#[async_trait]
pub trait Refresh: Send + Sync {
    /// Bring the index level. **An error refuses the search**: an answer over a part of the
    /// State would read as "nothing says that".
    async fn refresh(&self) -> Result<(), MemoryError>;
}

/// **The things are kept current by the subscriber**, so they are read here only when the boot
/// fill or a write's re-read failed. The mail and the runs are read here when a write changed
/// them.
#[async_trait]
impl Refresh for IndexedMemory {
    async fn refresh(&self) -> Result<(), MemoryError> {
        if !self.index.memory_is_loaded() {
            self.fill().await?;
        }
        self.index.read_words()
    }
}
