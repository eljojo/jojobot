//! **A person's box is read by no bot.** The operator's mail is left by a bot
//! and read by the operator, so every verb that could hand a message's text to
//! a bot asks this module first.
//!
//! A box is private when its owner is a person (see
//! [`jojobot_domain::mailbox::Mailbox::is_private`]). The answer comes from the
//! board, never from the message, so it holds for a message in any state.
//!
//! **The operator's box opens at the first post to them or the first code
//! request.** A bot addresses the operator by their handle, and only the person
//! `topic:instance` names has a box. Naming the operator opens nothing; the post
//! or the code request is the intentional act, and the handle is checked against the record exactly, so no typo opens a box.
//!
//! **A board that cannot be read refuses.** Whether a box is private is the
//! question every guard here rests on, and a guess that said no would hand out
//! the text it exists to keep.

use super::*;
use crate::orientation::instance_zone::OperatorIs;

use jojobot_domain::memory::OPERATOR_POSTERS;

fn operator_record_unreadable(addressee: &EntityId) -> CallToolResult {
    blocked_body(
        "OperatorsBox",
        addressee,
        &[],
        crate::answer::WayForward::memory_store_failure(format!(
            "Nothing was written. Who the operator is is {}.",
            crate::orientation::instance_zone::operator_unreadable(),
        )),
    )
}

impl Jojobot {
    /// Check before opening a box or making a run record. Apps use their own grant.
    pub(crate) async fn operator_post_refusal(
        &self,
        actor: &jojobot_domain::actor::Actor,
        recipient: &post_message::write::Recipient,
    ) -> Result<Option<CallToolResult>, McpError> {
        let Some(bot) = actor.bot().filter(|_| recipient.to_the_operator) else {
            return Ok(None);
        };
        let fields = match self.instance_fields().await {
            Ok(fields) => fields,
            Err(error) => {
                tracing::warn!(%error, "the instance's record could not be read for a post");
                return Ok(Some(operator_record_unreadable(&recipient.addressee)));
            }
        };
        if fields
            .get(jojobot_domain::memory::OPERATOR)
            .map(|handle| handle.trim())
            != Some(recipient.addressee.as_str())
        {
            return Ok(None);
        }
        let allowed = match fields.get(OPERATOR_POSTERS) {
            Some(list) => jojobot_domain::memory::types::list_holds(list, bot.as_str()),
            None => match self.chart_heads().await {
                Ok(heads) => heads.contains(bot),
                Err(error) => {
                    return crate::memory::declined::memory_declined("post_message", error)
                        .map(Some);
                }
            },
        };
        if allowed {
            return Ok(None);
        }
        let fields = match self.reads.fields(bot).await {
            Ok(fields) => fields,
            Err(error) => {
                return crate::memory::declined::memory_declined("post_message", error).map(Some);
            }
        };
        let route = match fields.get(jojobot_domain::memory::REPORTS_TO) {
            Some(manager) => {
                format!("Post to {manager}, the sender's reports_to manager, instead.")
            }
            None => format!("No reports_to manager is recorded for {bot}."),
        };
        Ok(Some(blocked_body(
            "OperatorPostNotAllowed",
            bot,
            &[],
            format!(
                "Nothing was written. {bot} is not named in {OPERATOR_POSTERS} on {}. {route}",
                jojobot_domain::memory::INSTANCE_RECORD,
            ),
        )))
    }
}

/// What the board says about one box name.
pub(crate) enum BoxStanding {
    /// The board lists the box and a person owns it.
    Person,
    /// The board lists the box and no person owns it.
    Bot,
    /// The board does not list the box. A name a lookup found and the board
    /// read after it does not know is a box that was renamed in between, so
    /// nothing says whose it is.
    Unlisted,
}

impl Jojobot {
    /// What the board says about the box named. An error when the board cannot
    /// say, so the caller refuses rather than reading on.
    pub(crate) async fn box_standing(
        &self,
        name: &mailbox::MailboxName,
    ) -> Result<BoxStanding, mailbox::MailboxError> {
        Ok(self
            .mailboxes
            .list_mailboxes()
            .await?
            .iter()
            .find(|held| &held.name == name)
            .map_or(BoxStanding::Unlisted, |held| {
                if held.is_private() {
                    BoxStanding::Person
                } else {
                    BoxStanding::Bot
                }
            }))
    }
}

