//! The classes of a write, and the guard on what a write leaves standing.

use super::*;

/// **Which bag a write of a key was made under**, stored with the write.
///
/// A record carries two bags: its own fields, and what it sets on its thing. The
/// class is the fact that lasts about a write, and whether the write reaches the
/// thing is a reading of it ([`reaches_the_thing`]). `Legacy` is every write made
/// before the class was kept: it was an own field, and it reached.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
pub enum WriteClass {
    /// Written before the class was kept.
    Legacy,
    /// Written as one of the record's own fields.
    Own,
    /// Written as a setting on the record's thing.
    Sets,
    /// **Written as one of the record's own fields after own fields stopped
    /// reaching their thing.** `Own` is the same key written while they still
    /// did, and keeps reaching: a thing holds what it held before the change.
    Stays,
}

impl WriteClass {
    /// **The spelling the store keeps.** Nothing outside this process declares
    /// it, so one test pins the three tokens by literal.
    pub fn as_token(self) -> &'static str {
        match self {
            WriteClass::Legacy => "legacy",
            WriteClass::Own => "own",
            WriteClass::Sets => "sets",
            WriteClass::Stays => "stays",
        }
    }

    /// The class a stored token names. An unknown token reads as `Legacy`, the
    /// class every write had before one was kept, so a row this build cannot
    /// read still reaches its thing as it always did.
    pub fn from_token(token: &str) -> WriteClass {
        match token {
            "own" => WriteClass::Own,
            "sets" => WriteClass::Sets,
            "stays" => WriteClass::Stays,
            _ => WriteClass::Legacy,
        }
    }
}
/// **Whether a write of this class reaches its thing.** The one reading the fold,
/// the history of a key and the backing of a value all go through, in every store
/// and in the fake. A key written as an own field after own fields stopped
/// reaching ([`WriteClass::Stays`]) stays on its record; every other class
/// reaches, so a row written before that change reads as it always did.
pub fn reaches_the_thing(class: WriteClass) -> bool {
    match class {
        WriteClass::Legacy | WriteClass::Own | WriteClass::Sets => true,
        WriteClass::Stays => false,
    }
}

