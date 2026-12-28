//! The one fold of a record's writes into what a thing holds, and the retraction and merge accounts over it.

use super::*;

/// **One write of one key on one thing, as the fold reads the substrate.**
///
/// [`FieldWrite`] is the same row served to a caller who asked for ONE key's
/// history, so it carries the key implicitly and carries the record's address
/// for a reader who wants to go and look. This one is thing-wide: it names its
/// key, and it carries the two things the fold decides on — where the write
/// sits in that key's order, and whether the record it arrived in still counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyWrite {
    /// The key this write was made under.
    pub key: String,
    /// Its place in the order of writes of THIS key on THIS thing, from one —
    /// what makes one of them the newest.
    pub ordinal: u64,
    /// What the write put there; `None` says it took the key off.
    pub value: Option<String>,
    /// **The key left the thing with this write, whichever claim held it**: a
    /// stored clear from before a clear by a claim that did not hold the key was
    /// refused (rule 677). It is no blank, because a blank is a value on a list
    /// and on a view declaration key. `value` is `None` when this is true.
    pub removed: bool,
    /// The record that carried it, local to the thing — what lets a write about
    /// to change that record's standing be found ([`stood_after`]).
    pub fact: FactId,
    /// The status of the record that carried it.
    pub status: FactStatus,
    /// **Who backs the record that carried it.** A value the user stated and a
    /// value an assistant worked out are different answers, and a fold that
    /// dropped this handed both back identically.
    pub provenance: Provenance,
    /// **How sure anyone was of that record**, the other axis. Both travel with
    /// the write because the write is what a folded value comes from.
    pub standing: Standing,
    /// **The note that record carries beside the claim**, if it carries one.
    ///
    /// A folded value is one sentence out of a record, and the record may say
    /// why: that a date was approximated, what a number counts, what the
    /// operator hedged. **The caveat travels with the value or it sits one hop
    /// away with nothing pointing at it** — and the read a person looks at is
    /// the one that would be missing it.
    pub note: Option<String>,
    /// **The app that wrote the record that carried it**, when one did.
    pub recorded_by: Option<crate::app::AppStamp>,
    /// **Who made this write**, read off the claim write that carried it
    /// ([`write_origin::written_by`]). `None` for a write an older build appended.
    pub writer: Option<crate::actor::Actor>,
    /// **The run that made this write**, and not the claim's first run.
    pub run: Option<String>,
    /// **When the store took this write in.** Stamped by the store at the
    /// append, never by a caller, and the one moment no caller can set or
    /// backdate: what the fold reads to say how old a held value is.
    ///
    /// **`None` is a write from before the store stamped its writes, and it
    /// stays `None`**: filling it in would claim jojobot learned something at a
    /// moment nobody observed. A value held by such a write has no age.
    pub written_at: Option<jiff::Timestamp>,
}

/// **Where a folded value came from, and who stands behind it.**
///
/// A value arrives as a string, and a string is all it carries on its own: a
/// value the user stated this morning and one an assistant guessed two years
/// ago read identically. **Under the default fold exactly one write wins**, so
/// the honest answer is that one claim's own certainty — its address, who backs
/// it, and how sure anyone was.
///
/// **Nothing here is a score and nothing is combined.** A key whose writes are
/// summed has no single winning write, so it has no backing to report and does
/// not appear: a number derived from several claims with different backings
/// would be a confidence somebody invented.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldBacking {
    /// The record whose write is the value being read.
    pub fact: FactId,
    /// Who backs that record.
    pub provenance: Provenance,
    /// How sure anyone was of it.
    pub standing: Standing,
    /// **What that record says beside the claim**, if anything.
    ///
    /// **Absent rather than empty**: a record nobody wrote a note on is not a
    /// record carrying a note that says nothing, and a reader that met an empty
    /// string would have to guess which.
    pub note: Option<String>,
    /// **The app that wrote that record**, when one did, so a reader tells "the
    /// app recorded this value" from "a bot said so". Absent for every record
    /// no app wrote.
    pub recorded_by: Option<crate::app::AppStamp>,
}

