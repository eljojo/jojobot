//! **How many live records a thing holds before a write must give.**
//!
//! A thread is the container built for an ongoing line in a life, and a line
//! that can always be appended to grows until it is too dear to read whole. So
//! a thread holds [`THREAD_RECORDS`] live records unless it carries a setting of
//! its own, and a write that would add one more is refused with nothing
//! written. The writer chooses what gives.
//!
//! **The interface takes any thing; only the thread has a default.** A thing of
//! another kind is bound only when it carries the setting.
//!
//! **A thought is not counted here.** A thought is a claim on a bot, and a
//! thread's ceiling for the bots that write thoughts into it is
//! [`THOUGHT_CAPACITY`](super::THOUGHT_CAPACITY), which this module leaves as it
//! was.

use super::seats::ORGANIZING_POINTER;
use super::{
    Declined, EntityId, Fact, MemoryError, Shown, THOUGHT_BODY_CAP, THOUGHT_CAPACITY, decline,
};
use crate::log::claims::Room;

/// **The key a thing's own record ceiling is read from.** An ordinary field,
/// folded like any other. The spelling is stored in a fields bag and nothing
/// outside this process declares it, so a case pins the literal.
pub const RECORD_CAPACITY: &str = "record_capacity";

/// **How many live records a thread holds when it carries no setting.**
pub const THREAD_RECORDS: usize = 3;

/// **The refusal a ceiling key gets for a value it cannot hold, or none.** The
/// one place that says what each ceiling key accepts, so a write is judged by
/// the same words wherever it arrives (rule 498). A record ceiling is a whole
/// number of one or more: zero would make a thing unwritable. A thought's
/// capacity and body cap are a whole number of zero or more. A key that is not a
/// ceiling is not judged. The key is matched trimmed, as the store keeps it.
///
/// The read stays lenient on purpose: a store that already holds a bad value
/// still boots and reads it as the default.
pub fn ceiling_value_refusal(key: &str, value: &str) -> Option<MemoryError> {
    let named = key.trim();
    let (least, form) = match named {
        RECORD_CAPACITY => (1, "one or more"),
        THOUGHT_CAPACITY | THOUGHT_BODY_CAP => (0, "zero or more"),
        _ => return None,
    };
    if value.trim().parse::<usize>().is_ok_and(|n| n >= least) {
        return None;
    }
    Some(MemoryError::InvalidFact(format!(
        "'{named}' holds a whole number of {form}, and '{value}' is not one. Send it again \
         with a number such as 5, or leave the key off to leave the container without that \
         ceiling"
    )))
}

/// **The label on a record jojobot writes about an act of its own**, a field of
/// that record and never of the thing: the history of a restore, the reason a
/// rename was let through. The act asked for no record, so the record forces no
/// decision about what to keep and takes no slot (see [`takes_no_slot`]). The
/// value names the act. Written by jojobot, and never by a caller. The spelling
/// is stored with the record and nothing outside this process declares it, so a
/// case pins the literal.
pub const ENGINE_RECORD: &str = "engine_record";

/// **The act named on the one record that holds what release notes a bot was
/// told**, as the value of [`ENGINE_RECORD`]. The record is rewritten in place by
/// each start that tells the bot more, and it is not one of the bot's rules.
pub const RELEASE_NOTES_RECORD: &str = "release_notes";

/// **Whether a claim that writes this key takes no slot under a record ceiling**: the
/// review mark and a record jojobot wrote about an act of its own.
pub fn takes_no_slot(key: &str) -> bool {
    [super::review::REVIEW_MARK, ENGINE_RECORD].contains(&key)
}

/// **A thing holds as many live claims as its ceiling allows**, and the write would add past it.
/// The claims ride on the refusal. A capture may take the one-claim reserve, and a merge may not.
pub fn past_its_ceiling(
    subject: &EntityId,
    &Room { limit, set, .. }: &Room,
    held: Vec<Fact>,
    adding: usize,
    merging: bool,
) -> Box<Declined> {
    let (live, excess) = (held.len(), (held.len() + adding).saturating_sub(limit));
    let (ours, whose) = match set {
        true => ("setting", "set on the thing"),
        false => ("default", "the default for a thread"),
    };
    let brings = match adding {
        0 => "this change would make it a thread holding that many".to_string(),
        more if merging => format!(
            "this merge brings {more} more. The merged thing folds to the lower of the two \
             things' own numbers, and the ceiling named here is that one"
        ),
        more => format!("this call brings {more} more"),
    };
    let borrow = match !merging && adding == 1 && live == limit {
        true => {
            " Or send this capture again with `borrow: true`, which lands the one claim over \
                 the ceiling, once; archive one afterwards to repay it."
        }
        false => "",
    };
    let say = format!(
        "'{subject}' holds {live} live records, its ceiling is {limit} ({whose}), and {brings}. \
         Make room by one of four routes. REWRITE: edit one of the records above in place with \
         update_fact, because an edit adds no record. ARCHIVE: archive {} of the records above \
         with update_fact (status: archived, and details saying why it no longer earns its slot), \
         then send this call again. SPLIT: when what is held has grown into a second line, make a \
         child of '{subject}' with add_entity (its parent set to '{subject}') and capture the \
         detail there. DOCUMENT: when the weight is long text, put it in a document with \
         put_document and keep one short record here that points at it. Raising `record_capacity` \
         (a bot above the writers into '{subject}' sets it) is for a thing whose job has grown, \
         never a way around these four routes.{borrow} {ORGANIZING_POINTER}",
        excess.max(1)
    );
    let routes = ["rewrite", "archive", "split", "document"].map(String::from);
    decline("OverCapacity", subject, say)
        .showing("live", Shown::Count(live))
        .showing("ceiling", Shown::Count(limit))
        .showing("ceiling_from", Shown::Word(ours.to_string()))
        .showing("adding", Shown::Count(adding))
        .showing("archive_needed", Shown::Count(excess))
        .showing("records", Shown::Claims(held))
        .showing("routes", Shown::Words(routes.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Each ceiling key's edge.** A record ceiling of zero would make a thing
    /// unwritable, so it starts at one; a thought's capacity and body cap keep
    /// the zero they have always taken. The literals are the stored spellings.
    #[test]
    fn each_ceiling_key_accepts_exactly_its_own_edge() {
        let accepts = |key: &str, value: &str| ceiling_value_refusal(key, value).is_none();
        assert!(!accepts("record_capacity", "0"));
        assert!(accepts("record_capacity", "1"));
        assert!(accepts(" record_capacity ", " 5 "));
        for bad in ["three", "-2", "2.5", "", " "] {
            assert!(!accepts("record_capacity", bad), "{bad:?}");
        }
        assert!(accepts("thought_capacity", "0"));
        assert!(accepts("thought_body_cap", "0"));
        assert!(!accepts("thought_capacity", "-1"));
        assert!(!accepts("thought_body_cap", "many"));
        assert!(
            accepts("any_other_key", "three"),
            "only ceilings are judged"
        );
    }

    /// A key that is the same spelling in storage as in this constant is
    /// pinned here, because nothing outside this process declares it.
    #[test]
    fn the_setting_is_spelled_record_capacity() {
        assert_eq!(RECORD_CAPACITY, "record_capacity");
        assert_eq!(ENGINE_RECORD, "engine_record");
        assert_eq!(THREAD_RECORDS, 3);
    }
}
