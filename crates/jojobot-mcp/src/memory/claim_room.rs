//! **A claim must fit one ordinary answer.**
//!
//! A read of a thing serves each of its records whole or not at all, and every
//! answer has a ceiling. A record that cannot fit one answer even alone is
//! served over the ceiling, which is the one thing the ceiling exists to
//! prevent. So the write that would make such a record is refused, with the
//! ways to say it, instead of the read being cut and the words being lost.
//!
//! The question is asked of the same arithmetic the read uses
//! ([`record_room`]), on a probe of the answer a read of the thing would serve
//! once the write has landed: the thing's own row with its folded fields, the
//! envelope, the first-read teaching, and the record rendered at its widest.

use super::*;
use crate::orientation::floor::{prospective_fact, widest_stamp};
use jojobot_domain::memory::{Fact, FactStatus, NewFact, Provenance, Standing};

/// The room a record has in one answer beside the rest of it and the pointer to what is left.
fn record_room(rest: usize, skeleton: usize, widest_pointer: usize) -> usize {
    jojobot_domain::text::ANSWER_CEILING.saturating_sub(rest + skeleton + widest_pointer)
}

/// A thing's folded fields, one value per key.
pub(crate) type Fold = std::collections::BTreeMap<String, String>;

/// **The widest revision count a record can wear.** A record written twice or
/// more carries a note naming how many times, and the note grows with the
/// count's digits; the probe wears five so an edit later never moves a record
/// that fit into one that does not.
const WIDEST_REVISION_COUNT: usize = 99_999;

/// **The last day a record can be read on.** A record with a stay-good day
/// reads as stale once the day passes, and the stale note makes it longer; the
/// probe is read on a day past every day so the longest rendering is the one
/// measured.
fn last_day() -> jiff::civil::Date {
    jiff::civil::date(9999, 12, 31)
}

/// A thing as a read serves it, held so a run of records is measured beside it.
pub(crate) struct RecordRoom {
    entity: Entity,
    folded: Fold,
}

/// **A record's size as a read serves it, and the room one part has for it.**
struct Measured {
    size: usize,
    room: usize,
    /// The thing's own row and the room one answer has for it, **when the row
    /// alone does not fit**: then no record on the thing can, and the cause is
    /// the row.
    row_over: Option<(usize, usize)>,
}

impl Jojobot {
    /// **The size of a claim on a thing as a read of `state` serves it**, stamped as the widest the
    /// store can stamp it, and with no claim the size of the thing's own row. `None` for a thing
    /// the State does not hold.
    pub(crate) fn measure_claim(
        state: &jojobot_domain::log::claims::State,
        thing: &EntityId,
        claim: Option<&Fact>,
        now: jiff::Timestamp,
    ) -> Option<jojobot_domain::log::claims::ClaimSize> {
        let home = state.canonical_handle(&thing.0)?;
        let (entity, folded, _) = state.thing_as_read(&home.0, &state.declared_types())?;
        let Some(claim) = claim else {
            let (size, rest, widest) = read_of_a_thing(&entity, &folded);
            let room = record_room(rest, 0, widest);
            return Some(jojobot_domain::log::claims::ClaimSize {
                size,
                room,
                row: None,
            });
        };
        let inserted_at = Some(widest_stamp(now));
        let fact = Fact {
            home,
            inserted_at,
            ..claim.clone()
        };
        let measured = measure_record(&fact, &entity, folded, now);
        Some(jojobot_domain::log::claims::ClaimSize {
            size: measured.size,
            room: measured.room,
            row: measured.row_over,
        })
    }

    /// **A thing read once, so that many records can be asked whether they pass.**
    /// `Ok(None)` when the thing is nobody's or its read is one the State does not
    /// serve: a thing this cannot measure is not known to be over, so every record
    /// passes it, as in [`Jojobot::refuses_a_claim_too_big_to_read`]. `Err` is a read
    /// that failed (an outage or stored damage), which the caller refuses with.
    pub(crate) async fn room_for_records(
        &self,
        subject: &EntityId,
    ) -> Result<Option<RecordRoom>, MemoryError> {
        Ok(self
            .thing_as_read(subject)
            .await?
            .map(|(entity, folded)| RecordRoom { entity, folded }))
    }

    /// **Whether a record about to be created passes the write guard** beside
    /// the thing in `room`, given that the thing holds `held` records once the
    /// whole write has landed. The arithmetic is the guard's own, not a copy:
    /// a record that passes here is a record the guard lets in.
    pub(crate) fn record_passes(&self, room: &RecordRoom, new: &NewFact, held: usize) -> bool {
        let (size, room) = self.record_size_and_room(room, new, held);
        size <= room
    }