impl Jojobot {
    /// **Whether this id is a card jojobot cannot read, sitting in a person's
    /// box.** A card that cannot be read answers no lookup by id, so the check
    /// that locates a message by its id never learns which box it is in. The
    /// board names the unreadable ids of each box, which is where to ask.
    pub(crate) async fn is_unreadable_in_a_private_box(
        &self,
        id: &MessageId,
    ) -> Result<bool, mailbox::MailboxError> {
        Ok(self
            .mailboxes
            .list_mailboxes()
            .await?
            .iter()
            .any(|held| held.is_private() && held.quarantined.contains(id)))
    }

    /// **The refusal a bot earns by naming this message, or `None` when its box
    /// is open to bots.** The one question every verb that takes an id asks
    /// first, with the message already located (`None` for a card jojobot
    /// cannot read).
    ///
    /// **A box is open only when the board lists it and no person owns it.** The
    /// message was located before the board was read, and a rename of the box's
    /// owner can land between the two: the lookup holds the old name and the
    /// board only the new one. Judging by "not among the person's boxes" would
    /// call that message public for being unmatched, so a box the board does not
    /// list is refused with a word to send the call again.
    pub(crate) async fn privacy_refusal(
        &self,
        id: &MessageId,
        located: Option<&Message>,
    ) -> Result<Option<CallToolResult>, mailbox::MailboxError> {
        Ok(match located {
            Some(message) => match self.box_standing(&message.mailbox).await? {
                BoxStanding::Bot => None,
                BoxStanding::Person => Some(private_box(id)),
                BoxStanding::Unlisted => Some(box_moved(id)),
            },
            None => self
                .is_unreadable_in_a_private_box(id)
                .await?
                .then(|| private_box(id)),
        })
    }
}

/// **The refusal for a message in a person's box.** It names the message the
/// caller gave and nothing about it: not the box, not the sender, not the
/// subject, not whether it exists as mail.
// TEMPORARY(9.3.6) `q-936-answer-path` off the composer, read_message/mark_processed.
pub(crate) fn private_box(id: &MessageId) -> CallToolResult {
    let how_to_proceed: WayForward = format!(
        "Nothing was delivered and nothing moved. Message '{id}' is not one any bot reads. \
         Mail written to a person is read by that person alone, on a surface that is not this \
         one, and no verb here opens it, in any state. To reach that person, post_message to \
         their handle."
    )
    .into();

    crate::answer::refuse(
        "PrivateBox",
        how_to_proceed,
        Some(serde_json::json!(id.as_str())),
        serde_json::json!({}),
    )
}

/// **The refusal for a message whose box the board did not list.** The box was
/// renamed while the call ran, so nothing could say whether a person owns it.
/// It names the message the caller gave and nothing about it.
// TEMPORARY(9.3.6) `q-936-answer-path` off the composer, read_message/mark_processed.
pub(crate) fn box_moved(id: &MessageId) -> CallToolResult {
    let how_to_proceed = WayForward::retry(format!(
        "Nothing was delivered and nothing moved. The box that message '{id}' sits in changed \
         its name while this call ran, so it could not be judged. Send the same call again."
    ));

    crate::answer::refuse(
        "BoxMoved",
        how_to_proceed,
        Some(serde_json::json!(id.as_str())),
        serde_json::json!({}),
    )
}

impl Jojobot {
    /// **A post to the handle the instance names as operator is refused when
    /// that handle is not a person.** The operator is a person. A record that
    /// names a bot names nobody, and a post to that bot would land in an
    /// ordinary bot's box that anyone booting it can read. The answer is the
    /// no-operator one: nothing is written and the way to name an operator is
    /// in it. A handle the record does not name is not this check's business.
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, operator-dependent mail tools.
    pub(crate) async fn refuses_a_non_person_operator(
        &self,
        addressee: &EntityId,
    ) -> Option<CallToolResult> {
        if addressee.kind() == Some(EntityKind::PERSON) {
            return None;
        }
        // **A record that cannot be read leaves this check out**, and the post
        // goes on to the addressee's own box. Refusing here would refuse every
        // post to a bot while the record is unreadable, and the box a bot's post
        // lands in is the same box either way.
        let operator = self.instance_operator().await.ok().flatten()?;
        (&operator == addressee).then(|| {
            blocked_body(
                "RefusesANonPersonOperator",
                addressee,
                &[],
                format!(
                    "Nothing was written: {}.",
                    crate::orientation::instance_zone::operator_is_not_a_person(&operator),
                ),
            )
        })
    }
}

