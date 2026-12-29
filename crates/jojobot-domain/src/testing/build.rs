//! **The one place a test builds a fact, an edit or a message.** A case names a
//! constructor here and then each value it needs, so a change of one of these
//! types is a change of this file.
//!
//! Gated behind `feature = "testing"` (and `cfg(test)` in this crate), so no
//! production binary holds it. The bar refuses a test that builds one of these
//! types in any other place.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date};

use crate::app::AppStamp;
use crate::log::claims::ClaimBody;
use crate::log::claims::turn::Turn;
use crate::log::{ObjectId, RecordId};
use crate::mailbox::{Message, MessageId, MessageState, NewMessage, TakenBy};
use crate::memory::done_gate::Override;
use crate::memory::text_edit::TextEdit;
use crate::memory::{
    ClaimAttributes, Edge, EntityId, EntityPatch, Fact, FactAddress, FactId, FactPatch, FactStatus,
    MemoryError, Provenance, Receipt, Standing,
};

/// **A new claim as a case sends it**: the thing it is about, and what is said of it. The doors a
/// case writes through split it into the two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFact {
    pub subject: EntityId,
    pub content: String,
    pub details: Option<String>,
    pub provenance: Provenance,
    pub standing: Option<Standing>,
    pub status: FactStatus,
    pub recorded_at: Date,
    pub attributes: ClaimAttributes,
    pub edge: Option<Edge>,
    pub fields: BTreeMap<String, String>,
    pub refs: Vec<EntityId>,
    pub derived_from: Option<FactAddress>,
    pub receipt: Option<Receipt>,
    pub app_stamp: Option<AppStamp>,
    pub drop: Option<FactAddress>,
    pub drop_because: Option<String>,
    pub borrow: bool,
    /// The bot whose run writes the claim, for a call that has no job to say it.
    pub written_by_bot: Option<EntityId>,
    /// The run the claim is written in.
    pub session: Option<String>,
    pub sets: BTreeSet<String>,
    pub derived: BTreeSet<String>,
    pub verb_labels: BTreeSet<String>,
    pub needs_override: Option<Override>,
}

impl NewFact {
    /// What is said, without the thing it is said of.
    pub fn said(self) -> FactPatch {
        FactPatch {
            content: Some(self.content),
            details: self.details,
            provenance: Some(self.provenance),
            standing: self.standing,
            status: Some(self.status),
            recorded_at: Some(self.recorded_at),
            happened_at: self.attributes.happened_at,
            happened_through: self.attributes.happened_through,
            stale_after: self.attributes.stale_after,
            edge: self.edge,
            fields: self.fields,
            refs: self.refs,
            derived_from: self.derived_from,
            receipt: self.receipt,
            app_stamp: self.app_stamp,
            drop: self.drop,
            drop_because: self.drop_because,
            borrow: self.borrow,
            session: self.session,
            sets: self.sets,
            derived: self.derived,
            verb_labels: self.verb_labels,
            needs_override: self.needs_override,
            ..Default::default()
        }
    }

    /// This claim captured in `turn`.
    pub fn captured(self, turn: &mut Turn<'_>) -> Result<RecordId, MemoryError> {
        let (thing, said) = self.split();
        turn.capture(&thing, said)
    }

    /// The thing and what is said of it.
    pub fn split(self) -> (EntityId, FactPatch) {
        (self.subject.clone(), self.said())
    }
}

/// A claim about `subject` as a capture takes it.
pub fn build_new_fact(subject: EntityId, content: impl Into<String>, recorded_at: Date) -> NewFact {
    NewFact {
        subject,
        content: content.into(),
        details: None,
        provenance: Provenance::default(),
        standing: None,
        status: FactStatus::default(),
        recorded_at,
        attributes: ClaimAttributes::default(),
        edge: None,
        fields: BTreeMap::new(),
        refs: Vec::new(),
        derived_from: None,
        receipt: None,
        app_stamp: None,
        drop: None,
        drop_because: None,
        borrow: false,
        written_by_bot: None,
        session: None,
        sets: Default::default(),
        derived: Default::default(),
        verb_labels: Default::default(),
        needs_override: None,
    }
}

