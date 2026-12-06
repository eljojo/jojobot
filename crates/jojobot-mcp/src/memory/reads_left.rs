//! **What an answer could not work out because a read failed.** A read that
//! fails never reads as nothing (rule 130): a note an answer would have carried,
//! or a count it would have made, is not left off or computed from a default
//! without saying so. Each step whose read fails names here what it left,
//! and the answer carries one block saying so
//! (rule 498).

use std::sync::Mutex;

/// What one answer left unworked, collected across its steps. Shared by
/// reference, so a step deep in a verb can add to it.
#[derive(Default)]
pub(crate) struct ReadsLeft(Mutex<Vec<(&'static str, String)>>);

impl ReadsLeft {
    /// A landed write keeps its receipt when the kinds cannot be read, and names the default.
    pub(crate) async fn kinds(
        &self,
        reads: &jojobot_domain::log::claims::Reads,
    ) -> jojobot_domain::memory::kinds::KindSet {
        match reads.kind_set().await {
            Ok(kinds) => kinds,
            Err(error) => {
                self.left(RECEIPT_KINDS, "kind_set", &error);
                Default::default()
            }
        }
    }

    /// **Record that the answer could not work `what` out**, because `read`
    /// failed, after logging the failure.
    pub(crate) fn left(
        &self,
        what: &'static str,
        read: impl std::fmt::Display,
        error: &jojobot_domain::memory::MemoryError,
    ) {
        tracing::warn!(%error, what, read = %read, "a read failed, so an answer left something out");
        self.left_for(what, read);
    }

    /// **Record a note that was left for want of a read already named**, without
    /// logging a failure again. **A pair already held is not held twice**: two
    /// measures of one answer that fail on the same read name it once.
    pub(crate) fn left_for(&self, what: &'static str, read: impl std::fmt::Display) {
        let entry = (what, read.to_string());
        let mut held = self.0.lock().expect("never poisoned");
        if !held.contains(&entry) {
            held.push(entry);
        }
    }

    /// **The block the answer carries**, or nothing when nothing was left.
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, memory tools/start_here.
    pub(crate) fn block(&self) -> Option<serde_json::Value> {
        self.block_layers()
            .into_iter()
            .next()
            .map(|layer| layer.body)
    }

    /// The layers twin of [`ReadsLeft::block`]: the block as a core layer under `reads_left`.
    pub(crate) fn block_layers(&self) -> Vec<crate::answer::compose::Layer> {
        let left = self.0.lock().expect("never poisoned");
        if left.is_empty() {
            return Vec::new();
        }
        let block = serde_json::json!({
            "not_worked_out": left
                .iter()
                .map(|(what, read)| serde_json::json!({"what": what, "read": read}))
                .collect::<Vec<_>>(),
            "note": "A read failed, so what not_worked_out names was left off, or worked \
                     out from a default, rather than worked out from what is stored. \
                     The answer is otherwise as it was. Send the same call again to see \
                     whether it reads; for a boot_floor entry, retry the write or call \
                     start_here for the bot.",
        });
        vec![crate::answer::compose::Layer::new(
            KEY,
            crate::answer::compose::Kind::Core,
            crate::answer::compose::Tier::High,
            "start_here",
            block,
        )]
    }

    /// **Put the block on a receipt** when anything was left. A receipt that already
    /// carries the block, from another step's collector, gains these entries beside
    /// its own, so two collectors never overwrite each other.
    pub(crate) fn note(&self, body: &mut serde_json::Value) {
        let (Some(block), Some(object)) = (self.block(), body.as_object_mut()) else {
            return;
        };
        match object.get_mut(KEY) {
            Some(held) => {
                if let (Some(held), Some(more)) = (
                    held["not_worked_out"].as_array_mut(),
                    block["not_worked_out"].as_array(),
                ) {
                    // **A pair another collector already put on the receipt is not
                    // put on twice**, as `left_for` holds one pair once in a collector.
                    let fresh: Vec<_> = more.iter().filter(|entry| !held.contains(entry)).collect();
                    held.extend(fresh.into_iter().cloned());
                }
            }
            None => {
                object.insert(KEY.into(), block);
            }
        }
    }
}

/// The kinds used to render the receipt could not be read.
pub(crate) const RECEIPT_KINDS: &str = "receipt_kinds";

/// The key the block rides under.
pub(crate) const KEY: &str = "reads_left";

/// **The count of accounts a capture's receipt gives**: left off, since the claims
/// of the thing could not be read.
pub(crate) const ACCOUNT_COUNT: &str = "account_count";
/// **Which keys of a record reached the thing**: left unsaid, since the store could
/// not say which it holds off the thing.
pub(crate) const REACH_NOTE: &str = "reach_note";
/// **The role a bot claims by default**: not claimed, since the bot's fields could
/// not be read.
pub(crate) const CARRIED_ROLE: &str = "carried_role";
/// **The seat count of a boot**: worked out at the default, since the bot's fields
/// could not be read.
pub(crate) const SEAT_COUNT: &str = "seat_count";
/// **The note on a status word the board does not hold**: left off, since the
/// board that governs the thing could not be read.
pub(crate) const BOARD_WORD_NOTE: &str = "status_word_note";
/// **The keys that left the thing when a record came off it**: left off, since what
/// the thing held could not be read.
pub(crate) const KEYS_LEFT_NOTE: &str = "keys_left_note";
/// **The default policy a rhythm got**: left off, since what it holds could not be read.
pub(crate) const POLICY_NOTE: &str = "policy_note";
/// **The warning that a partially cleared rhythm still falls due**: left off,
/// since the rhythm's fields could not be read after the clear.
pub(crate) const HALF_CLEARED_SCHEDULE_NOTE: &str = "half_cleared_schedule_note";
/// **The emergency-reserve note of a thought**: left off, since the room could not be read.
pub(crate) const RESERVE_NOTE: &str = "reserve_note";
/// **The emergency-reserve note of a record**: left off, since the thing's fields could not be read.
pub(crate) const RECORD_RESERVE_NOTE: &str = "record_reserve_note";
/// **The boot floor a write was held to**: not measured, since the bot's fields,
/// claims or boot could not be read.
pub(crate) const BOOT_FLOOR: &str = "boot_floor";
/// **What rests on a claim that was just taken back**: not listed, since the read
/// of the claims worked out from it failed after the retraction landed.
pub(crate) const BUILT_ON_THIS: &str = "built_on_this";
/// **The pointing of the caller's bot at work it owns that a write moved**: not done,
/// since the read of the instance's record that says whether the status word means `now`
/// failed.
pub(crate) const WORKING_ON_FILL: &str = "working_on_fill";
/// **The stored due day**: not worked out, since the instance's status mapping
/// could not be read.
pub(crate) const DUE_ON: &str = "due_on";
/// **The keys of a write that equal the build's defaults**: not named, since the
/// State that holds the defaults could not answer.
pub(crate) const ECHOED_DEFAULTS: &str = "echoed_defaults";
/// **The keys an edit moved from a record's own fields to its settings**: not
/// named, since the read of which keys the record held off the thing failed.
pub(crate) const MOVED_TO_SETS: &str = "moved_to_sets";
/// **The teaching for taking the star off a rule**: not given, since the read of
/// whether the record was starred failed.
pub(crate) const STAR_TEACHING: &str = "star_teaching";
/// **The note that a claim may belong on a thing it names**: not made, since the
/// listing of things could not be read.
pub(crate) const POSSIBLE_SUBJECT_NOTE: &str = "possible_subject_note";
/// **The note that a key did not reach a thing the claim names**: not made, since
/// the listing or the fields of a named thing could not be read.
pub(crate) const KEYS_MISSED_NOTE: &str = "keys_missed_note";
/// **The note that the claim a capture was derived from is archived**: not made,
/// since the claims of the thing that holds the source could not be read.
pub(crate) const SOURCE_ARCHIVED_NOTE: &str = "source_archived_note";
/// **The question about a creation that resembles a thing the session was shown**:
/// not asked, since the listing of that kind could not be read.
pub(crate) const NEAR_NAME_QUESTION: &str = "near_name_question";

/// **Say on a receipt that a check was not made**, after logging the failure. A
/// receipt that carries no such note must never read as one whose check found
/// nothing (rule 130).
pub(crate) fn unchecked(
    body: &mut serde_json::Value,
    what: &'static str,
    read: impl std::fmt::Display,
    error: &jojobot_domain::memory::MemoryError,
) {
    let left = ReadsLeft::default();
    left.left(what, read, error);
    left.note(body);
}