/// **The class each key of a write is written under**, and the refusal when a
/// key would change bag.
///
/// `held` is the class of each key the record holds NOW: a key whose newest write
/// took it off is not held. A key named under `fields` keeps the class it is held
/// under (a legacy key stays legacy, so correcting an old claim still corrects the
/// thing) and is a new own field when new: [`WriteClass::Stays`] once own fields
/// have stopped reaching their thing (`own_fields_stay`), [`WriteClass::Own`]
/// before. A key named in `sets` is `Sets` when new, when already `Sets`, and when
/// it was an own field: that one MOVES to the setting bag in the same write.
/// A setting named as an own field is [`MemoryError::KeyInOtherBag`], which names
/// the route. A clear keeps
/// the class of the key it clears, so `clear_fields` takes a key off whichever
/// bag holds it.
///
/// **A key jojobot computed is in `derived`, and it reaches its thing.** The
/// check-in schedule, a due day and a role's lease are jojobot's own arithmetic
/// on the thing, not a caller's words on a record. Such a key is `Sets`, except
/// where the record already holds it as a key that reaches (`Legacy` or `Own`),
/// which it keeps, so a patch to an old record never meets the refusal.
///
/// **A describing key cannot be set on a thing**: a label on one record is never a
/// property of the thing, so naming one in `sets` is refused by name.
pub fn classes_for_write(
    held: &BTreeMap<String, WriteClass>,
    written: &BTreeMap<String, String>,
    sets: &std::collections::BTreeSet<String>,
    derived: &std::collections::BTreeSet<String>,
    cleared: &[String],
    declared: &[types::DeclaredType],
    own_fields_stay: bool,
) -> Result<BTreeMap<String, WriteClass>, MemoryError> {
    let mut classes = BTreeMap::new();
    for key in sets {
        let key = key.trim();
        if !written.keys().any(|k| k.trim() == key) {
            return Err(MemoryError::InvalidFact(format!(
                "'{key}' is named as a setting but carries no value: a setting is a key with a \
                 value, and a key is taken off with clear_fields"
            )));
        }
        if types::fold_of(key, declared) == types::Fold::Describes {
            return Err(MemoryError::InvalidFact(format!(
                "'{key}' describes the record that carries it and is never a property of its \
                 thing, so it cannot be set on the thing. Write it as one of the record's own \
                 fields"
            )));
        }
    }
    let new_own_field = if own_fields_stay {
        WriteClass::Stays
    } else {
        WriteClass::Own
    };
    for key in written.keys() {
        let key = key.trim();
        let names_as_setting = sets.iter().any(|s| s.trim() == key);
        let computed = derived.iter().any(|d| d.trim() == key);
        let class = match (held.get(key), names_as_setting) {
            _ if computed => match held.get(key) {
                Some(kept @ (WriteClass::Legacy | WriteClass::Own)) => *kept,
                _ => WriteClass::Sets,
            },
            (None, true) | (Some(WriteClass::Sets), true) => WriteClass::Sets,
            (None, false) => new_own_field,
            (Some(WriteClass::Legacy), false) => WriteClass::Legacy,
            (Some(WriteClass::Own), false) => WriteClass::Own,
            (Some(WriteClass::Stays), false) => WriteClass::Stays,
            // A key jojobot computes is the thing's own state, so a caller's edit of it
            // on the record that holds it goes on reaching the thing.
            (Some(WriteClass::Sets), false) if crate::attention::COMPUTED_KEYS.contains(&key) => {
                WriteClass::Sets
            }
            (Some(WriteClass::Sets), false) => {
                return Err(MemoryError::KeyInOtherBag {
                    key: key.to_string(),
                    held: "a setting on the thing",
                    named: "one of the record's own fields",
                });
            }
            // **An own field named as a setting MOVES to the setting bag in this
            // write.** It is the same key on the same record with the value the
            // caller sent, and from this write the thing holds it. The other way
            // is still two calls (a clear, then a write), because a setting made
            // an own field would take a key off the thing without anybody saying
            // so.
            (Some(WriteClass::Legacy | WriteClass::Own | WriteClass::Stays), true) => {
                WriteClass::Sets
            }
        };
        classes.insert(key.to_string(), class);
    }
    for key in cleared {
        let key = key.trim();
        if let Some(class) = held.get(key) {
            classes.entry(key.to_string()).or_insert(*class);
        }
    }
    Ok(classes)
}

/// **The writes an edit makes on a record's keys**, in the order
/// [`apply_fact_patch`] applies them: a cleared key carries no value, and a set
/// key carries what it puts there.
///
/// It exists so that what the substrate records and what the record reads back
/// are derived from one place. The keys are trimmed here because the patch
/// trims them there, and a substrate holding `" cost"` under a record reading
/// back `cost` is a history nobody can ask for.
///
/// A patch that names no key makes no write. An edit to a claim's content is not
/// a write of a key, and a history that gained an entry every time a sentence
/// was fixed would count sentences.
///
/// **A clear is scoped to the record it addresses**, which is why `carried` —
/// the addressed record's own fields as they read now — is here. Naming a key
/// that record does not carry is a no-op, exactly as [`FactPatch::clear_fields`]
/// says: the patch describes the record, and the record already does not carry
/// it. Writing the clear anyway would take the key off the THING, because a
/// clear is the newest write of its key — a loss no surface the caller sees
/// would report, since the receipt is the addressed record's projection and the
/// record that really holds the key still reads it back.
pub fn writes_of(
    patch: &FactPatch,
    carried: &BTreeMap<String, String>,
) -> Vec<(String, Option<String>)> {
    patch
        .clear_fields
        .iter()
        .map(|key| key.trim().to_string())
        .filter(|key| carried.contains_key(key))
        .map(|key| (key, None))
        .chain(
            patch
                .fields
                .iter()
                .map(|(key, value)| (key.trim().to_string(), Some(value.clone()))),
        )
        .collect()
}

