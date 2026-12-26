//! **What the cases count of the State's work on this thread**, and the check that
//! holds the upkeep to a full fold. Compiled for tests and the `testing` feature alone.

use super::*;

// **How many streams the reads have looked at on this thread**, so a case can
// say a read costs the streams of its own thing and not the size of the State.
thread_local! {
    pub(super) static STREAMS_EXAMINED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static READ_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static READ_WALKS: std::cell::Cell<[usize; 3]> = const { std::cell::Cell::new([0; 3]) };
    static HELD_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static LISTINGS_EXAMINED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// **How many things the folds have folded on this thread**, so a case can say a
// read folds nothing and a write folds one thing.
#[cfg(test)]
thread_local! {
    static FOLDS_COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static FACTS_COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static SCANS_COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static VISITS_COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static BUILDS_COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static CHAINS_COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TRAIL_WRITES_COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static WORDS_COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl State {
    /// Key-stream reads, backing folds and claim-history reads on this thread.
    pub fn read_walks() -> [usize; 3] {
        READ_WALKS.with(std::cell::Cell::get)
    }

    /// Start a new observation after the fixture's writes have applied.
    pub fn reset_read_walks() {
        READ_WALKS.with(|n| n.set([0; 3]));
    }

    pub(super) fn note_read_walk(slot: usize) {
        READ_WALKS.with(|n| {
            let mut counts = n.get();
            counts[slot] += 1;
            n.set(counts);
        });
    }

    /// Entity rows and field maps built on this thread, including listing rows.
    pub fn read_builds() -> usize {
        READ_BUILDS.with(std::cell::Cell::get)
    }

    /// Start a new observation of entity and field-map construction.
    pub fn reset_read_builds() {
        READ_BUILDS.with(|n| n.set(0));
    }

    pub(super) fn note_read_build() {
        READ_BUILDS.with(|n| n.set(n.get() + 1));
    }

    /// Whole-State listings on this thread, including listings inside a scoped read.
    pub fn listings_examined() -> usize {
        LISTINGS_EXAMINED.with(std::cell::Cell::get)
    }

    /// Start a new observation on this thread.
    pub fn reset_listings_examined() {
        LISTINGS_EXAMINED.with(|n| n.set(0));
    }

    /// Note one listing of the whole State.
    pub(super) fn note_listing() {
        LISTINGS_EXAMINED.with(|n| n.set(n.get() + 1));
    }

    /// Note one stream looked at.
    pub(super) fn note_stream() {
        STREAMS_EXAMINED.with(|n| n.set(n.get() + 1));
    }

    /// Reads of what an entity's served parts depend on, on this thread.
    pub fn held_reads() -> usize {
        HELD_READS.with(std::cell::Cell::get)
    }

    /// Start a new observation of those reads.
    pub fn reset_held_reads() {
        HELD_READS.with(|n| n.set(0));
    }

    pub(super) fn note_held_read() {
        HELD_READS.with(|n| n.set(n.get() + 1));
    }

    /// **Whether what is held is what a fold of the streams makes**, for the case
    /// that holds the upkeep to a full fold.
    pub fn held_fields_are_what_a_fold_makes(&self) -> Result<(), String> {
        let declared = self.declared_snapshot.clone();
        let mut subjects: BTreeSet<ObjectId> = self
            .streams
            .keys()
            .map(|(subject, _)| self.survivor(subject).clone())
            .collect();
        subjects.extend(self.held_fields.things.keys().cloned());
        for subject in subjects {
            let made = self.fold_subject(&subject, &declared);
            let held = self.fields(&subject, &declared);
            if made != held {
                return Err(format!(
                    "{subject:?} holds {held:?} and a fold makes {made:?}"
                ));
            }
            let ages = memory::folded_ages(&self.key_writes(&subject), &declared);
            let held_ages = self.held_since(&subject, &declared);
            if ages != held_ages {
                return Err(format!(
                    "{subject:?} holds ages {held_ages:?} and a fold makes {ages:?}"
                ));
            }
            let newest = self.computed_newest_change(&subject);
            if newest != self.newest_change(&subject) {
                return Err(format!(
                    "{subject:?} holds newest {:?} and the writes make {newest:?}",
                    self.newest_change(&subject)
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
impl State {
    /// The count of things folded on this thread, for a case.
    pub(crate) fn folds_counted() -> usize {
        FOLDS_COUNTED.with(std::cell::Cell::get)
    }

    /// Reset that count.
    pub(crate) fn reset_folds_counted() {
        FOLDS_COUNTED.with(|n| n.set(0));
        FACTS_COUNTED.with(|n| n.set(0));
        SCANS_COUNTED.with(|n| n.set(0));
        VISITS_COUNTED.with(|n| n.set(0));
        BUILDS_COUNTED.with(|n| n.set(0));
        CHAINS_COUNTED.with(|n| n.set(0));
        TRAIL_WRITES_COUNTED.with(|n| n.set(0));
        WORDS_COUNTED.with(|n| n.set(0));
    }

    /// The count of claims whose words a link lookup rendered, for a case.
    pub(crate) fn words_counted() -> usize {
        WORDS_COUNTED.with(std::cell::Cell::get)
    }

    /// Note one claim's words rendered.
    pub(super) fn note_words() {
        WORDS_COUNTED.with(|n| n.set(n.get() + 1));
    }

    /// The count of entities, field maps and scans a read built on this thread,
    /// for a case: what a read returns is built, and nothing else should be.
    pub(crate) fn builds_counted() -> usize {
        BUILDS_COUNTED.with(std::cell::Cell::get)
    }

    /// Note one thing built.
    pub(super) fn note_build() {
        BUILDS_COUNTED.with(|n| n.set(n.get() + 1));
    }

    /// The count of claim chains a read built on this thread, for a case.
    pub(crate) fn chains_counted() -> usize {
        CHAINS_COUNTED.with(std::cell::Cell::get)
    }

    /// The count of key writes a read built on this thread, for a case.
    pub(crate) fn trail_writes_counted() -> usize {
        TRAIL_WRITES_COUNTED.with(std::cell::Cell::get)
    }

    /// Note the build of one claim's chain.
    pub(super) fn note_chain() {
        CHAINS_COUNTED.with(|n| n.set(n.get() + 1));
    }

    /// Note the build of one key write.
    pub(super) fn note_trail_write() {
        TRAIL_WRITES_COUNTED.with(|n| n.set(n.get() + 1));
    }

    pub(crate) fn facts_counted() -> usize {
        FACTS_COUNTED.with(std::cell::Cell::get)
    }

    /// The count of things a read built a scan of on this thread, for a case.
    pub(crate) fn scans_counted() -> usize {
        SCANS_COUNTED.with(std::cell::Cell::get)
    }

    /// The count of things a browse looked at on this thread, for a case.
    pub(crate) fn visits_counted() -> usize {
        VISITS_COUNTED.with(std::cell::Cell::get)
    }

    /// Note a scan of one thing.
    pub(super) fn note_scan() {
        SCANS_COUNTED.with(|n| n.set(n.get() + 1));
    }

    /// Note one thing looked at by a browse.
    pub(super) fn note_visit() {
        VISITS_COUNTED.with(|n| n.set(n.get() + 1));
    }

    /// Note one thing folded.
    pub(super) fn note_fold() {
        FOLDS_COUNTED.with(|n| n.set(n.get() + 1));
    }

    /// Note one claim read.
    pub(super) fn note_fact() {
        FACTS_COUNTED.with(|n| n.set(n.get() + 1));
    }
}
