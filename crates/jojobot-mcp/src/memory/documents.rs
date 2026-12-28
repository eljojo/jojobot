//! **What the document verbs share**: which records of a document are its live
//! sections, in order, and the section each one is.
//!
//! A section is a claim on the document thing that carries an `order` field, so
//! the records that make up a document are found by the key they carry, the way
//! a loop is found by the keys that make it one. A record without it is an
//! ordinary claim about the document and is not part of its text.

use super::declined::TokenSlot;
use super::put_document::{document_named, words_resolve};
use super::writing::{Halt, Writing};
use super::written::{Refused, bad, scan};
use super::*;
use crate::changed::Changed;
use jiff::civil::Date;
use jojobot_domain::actor::Actor;
use jojobot_domain::log::claims::{self, Reads, State, turn::Turn};
use jojobot_domain::memory::FactId;
use jojobot_domain::memory::document;
use jojobot_domain::memory::order;

pub use jojobot_query_api::words::live_text;
pub(crate) use jojobot_query_api::words::{Held, live_sections, section_text};

/// **The positions of a section and of every chunk that carries it on**, in
/// reading order. A position that names a chunk stands for the section it
/// carries on.
pub(crate) fn run_of(live: &[Held<'_>], at: usize) -> Vec<usize> {
    let head = match live[at].head {
        Some(head) => live.iter().position(|h| h.fact.id.0 == head).unwrap_or(at),
        None => at,
    };
    let id = live[head].fact.id.0.as_str();
    (0..live.len())
        .filter(|n| *n == head || live[*n].head == Some(id))
        .collect()
}

/// **Where a moved section goes**: the order key for the section itself and for
/// each chunk that carries it on, which move with it.
pub(crate) struct MovePlan {
    pub(crate) head_order: String,
    /// The edges the moved section's own record takes with its new place, when its
    /// lead changes.
    pub(crate) head_edges: Option<String>,
    /// **The writes that follow the section's own**, each a record, the key to set
    /// on it and the value: the order key of a chunk that carries the section on,
    /// and the edges of a section whose lead the move changed.
    pub(crate) rest: Vec<(FactAddress, &'static str, String)>,
}

/// **One write a restore makes.**
enum Step {
    /// A section that stands is edited back to its wording.
    Rewrite {
        address: FactAddress,
        patch: Box<FactPatch>,
    },
    /// A section that was archived since, or whose run is re-made whole, comes
    /// back as a new record that names the one it restores. An archived claim has
    /// no un-archive.
    Recreate {
        old: FactAddress,
        new: Box<NewFact>,
        /// `None` for a section's heading. For a chunk that carries it on: the
        /// heading's record when that stands, or `Some(None)` for the heading
        /// this restore has just written.
        continues: Option<Option<String>>,
    },
    /// A section made since is archived.
    Archive { address: FactAddress },
}

/// **What a restore would write**, worked out before any write, with the
/// sections it would change whose wording is the operator's own.
#[derive(Default)]
struct RestorePlan {
    steps: Vec<Step>,
    /// The sections, by the address they have in the record of that day or now,
    /// that a change would touch and whose current or restored wording is
    /// testimony.
    testimony: Vec<FactAddress>,
    /// The records the plan touches, to name any whose state rests on a write
    /// with no moment.
    touched: Vec<FactId>,
}

/// Whether a record about to be written is a section's heading and not a chunk
/// that carries one on.
fn continues_none(new: &NewFact) -> bool {
    !new.fields.contains_key(document::CONTINUES)
}

fn is_testimony(held: &Held<'_>) -> bool {
    held.fact.provenance == Provenance::Testimony
}

/// The keys two records of one section are compared by. **A chunk's link to its
/// heading is left out when the records are two: the copy of a chunk points at
/// the copy of its heading, so the link differs and says nothing.**
fn compared_keys(same_record: bool) -> impl Iterator<Item = &'static str> {
    SECTION_KEYS
        .into_iter()
        .filter(move |key| same_record || *key != document::CONTINUES)
}

/// Whether two records of one section read the same: its words and the keys a
/// section is read back from.
fn same_section(then: &Fact, now: &Fact) -> bool {
    let same_record = then.id == now.id;
    then.content == now.content
        && then.details.as_deref().unwrap_or("") == now.details.as_deref().unwrap_or("")
        && compared_keys(same_record).all(|key| then.fields.get(key) == now.fields.get(key))
}

/// The edit that puts a standing section back to its wording of that day.
fn patch_back(then: &Fact, now: &Fact) -> FactPatch {
    let mut patch = FactPatch::default();
    if then.content != now.content {
        patch.content = Some(then.content.clone());
    }
    if then.details.as_deref().unwrap_or("") != now.details.as_deref().unwrap_or("") {
        patch.details = Some(then.details.clone().unwrap_or_default());
    }
    for key in compared_keys(then.id == now.id) {
        match (then.fields.get(key), now.fields.get(key)) {
            (Some(was), held) if held != Some(was) => {
                patch.fields.insert(key.to_string(), was.clone());
            }
            (None, Some(_)) => patch.clear_fields.push(key.to_string()),
            _ => {}
        }
    }
    patch
}

/// The new record a section comes back as: the words, provenance and keys it had,
/// and the address of the record it restores.
fn restored_record(subject: &EntityId, then: &Fact, session: &str, day: Date) -> NewFact {
    let mut new = NewFact::about(subject.clone(), then.content.clone(), day);
    new.details = then.details.clone().filter(|details| !details.is_empty());
    new.provenance = then.provenance;
    new.standing = Some(then.standing);
    new.fields = then.fields.clone();
    new.fields.remove(document::CONTINUES);
    // **The copy says which version it reproduces**, and a copy of a copy says
    // the version it was asked to reproduce, so the mark is set after the
    // fields are taken from the section.
    new.fields.insert(
        document::RESTORED_FROM.to_string(),
        then.address().to_string(),
    );
    new.derived_from = Some(then.address());
    new.session = Some(session.to_string());
    new
}

/// **Work out what puts the document back as it stood.** `then` and `now` are the
/// live sections of that day and of today, in reading order. A section's run (the
/// heading and the chunks that carry it on) is restored whole or not at all.
fn plan_restore(
    subject: &EntityId,
    then: &[Held<'_>],
    now: &[Held<'_>],
    marks: &std::collections::HashMap<String, String>,
    session: &str,
    day: Date,
) -> RestorePlan {
    let now_by_id: std::collections::HashMap<&str, usize> = now
        .iter()
        .enumerate()
        .map(|(at, held)| (held.fact.id.0.as_str(), at))
        .collect();
    // **A section restored before stands under a new record that says which version
    // it reproduces** (`restored_from`), so a second restore to the same moment finds
    // it there and has nothing to do. An archived claim has no un-archive, which is
    // why the copy is a record of its own.
    //
    // **Only that mark makes a record a restore's copy.** `derived_from` is also how a
    // writer says a record was worked out from another, so a record that names a
    // version there and carries no mark is never taken for its copy.
    let now_by_origin: std::collections::HashMap<String, usize> = now
        .iter()
        .enumerate()
        .filter_map(|(at, held)| {
            held.fact
                .fields
                .get(document::RESTORED_FROM)
                .map(|from| (marks.get(from).unwrap_or(from).clone(), at))
        })
        .collect();
    let counterpart = |was: &Held<'_>| -> Option<usize> {
        now_by_id
            .get(was.fact.id.0.as_str())
            .copied()
            .or_else(|| now_by_origin.get(&was.fact.address().to_string()).copied())
    };
    let mut plan = RestorePlan::default();
    let mut restored_heads = std::collections::BTreeSet::new();
    for at in (0..then.len()).filter(|n| then[*n].head.is_none()) {
        let run = run_of(then, at);
        let head_id = then[at].fact.id.0.as_str();
        restored_heads.insert(head_id);
        let head_now = counterpart(&then[at]);
        let now_run: Vec<usize> = match head_now {
            Some(head_at) => {
                restored_heads.insert(now[head_at].fact.id.0.as_str());
                run_of(now, head_at)
            }
            None => Vec::new(),
        };
        // A section whose wording is the operator's cannot be edited in place by
        // another session, so a run holding one is re-made whole.
        let remake = now_run.is_empty()
            || run.iter().any(|n| {
                let was = &then[*n];
                match counterpart(was) {
                    Some(held) => {
                        !same_section(was.fact, now[held].fact)
                            && (is_testimony(was) || is_testimony(&now[held]))
                    }
                    None => false,
                }
            });
        if remake {
            for n in &now_run {
                let held = &now[*n];
                plan.steps.push(Step::Archive {
                    address: held.fact.address(),
                });
                plan.touched.push(held.fact.id.clone());
                if is_testimony(held) {
                    plan.testimony.push(held.fact.address());
                }
            }
            for (place, n) in run.iter().enumerate() {
                let was = &then[*n];
                plan.steps.push(Step::Recreate {
                    old: was.fact.address(),
                    new: Box::new(restored_record(subject, was.fact, session, day)),
                    continues: (place > 0).then_some(None),
                });
                plan.touched.push(was.fact.id.clone());
                if is_testimony(was) {
                    plan.testimony.push(was.fact.address());
                }
            }
            continue;
        }
        for n in &run {
            let was = &then[*n];
            match counterpart(was) {
                Some(held) if same_section(was.fact, now[held].fact) => {}
                Some(held) => {
                    plan.steps.push(Step::Rewrite {
                        address: now[held].fact.address(),
                        patch: Box::new(patch_back(was.fact, now[held].fact)),
                    });
                    plan.touched.push(was.fact.id.clone());
                }
                None => {
                    // **The heading that STANDS carries the chunk on**, which is the
                    // copy of the heading when an earlier restore made one. The
                    // original is archived by then, and a chunk that continues an
                    // archived heading is never read.
                    let heading = head_now.map_or(head_id, |at| now[at].fact.id.0.as_str());
                    plan.steps.push(Step::Recreate {
                        old: was.fact.address(),
                        new: Box::new(restored_record(subject, was.fact, session, day)),
                        continues: Some(Some(heading.to_string())),
                    });
                    plan.touched.push(was.fact.id.clone());
                    if is_testimony(was) {
                        plan.testimony.push(was.fact.address());
                    }
                }
            }
        }
        let wanted: std::collections::BTreeSet<&str> = run
            .iter()
            .filter_map(|n| counterpart(&then[*n]))
            .map(|held| now[held].fact.id.0.as_str())
            .collect();
        for n in &now_run {
            let held = &now[*n];
            if !wanted.contains(held.fact.id.0.as_str()) {
                plan.steps.push(Step::Archive {
                    address: held.fact.address(),
                });
                plan.touched.push(held.fact.id.clone());
                if is_testimony(held) {
                    plan.testimony.push(held.fact.address());
                }
            }
        }
    }
    // A section that stands now and did not stand then is archived: its heading
    // alone, because the chunks that carry it on go with it.
    for held in now.iter().filter(|held| held.head.is_none()) {
        if !restored_heads.contains(held.fact.id.0.as_str()) {
            plan.steps.push(Step::Archive {
                address: held.fact.address(),
            });
            plan.touched.push(held.fact.id.clone());
            if is_testimony(held) {
                plan.testimony.push(held.fact.address());
            }
        }
    }
    plan
}

/// What a restore asks, in the types the decision reads.
struct Restore {
    document: String,
    /// The moment as sent, and the instant it names.
    asked: String,
    moment: jiff::Timestamp,
    confirmed: bool,
    day: Date,
    session: String,
}

/// What a restore wrote.
struct Restored {
    subject: EntityId,
    rewritten: Vec<String>,
    recreated: Vec<serde_json::Value>,
    archived: Vec<String>,
    changed: Changed,
}

/// The decision of a restore: see [`Jojobot::restore_document`].
fn sections_restored(turn: &mut Turn<'_>, restore: Restore) -> Result<(Restored, String), Refused> {
    let Restore {
        document,
        asked,
        moment,
        confirmed,
        day,
        session,
    } = restore;
    let subject = document_named(&turn.now, &document)?;
    let then = facts_as_of_in(&turn.now, &subject, moment)?;
    let now_facts = Reads::recall_from(&turn.now, &subject)?;
    let then_live = live_sections(&then.facts);
    if then_live.is_empty() {
        return Err(bad(format!(
            "restore_to '{asked}' names a moment at which {subject} held no sections: it \
             did not exist yet, or held none. A restore to it would archive every section, \
             which is not a restoration. Name a later moment, and read it first with \
             read_document and as_of"
        )));
    }
    let now_live = live_sections(&now_facts);
    // **A mark names a version by the address it had when the copy was made.**
    // A rename or a merge since then moved that version, so each mark is read
    // to where its version is served now before a copy is looked for.
    let mut marks = std::collections::HashMap::new();
    for held in &now_live {
        let Some(mark) = held.fact.fields.get(document::RESTORED_FROM) else {
            continue;
        };
        let Ok(address) = FactAddress::parse(mark) else {
            continue;
        };
        let served = Reads::served_address_in(&turn.now, &address)?;
        marks.insert(mark.clone(), served.to_string());
    }
    let plan = plan_restore(&subject, &then_live, &now_live, &marks, &session, day);

    let unplaced: Vec<String> = plan
        .touched
        .iter()
        .filter(|id| then.unplaced.contains(id))
        .map(|id| format!("{subject}#{}", id.0))
        .collect();
    if !unplaced.is_empty() {
        return Err(bad(format!(
            "restore_to '{asked}' would place {}, whose state at that moment rests on a \
             write recorded before writes carried a moment, so no moment places it. \
             Nothing was written. Restore the others by editing those sections with \
             update_fact",
            unplaced.join(", ")
        )));
    }
    let mut testimony: Vec<String> = plan.testimony.iter().map(ToString::to_string).collect();
    testimony.sort();
    testimony.dedup();
    if !testimony.is_empty() && !confirmed {
        return Err(bad(format!(
            "restore_to '{asked}' would change {} whose wording is testimony, the \
             operator's own words: {}. A restore may not put the operator's old words back \
             over the current ones on its own say-so, because what replaced them may be \
             their own correction. Nothing was written. Send confirmed_by_user: true once \
             the operator has confirmed it",
            crate::answer::counted(testimony.len(), "section", "sections"),
            testimony.join(", ")
        )));
    }
    words_resolve(
        &turn.now,
        plan.steps.iter().filter_map(|step| match step {
            Step::Recreate { new, .. } => Some(new.as_ref()),
            _ => None,
        }),
        &[],
    )?;

<<<<<<< aaac18b7bf
||||||| edb7deb7bf
=======
    turn.writes_back_what_was_stored();
>>>>>>> 7fc296b069
    let before = scan(&turn.now, &subject)?;
    let (mut rewritten, mut recreated, mut archived) = (Vec::new(), Vec::new(), Vec::new());
    let mut heading_record: Option<String> = None;
    for step in plan.steps {
        match step {
            Step::Rewrite { address, patch } => {
                turn.edit(&address, *patch)?;
                rewritten.push(address.to_string());
            }
            Step::Archive { address } => {
                let patch = FactPatch {
                    status: Some(FactStatus::Archived),
                    ..Default::default()
                };
                turn.edit(&address, patch)?;
                archived.push(address.to_string());
            }
            Step::Recreate {
                old,
                mut new,
                continues,
            } => {
                if let Some(link) = continues {
                    let heading = link.or_else(|| heading_record.clone()).expect(
                        "a chunk that carries a section on comes after the heading it follows",
                    );
                    new.fields.insert(document::CONTINUES.to_string(), heading);
                }
                let is_heading = continues_none(&new);
                let record = turn.capture(*new)?;
                let fact = turn.fact(&record)?;
                if is_heading {
                    heading_record = Some(fact.id.0.clone());
                }
                recreated.push(serde_json::json!({
                    "from": old.to_string(),
                    "to": fact.address().to_string(),
                }));
            }
        }
    }
    let changed = Changed::of_thing(before.as_ref(), scan(&turn.now, &subject)?.as_ref());
    let landed = serde_json::json!({ "document": subject.as_str() }).to_string();
    Ok((
        Restored {
            subject,
            rewritten,
            recreated,
            archived,
            changed,
        },
        landed,
    ))
}

/// **A document's records as they stood at one moment**, rebuilt so the same
/// reading code that serves today's page serves that one.
pub(crate) struct AsOf {
    /// The records that existed then, each carrying the wording, the archive
    /// state and the section keys it held then. A record made later is absent.
    pub(crate) facts: Vec<Fact>,
    /// The instant the answer is about.
    pub(crate) moment: jiff::Timestamp,
    /// The records whose state at that moment rests on a write the store kept
    /// with no moment of its own, and that the read therefore placed before
    /// every stamped one. It names them rather than vouching for them.
    pub(crate) unplaced: Vec<FactId>,
}

/// **The keys a section is read back from, besides its words.** What a section
/// held under them then is what places it and shapes its edges.
const SECTION_KEYS: [&str; 4] = [
    document::ORDER,
    document::LEVEL,
    document::EDGES,
    document::CONTINUES,
];

/// **Rebuild a document's records as they stood at `moment`.** Each record
/// takes its newest write at or before the moment, and each section key its
/// newest write at or before it. A record with no write by then did not exist
/// and is left out; a record whose write by then was an archive is present
/// and archived. A write with no moment is older than every write with one.
///
/// **`subject` is the handle the document wears now**: the merge events name a
/// survivor by it, so both callers resolve what a caller sent first.
fn facts_as_of_in(
    state: &State,
    subject: &EntityId,
    moment: jiff::Timestamp,
) -> Result<AsOf, MemoryError> {
    let facts = Reads::recall_from(state, subject)?;
    let chains = Reads::claim_histories_from(state, subject)?;
    let trails = Reads::key_trails_from(state, subject)?;
    let by_then = |written_at: Option<jiff::Timestamp>| written_at.is_none_or(|at| at <= moment);
    // **A claim that came in through a merge made after `moment` was not on
    // this document then.** A merge moves claims and keeps their dates, so
    // their writes alone would place them here from the day they were made.
    // The merge event names the ids they wear under this document.
    let arrived_later: std::collections::HashSet<FactId> = state
        .merge_events(Some(subject))
        .into_iter()
        .filter(|event| &event.survivor == subject && event.merged_at > moment)
        .flat_map(|event| event.claims.into_iter().map(|(_, now)| now))
        .collect();
    let mut kept = Vec::with_capacity(facts.len());
    let mut unplaced = Vec::new();
    for mut fact in facts {
        if arrived_later.contains(&fact.id) {
            continue;
        }
        let Some(write) = chains
            .get(&fact.id)
            .and_then(|chain| chain.iter().rev().find(|write| by_then(write.written_at)))
        else {
            continue;
        };
        if write.written_at.is_none() {
            unplaced.push(fact.id.clone());
        }
        fact.content = write.content.clone();
        fact.details = write.details.clone();
        fact.status = write.status;
        fact.provenance = write.provenance;
        fact.standing = write.standing;
        for key in SECTION_KEYS {
            let held = trails
                .record_writes
                .iter()
                .filter(|w| w.fact == fact.id && w.key == key && by_then(w.written_at))
                .max_by_key(|w| w.ordinal)
                .and_then(|w| w.value.clone());
            match held {
                Some(value) => {
                    fact.fields.insert(key.to_string(), value);
                }
                None => {
                    fact.fields.remove(key);
                }
            }
        }
        kept.push(fact);
    }
    Ok(AsOf {
        facts: kept,
        moment,
        unplaced,
    })
}

impl Jojobot {
    /// **The instant a caller's `as_of` names.** A day means the end of that
    /// day, in the zone the asking run works in, else the instance's: the
    /// document as it stood when that day was over. An instant is taken as given.
    pub(crate) async fn moment_of(
        &self,
        asked: &str,
        caller: Option<&crate::caller::Caller>,
    ) -> Result<jiff::Timestamp, MemoryError> {
        let asked = asked.trim();
        if let Ok(day) = asked.parse::<jiff::civil::Date>() {
            let zone = match caller.and_then(crate::caller::Caller::zone) {
                Some(zone) => zone,
                None => self.unzoned_frame().await,
            };
            return day
                .at(23, 59, 59, 999_999_999)
                .to_zoned(zone)
                .map(|end| end.timestamp())
                .map_err(|why| {
                    MemoryError::InvalidQuery(format!(
                        "as_of '{asked}' names a day this zone cannot place: {why}"
                    ))
                });
        }
        asked.parse::<jiff::Timestamp>().map_err(|_| {
            MemoryError::InvalidQuery(format!(
                "as_of is a day, YYYY-MM-DD, or an instant such as 2026-08-03T12:00:00Z, and \
                 '{asked}' is neither"
            ))
        })
    }

    /// **Put a document back as it stood at a moment**, decided and saved in one
    /// turn. Every section that differs gets a new write carrying its old wording;
    /// a section archived since comes back as a new record that names the
    /// archived one; a section made since is archived. Nothing is rewritten in
    /// the history.
    ///
    /// **All the writes commit together or none do.** A restore that would change
    /// a section whose wording is testimony is refused whole unless the call is
    /// confirmed, one to a moment the document held nothing is refused, and one
    /// that rests on a write with no moment is refused naming it.
    pub(super) async fn restore_document(
        &self,
        call: &Writing<'_>,
        document: &str,
        asked: &str,
        confirmed: bool,
        day: Date,
    ) -> Result<Answer, Halt> {
        let moment = match self.moment_of(asked, Some(&call.caller)).await {
            Ok(moment) => moment,
            Err(e) => return Err(call.declined(e)),
        };
        let restore = Restore {
            document: document.to_string(),
            asked: asked.to_string(),
            moment,
            confirmed,
            day,
            session: call.caller.sid.as_str().to_string(),
        };
        let by = Actor::Bot(call.caller.bot.clone());
        let run = Some(restore.session.clone());
        let job = self.capture_job(&by, call.reads.clone());
        // **Not armed**, so a restore takes no request id: sent twice it writes
        // nothing the second time.
        let restored = claims::job::within(
            job,
            Box::pin(
                self.writes
                    .decide(by, run, move |turn| sections_restored(turn, restore)),
            ),
        )
        .await
        .map_err(|refused: Refused| refused.halt(call.verb, &TokenSlot::default()))?;
        call.beat(restored.subject.as_str()).await;
        let changed_count =
            restored.rewritten.len() + restored.recreated.len() + restored.archived.len();
        let body = serde_json::json!({
            "document": restored.subject.as_str(),
            "restored": {
                "asked": asked,
                "moment": moment.to_string(),
                "changed": changed_count,
                "rewritten": restored.rewritten,
                "recreated": restored.recreated,
                "archived": restored.archived,
            },
        });
        let holds = format!(
            "{} was put back as it stood at {moment}: {}. read_document returns it, \
             and the history of every section still holds every version.",
            restored.subject,
            crate::answer::counted(changed_count, "write", "writes")
        );
        Ok(document_receipt(call, body, restored.changed, holds))
    }

    /// [`facts_as_of_in`], over the State as it stands.
    pub(crate) async fn facts_as_of(
        &self,
        subject: &EntityId,
        moment: jiff::Timestamp,
    ) -> Result<AsOf, MemoryError> {
        self.reads
            .at(|state| facts_as_of_in(state, subject, moment))?
    }
}

/// **The order keys of `count` sections placed right behind `sections[behind]`**, or of the
/// first sections of a document that holds none. A put and a move both mint their keys here.
/// A restore mints none: it gives each section back the key it held.
pub(super) fn keys_behind(
    sections: &[&Held<'_>],
    behind: Option<usize>,
    count: usize,
) -> Result<Vec<String>, order::OrderError> {
    let lower = behind.map(|at| sections[at].order.as_str());
    let upper = behind
        .and_then(|at| sections.get(at + 1))
        .map(|next| next.order.as_str());
    order::spread(lower, upper, count)
}

/// **The receipt of a call that wrote a whole document**, a put or a restore: what the call
/// did, what changed on the document, and one sentence that says what holds now.
pub(super) fn document_receipt(
    call: &Writing<'_>,
    body: serde_json::Value,
    changed: Changed,
    holds: String,
) -> Answer {
    let mut layers = changed.layers();
    layers.extend(crate::answer::postcondition_layers(holds));
    call.receipt(body, layers)
}

/// **Plan the move of the section at `address` behind the section `after`
/// names.** Both have to be live sections of the same document. A section
/// moves with the chunks that carry it on, and lands behind the target's own
/// chunks, so a section is never cut in two by a move. A chunk is not moved
/// on its own: the section it carries on is.
pub(crate) fn plan_move(
    state: &State,
    address: &FactAddress,
    after: &str,
) -> Result<MovePlan, MemoryError> {
    let refused = |what: String| {
        MemoryError::InvalidFact(format!(
            "`after` moves a section of a document to the place behind another section of \
             the same document. {what}"
        ))
    };
    // **Both addresses are read where their claims are now**: under the
    // handle the document answers to today, and past a merge. A caller holds
    // an address from before a rename or a merge, and the sections below
    // are listed under the handle they wear now.
    let address = &Reads::served_address_in(state, address)?;
    let target = Reads::served_address_in(state, &FactAddress::parse(after)?)?;
    let facts = Reads::recall_from(state, &address.home)?;
    let live = live_sections(&facts);
    let is = |held: &Held<'_>, wanted: &FactAddress| {
        held.fact.home == wanted.home && held.fact.id == wanted.local
    };
    let Some(at) = live.iter().position(|held| is(held, address)) else {
        return Err(refused(format!(
            "{address} is not a live section: it is no part of a document, or it was \
             archived. Edit an ordinary claim without `after`. To add a section to a \
             document, use put_document with `after` the last section"
        )));
    };
    if live[at].head.is_some() {
        return Err(refused(format!(
            "{address} carries on the section before it. Move that section: this one \
             moves with it"
        )));
    }
    let run = run_of(&live, at);
    let Some(target_at) = live.iter().position(|held| is(held, &target)) else {
        return Err(refused(format!(
            "{after} is not a live section of {}. Name the address of the section it \
             should follow. To add a section, use put_document with `after` the last \
             section",
            address.home
        )));
    };
    if run.contains(&target_at) {
        return Err(refused("A section cannot follow itself.".to_string()));
    }
    let target_end = *run_of(&live, target_at)
        .last()
        .expect("a run holds its section");
    let remaining: Vec<&Held<'_>> = live
        .iter()
        .enumerate()
        .filter(|(n, _)| !run.contains(n))
        .map(|(_, held)| held)
        .collect();
    let behind = remaining
        .iter()
        .position(|held| is(held, &live[target_end].fact.address()))
        .expect("the target's last chunk is among the sections that stay");
    let orders = keys_behind(&remaining, Some(behind), run.len())
        .map_err(|e| refused(format!("No room is left to place it there: {e}")))?;
    let mut orders = orders.into_iter();
    let head_order = orders.next().expect("one order for the section itself");
    // The chunks in the order they read now, which after a move that
    // stopped partway is not the order the heading sits in.
    let mut rest: Vec<(FactAddress, &'static str, String)> = run
        .iter()
        .filter(|n| **n != at)
        .map(|n| live[*n].fact.address())
        .zip(orders)
        .map(|(chunk, order)| (chunk, document::ORDER, order))
        .collect();
    let (head_edges, seams) = seams_after_a_move(&live, at, target_at);
    rest.extend(
        seams
            .into_iter()
            .map(|(who, edges)| (who, document::EDGES, edges)),
    );
    Ok(MovePlan {
        head_order,
        head_edges,
        rest,
    })
}

/// **The leads a move changes, worked out once from the order the sections will
/// have.** Every pair of neighbours the move creates is a seam the one function in
/// the document module joins: the moved section behind the target gets a blank
/// line, the section after it gets one too, and the two that were on either side
/// of the moved section's old place are mended only if they are glued. A section
/// that becomes the first keeps no leading blank. Only a lead is written, and only
/// when it changes: the moved section's own comes back as its new edges, the
/// others as the records to write.
fn seams_after_a_move(
    live: &[Held<'_>],
    moved: usize,
    target: usize,
) -> (Option<String>, Vec<(FactAddress, String)>) {
    let heads: Vec<usize> = (0..live.len())
        .filter(|n| live[*n].head.is_none())
        .collect();
    // **The head of the target's run is its record with no head of its own.** A
    // forward move that stopped after the heading leaves chunks reading before it,
    // so the first of the run in reading order can be a chunk.
    let target_head = run_of(live, target)
        .into_iter()
        .find(|n| live[*n].head.is_none())
        .expect("a run holds its section");
    let mut after: Vec<usize> = heads.iter().copied().filter(|n| *n != moved).collect();
    let behind = after
        .iter()
        .position(|n| *n == target_head)
        .expect("the target is a section that stays");
    after.insert(behind + 1, moved);
    let was: std::collections::BTreeSet<(usize, usize)> =
        heads.windows(2).map(|pair| (pair[0], pair[1])).collect();
    // What a section's text ends with is on the last chunk that carries it on.
    let tail_of = |n: usize| {
        let last = *run_of(live, n).last().expect("a run holds its section");
        live[last].section.edges.tail.as_str()
    };
    let mut head_edges = None;
    let mut others = Vec::new();
    for (at, section) in after.iter().copied().enumerate() {
        let edges = &live[section].section.edges;
        let lead = match at.checked_sub(1).map(|before| after[before]) {
            None if heads.first() == Some(&section) => continue,
            None => document::lead_closing_a_gap(None, &edges.lead),
            // **The moved section's own neighbours are judged by what they read now,
            // never by whether they were neighbours before.** A move whose first
            // call stopped after the section's own place already reads the
            // section in its new place, and a replan that took that pair as
            // old would leave the joins the stopped call did not write.
            Some(before) if section == moved || before == moved => {
                document::lead_behind(Some(tail_of(before)), &edges.lead)
            }
            Some(before) if was.contains(&(before, section)) => continue,
            Some(before) => document::lead_closing_a_gap(Some(tail_of(before)), &edges.lead),
        };
        if lead == edges.lead {
            continue;
        }
        let encoded = document::Edges {
            lead,
            ..edges.clone()
        }
        .encode();
        // **A lead with an indent is left as its writer wrote it**: the move asks
        // the gate's own question, so it writes only what the gate lets through on
        // a section another session wrote.
        if !document::differs_only_by_a_blank_lead(&edges.encode(), &encoded) {
            continue;
        }
        if section == moved {
            head_edges = Some(encoded);
        } else {
            others.push((live[section].fact.address(), encoded));
        }
    }
    (head_edges, others)
}

#[cfg(test)]
mod resend_move_tests;
#[cfg(test)]
mod tests;