    /// **The same measurement as [`Self::record_passes`], as the two numbers it
    /// compares**: the record as a read serves it and the most characters one
    /// record on the thing can carry.
    pub(crate) fn record_size_and_room(
        &self,
        room: &RecordRoom,
        new: &NewFact,
        held: usize,
    ) -> (usize, usize) {
        let fact = prospective_fact(new, held, Some(widest_stamp(self.clock().now())));
        let measured = self.measured_beside(&fact, &room.entity, room.folded.clone());
        (measured.size, measured.room)
    }

    /// **The record measured beside a thing the caller supplies**, as the thing
    /// will read once the write has landed.
    fn measured_beside(&self, fact: &Fact, entity: &Entity, folded: Fold) -> Measured {
        // A claim written through a former spelling is served under the current
        // handle, in its address and its subject, so it is measured as that.
        let served = Fact {
            home: entity.id.clone(),
            subject: entity.id.clone(),
            ..fact.clone()
        };
        measure_record(&served, entity, folded, self.clock().now())
    }

    /// **The thing as a read serves it: its row and its folded fields**, in one
    /// targeted read for a current handle. Only a miss resolves a former handle;
    /// listing every entity on the ordinary path would make every write cost the
    /// size of the store.
    ///
    /// `Ok(None)` is a thing nobody holds. `Err` is a read that failed: an outage,
    /// stored damage or a thing the State does not serve.
    async fn thing_as_read(&self, id: &EntityId) -> Result<Option<(Entity, Fold)>, MemoryError> {
        let missed = |e: MemoryError| {
            if refuses_on(&e) {
                Err(e)
            } else {
                passes_unmeasured(id, &e);
                Ok(None)
            }
        };
        // A member's number is measured as the member, never as a thing nobody
        // holds, which no measure would refuse.
        let id = match self.row_handle(id).await {
            Ok(id) => id,
            Err(e) => return missed(e),
        };
        let scanned = match self.reads.scan_entity(&id) {
            Ok(Some(scanned)) => scanned,
            Ok(None) => {
                let current = match self.current_handle(&id).await {
                    Ok(current) => current,
                    Err(e) => return missed(e),
                };
                match self.reads.scan_entity(&current) {
                    Ok(Some(scanned)) => scanned,
                    Ok(None) => return Ok(None),
                    Err(e) => return missed(e),
                }
            }
            Err(e) => return missed(e),
        };
        Ok(scanned.entity.map(|entity| (entity, scanned.fields)))
    }
}

/// **A read of one thing with facts asked for, before any fact is added**: the
/// size of the thing's own row, the size of the rest of the answer, and the size
/// of the pointer that names what comes after a part. The same three numbers
/// `fit_recall` spends against the ceiling.
fn read_of_a_thing(entity: &Entity, folded: &Fold) -> (usize, usize, usize) {
    let mut object = crate::memory::wire::entity_json(entity);
    object["fields"] = folded
        .iter()
        .map(|(key, value)| (key.clone(), serde_json::Value::from(value.as_str())))
        .collect::<serde_json::Map<_, _>>()
        .into();
    object["as_of"] = "9999-12-31".into();
    object["facts"] = serde_json::json!([]);
    let skeleton = object.to_string().chars().count() + 1;
    let envelope = read_envelope(entity.kind.as_token());
    let rest = envelope.to_string().chars().count() + crate::status_bar::widest_status_bar();
    let widest = crate::answer::widest_not_shown("objects");
    (skeleton, rest, widest)
}

/// **The answer of a read of one thing, less the thing**: every key `recall` can
/// add to an answer beside its objects, each at the width it can grow to. The
/// guard keeps this much back, so a key `recall` adds and this lacks is room the
/// guard does not keep.
pub(crate) fn read_envelope(kind: &str) -> serde_json::Value {
    serde_json::json!({
        "count": 1,
        "objects": [],
        "built_on": null,
        "record_history_unreached": null,
        "values": null,
        "overdue_as_of": null,
        "overdue_excluded": null,
        "overdue_excluded_because": crate::memory::left_out::widest_overdue_excluded_because(kind),
        "ready_note": crate::memory::left_out::widest_ready_note(),
        "ready_left_out": crate::memory::left_out::widest_ready_left_out(),
        "near_day": null,
        "near_within_days": null,
        "near_clock": null,
        "near_unplaced": null,
        "withheld": 0,
        "archived_excluded": 0,
        "merged_excluded": 0,
        "teaching": [crate::teaching::CLAIMS_TEACHING],
    })
}