/// **The thing's fields as they will stand once this edit lands** — what
/// [`guard_fit`] weighs the write against.
///
/// Built over the substrate rather than over the records, because that is the
/// only place the answer is: the patch's own writes take the newest ordinals of
/// their keys, so a set replaces the thing's value whichever record held it —
/// and a clear of a key the addressed record carries takes it off the thing when
/// the record is the one holding it, and withdraws only the record's own write
/// when another record holds it. A clear the record does not need writes
/// nothing, so it costs the thing nothing ([`writes_of`]).
///
/// **A status is a write's standing, so an edit that moves the record past
/// re-weighs every key it wrote.** Only writes carried by an active record
/// fold, and the key falls back to the newest write that still counts — which
/// is why this restates the standing of this record's writes rather than only
/// laying the new ones on top.
///
/// `edited` is the record as the patch leaves it: its id says which writes are
/// its, and its status is the standing its writes — old and new — will have.
/// `carried` is that same record as it reads BEFORE the patch, which is what
/// decides whether each clear is a write at all.
pub fn stood_after(
    writes: &[KeyWrite],
    edited: &Fact,
    patch: &FactPatch,
    carried: &BTreeMap<String, String>,
    classes: &BTreeMap<String, WriteClass>,
    declared: &[types::DeclaredType],
) -> BTreeMap<String, String> {
    let mut next: Vec<KeyWrite> = writes
        .iter()
        .map(|write| KeyWrite {
            status: if write.fact == edited.id {
                edited.status
            } else {
                write.status
            },
            ..write.clone()
        })
        .collect();
    // In [`writes_of`]'s order and taking the ordinals an append would take, so
    // the guard cannot judge a result the substrate would not produce.
    for (key, value) in writes_of(patch, carried) {
        if !reaches_the_thing(classes.get(&key).copied().unwrap_or(WriteClass::Own)) {
            continue;
        }
        let ordinal = next
            .iter()
            .filter(|w| w.key == key)
            .map(|w| w.ordinal)
            .max()
            .unwrap_or(0)
            + 1;
        next.push(KeyWrite {
            removed: false,
            key,
            ordinal,
            value,
            fact: edited.id.clone(),
            status: edited.status,
            provenance: edited.provenance,
            standing: edited.standing,
            note: edited.details.clone(),
            recorded_by: edited.app_stamp.clone(),
            writer: None,
            run: None,
            // A write that has not happened has no moment, and the guard that
            // reads this judges values, not ages.
            written_at: None,
        });
    }
    folded_fields(&next, declared)
}

/// **The thing's fields as they will stand once this capture lands** — the
/// capture-side twin of [`stood_after`], and what [`guard_fit`] weighs a new
/// record against.
///
/// A thing's fields are every write on it folded, so a NEW record carrying a
/// key takes that key on the thing exactly as an edit to an old record does.
/// A guard that ran on the edit alone would hold the rule true of one verb
/// while the other walked past it.
///
/// Every key the record carries is a write, taking the next ordinal of its key,
/// which is the ordinal the substrate will give it — a guard judging a result
/// the store would not produce is worse than no guard.
///
/// It reads the declarations for the same reason [`stood_after`] does: how a
/// key folds is declared, so a guard that folded the capture path one way and
/// the edit path another would judge two different things about one store.
pub fn stood_after_capture(
    writes: &[KeyWrite],
    captured: &Fact,
    declared: &[types::DeclaredType],
) -> BTreeMap<String, String> {
    stood_after_record(
        writes,
        &NewRecord {
            id: &captured.id,
            fields: &captured.fields,
            status: captured.status,
            provenance: captured.provenance,
            standing: captured.standing,
            note: captured.details.as_ref(),
            recorded_by: captured.app_stamp.as_ref(),
        },
        declared,
    )
}

/// **The parts of a new record that the write of its keys carries**: what
/// [`stood_after_record`] reads, so a caller that holds no [`Fact`] can ask.
pub struct NewRecord<'a> {
    pub id: &'a FactId,
    pub fields: &'a BTreeMap<String, String>,
    pub status: FactStatus,
    pub provenance: Provenance,
    pub standing: Standing,
    pub note: Option<&'a String>,
    pub recorded_by: Option<&'a crate::app::AppStamp>,
}

