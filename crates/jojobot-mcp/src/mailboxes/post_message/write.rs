//! **One post, by whoever makes it**: a bot's verb, an app or a rehearsal. Who it is for is judged
//! first, then what it says, and then it is saved.

use jojobot_domain::actor::Actor;
use jojobot_domain::log::mail::Posting;
use jojobot_domain::memory::{INSTANCE_RECORD, OPERATOR, OPERATOR_POSTERS, REPORTS_TO, types};

use super::*;
use crate::memory::Halt;
use crate::orientation::instance_zone::{self, OperatorIs};

/// A post, as its caller sends it.
#[derive(serde::Deserialize)]
pub(crate) struct MessageWrite {
    pub(super) to: String,
    pub(super) body: String,
    pub(super) subject: Option<String>,
    pub(super) in_reply_to: Option<String>,
    pub(super) supersedes: Option<String>,
}

/// Who a post is for.
pub(crate) struct Recipient {
    pub(crate) addressee: EntityId,
    /// The name it was sent to, when that one was folded into the addressee.
    pub(super) sent_to: Option<EntityId>,
}

impl Recipient {
    pub(crate) fn is_the_operator(&self) -> bool {
        self.addressee.kind() == Some(EntityKind::PERSON)
    }
}

fn unreadable_operator(addressee: &EntityId) -> Answer {
    let why = instance_zone::operator_unreadable();
    let why = format!("Nothing was written. Who the operator is is {why}.");
    blocked_body(
        "OperatorsBox",
        addressee,
        &[],
        WayForward::memory_store_failure(why),
    )
}

impl Jojobot {
    /// Who a post is for, once its title is one that can be shown.
    pub(crate) async fn message_recipient(&self, args: &MessageWrite) -> Result<Recipient, Halt> {
        if let Err(e) = mailbox::validate_subject(args.subject.as_deref()) {
            return Err(memory_declined("post_message", e).into());
        }
        self.addressee(&args.to).await
    }

    /// **Who mail to this name goes to**, or why nobody of it has mail. Among people only the
    /// operator has.
    pub(crate) async fn addressee(&self, to: &str) -> Result<Recipient, Halt> {
        let named = bot_handle(to);
        if let Err(e) = jojobot_domain::memory::validate_subject_in(&self.reads.kind_set(), &named)
        {
            let told = format!(
                "Nothing was written: {e}. Write to a bot by name — a bare name like 'gamma', or \
                 its full handle."
            );
            return Err(misused(told).into());
        }
        let refused = |code, why: String| {
            Halt::from(blocked_body(
                code,
                &named,
                &[],
                format!("Nothing was written{why}"),
            ))
        };
        let operator = instance_zone::operator_of(&self.reads);
        if named.kind() != Some(EntityKind::PERSON) {
            if let Ok(OperatorIs::NotAPerson(held)) = &operator
                && held == &named
            {
                let why = instance_zone::operator_is_not_a_person(held);
                return Err(refused("RefusesANonPersonOperator", format!(": {why}.")));
            }
            // Mail uses the handle the addressed bot still wears. A folded row keeps
            // that handle and forwards to its survivor.
            let reader = self.reads.moment(self.clock().now(), None).and_then(|now| {
                let known = now.found(&named)?.is_some_and(|bot| bot.row.id == named);
                Ok(known
                    .then(|| now.canonical_handle(named.as_str()))
                    .flatten())
            });
            let reader = reader.map_err(|e| Halt::declined("post_message", e))?;
            let reader = reader.filter(|reader| reader.kind() == Some(EntityKind::BOT));
            let addressee = reader.ok_or_else(|| self.no_such_addressee(&named))?;
            let sent_to = (addressee != named).then_some(named);
            return Ok(Recipient { addressee, sent_to });
        }
        match operator {
            Ok(OperatorIs::Person(operator)) if operator == named => Ok(Recipient {
                addressee: named,
                sent_to: None,
            }),
            Ok(OperatorIs::Person(_)) => Err(refused(
                "OperatorsBox",
                ". Only the operator has a mailbox among people, and this person is not the \
                 operator. To reach the operator, write to the handle the boot names under \
                 operator with post_message."
                    .into(),
            )),
            Ok(OperatorIs::NotAPerson(held)) => {
                let why = instance_zone::operator_is_not_a_person(&held);
                Err(refused("OperatorsBox", format!(": {why}.")))
            }
            Ok(OperatorIs::Nobody) => {
                let why = instance_zone::no_operator_yet();
                Err(refused(
                    "OperatorsBox",
                    format!(
                        ". No person is the operator yet, so no person has a mailbox. The operator is \
                     named on the instance's record: {why}."
                    ),
                ))
            }
            Err(error) => {
                tracing::warn!(%error, "the instance's record could not be read for a post");
                Err(unreadable_operator(&named).into())
            }
        }
    }