/// A stored claim about `home`.
pub fn build_fact(
    id: FactId,
    home: EntityId,
    content: impl Into<String>,
    recorded_at: Date,
) -> Fact {
    Fact::about(id, home, content, recorded_at)
}

/// A claim as the log holds it.
pub fn build_claim_body(
    label: impl Into<String>,
    home: ObjectId,
    content: impl Into<String>,
    recorded_at: Date,
) -> ClaimBody {
    ClaimBody::about(label, home, content, recorded_at)
}

/// An edit of a claim that names no change.
pub fn build_fact_patch() -> FactPatch {
    FactPatch::default()
}

/// An edit of an entity that names no change.
pub fn build_entity_patch() -> EntityPatch {
    EntityPatch::default()
}

/// A message to post.
pub fn build_new_message(
    to: EntityId,
    body: impl Into<String>,
    sender: impl Into<String>,
    sent_at: Timestamp,
) -> NewMessage {
    NewMessage {
        to,
        body: body.into(),
        subject: None,
        sender: sender.into(),
        sent_at,
        in_reply_to: None,
        supersedes: None,
        posted_by_session: None,
    }
}

/// A message on the board that nobody has taken.
pub fn build_message(
    id: MessageId,
    to: EntityId,
    body: impl Into<String>,
    sender: impl Into<String>,
    sent_at: Timestamp,
) -> Message {
    Message {
        id,
        to,
        body: body.into(),
        subject: None,
        sender: sender.into(),
        sent_at,
        state: MessageState::New,
        notes: None,
        in_reply_to: None,
        supersedes: None,
        superseded_by: None,
        taken_by: None,
        sender_mail_waiting_at_send: None,
        posted_by_session: None,
    }
}

