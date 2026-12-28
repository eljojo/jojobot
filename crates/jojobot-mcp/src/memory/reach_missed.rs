//! **A write whose keys landed on its subject says so when a thing it names got
//! none of them** (rule 456, beside the receipt's `reached_the_thing` line).
//!
//! A fact can be filed on the company that services an object, with the object
//! named in the refs or the words. The keys the caller sent in `sets` landed on
//! the subject, and the named thing holds none: the receipt says where they
//! went, so the writer can move them. It is silent when the caller sent no key
//! in `sets`, when no other thing is named in full, and when the named thing
//! holds one of the keys. Every receipt lists the things; a session reads the
//! sentence about them once, under `keys_missed_note`.

use super::possible_subject::{claim_text, points_at};
use super::written::Landed;
use super::*;
use crate::answer::compose::Layer;
use jojobot_domain::log::claims::Reads;

/// **How many things one sentence names.**
const NAMED_AT_MOST: usize = 3;

impl Landed<'_> {
    /// **Say which named things received none of the keys the caller sent in
    /// `sets` that reached the subject.** `sent` is what the caller put in `sets`,
    /// so a key jojobot computed (a check-in's outcome and dates, the review
    /// stamp, a due moment) is never reported as a landing.
    pub(super) fn keys_missed(
        &self,
        fact: &Fact,
        sent: &[String],
        reached: &[String],
    ) -> Result<Vec<Layer>, MemoryError> {
        let landed: Vec<&String> = sent.iter().filter(|key| reached.contains(*key)).collect();
        if landed.is_empty() {
            return Ok(Vec::new());
        }
        let (known, text) = (self.now.rows()?, claim_text(fact));
        let subject = known.iter().find(|entity| entity.id == fact.subject);
        let parent = subject.and_then(|entity| entity.parent.as_ref());
        // **The named things, refs first**, in the order a reader sees them. A thing the build
        // supplies has no badge: it is part of the software, never a thing the operator's keys
        // belong on.
        let in_words = jojobot_domain::memory::words::named_in_full(&text, &known);
        let in_words = in_words
            .into_iter()
            .filter(|entity| entity.badge.is_some() && !points_at(fact, parent, &text, &entity.id));
        let named = (fact.refs.iter().map(|id| (id, "refs")))
            .chain(in_words.map(|entity| (&entity.id, "words")));
        let mut missed: Vec<(&EntityId, &str)> = Vec::new();
        for (id, how) in named {
            if missed.len() < NAMED_AT_MOST
                && *id != fact.subject
                && !missed.iter().any(|(seen, _)| *seen == id)
            {
                // One that cannot be read is left out alone, and the receipt says so.
                let held = Reads::fields_from(&self.now, id).map(Some);
                let held = self.or_left(super::reads_left::KEYS_MISSED_NOTE, held);
                if held.is_some_and(|held| !landed.iter().any(|key| held.contains_key(*key))) {
                    missed.push((id, how));
                }
            }
        }
        if missed.is_empty() {
            return Ok(Vec::new());
        }
        let keys: Vec<_> = landed.iter().map(|key| key.as_str()).collect();
        let handles: Vec<_> = missed.iter().map(|(id, _)| id.to_string()).collect();
        let things: Vec<_> = (missed.iter())
            .map(|(id, how)| format!("{id}, named in your {how},"))
            .collect();
        let said = format!(
            "{} landed on {}; {} did not receive {}",
            keys.join(", "),
            fact.subject,
            things.join(" and "),
            if landed.len() == 1 { "it" } else { "them" },
        );
        Ok(vec![
            Layer::core("a_named_thing_did_not_receive_them", handles),
            crate::answer::receipt_note("keys_missed_note", said),
        ])
    }
}