/// **Which write each folded value came from**, over the same rows and by the
/// same rule [`folded_fields`] uses.
///
/// One function of the writes, so the value and its backing cannot come to
/// disagree about which write won. **A summing key is absent rather than
/// guessed at** — see [`FieldBacking`].
pub fn folded_backing(
    writes: &[KeyWrite],
    declared: &[types::DeclaredType],
) -> BTreeMap<String, FieldBacking> {
    let mut standing: Vec<&KeyWrite> = writes
        .iter()
        .filter(|w| w.status == FactStatus::Active && !reserved_key(&w.key))
        .collect();
    standing.sort_by(|a, b| a.key.cmp(&b.key).then(a.ordinal.cmp(&b.ordinal)));
    let mut backing = BTreeMap::new();
    for write in standing {
        if types::fold_of(&write.key, declared) != types::Fold::Newest {
            backing.remove(&write.key);
            continue;
        }
        match types::held_value(write, declared) {
            // A clear is a write, and so is a blank: each takes the backing off
            // with the value when it comes from the claim that backs the key, as
            // the fold takes the key off. From any other claim it withdraws that
            // claim's write only, and the key stays backed.
            None => {
                let effect = key_effect(write);
                let held = backing
                    .get(&write.key)
                    .map(|held: &FieldBacking| &held.fact);
                if holder_after(held, &write.fact, effect).is_none() {
                    backing.remove(&write.key);
                }
            }
            Some(_) => {
                let held = backing
                    .get(&write.key)
                    .map(|held: &FieldBacking| &held.fact);
                if holder_after(held, &write.fact, KeyEffect::Sets).is_some() {
                    backing.insert(
                        write.key.clone(),
                        FieldBacking {
                            recorded_by: write.recorded_by.clone(),
                            fact: write.fact.clone(),
                            provenance: write.provenance,
                            standing: write.standing,
                            note: write.note.clone(),
                        },
                    );
                }
            }
        }
    }
    backing
}

/// **How old what a thing holds is.** The moment the store took in its newest
/// write of any kind, and for each key the moment of the write holding its value
/// now. A recall reads the first as the day the object was last learned about
/// and prints a key's own day only where it differs.
///
/// **Absence is the answer where no moment was observed.** A store that stamps
/// nothing, a write from before writes were stamped and a thing nobody has
/// written all give nothing here, and a reader must not turn that into a day.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FieldAges {
    /// The newest moment any write on the thing was taken in: its fields, its
    /// records of any status, and its own row.
    pub newest: Option<jiff::Timestamp>,
    /// For each held key, the moment of the write holding its value. A key
    /// whose holding write carries no moment is absent.
    pub keys: BTreeMap<String, jiff::Timestamp>,
}

/// **What a write does to the claim holding a newest-wins key.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEffect {
    /// A write of a value: the writer holds the key.
    Sets,
    /// A clear, an event about the writer's own write: the key leaves the thing
    /// only when the writer is the one holding it.
    Clears,
    /// A blank, and a stored removal (rule 677): the key leaves the thing
    /// whichever claim held it.
    Removes,
}

/// **Who holds a newest-wins key after one write, given who held it before.**
///
/// The one decision the fold of the fields, the backing and the link walk each
/// take a holder from, so the three cannot disagree about which claim a key
/// comes from (rule 498).
pub fn holder_after<T: PartialEq>(held: Option<T>, writer: T, effect: KeyEffect) -> Option<T> {
    match effect {
        KeyEffect::Sets => Some(writer),
        KeyEffect::Clears => held.filter(|held| *held != writer),
        KeyEffect::Removes => None,
    }
}

/// What a write that holds no value does to the holder of its key: a stored
/// removal and a blank take the key off whichever claim held it, and a clear
/// does so only for the claim holding it.
pub(super) fn key_effect(write: &KeyWrite) -> KeyEffect {
    if write.value.is_none() && !write.removed {
        KeyEffect::Clears
    } else {
        KeyEffect::Removes
    }
}