/// **The room for one record beside this thing**, and its row when that is over.
fn room_beside(entity: &Entity, folded: &Fold) -> (usize, Option<(usize, usize)>) {
    let (skeleton, rest, widest) = read_of_a_thing(entity, folded);
    let row_room = record_room(rest, 0, widest);
    (
        record_room(rest, skeleton, widest),
        (skeleton > row_room).then_some((skeleton, row_room)),
    )
}

/// **A record as a read of its thing serves it, in characters.** The write
/// refusal and the boot both ask this, so the two cannot come to disagree about
/// what fits.
fn record_size(fact: &Fact, now: jiff::Timestamp) -> usize {
    // Stamped as the widest the store can stamp it, whatever the record
    // carries now: a stamp prints from 20 to 30 characters, and a record
    // that fits only with a short one would stop fitting on the next edit.
    let mut stamped = fact.clone();
    stamped.inserted_at = Some(widest_stamp(now));
    // The same reasoning for the three words an edit can change: a record
    // measured in its longest spelling of each does not grow when an edit
    // archives it, settles it or restates how it is known, so a record that
    // fits stays editable and a record already over stays repairable.
    stamped.status = FactStatus::Archived;
    stamped.standing = Standing::Settled;
    stamped.provenance = Provenance::Observation;
    let record = crate::memory::wire::fact_json(&stamped, last_day(), Some(WIDEST_REVISION_COUNT));
    record.to_string().chars().count() + 1
}

/// **A record about to land, measured beside the thing with its keys folded on.**
fn measure_record(
    fact: &Fact,
    entity: &Entity,
    mut folded: Fold,
    now: jiff::Timestamp,
) -> Measured {
    // The describing keys stay on their claim and never reach the thing.
    let describing = crate::seed::describing_keys();
    for (key, value) in &fact.fields {
        if !describing.contains(key) {
            folded.insert(key.clone(), value.clone());
        }
    }
    let (room, row_over) = room_beside(entity, &folded);
    Measured {
        size: record_size(fact, now),
        room,
        row_over,
    }
}

/// **A stored record no answer could carry whole**, as the write refusal
/// measures it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredOver {
    /// The thing the record is on.
    pub thing: String,
    /// The record's address, which an edit reaches it through.
    pub address: String,
}

/// **What a pass over the stored records found.**
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StoredScan {
    /// How many records were measured.
    pub measured: usize,
    /// The records that do not fit, in the order the scan held them.
    pub over: Vec<StoredOver>,
    /// The things whose own name, aliases and keys do not fit, so that no record
    /// on them can. Each is named once, and its records are not repeated above.
    pub things_over: Vec<(String, usize, usize)>,
}

/// **Every stored record that no answer could carry whole**, found in a scan the
/// caller already holds. The measure is the one the write refusal uses.
pub fn stored_records_over_the_ceiling(
    scan: &[jojobot_domain::memory::search::DocScan],
    now: jiff::Timestamp,
) -> StoredScan {
    let mut found = StoredScan::default();
    for doc in scan {
        let Some(entity) = &doc.entity else {
            continue;
        };
        // A folded handle holds nothing of its own, and a read of it serves no
        // records.
        if entity.merged_into.is_some() {
            continue;
        }
        // **The thing's own name, aliases and keys are asked once**, because when
        // they do not fit no record on the thing can, and naming every record
        // for it would be a hundred lines for one cause.
        let (room, row_over) = room_beside(entity, &doc.fields);
        if let Some((skeleton, row_room)) = row_over {
            found.measured += doc.facts.len();
            found
                .things_over
                .push((entity.id.to_string(), skeleton, row_room));
            continue;
        }
        for fact in &doc.facts {
            // Archived records cannot be edited to shorten them.
            if fact.status == FactStatus::Archived {
                continue;
            }
            found.measured += 1;
            if record_size(fact, now) > room {
                found.over.push(StoredOver {
                    thing: entity.id.to_string(),
                    address: fact.address().to_string(),
                });
            }
        }
    }
    found
}

/// **Which failed reads refuse a write whose size they could not measure.** An
/// outage and stored damage do: the thing may be over, and nothing says it is not
/// (rule 130).
pub(crate) fn refuses_on(error: &MemoryError) -> bool {
    matches!(
        error,
        MemoryError::Store(_) | MemoryError::StoredDamage { .. }
    )
}