/// The fold [`stood_after_capture`] answers, from the parts of the record.
pub fn stood_after_record(
    writes: &[KeyWrite],
    captured: &NewRecord<'_>,
    declared: &[types::DeclaredType],
) -> BTreeMap<String, String> {
    let mut next = writes.to_vec();
    for (key, value) in captured.fields {
        let ordinal = next
            .iter()
            .filter(|w| &w.key == key)
            .map(|w| w.ordinal)
            .max()
            .unwrap_or(0)
            + 1;
        next.push(KeyWrite {
            removed: false,
            key: key.clone(),
            ordinal,
            value: Some(value.clone()),
            fact: captured.id.clone(),
            status: captured.status,
            note: captured.note.cloned(),
            recorded_by: captured.recorded_by.cloned(),
            writer: None,
            run: None,
            provenance: captured.provenance,
            standing: captured.standing,
            written_at: None,
        });
    }
    folded_fields(&next, declared)
}

/// **A write may not drop a thing below its kind's required keys, and may not
/// put in any key that kind declared a value the key does not hold.**
///
/// **Two independent rules, and collapsing them is the mistake this shape
/// exists to avoid.** What a thing must HOLD is the required set — small on
/// purpose, because a required key is a refusal waiting to happen. What a key
/// may CONTAIN is checked every time the key is written, required or optional,
/// because an optional key is welcome rather than unchecked.
///
/// **Both are the KIND's, and a type a caller declared is neither.** A type's
/// keys are the vocabulary a reader asks with; they hold no write to anything.
/// The one thing a type can hold a write to is its `must`, judged by
/// [`must::guard_must`] and not here.
///
/// Strict is a **floor, not a ceiling**: what a kind requires has to survive,
/// and anything else a caller wants to say is welcome. Adding a key is never
/// refused, including a key nothing mentions, and a record that answers no
/// declaration at all is a first-class record.
///
/// **It reads the RESULT, never the change** — the thing's fields as they will
/// stand once the write lands, against the thing's fields as they stand now. A
/// check on the change itself builds a wedge: a thing already missing a key
/// would have every repair to it measured against a rule it already breaks, and
/// the record could never be fixed. Reading the result means **a thing that
/// fits nothing has nothing to protect**, so nothing is refused and it stays
/// repairable.
///
/// **The thing's own KIND governs, and nothing else does.** The guard is asked
/// about one declaration — the one named by the token in front of the thing's
/// handle — so what may be taken off a `pet:` is what the kind `pet` names.
/// **A declared type's keys govern no write.** A type is the vocabulary a caller asks
/// WITH: it says which things answer a shape, and answering a shape is not the
/// same act as being held to one. Governing by resemblance would make any thing
/// that structurally completes any declaration in the store subject to it, with
/// nothing offered and nothing confirmed — a thing on which somebody wrote a
/// kind's five keys would be governed by a kind it is not.
///
/// **A kind that names no keys governs nothing**, and most shipped kinds name
/// none. The loop kind names two required keys, so what this refuses is a write
/// that would take `name` or `last_check_in` off a rhythm. The floor of a kind
/// that names nothing is empty rather than absent: it fills when that kind
/// carries keys.
///
/// **A key is lost three ways, and this refuses two of them.** Taking the key
/// off is one. Putting a value in it that the key does not hold is the other,
/// because holding a key badly is not holding it — so a thing whose venue slot
/// has a pet in it has stopped being a stay just as surely as one with no venue
/// slot. Both fall out of the one definition of the floor
/// ([`types::Match::meets_the_floor`]) rather than being two rules that could
/// come to disagree.
///
/// **The third is a retraction, and it is served on purpose.** Taking a record
/// back is one-way and deliberate, and it says the record should never have
/// been written; a store that refused one because a type would lose a key would
/// make a claim somebody wants taken back impossible to take back. Guard the
/// ordinary writes, never the deliberate ones.
///
/// The refusal names the type and the key, because those are what a caller
/// needs to decide what to do; the value refusal also names what the key wanted
/// and what was sent, since a caller looking at a well-formed handle cannot
/// otherwise see what is wrong with it.
pub fn guard_fit_resolved(
    kind: &str,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    declared: &[types::DeclaredType],
    resolved: &BTreeMap<EntityId, EntityId>,
    open_entries: &[String],
) -> Result<(), MemoryError> {
    // **The prefix as written, never the parsed kind.** A handle whose kind the
    // set never loaded still names one, and a guard that went quiet on an
    // unseeded process would stop refusing rather than say it could not tell.
    for declaration in declared.iter().filter(|d| d.name == kind) {
        // **① What a key HOLDS is checked whenever the key is SET** — required
        // or optional alike, and whether or not the thing meets its floor. The
        // two properties are independent: "the colour has to be a colour" is
        // not "every bike must have a colour".
        //
        // **Only what this write sets.** Asked of the whole result it would
        // re-refuse a bad value already stored, so every repair to a messy
        // thing would be measured against a rule the thing already breaks and
        // the record could never be fixed. Asked behind the floor it would
        // never fire on the write that first puts a value in a key, which is
        // the write worth catching.
        for field in &declaration.fields {
            let Some(value) = after.get(&field.key) else {
                continue;
            };
            if before.get(&field.key) == Some(value) {
                continue;
            }
            // **The words a work item or project may hold are the vocabulary
            // of its `status`, not a reason to refuse.** A word outside the
            // accepted set lands: the answer to the write says so, and the read
            // of the thing counts the word as unfinished (rule 426). What the
            // key holds is still checked: its value type, and the kind a
            // reference points at. Every other named set keeps its refusal until
            // a strictness switch exists.
            let field = &if kinds::holds_columns(kind) && field.key == kinds::STATUS {
                types::Field {
                    one_of: None,
                    ..field.clone()
                }
            } else {
                field.clone()
            };
            if !field.accepts_with_kind(value, &|item| {
                let id = EntityId(item.trim().to_string());
                resolved.get(&id).unwrap_or(&id).kind()
            }) {
                let bad = types::Mistyped {
                    key: field.key.clone(),
                    declared: field.holds,
                    points_at: field.points_at.clone(),
                    one_of: field.one_of.clone(),
                    value: value.clone(),
                    required: field.required,
                };
                let instead = declaration
                    .fields
                    .iter()
                    .filter(|other| {
                        other.key != field.key
                            && other.list
                            && other.holds == types::ValueType::Reference
                            && other.accepts_with_kind(value, &|item| {
                                let id = EntityId(item.trim().to_string());
                                resolved.get(&id).unwrap_or(&id).kind()
                            })
                    })
                    .map(|other| other.key.clone())
                    .collect::<Box<[String]>>();
                return Err(MemoryError::BreaksType {
                    name: declaration.name.clone(),
                    instead,
                    key: bad.key.clone(),
                    wanted: bad.wanted(),
                    value: bad.value,
                });
            }
        }
        // **② The floor, and it is the REQUIRED keys alone.** A thing that held
        // every one of them may not lose one. An optional key goes freely: a
        // thing without it is not a thing with something missing.
        //
        // A thing that did not meet its floor before has nothing this protects.
        if !declaration
            .matched_by(before)
            .is_some_and(|m| m.meets_the_floor())
        {
            continue;
        }
        let lost: Vec<String> = declaration
            .fields
            .iter()
            .filter(|f| f.required)
            .map(|f| f.key.clone())
            .filter(|key| !after.contains_key(key))
            .collect();
        if !lost.is_empty() {
            return Err(MemoryError::BreaksFit {
                name: declaration.name.clone(),
                keys: lost,
            });
        }
    }
    // **A project's list of columns has to hold every shipped status.** A board
    // that dropped one would leave the shipped word meaning nothing there, and
    // "what is waiting" would answer differently from one board to the next.
    // Checked when the list is set, like every other key a kind declares. **The
    // instance's own list is not held to it**: it ADDS words beside the shipped
    // five and need not repeat them. **An empty list is not held to it**: it names
    // no column, so the board uses its default columns, as the deployed release
    // read a blank. Rule 751 keeps the key holding the empty list; the PM ruled
    // that the guard yields to it here, on the card for this bug.
    if kind == EntityKind::PROJECT.as_token()
        && let Some(value) = after.get(kinds::COLUMNS)
        && before.get(kinds::COLUMNS) != Some(value)
        && let Some(listed) = kinds::columns_of(after)
        && kinds::WORK_STATUSES
            .iter()
            .any(|shipped| !listed.iter().any(|column| column == shipped))
    {
        return Err(MemoryError::BreaksType {
            name: kind.to_string(),
            instead: Box::default(),
            key: kinds::COLUMNS.to_string(),
            wanted: format!(
                "a list holding every one of {}",
                kinds::WORK_STATUSES.join(", ")
            ),
            value: value.clone(),
        });
    }
    // **A thing is not finished with an entry still open on a list hung on it.**
    // The store gathers `open_entries` only for a write that moves the thing to
    // done ([`done_gate::moves_to_done`]), so any other write arrives with none.
    if !open_entries.is_empty() && done_gate::moves_to_done(kind, before, after) {
        return Err(done_gate::refusal(open_entries));
    }
    // **A shipped status word cannot be given another meaning, and a word is
    // mapped only to a shipped one.** The instance maps its own words with
    // `status_word/<word>`; a mapping whose word is one of the shipped five
    // would let `done` mean something else on one instance, and "what is
    // finished" would stop being one question. Checked when the mapping is set. Held on any topic carrying one, for the reason the list
    // above is.
    if kind == EntityKind::TOPIC.as_token() {
        for (key, value) in after {
            let Some(word) = key.strip_prefix(kinds::STATUS_WORD) else {
                continue;
            };
            if before.get(key) == Some(value) {
                continue;
            }
            if kinds::WORK_STATUSES.contains(&word.trim()) {
                return Err(MemoryError::RemapsShippedWord {
                    word: word.trim().to_string(),
                    value: value.clone(),
                });
            }
            // **A mapping to a word the software does not ship maps nothing**
            // ([`kinds::meaning_of`] reads it as no meaning), so it is refused
            // when it is set and the five are named.
            if !kinds::WORK_STATUSES.contains(&value.trim()) {
                return Err(MemoryError::BreaksType {
                    name: kind.to_string(),
                    instead: Box::default(),
                    key: key.clone(),
                    wanted: format!("one of {}", kinds::WORK_STATUSES.join(", ")),
                    value: value.clone(),
                });
            }
        }
    }
    // **A view's inputs have to read, and its question may use only the ones it
    // declares.** The view kind's own rule, so it runs whether or not anything
    // declared the kind.
    if kind == EntityKind::VIEW.as_token()
        && let Some((key, wanted)) = view_inputs::breaks_a_view(before, after)
    {
        return Err(MemoryError::BreaksType {
            name: kind.to_string(),
            instead: Box::default(),
            value: after.get(&key).cloned().unwrap_or_default(),
            key,
            wanted,
        });
    }
    // **A loop that cannot say when its next cycle falls due is refused when it
    // is made.** It is the loop kind's own rule and not a declaration's, so it
    // runs whether or not anything declared the kind.
    if kind == EntityKind::RHYTHM.as_token() {
        // A cadence with no `advances_from` is a whole schedule: the policy
        // defaults beside the cadence, in `attention::schedule_of`.
        if crate::attention::leaves_two_cadences(before, after) {
            return Err(MemoryError::InvalidFact(format!(
                "this would leave a rhythm holding both '{}' and '{}', and a rhythm repeats one \
                 way. Send one: '{}' for every N days, or '{}' for a calendar rule such as \
                 FREQ=MONTHLY;BYMONTHDAY=1",
                crate::attention::CADENCE_DAYS,
                crate::attention::RRULE,
                crate::attention::CADENCE_DAYS,
                crate::attention::RRULE,
            )));
        }
        if let Some(refused) = crate::attention::refuses_a_rule(before, after) {
            // **A rule that no day satisfies names the key that holds the day**
            // the loop runs it from, which is the one a caller changes.
            let from = match refused {
                crate::recurrence::RuleRefused::NeverOccurs { from: Some(_) } => format!(
                    ". The loop runs it from '{}': change that day, or the rule",
                    crate::attention::rule_anchor_key(after)
                ),
                _ => String::new(),
            };
            return Err(MemoryError::InvalidFact(format!(
                "'{}' {refused}{from}",
                crate::attention::RRULE
            )));
        }
        if crate::attention::leaves_advances_from_without_a_cadence(before, after) {
            return Err(MemoryError::BreaksSchedule {
                held: crate::attention::ADVANCES_FROM.to_string(),
                missing: crate::attention::CADENCE_DAYS.to_string(),
            });
        }
    }
    Ok(())
}
