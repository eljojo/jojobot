//! **A status word outside the words a work item or project accepts — named on
//! the write that put it there.**
//!
//! A status never refuses (rule 426): the word lands. What the answer owes the
//! writer is the three facts a refusal used to carry. Which words govern this
//! thing, that the word counts as not finished until the instance says what it
//! means, and the one write that says so.

use super::written::Landed;
use super::*;
use crate::answer::compose::Layer;
use jojobot_domain::log::claims::Reads;
use jojobot_domain::memory::kinds;

impl Landed<'_> {
    /// **Note it on the receipt when this write set a status that the thing's
    /// accepted words do not hold and the instance has not mapped.** Nothing
    /// unless `fact` is about a work item or a project and sets `status`. A word
    /// the five, the instance's columns or the governing project's columns hold
    /// is quiet, and so is a word mapped to a shipped one.
    pub(super) fn status_word(&self, fact: &Fact) -> Result<Option<Layer>, MemoryError> {
        let (subject, kind) = (&fact.subject, fact.subject.kind_token());
        let word = fact.fields.get(kinds::STATUS).map(|word| word.trim());
        let shipped = |word: &str| kinds::meaning_of(word, &Default::default()).is_some();
        let own = |word: &&str| kinds::holds_columns(kind) && !shipped(word);
        let Some(word) = word.filter(own) else {
            return Ok(None);
        };
        let instance = self.now.instance()?;
        if kinds::meaning_of(word, instance).is_some() {
            return Ok(None);
        }
        // The project whose columns govern it: the one it is filed under, or a project itself.
        let filed = self.now.thing(subject)?.row.parent;
        let project = |id: &EntityId| id.kind() == Some(EntityKind::PROJECT);
        let own = Some(subject.clone()).filter(project);
        let project = filed.filter(project).or(own);
        let board = project.as_ref();
        let board = board.map(|board| Reads::fields_from(&self.now, board));
        let accepted = kinds::accepted_words(instance, board.transpose()?.as_ref());
        if accepted.iter().any(|held| held == word) {
            return Ok(None);
        }
        let record = crate::orientation::instance_zone::INSTANCE_RECORD;
        let board = project.map(|project| format!(" or on {project} (that board only)"));
        let note = format!(
            "'{word}' is not one of the words this {kind} holds: {}. It counts as not finished. \
             One write in `sets` binds it: add it to `{}` on {record} (every board){}, or write \
             `{}{word}` on {record} set to the shipped word it means, one of {}.",
            accepted.join(", "),
            kinds::COLUMNS,
            board.unwrap_or_default(),
            kinds::STATUS_WORD,
            kinds::WORK_STATUSES.join(", "),
        );
        Ok(Some(Layer::core("status_word_note", note)))
    }
}