impl Jojobot {
    /// Locate the operator's box without writing. The post opens a missing box
    /// in its own batch; a code request can still open one through `operators_box`.
    pub(crate) async fn operator_box_destination(
        &self,
        addressee: &EntityId,
    ) -> Result<(mailbox::MailboxName, bool), CallToolResult> {
        let operator = match crate::orientation::instance_zone::operator_of(&self.reads).await {
            Ok(operator) => operator,
            Err(e) => {
                tracing::warn!(error = %e, "the instance's record could not be read for a post");
                return Err(operator_record_unreadable(addressee));
            }
        };
        let operator = match operator {
            OperatorIs::Person(operator) => operator,
            OperatorIs::NotAPerson(held) => {
                return Err(blocked_body(
                    "OperatorsBox",
                    addressee,
                    &[],
                    format!(
                        "Nothing was written: {}.",
                        crate::orientation::instance_zone::operator_is_not_a_person(&held),
                    ),
                ));
            }
            OperatorIs::Nobody => {
                return Err(blocked_body(
                    "OperatorsBox",
                    addressee,
                    &[],
                    format!(
                        "Nothing was written. No person is the operator yet, so no person has a \
                         mailbox. The operator is named on the instance's record: {}.",
                        crate::orientation::instance_zone::no_operator_yet(),
                    ),
                ));
            }
        };
        if &operator != addressee {
            return Err(blocked_body(
                "OperatorsBox",
                addressee,
                &[],
                "Nothing was written. Only the operator has a mailbox among people, and this \
                 person is not the operator. To reach the operator, write to the handle the \
                 boot names under operator.",
            ));
        }
        match self.own_box(addressee).await {
            OwnBox::The(name) => return Ok((name, false)),
            OwnBox::Several(boxes) => {
                return Err(blocked_body(
                    "OperatorsBox",
                    addressee,
                    &[],
                    WayForward::person(format!(
                        "Nothing was written. {}",
                        crate::orientation::instance_zone::operator_owns_several_boxes(
                            &boxes
                                .iter()
                                .map(|b| b.as_str().to_string())
                                .collect::<Vec<_>>(),
                        ),
                    )),
                ));
            }
            OwnBox::Unreadable => {
                return Err(blocked_body(
                    "OperatorsBox",
                    addressee,
                    &[],
                    WayForward::mailbox_store_failure(
                        "Nothing was written. jojobot could not read the mail board, so it \
                         cannot say where this belongs. Nothing is wrong with your call: try it \
                         again.",
                    ),
                ));
            }
            OwnBox::None => {}
        }
        Ok((mailbox::MailboxName::named_for(addressee), true))
    }

    /// **The box a post to `addressee` goes into**, opening it when this is the
    /// first post or code request for the operator. A refusal as the answer when the addressee is
    /// a person who is not the operator, when nobody is, or when the box cannot
    /// be found or opened.
    // TEMPORARY(9.3.6) `q-936-answer-path` off the composer, operator-dependent mail tools.
    pub(crate) async fn operators_box(
        &self,
        addressee: &EntityId,
    ) -> Result<mailbox::MailboxName, CallToolResult> {
        let (name, missing) = self.operator_box_destination(addressee).await?;
        if !missing {
            return Ok(name);
        }
        let mut token: Option<String> = None;
        for _ in 0..2 {
            // Code requests keep their existing box part. Posts use the Mail batch.
            match jojobot_domain::request::armed_part(
                "box",
                None,
                self.mailboxes
                    .create_mailbox(&name, addressee, token.as_deref()),
            )
            .await
            {
                Ok(mailbox::Guarded::Written(opened)) => return Ok(opened.name),
                // **A resemblance is not a collision.** The name is derived, so
                // a bot's box `lisa` beside `person-lisa` is two boxes of two
                // owners, and the screen's token is what it hands back for
                // that. An exact name is a real collision and is never lifted.
                Ok(mailbox::Guarded::Blocked {
                    attempted,
                    candidates,
                }) if token.is_none()
                    && candidates
                        .iter()
                        .all(|c| c.reason != mailbox::guard::MatchReason::Exact) =>
                {
                    token = Some(mailbox::guard::override_token(&attempted, &candidates));
                }
                // Two first posts at once: the other one opened it. Take it.
                Ok(mailbox::Guarded::Blocked { .. }) => {
                    if let OwnBox::The(name) = self.own_box(addressee).await {
                        return Ok(name);
                    }
                    break;
                }
                Ok(mailbox::Guarded::UnknownOwner { .. }) | Err(_) => break,
            }
        }
        Err(blocked_body(
            "OperatorsBox",
            addressee,
            &[],
            "Nothing was written. The operator has no mailbox yet and it could not be opened \
             now. Nothing is wrong with your call: try it again, and report it if it \
             repeats.",
        ))
    }
}