/// **A read that did not refuse and did not find the thing is logged**, unless the
/// thing is simply nobody's.
fn passes_unmeasured(thing: &EntityId, error: &MemoryError) {
    if !matches!(error, MemoryError::UnknownEntity { .. }) {
        tracing::warn!(
            error = %error,
            %thing,
            "a size guard could not measure a thing and let the write pass",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jojobot_domain::memory::NewEntity;
    use jojobot_domain::testing::*;

    #[tokio::test]
    async fn the_scan_names_only_the_stored_record_over_the_ceiling() {
        let memory = crate::harness::Served::bare();
        let subject = EntityId("thing:alpha".into());
        memory
            .writes
            .add_entity(NewEntity::new(subject.clone(), "Alpha", "fixture"))
            .await
            .expect("the thing lands")
            .written()
            .expect("not blocked");
        let now = "2026-11-25T01:00:00Z".parse().expect("a moment");
        let mut addresses = Vec::new();
        for over in [true, false] {
            let mut new =
                build_new_fact(subject.clone(), "record", jiff::civil::date(2026, 11, 25));
            new.details = Some("x".into());
            let fact = memory
                .writes
                .capture(new)
                .await
                .expect("the record lands")
                .written()
                .expect("not blocked");
            let scan = memory.reads.scan().expect("the stored records read");
            let doc = scan
                .iter()
                .find(|doc| {
                    doc.entity
                        .as_ref()
                        .is_some_and(|entity| entity.id == subject)
                })
                .expect("the thing is scanned");
            let measured = measure_record(
                &fact,
                doc.entity.as_ref().expect("the thing"),
                doc.fields.clone(),
                now,
            );
            let length = if over {
                28_001
            } else {
                measured.room - measured.size
            };
            memory
                .writes
                .update_fact(
                    &fact.address(),
                    build_fact_patch().with_details(Some("x".repeat(length))),
                    &EntityId("bot:sigma".into()),
                )
                .await
                .expect("the edit lands")
                .written()
                .expect("not blocked");
            addresses.push(fact.address().to_string());
        }
        let scan = memory.reads.scan().expect("the stored records read");
        let doc = scan
            .iter()
            .find(|doc| {
                doc.entity
                    .as_ref()
                    .is_some_and(|entity| entity.id == subject)
            })
            .expect("the thing is scanned");
        let under = doc
            .facts
            .iter()
            .find(|fact| fact.address().to_string() == addresses[1])
            .expect("the stored record just under the ceiling");
        let measured = measure_record(
            under,
            doc.entity.as_ref().expect("the thing"),
            doc.fields.clone(),
            now,
        );
        assert_eq!(measured.room - measured.size, 1);
        let found = stored_records_over_the_ceiling(&scan, now);
        assert_eq!(
            found
                .over
                .iter()
                .map(|record| record.address.as_str())
                .collect::<Vec<_>>(),
            vec![addresses[0].as_str()]
        );
        assert!(found.things_over.is_empty());
    }

    /// **The guard keeps back room for every note a read adds about what it left
    /// out, at the width the note can grow to.** A note a read of one thing can
    /// carry, built by the one function the verb builds it with, fits inside
    /// what the envelope holds for it, so a record the guard lets through is
    /// still served under the ceiling beside the note.
    #[test]
    fn the_envelope_holds_room_for_the_notes_about_what_a_read_left_out() {
        use crate::memory::left_out;
        use jojobot_domain::log::claims::LeftOut;
        use jojobot_domain::memory::readiness::Ask;

        let envelope = read_envelope("work");
        let held = |key: &str| envelope[key].to_string().chars().count();

        // A read of one thing leaves that thing out for exactly one reason.
        for why in LeftOut::ALL {
            let because = std::collections::BTreeMap::from([(
                why,
                std::collections::BTreeMap::from([("work".to_string(), usize::MAX)]),
            )]);
            let owed = left_out::overdue_excluded_because(&because).expect("a note");
            assert!(held("overdue_excluded_because") >= owed.to_string().chars().count());
        }

        for ask in Ask::ALL {
            assert!(
                held("ready_note")
                    >= serde_json::json!(left_out::ready_note(ask))
                        .to_string()
                        .chars()
                        .count()
            );
        }
        for ask in [None, Some(Ask::Ready), Some(Ask::Plan)] {
            let note = left_out::ready_left_out(250, ask).expect("a note");
            assert!(held("ready_left_out") >= note.to_string().chars().count());
        }
    }
}