/// **A thing's fields: the newest write of each key on it.**
///
/// What a thing IS gets written down a piece at a time — one sitting records
/// what it weighs, another records when it arrives — so the question "does this
/// carry the keys of a type" is asked of the thing and never of one record. Ask
/// it of a record and a thing described over two sittings answers nothing,
/// which is how most things get written down.
///
/// **It folds the writes and not the records, because those two orders
/// disagree.** A record projects its own fields from the newest write each of
/// its keys made, which throws away both when that write happened relative to
/// another record's and the fact that a key was ever taken off. So a key living
/// on two records, whose OLDER record is edited afterwards, folds to the value
/// the edit replaced — and a key cleared on the newest record comes back from
/// an older one. The substrate resolves the same key by its own per-(thing,
/// key) order; there is one right answer and this is where it is read.
///
/// **A clear is a write.** `None` takes the key off the thing when it is the
/// newest write of that key, and it stops doing so the moment somebody writes
/// the key again.
///
/// **Only writes carried by [`FactStatus::Active`] records fold.** A record
/// that was taken back or moved past is not what the thing is now, and a thing
/// that fitted a type on the strength of a retracted claim would be conforming
/// because of something nobody stands behind — so such a write is passed over
/// entirely, and the newest write that still counts wins the key.
///
/// **A key jojobot writes itself never folds** ([`reserved_key`]). What a thing
/// IS is what somebody said about it, and the marker is machinery: it says one
/// record takes another back, which is a fact about the rail and not a property
/// of the thing. Folded in, it would read out as the thing's one property — an
/// agent told a thing IS a fact address, a page rendering it under what the
/// thing is, an index posting for it. The record keeps it, which is where
/// [`Fact::is_retraction`] reads it. **Excluded here rather than at the callers
/// because this is the one fold**, so a second reserved key is out of the dense
/// row the day it is named.
pub fn folded_fields(
    writes: &[KeyWrite],
    declared: &[types::DeclaredType],
) -> BTreeMap<String, String> {
    fold(writes, declared).0
}

/// **When the store took in the write that holds each key's value now.**
///
/// The same fold as [`folded_fields`], read for its other output, so what a key
/// holds and how old it is cannot come from two passes that disagree. A counter
/// is held by its newest write. **A key whose holding write was never stamped
/// is not here**, and neither is a key the fold does not hold: absence is the
/// honest answer where no moment was observed.
pub fn folded_ages(
    writes: &[KeyWrite],
    declared: &[types::DeclaredType],
) -> BTreeMap<String, jiff::Timestamp> {
    fold(writes, declared)
        .1
        .into_iter()
        .filter_map(|(key, moment)| moment.map(|moment| (key, moment)))
        .collect()
}
/// **What each key holds and when its holding write was taken in**, from the one
/// fold, so a held value and its age come out of one pass and cannot disagree. A
/// key whose holding write was never stamped has `None`.
pub fn folded_fields_with_ages(
    writes: &[KeyWrite],
    declared: &[types::DeclaredType],
) -> (
    BTreeMap<String, String>,
    BTreeMap<String, Option<jiff::Timestamp>>,
) {
    fold(writes, declared)
}
/// The one fold: each held key's value, and the moment of the write holding it.
pub(super) fn fold(
    writes: &[KeyWrite],
    declared: &[types::DeclaredType],
) -> (
    BTreeMap<String, String>,
    BTreeMap<String, Option<jiff::Timestamp>>,
) {
    let mut standing: Vec<&KeyWrite> = writes
        .iter()
        .filter(|w| w.status == FactStatus::Active && !reserved_key(&w.key))
        .collect();
    // Ordered here rather than trusted from the caller: the order is what the
    // answer IS, and a store that handed its rows over in another one would be
    // deciding the fold with its query plan.
    standing.sort_by(|a, b| a.key.cmp(&b.key).then(a.ordinal.cmp(&b.ordinal)));
    let mut folded = BTreeMap::new();
    let mut moments: BTreeMap<String, Option<jiff::Timestamp>> = BTreeMap::new();
    // A counter's running total, kept beside the row because the row holds text
    // and a total has to keep adding. It is dropped with the key, so a clear
    // ends the total the same way it ends the value.
    let mut totals: BTreeMap<&str, Total> = BTreeMap::new();
    // **The claim whose write holds each newest-wins key.** A clear is an event
    // about one claim's write, decided at its own place in the order: when the
    // claim is the one holding the key, the key leaves the thing and an older
    // write does not return; otherwise only that claim's write is withdrawn and
    // the thing keeps its value.
    let mut holders: BTreeMap<&str, &FactId> = BTreeMap::new();
    for write in standing {
        let Some(value) = types::held_value(write, declared) else {
            // Only a clear is an event about its claim's write. A blank is a write
            // of its own, the newest word on the key, and takes the key off.
            if types::fold_of(&write.key, declared) == types::Fold::Newest {
                let effect = key_effect(write);
                let held = holders.get(write.key.as_str()).copied();
                if holder_after(held, &write.fact, effect).is_some() {
                    continue;
                }
            }
            holders.remove(write.key.as_str());
            folded.remove(&write.key);
            moments.remove(&write.key);
            totals.remove(write.key.as_str());
            continue;
        };
        match types::fold_of(&write.key, declared) {
            types::Fold::Newest => {
                let held = holders.get(write.key.as_str()).copied();
                if let Some(holder) = holder_after(held, &write.fact, KeyEffect::Sets) {
                    holders.insert(write.key.as_str(), holder);
                }
                folded.insert(write.key.clone(), value.clone());
                moments.insert(write.key.clone(), write.written_at);
                continue;
            }
            // **A label on one record is not a property of the thing.** The
            // record keeps the key, and a read of the record still sees it; the
            // thing's fields never do. This is the one fold, so nothing else
            // needs to know.
            types::Fold::Describes => continue,
            types::Fold::Sum => {}
        }
        match totals
            .get(write.key.as_str())
            .copied()
            .unwrap_or_default()
            .plus(value)
        {
            Some(total) => {
                totals.insert(&write.key, total);
                folded.insert(write.key.clone(), total.render());
                moments.insert(write.key.clone(), write.written_at);
            }
            // **A write that is no number adds nothing, and the key still
            // arrives.** The messy record is the truth and the typed path
            // reports it rather than refusing over it — the same posture
            // [`types::Compare::holds_between`] takes when it is asked to
            // compare a value that will not parse. Hiding the key instead would
            // read as one nobody ever wrote.
            None => {
                if !folded.contains_key(&write.key) {
                    folded.insert(write.key.clone(), value.clone());
                    moments.insert(write.key.clone(), write.written_at);
                }
            }
        }
    }
    (folded, moments)
}