/// Each `with_` method sets one value and hands the whole back.
macro_rules! setters {
    ($(#[$doc:meta])* $trait:ident for $type:ty { $($method:ident => $field:ident: $value:ty,)* }) => {
        $(#[$doc])*
        pub trait $trait: Sized {
            $(fn $method(self, $field: $value) -> Self;)*
        }

        impl $trait for $type {
            $(fn $method(mut self, $field: $value) -> Self {
                self.$field = $field;
                self
            })*
        }
    };
}

setters!(NewFactSetters for NewFact {
    with_subject => subject: EntityId,
    with_content => content: String,
    with_details => details: Option<String>,
    with_provenance => provenance: Provenance,
    with_standing => standing: Option<Standing>,
    with_status => status: FactStatus,
    with_recorded_at => recorded_at: Date,
    with_attributes => attributes: ClaimAttributes,
    with_edge => edge: Option<Edge>,
    with_fields => fields: BTreeMap<String, String>,
    with_refs => refs: Vec<EntityId>,
    with_derived_from => derived_from: Option<FactAddress>,
    with_receipt => receipt: Option<Receipt>,
    with_app_stamp => app_stamp: Option<AppStamp>,
    with_drop => drop: Option<FactAddress>,
    with_drop_because => drop_because: Option<String>,
    with_borrow => borrow: bool,
    with_written_by_bot => written_by_bot: Option<EntityId>,
    with_session => session: Option<String>,
    with_sets => sets: BTreeSet<String>,
    with_derived => derived: BTreeSet<String>,
    with_verb_labels => verb_labels: BTreeSet<String>,
    with_needs_override => needs_override: Option<Override>,
});

setters!(FactSetters for Fact {
    with_id => id: FactId,
    with_home => home: EntityId,
    with_subject => subject: EntityId,
    with_content => content: String,
    with_details => details: Option<String>,
    with_provenance => provenance: Provenance,
    with_standing => standing: Standing,
    with_status => status: FactStatus,
    with_recorded_at => recorded_at: Date,
    with_attributes => attributes: ClaimAttributes,
    with_inserted_at => inserted_at: Option<Timestamp>,
    with_receipt => receipt: Option<Receipt>,
    with_app_stamp => app_stamp: Option<AppStamp>,
    with_written_by_another => written_by_another: bool,
    with_edge => edge: Option<Edge>,
    with_fields => fields: BTreeMap<String, String>,
    with_refs => refs: Vec<EntityId>,
    with_derived_from => derived_from: Option<FactAddress>,
    with_stands_for => stands_for: Vec<FactAddress>,
    with_sets => sets: BTreeSet<String>,
    with_reaching => reaching: BTreeSet<String>,
    with_field_links => field_links: BTreeMap<String, Vec<EntityId>>,
});

setters!(ClaimBodySetters for ClaimBody {
    with_label => label: String,
    with_home => home: ObjectId,
    with_content => content: String,
    with_details => details: Option<String>,
    with_provenance => provenance: Provenance,
    with_standing => standing: Standing,
    with_status => status: FactStatus,
    with_recorded_at => recorded_at: Date,
    with_attributes => attributes: ClaimAttributes,
    with_edge => edge: Option<(String, ObjectId)>,
    with_derived_from => derived_from: Option<RecordId>,
    with_refs => refs: Vec<ObjectId>,
    with_stands_for => stands_for: Vec<RecordId>,
    with_receipt => receipt: Option<Receipt>,
    with_app => app: Option<AppStamp>,
    with_inserted_at => inserted_at: Option<Timestamp>,
});

setters!(FactPatchSetters for FactPatch {
    with_content => content: Option<String>,
    with_details => details: Option<String>,
    with_text_edit => text_edit: Option<TextEdit>,
    with_status => status: Option<FactStatus>,
    with_recorded_at => recorded_at: Option<Date>,
    with_happened_at => happened_at: Option<Date>,
    with_clear_happened_at => clear_happened_at: bool,
    with_happened_through => happened_through: Option<Date>,
    with_clear_happened_through => clear_happened_through: bool,
    with_provenance => provenance: Option<Provenance>,
    with_standing => standing: Option<Standing>,
    with_receipt => receipt: Option<Receipt>,
    with_edge => edge: Option<Edge>,
    with_clear_edge => clear_edge: bool,
    with_fields => fields: BTreeMap<String, String>,
    with_clear_fields => clear_fields: Vec<String>,
    with_derived_from => derived_from: Option<FactAddress>,
    with_clear_derived_from => clear_derived_from: bool,
    with_stands_for => stands_for: Option<Vec<FactAddress>>,
    with_clear_stands_for => clear_stands_for: bool,
    with_stale_after => stale_after: Option<Date>,
    with_clear_stale_after => clear_stale_after: bool,
    with_confirmed_by_user => confirmed_by_user: bool,
    with_released_by => released_by: Option<String>,
    with_session => session: Option<String>,
    with_sets => sets: BTreeSet<String>,
    with_derived => derived: BTreeSet<String>,
    with_expected_revision => expected_revision: Option<usize>,
    with_needs_override => needs_override: Option<Override>,
});

setters!(EntityPatchSetters for EntityPatch {
    with_name => name: Option<String>,
    with_aliases => aliases: Option<Vec<String>>,
    with_source => source: Option<String>,
    with_crm => crm: Option<String>,
    with_session => session: Option<String>,
    with_override_token => override_token: Option<String>,
    with_override_reason => override_reason: Option<String>,
});

setters!(NewMessageSetters for NewMessage {
    with_to => to: EntityId,
    with_body => body: String,
    with_subject => subject: Option<String>,
    with_sender => sender: String,
    with_sent_at => sent_at: Timestamp,
    with_in_reply_to => in_reply_to: Option<MessageId>,
    with_supersedes => supersedes: Option<MessageId>,
    with_posted_by_session => posted_by_session: Option<String>,
});

setters!(MessageSetters for Message {
    with_id => id: MessageId,
    with_to => to: EntityId,
    with_body => body: String,
    with_subject => subject: Option<String>,
    with_sender => sender: String,
    with_sent_at => sent_at: Timestamp,
    with_state => state: MessageState,
    with_notes => notes: Option<String>,
    with_in_reply_to => in_reply_to: Option<MessageId>,
    with_supersedes => supersedes: Option<MessageId>,
    with_superseded_by => superseded_by: Option<MessageId>,
    with_taken_by => taken_by: Option<TakenBy>,
    with_sender_mail_waiting_at_send => sender_mail_waiting_at_send: Option<usize>,
    with_posted_by_session => posted_by_session: Option<String>,
});
