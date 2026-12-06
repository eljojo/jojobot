//! **Closing many messages in one call**, so closing mail costs what reading it
//! does. One shared-State decision validates all IDs and one append closes them.
//! A refusal or failed commit leaves every message as it was.

use super::*;

/// The most messages one call closes.
const MOST_IDS: usize = 200;

impl Jojobot {
    /// **Close every message named, or none.** Every id is checked before any is
    /// written: one that names nothing, that cannot be read, that is in another
    /// box or in a person's refuses the call, names that id, and leaves every
    /// message as it was. A message already processed is left alone and counted,
    /// which is what makes a resend of the same call safe.
    // TEMPORARY(9.3.6) `q-936-answer-s6-post-verb-joins-as-layers` off the composer, mark_processed.
    pub(super) async fn close_many(
        &self,
        args: &MarkProcessedArgs,
        ids: &[String],
        acting: mailbox::Acting<'_>,
    ) -> Result<CallToolResult, McpError> {
        if args.quarantine.is_some() {
            return Ok(misused(
                "Nothing was written: `message_ids` closes messages, and a quarantine is a \
                 decision about one. Quarantine them one at a time with `message_id`.",
            ));
        }
        let mut wanted: Vec<MessageId> = Vec::new();
        for id in ids.iter().map(|id| id.trim()) {
            let id = MessageId(id.to_string());
            if !wanted.contains(&id) {
                wanted.push(id);
            }
        }
        if wanted.is_empty() || wanted.len() > MOST_IDS {
            return Ok(misused(format!(
                "Nothing was written: `message_ids` names {} messages, and a call closes from 1 \
                 to {MOST_IDS}. Send the ids in calls of that size.",
                wanted.len()
            )));
        }
        let mine = match self.my_box(args.sid.as_deref()).await {
            Ok(mine) => mine,
            Err(refused) => return Ok(refused),
        };
        let held = match self.mailboxes.messages_by_id(&wanted).await {
            Ok(messages) => messages
                .into_iter()
                .map(|message| (message.id.clone(), message))
                .collect::<std::collections::BTreeMap<_, _>>(),
            Err(error) => return mailbox_declined(error),
        };
        for id in &wanted {
            let located = held.get(id);
            if let Some(refused) = self
                .privacy_refusal(id, located)
                .await
                .map_err(mailbox_error)?
            {
                return Ok(refused);
            }
            let Some(message) = located else {
                // Prepare distinguishes an unknown id from a quarantined card before any append.
                continue;
            };
            if message.mailbox != mine.name {
                return mailbox_declined(MailboxError::NotYourMessage {
                    attempted: id.to_string(),
                    mailbox: message.mailbox.as_str().to_string(),
                    by: mine.name.as_str().to_string(),
                });
            }
        }
        let processed =
            match jojobot_domain::request::armed(jojobot_domain::log::claims::job::within(
                self.mail_job(args.sid.as_deref()),
                self.mailboxes
                    .process(&wanted, &mine.name, args.notes.as_deref(), acting),
            ))
            .await
            {
                Ok(processed) => processed,
                Err(error) => return mailbox_declined(error),
            };
        let mut changed = crate::changed::Changed::default();
        let mut closed = Vec::new();
        for step in &processed.transitions {
            changed = changed.and(crate::changed::Changed::value(
                step.message.as_str(),
                crate::changed::STATE,
                Some(step.from.as_token()),
                Some(mailbox::MessageState::Processed.as_token()),
            ));
            closed.push(step.message.as_str());
        }
        let mut already = Vec::new();
        let mut superseded = Vec::new();
        let mut stored = None;
        for message in &processed.messages {
            if closed.contains(&message.id.as_str()) {
                if stored.is_none() {
                    stored = message.notes.clone();
                }
            } else if message.state == mailbox::MessageState::Processed {
                already.push(message.id.clone());
            } else {
                superseded.push(message.id.clone());
            }
        }
        // **With an id the call is finished when every message is closed**, which
        // spends the id: the same call sent again then finds them closed and is
        // answered as such, and writes nothing.
        jojobot_domain::request::finished();
        if let Some(first) = closed.first() {
            self.beat("mark_processed", first, args.sid.as_deref())
                .await;
        }
        let mut body = serde_json::json!({
            "processed": closed.len(),
            "ids": closed,
            "already_processed": already.iter().map(MessageId::as_str).collect::<Vec<_>>(),
        });
        // **Named apart, never counted**: a superseded message is final and this
        // call did not close it.
        if !superseded.is_empty() {
            body["superseded"] = superseded.iter().map(MessageId::as_str).collect();
        }
        // **The notes are what the store kept**, and a cut is announced the way the
        // single close announces it. A call that closed nothing wrote no note.
        if let Some(stored) = stored.as_deref() {
            body["notes"] = stored.into();
            let asked = args
                .notes
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty());
            crate::answer::write_legacy_layers(
                &mut body,
                crate::answer::delta_layers(
                    crate::answer::Difference::between("notes", asked, stored)
                        .into_iter()
                        .collect(),
                    crate::answer::compose::Tier::Medium,
                    "recall",
                ),
            );
        }
        crate::answer::note_postcondition(
            &mut body,
            format!(
                "{} messages are processed, which is the last state on this rail. Each is \
                 archived and not deleted: it stays readable, and a read of it moves nothing. \
                 The same call sent again closes none twice.",
                closed.len()
            ),
        );
        crate::changed::note_changed(&mut body, changed);
        receipt_answer(body)
    }
}