/// **A counter's running total.**
///
/// Whole numbers add as whole numbers, because that is what a counter counts
/// and a float sum shows a caller rounding they never wrote. The moment a value
/// arrives that is not whole the total becomes fractional and stays there.
#[derive(Debug, Clone, Copy, Default)]
pub(super) enum Total {
    #[default]
    Empty,
    Whole(i128),
    Fractional(f64),
}

impl Total {
    /// This total with one more value added, or nothing when the value is no
    /// number at all.
    fn plus(self, value: &str) -> Option<Total> {
        let value = value.trim();
        let held = match self {
            Total::Empty => Total::Whole(0),
            held => held,
        };
        match (held, value.parse::<i64>()) {
            (Total::Whole(running), Ok(added)) => Some(Total::Whole(running + i128::from(added))),
            _ => {
                let running = match held {
                    Total::Fractional(running) => running,
                    Total::Whole(running) => running as f64,
                    Total::Empty => 0.0,
                };
                value
                    .parse::<f64>()
                    .ok()
                    .map(|added| Total::Fractional(running + added))
            }
        }
    }

    /// What the folded row holds.
    fn render(self) -> String {
        match self {
            Total::Empty => "0".to_string(),
            Total::Whole(running) => running.to_string(),
            Total::Fractional(running) => running.to_string(),
        }
    }
}

/// **Whether this row can be taken back, and why not when it cannot.**
///
/// Two different mistakes with two different ways out, which is why they are
/// two sentences rather than one refusal. It lives in the domain because both
/// adapters call it: a rule enforced in one store and not the other is a rule
/// that holds until somebody switches stores.
///
/// **One-way is enforced here rather than intended elsewhere.** Nothing takes
/// a row out of [`FactStatus::Archived`] — not this verb, which refuses a
/// second pass, and not an ordinary edit, which refuses an archived row
/// outright. A rule that only lives in a tool description is a rule until the
/// first caller who did not read it.
pub fn check_retractable(fact: &Fact) -> Result<(), MemoryError> {
    // **Its own variant, because it is not the same refusal.** The other two
    // say the act cannot be performed on this row; this one says it has been
    // — archived already, whether by this verb or by an ordinary edit that
    // marked it so — and the caller is asking for a state jojobot is already
    // holding.
    if fact.status == FactStatus::Archived {
        let attempted = fact.address();
        let say = format!(
            "'{attempted}' is already archived: the claim jojobot holds is the one you asked for, \
             and there was nothing left to write. Archiving is one-way, so nothing takes a claim \
             back out of it. If that was itself a mistake, capture what is so now as a new claim"
        );
        return Err(decline("AlreadyRetracted", attempted, say).into());
    }
    if fact.is_retraction() {
        let attempted = fact.address();
        let say = format!(
            "'{attempted}' cannot be retracted: it is itself a retraction, the last word on what it \
             takes back. If the retraction was a mistake, capture what is so now as a new record"
        );
        return Err(decline("NotRetractable", attempted, say).into());
    }
    Ok(())
}