    /// **Who may write to the operator**: the bots their record names, or else the heads of the
    /// chart. Any other is sent to its manager.
    async fn may_write_to_the_operator(
        &self,
        actor: &Actor,
        operator: &EntityId,
    ) -> Result<(), Halt> {
        let Some(bot) = actor.bot() else {
            return Ok(());
        };
        let declined = |e| Halt::declined("post_message", e);
        let fields = self.instance_fields().await.map_err(|error| {
            tracing::warn!(%error, "the instance's record could not be read for a post");
            unreadable_operator(operator)
        })?;
        let allowed = match fields.get(OPERATOR_POSTERS) {
            Some(list) => types::list_holds(list, bot.as_str()),
            None => {
                let heads = self.reads.over(|view| view.claims.chart_heads(false));
                heads.map_err(declined)?.contains(bot)
            }
        };
        if allowed || fields.get(OPERATOR).map(|held| held.trim()) != Some(operator.as_str()) {
            return Ok(());
        }
        let route = match self.reads.fields(bot).map_err(declined)?.get(REPORTS_TO) {
            Some(manager) => {
                format!("Post to {manager}, the sender's reports_to manager, instead.")
            }
            None => format!("No reports_to manager is recorded for {bot}."),
        };
        let told = format!(
            "Nothing was written. {bot} is not named in {OPERATOR_POSTERS} on {INSTANCE_RECORD}. {route}"
        );
        Err(blocked_body("OperatorPostNotAllowed", bot, &[], told).into())
    }

    /// **Save a post**, in the run and under the card of the session that makes it, if one does.
    pub(crate) async fn post_message_write(
        &self,
        actor: &Actor,
        args: MessageWrite,
        recipient: &Recipient,
        caller: Option<&Caller>,
    ) -> Result<Posting, Halt> {
        let declined = |e| Halt::from(memory_declined("post_message", e));
        let to = &recipient.addressee;
        let mut body = args.body;
        if recipient.is_the_operator() {
            self.may_write_to_the_operator(actor, to).await?;
            body = self.quotes_expanded(&body).await.map_err(declined)?;
        }
        let Some(sender) = actor.sender() else {
            let why = "this actor does not send messages yet";
            return Err(declined(mailbox::no_message_to_keep(why)));
        };
        let named = |id: Option<String>| {
            let id = id.map(|id| id.trim().to_string());
            id.filter(|id| !id.is_empty()).map(MessageId)
        };
        let new = NewMessage {
            to: to.clone(),
            body,
            subject: args.subject,
            sender,
            sent_at: self.clock().now(),
            in_reply_to: named(args.in_reply_to),
            supersedes: named(args.supersedes),
            posted_by_session: caller.map(|caller| match &caller.card {
                Some(card) => card.0.clone(),
                None => caller.run.0.clone(),
            }),
        };
        // Refused here and not when it is read, because then nobody could mend it.
        if let Some(room) = body_room_beyond(&new) {
            return Err(declined(mailbox::no_message_to_keep(format!(
                "this body is {} characters and the largest a reader can be handed whole is \
                 about {room}. Split it into several messages, or put the long text on a document \
                 with put_document and send its address",
                new.body.chars().count()
            ))));
        }
        let run = caller.map(|caller| caller.run.clone());
        let posting =
            self.writes
                .decide_mail(actor.clone(), run.clone().map(|run| run.0), move |turn| {
                    if let Some(run) = run {
                        // A run that has nothing on its record gets one with its first message.
                        turn.first_write(&run, FRESH_FOCUS)?;
                    }
                    let posting = turn.post(&new, true)?;
                    let landed = posting.posted.id.to_string();
                    Ok((posting, landed))
                });
        posting.await.map_err(declined)
    }
}
