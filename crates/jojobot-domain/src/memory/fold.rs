//! The one fold of a record's writes into what a thing holds, and the retraction and merge accounts over it.

use super::*;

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

/// Fold one key's active writes in ordinal order. Its raw holder supplies
/// stored links (rule 646). Its value's source supplies age and, for Newest,
/// backing. A counter can take its age from a different write than its link.
///
/// A live clear of the holding claim removes the value without reviving an
/// older write. A clear from another claim leaves a newest-wins value in place.
/// A stored removal predates that distinction and removes any holder (rule
/// 677). An empty string can still be a value on a list or view declaration.
pub(crate) fn fold_key<'a, Row: Copy, Id: Eq + 'a>(
    key: &str,
    declared: &[types::DeclaredType],
    writes: impl Iterator<Item = (Row, &'a Id, Option<&'a str>, bool)>,
) -> (Option<(String, Row)>, Option<Row>) {
    use types::Fold::{Describes, Newest};
    let mode = types::fold_of(key, declared);
    // Reserved markers describe the record or the log, such as the address a
    // retraction takes back. A key declared Describes is also a record label.
    // Keep both on their records and out of the thing's fields.
    let projects = !reserved_key(key) && mode != Describes;
    let mut value = None;
    let mut holder = None;
    let mut total = Total::default();
    for (row, record, raw, removed) in writes {
        if raw.is_some() {
            holder = Some((row, record));
        } else if removed || holder.is_some_and(|(_, id)| id == record) {
            holder = None;
        }
        if !projects {
            continue;
        }
        // A blank or stored removal clears the key. An ordinary clear on
        // a newest-wins key only withdraws its own claim's write.
        if let Some(text) = raw.filter(|text| types::held_value(key, text, declared)) {
            if mode == Newest {
                value = Some((text, row, record));
            } else if let Some(sum) = total.plus(text) {
                total = sum;
                value = Some((text, row, record));
            } else {
                // Keep the first raw value until a number arrives. Omitting
                // the key would hide the malformed data from the typed read.
                value.get_or_insert((text, row, record));
            }
        } else if mode != Newest
            || raw.is_some()
            || removed
            || value.is_some_and(|(_, _, id)| id == record)
        {
            value = None;
            // A clear ends the running total. A later write starts a new one.
            total = Total::default();
        }
    }
    let value = value.map(|(text, row, _)| {
        let text = if matches!(total, Total::Empty) {
            text.to_owned()
        } else {
            total.render()
        };
        (text, row)
    });
    (value, holder.map(|(row, _)| row))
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
/// two sentences rather than one refusal.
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
/// **Two rows rather than one, and this is what an append-only log looks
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
