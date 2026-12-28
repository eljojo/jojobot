use super::*;

/// **One write of one key on one thing — the substrate a field read projects
/// from.**
///
/// A key is written a piece at a time: every capture carrying it and every edit
/// reaching it is a write of its own, kept. The current value of the key is the
/// newest of them, which is what an ordinary read answers with; the writes
/// themselves are what a history answers with, and how many there are
/// is the answer to "how many times".
///
/// **The address is the thing and the key**, never the record's id. A hundred
/// sittings that each record one donut are a hundred records, so a history
/// hanging off a record's id would be a hundred histories of length one and
/// could count nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldWrite {
    /// **When the store took this write in**, when it stamped one.
    pub written_at: Option<jiff::Timestamp>,
    /// **What this write put there, and `None` says it took the key off.**
    ///
    /// A clear is a write like any other: nothing is removed from the
    /// substrate, so the key stops being current while the writes that put it
    /// there stay readable.
    pub value: Option<String>,
    /// The record that carried the write — its address, so a reader can go and
    /// read what else that sitting said.
    pub fact: FactAddress,
    /// **The day the record this write arrived in was made** — see
    /// [`Fact::recorded_at`].
    pub recorded_at: Date,
    /// That record's status. A write inside a record that is now archived
    /// still happened, so it is reported rather than dropped — and reported
    /// as archived, so a count can leave it out.
    pub status: FactStatus,
    /// **Who backs the record it came from**, so a reader of a key's history
    /// can tell a value somebody stated from one somebody guessed.
    pub provenance: Provenance,
    /// **How sure anyone was of that record.**
    pub standing: Standing,
    /// **The note that record carries**, if it carries one.
    pub note: Option<String>,
    /// **The app that wrote that record**, if one did.
    pub recorded_by: Option<crate::app::AppStamp>,
    /// **Who made this write**, read off the claim write that carried it. `None`
    /// for a write an older build appended.
    pub writer: Option<crate::actor::Actor>,
    /// **The run that made this write**, which is not the claim's first run once
    /// the claim was edited. `None` as `writer` is.
    pub run: Option<String>,
}

/// **Every write on a thing, at once**: what the cases compare two memories by.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyTrails {
    /// The history of every key any write on the thing ever named.
    pub history: BTreeMap<String, Vec<FieldWrite>>,
    /// The keys each claim keeps off the thing, by its label. One that keeps none off has no entry.
    pub kept_off: BTreeMap<FactId, std::collections::BTreeSet<String>>,
    /// Every write of a key that stays on its claim, oldest first within a key.
    pub record_writes: Vec<RecordFieldWrite>,
}

/// One write of a key that stays on the claim that carried it.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordFieldWrite {
    pub fact: FactId,
    pub key: String,
    /// Its place among the writes of this key on this thing, from one.
    pub ordinal: u64,
    /// What the write put there; `None` says it took the key off.
    pub value: Option<String>,
    pub written_at: Option<jiff::Timestamp>,
}