/// The record a retraction leaves behind: **a dated record of its own**, homed
/// with the record it takes back and naming it by address.
///
/// **Two rows rather than one, and this is what an append-only substrate looks
/// like in miniature.** The reason is not written into the row being retracted,
/// because that row is what somebody wrote and a later act does not get to
/// rewrite it. Taking something back is itself a thing that happened, on a day,
/// so it is recorded the way everything else that happened is. The two then
/// read as one story: the retracted row is marked, and the row beside it says
/// why.
///
/// Inference, like any other claim jojobot did not hear from the user
/// directly. The retraction is a real act either way — what is a hypothesis is
/// the REASON, and defaulting a reason to testimony would bless the retracting
/// agent's own account of itself.
///
/// **The reason is optional**, and when it is absent the record says that
/// rather than inventing one. A row still needs content, so there is a
/// sentence here either way; this one states only the act and the absence,
/// which is the whole of what jojobot knows when nobody said why.
pub fn retraction_of(
    target: &Fact,
    reason: Option<&str>,
    date: Date,
) -> Result<NewFact, MemoryError> {
    check_retractable(target)?;
    let reason = reason.map(str::trim).filter(|r| !r.is_empty());
    if let Some(reason) = reason {
        validate_content(reason)?;
    }
    let content = match reason {
        Some(reason) => normalize_content(reason),
        None => "retracted; no reason was given".to_string(),
    };
    Ok(NewFact {
        // **The link is written here, by jojobot, and never by a caller** — a
        // retraction that pointed wherever its author said would be a way to
        // mark somebody else's record taken back. That is why the key is
        // reserved; see [`reserved_key`].
        //
        // **No separate existence screen runs on this value, and none is
        // missing.** `target` is the record `retract`'s own caller read
        // successfully, in the transaction that is about to write this
        // account beside it — `target.address()` names a row that
        // demonstrably exists at the moment this call is made. A screen here
        // would check a value nothing between the read and this write can
        // change.
        fields: [(RETRACTS.to_string(), target.address().to_string())]
            .into_iter()
            .collect(),
        ..NewFact::about(target.subject.clone(), content, date)
    })
}

/// **The dated account a merge writes on the survivor.**
///
/// Built here rather than in each store, exactly as [`retraction_of`] is, so
/// the two stores cannot come to disagree about what the record of a fold looks
/// like.
pub fn merge_account(
    folded: &EntityId,
    survivor: &EntityId,
    reason: Option<&str>,
    date: Date,
) -> Result<NewFact, MemoryError> {
    let reason = reason.map(str::trim).filter(|r| !r.is_empty());
    if let Some(reason) = reason {
        validate_content(reason)?;
    }
    let content = match reason {
        Some(reason) => normalize_content(reason),
        None => format!("folded {folded} into this thing; no reason was given"),
    };
    Ok(NewFact {
        // Written by jojobot and never by a caller — see [`reserved_key`].
        //
        // **No separate existence screen runs on this value, and none is
        // missing.** `merge`'s own caller has already matched both `folded`
        // and `survivor` against the live entity index, by identity, in the
        // same transaction this account is about to land in — this is not a
        // handle resolved or transformed since, it is the exact value just
        // checked. A screen here would check a value nothing between that
        // check and this write can change.
        // **It says what jojobot did, so it takes no slot** under a record
        // ceiling (see [`capacity::ENGINE_RECORD`]): the records that arrive are
        // the only ones a merge adds that a writer chose.
        fields: [
            (MERGED_FROM.to_string(), folded.to_string()),
            (capacity::ENGINE_RECORD.to_string(), "merge".to_string()),
        ]
        .into_iter()
        .collect(),
        ..NewFact::about(survivor.clone(), content, date)
    })
}
