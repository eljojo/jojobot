//! **A status word outside the words a work item or project accepts — named on
//! the write that put it there.**
//!
//! A status never refuses (rule 426): the word lands. What the answer owes the
//! writer is the three facts a refusal used to carry. Which words govern this
//! thing, that the word counts as not finished until the instance says what it
//! means, and the one write that says so.

use super::*;
use jojobot_domain::memory::kinds;

impl Jojobot {
    /// **Note it on the receipt when this write set a status that the thing's
    /// accepted words do not hold and the instance has not mapped.** A no-op
    /// unless `fact` is about a work item or a project and sets `status`. A word
    /// the five, the instance's columns or the governing project's columns hold
    /// is quiet, and so is a word mapped to a shipped one.
    ///
    /// A read failure leaves the note unworked and names it under `reads_left`.
    /// This bookkeeping must never be the reason the write fails or reads as one.
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, capture/add_entity/update_entity/update_fact.
    pub(crate) async fn note_status_word(&self, fact: &Fact, body: &mut serde_json::Value) {
        if !kinds::holds_columns(fact.subject.kind_token()) {
            return;
        }
        let Some(word) = fact.fields.get(kinds::STATUS).map(|word| word.trim()) else {
            return;
        };
        // A shipped word means itself whatever the instance maps, so it needs no
        // note and no read of the record.
        if kinds::meaning_of(word, &Default::default()).is_some() {
            return;
        }
        // Without the record the word cannot be called unmapped. Name the note
        // that could not be worked out instead of judging the word from no map.
        let instance = match self.instance_fields().await {
            Ok(instance) => instance,
            Err(error) => {
                super::reads_left::unchecked(
                    body,
                    super::reads_left::BOARD_WORD_NOTE,
                    "instance_fields",
                    &error,
                );
                return;
            }
        };
        if kinds::meaning_of(word, &instance).is_some() {
            return;
        }
        // **A board that cannot be read is named, never read as no board**: without its
        // columns a word the board holds would be called unmapped, a note that is wrong.
        let reads = super::reads_left::ReadsLeft::default();
        let project = match self.governing_project(&fact.subject).await {
            Ok(project) => project,
            Err(e) => {
                reads.left(super::reads_left::BOARD_WORD_NOTE, &fact.subject, &e);
                reads.note(body);
                return;
            }
        };
        let project_fields = match &project {
            Some(project) => match self.reads.fields(project).await {
                Ok(fields) => Some(fields),
                Err(e) => {
                    reads.left(super::reads_left::BOARD_WORD_NOTE, project, &e);
                    reads.note(body);
                    return;
                }
            },
            None => None,
        };
        let accepted = kinds::accepted_words(&instance, project_fields.as_ref());
        if accepted.iter().any(|held| held == word) {
            return;
        }
        let instance_record = crate::orientation::instance_zone::INSTANCE_RECORD;
        let board = match &project {
            Some(project) => format!(" or on {project} (that board only)"),
            None => String::new(),
        };
        let note = format!(
            "'{word}' is not one of the words this {} holds: {}. It counts as not finished. \
             One write in `sets` binds it: add it to `{}` on {instance_record} (every \
             board){board}, or write `{}{word}` on {instance_record} set to the shipped word it \
             means, one of {}.",
            fact.subject.kind_token(),
            accepted.join(", "),
            kinds::COLUMNS,
            kinds::STATUS_WORD,
            kinds::WORK_STATUSES.join(", "),
        );
        if let Some(object) = body.as_object_mut() {
            object.insert("status_word_note".into(), note.into());
        }
    }

    /// **The project whose columns govern a thing's status**: the project a work
    /// item is filed under, the project a project is filed under, or the project
    /// itself when it is filed under none. `None` for a thing filed under no
    /// project, and when the roster cannot be read.
    async fn governing_project(
        &self,
        subject: &EntityId,
    ) -> Result<Option<EntityId>, jojobot_domain::memory::MemoryError> {
        let Some(kind) = subject.kind() else {
            return Ok(None);
        };
        let held = self.reads.list_entities(Some(kind)).await?;
        let Some(entity) = held.iter().find(|entity| &entity.id == subject) else {
            return Ok(None);
        };
        let parent = entity
            .parent
            .clone()
            .filter(|parent| parent.kind() == Some(EntityKind::PROJECT));
        Ok(parent.or_else(|| (kind == EntityKind::PROJECT).then(|| subject.clone())))
    }
}
