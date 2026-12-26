//! **The operator's two actions are commands that judge the operator and the box
//! themselves, and the rail's read takes no delivery.** A page that holds only
//! these handles cannot reach a message that is not the operator's, and cannot
//! move one by looking.

use super::operator_rail::{commands, rail};
use super::testing::*;
use super::*;
use jojobot_domain::actor::Actor;
use jojobot_domain::mailbox::{MessageId, MessageState};
use jojobot_domain::memory::EntityId;
use jojobot_query_api::{OperatorIs, Refused};

/// A handler whose operator is milhouse and who has been left a message by
/// epsilon, plus a message epsilon left gamma. Returns both ids.
async fn a_world(jojobot: &crate::Jojobot) -> (MessageId, MessageId) {
    owning(jojobot, "epsilon").await;
    owning(jojobot, "gamma").await;
    name_the_operator(jojobot, "milhouse").await;
    let theirs = send(jojobot, "person:milhouse", "epsilon", "for the operator").await;
    let others = send(jojobot, "gamma", "epsilon", "for gamma").await;
    (
        MessageId(theirs["id"].as_str().expect("an id").to_string()),
        MessageId(others["id"].as_str().expect("an id").to_string()),
    )
}

async fn state_of(jojobot: &crate::Jojobot, id: &MessageId) -> MessageState {
    jojobot
        .mailboxes
        .message_by_id(id)
        .await
        .expect("the board reads")
        .expect("the message exists")
        .state
}

#[tokio::test]
async fn opening_takes_delivery_of_the_one_message_and_names_the_operator() {
    let jojobot = mailbox_handler();
    let (theirs, others) = a_world(&jojobot).await;
    let acting = commands(
        jojobot.reads.clone(),
        jojobot.mailboxes.clone(),
        jojobot_domain::clock::Clock::default(),
    );
    let operator = acting.open(&theirs).await.expect("the operator's own mail");
    assert_eq!(operator, EntityId("person:milhouse".into()));
    assert_eq!(state_of(&jojobot, &theirs).await, MessageState::Read);
    assert_eq!(state_of(&jojobot, &others).await, MessageState::New);
}

#[tokio::test]
async fn marking_processed_keeps_the_note_and_leaves_the_rest_of_the_box() {
    let jojobot = mailbox_handler();
    let (theirs, _) = a_world(&jojobot).await;
    let second = send(&jojobot, "person:milhouse", "epsilon", "a second").await;
    let second = MessageId(second["id"].as_str().expect("an id").to_string());
    let acting = commands(
        jojobot.reads.clone(),
        jojobot.mailboxes.clone(),
        jojobot_domain::clock::Clock::default(),
    );
    acting
        .mark_processed(&theirs, Some("seen to"))
        .await
        .expect("the operator's own mail");
    let kept = jojobot
        .mailboxes
        .message_by_id(&theirs)
        .await
        .expect("reads")
        .expect("exists");
    assert_eq!(kept.state, MessageState::Processed);
    assert_eq!(kept.notes.as_deref(), Some("seen to"));
    assert_eq!(state_of(&jojobot, &second).await, MessageState::New);
}

#[tokio::test]
async fn a_message_in_a_bots_box_is_refused_and_changes_nothing() {
    let jojobot = mailbox_handler();
    let (_, others) = a_world(&jojobot).await;
    let acting = commands(
        jojobot.reads.clone(),
        jojobot.mailboxes.clone(),
        jojobot_domain::clock::Clock::default(),
    );
    assert_eq!(acting.open(&others).await, Err(Refused::NotTheirs));
    assert_eq!(
        acting.mark_processed(&others, None).await,
        Err(Refused::NotTheirs)
    );
    assert_eq!(state_of(&jojobot, &others).await, MessageState::New);
}

#[tokio::test]
async fn an_instance_with_no_operator_refuses_both_actions() {
    let jojobot = mailbox_handler();
    owning(&jojobot, "gamma").await;
    let sent = send(&jojobot, "gamma", "gamma", "to myself").await;
    let id = MessageId(sent["id"].as_str().expect("an id").to_string());
    let acting = commands(
        jojobot.reads.clone(),
        jojobot.mailboxes.clone(),
        jojobot_domain::clock::Clock::default(),
    );
    assert_eq!(acting.open(&id).await, Err(Refused::NoOperator));
    assert_eq!(
        acting.mark_processed(&id, None).await,
        Err(Refused::NoOperator)
    );
}

#[tokio::test]
async fn an_operator_with_no_box_yet_refuses_both_actions() {
    let jojobot = mailbox_handler();
    owning(&jojobot, "epsilon").await;
    owning(&jojobot, "gamma").await;
    name_the_operator(&jojobot, "milhouse").await;
    // Nobody has written to the operator, so their box is not open.
    let sent = send(&jojobot, "gamma", "epsilon", "for gamma").await;
    let id = MessageId(sent["id"].as_str().expect("an id").to_string());
    let acting = commands(
        jojobot.reads.clone(),
        jojobot.mailboxes.clone(),
        jojobot_domain::clock::Clock::default(),
    );
    assert_eq!(acting.open(&id).await, Err(Refused::NoBox));
    assert_eq!(acting.mark_processed(&id, None).await, Err(Refused::NoBox));
    assert_eq!(state_of(&jojobot, &id).await, MessageState::New);
}

#[tokio::test]
async fn an_operator_owning_two_boxes_is_damage_and_not_a_choice() {
    let jojobot = mailbox_handler();
    let (theirs, _) = a_world(&jojobot).await;
    a_second_box_for_a_person(&jojobot, "milhouse", "milhouse-spare").await;
    let acting = commands(
        jojobot.reads.clone(),
        jojobot.mailboxes.clone(),
        jojobot_domain::clock::Clock::default(),
    );
    let refused = acting.open(&theirs).await.expect_err("damage");
    assert!(matches!(refused, Refused::SeveralBoxes(names) if names.len() == 2));
    assert_eq!(state_of(&jojobot, &theirs).await, MessageState::New);
}

#[tokio::test]
async fn reading_the_rail_moves_no_message() {
    let jojobot = mailbox_handler();
    let (theirs, others) = a_world(&jojobot).await;
    let read = rail(jojobot.reads.clone(), jojobot.mailboxes.clone());
    assert_eq!(
        read.operator().await.expect("the record reads"),
        OperatorIs::Person(EntityId("person:milhouse".into()))
    );
    let owners: Vec<String> = read
        .boxes(&Actor::Operator)
        .await
        .expect("boxes")
        .into_iter()
        .map(|held| held.owner.as_str().to_string())
        .collect();
    for owner in ["bot:epsilon", "bot:gamma", "person:milhouse"] {
        assert!(
            owners.iter().any(|held| held == owner),
            "{owner}: {owners:?}"
        );
    }
    let ids: Vec<String> = read
        .messages(&Actor::Operator, None)
        .await
        .expect("messages")
        .messages
        .into_iter()
        .map(|message| message.id.as_str().to_string())
        .collect();
    for sent in [&theirs, &others] {
        assert!(
            ids.iter().any(|id| id == sent.as_str()),
            "{sent:?}: {ids:?}"
        );
    }
    assert_eq!(state_of(&jojobot, &theirs).await, MessageState::New);
    assert_eq!(state_of(&jojobot, &others).await, MessageState::New);
}

/// **A read of one box answers what the whole rail holds of that box**: the
/// operator all of it, a bot what it may read, counting what it left out there.
#[tokio::test]
async fn the_rail_read_of_one_box_holds_that_box_and_no_other() {
    let jojobot = mailbox_handler();
    for bot in ["epsilon", "gamma", "delta"] {
        owning(&jojobot, bot).await;
    }
    let authored = send(&jojobot, "delta", "epsilon", "from epsilon").await;
    let others = send(&jojobot, "delta", "gamma", "from gamma").await;
    let elsewhere = send(&jojobot, "gamma", "epsilon", "another box").await;
    let read = rail(jojobot.reads.clone(), jojobot.mailboxes.clone());
    let boxes = read.boxes(&Actor::Operator).await.expect("boxes");
    let delta = boxes
        .iter()
        .find(|held| held.owner.as_str() == "bot:delta")
        .expect("delta has a box")
        .name
        .clone();
    let held = |answer: &jojobot_query_api::RailMessages| {
        answer
            .messages
            .iter()
            .map(|message| message.id.as_str().to_string())
            .collect::<Vec<_>>()
    };
    let all = read
        .messages(&Actor::Operator, Some(&delta))
        .await
        .expect("messages");
    let id = |sent: &serde_json::Value| sent["id"].as_str().expect("an id").to_string();
    assert_eq!(held(&all), [id(&authored), id(&others)]);
    assert!(!held(&all).contains(&id(&elsewhere)));
    let epsilon = Actor::Bot(EntityId("bot:epsilon".into()));
    let scoped = read
        .messages(&epsilon, Some(&delta))
        .await
        .expect("messages");
    assert_eq!(held(&scoped), [id(&authored)]);
    assert_eq!(scoped.left_out, 1, "gamma's mail in the box beside");
}

/// A second box written straight to the store for a person, as stored damage.
async fn a_second_box_for_a_person(jojobot: &crate::Jojobot, person: &str, name: &str) {
    jojobot
        .mailboxes
        .create_mailbox(
            &jojobot_domain::mailbox::MailboxName(name.to_string()),
            &EntityId(format!("person:{person}")),
            None,
        )
        .await
        .expect("a second box is written straight to the store");
}

/// **The rail answers a bot what rule 139 lets it read, and the operator
/// everything.** Epsilon has gamma below it on the chart; delta is beside it and
/// the assistant is unrelated. Each negative sits in the same read as its
/// positive: epsilon's box and gamma's box come back, delta's and the assistant's
/// do not, and the mail in them follows the same rule through the one check.
#[tokio::test]
async fn the_rail_answers_a_bot_only_what_the_chart_lets_it_read_and_the_operator_all() {
    let jojobot = mailbox_handler();
    let assistant = owning(&jojobot, "assistant").await;
    for bot in ["epsilon", "gamma", "delta"] {
        owning(&jojobot, bot).await;
    }
    crate::memory::testing::capture_as(
        &jojobot,
        &assistant,
        crate::memory::capture::CaptureArgs {
            sets: Some([("reports_to".into(), "bot:epsilon".into())].into()),
            ..crate::memory::testing::capture_args("bot:gamma", "who manages this bot")
        },
    )
    .await;
    name_the_operator(&jojobot, "milhouse").await;
    let mut sent = std::collections::BTreeMap::new();
    for (name, to, from) in [
        ("own", "epsilon", "delta"),
        ("below", "gamma", "delta"),
        ("beside", "delta", "gamma"),
        ("authored_beside", "delta", "epsilon"),
        ("unrelated", "assistant", "delta"),
        ("operators", "person:milhouse", "delta"),
    ] {
        let message = send(&jojobot, to, from, name).await;
        sent.insert(name, message["id"].as_str().expect("an id").to_string());
    }
    let read = rail(jojobot.reads.clone(), jojobot.mailboxes.clone());
    let epsilon = Actor::Bot(EntityId("bot:epsilon".into()));

    let owners: Vec<String> = read
        .boxes(&epsilon)
        .await
        .expect("boxes")
        .into_iter()
        .map(|held| held.owner.as_str().to_string())
        .collect();
    assert_eq!(owners.len(), 2, "{owners:?}");
    for owner in ["bot:epsilon", "bot:gamma"] {
        assert!(owners.iter().any(|held| held == owner), "{owners:?}");
    }
    let readable: Vec<String> = read
        .messages(&epsilon, None)
        .await
        .expect("messages")
        .messages
        .into_iter()
        .map(|message| message.id.as_str().to_string())
        .collect();
    for name in ["own", "below", "authored_beside"] {
        assert!(
            readable.contains(&sent[name]),
            "{name} is not read: {readable:?}"
        );
    }
    for name in ["beside", "unrelated", "operators"] {
        assert!(
            !readable.contains(&sent[name]),
            "{name} was read: {readable:?}"
        );
    }

    let everything = read
        .messages(&Actor::Operator, None)
        .await
        .expect("messages")
        .messages;
    for name in sent.keys() {
        assert!(
            everything
                .iter()
                .any(|message| message.id.as_str() == sent[name]),
            "the operator does not read {name}"
        );
    }
    assert_eq!(
        read.boxes(&Actor::Operator).await.expect("boxes").len(),
        5,
        "the operator reads every box"
    );
}

/// **A bot reads the mail it wrote into a box beside or above its own, and never
/// the notes the recipient wrote on it** (rule 139: never up). The rail takes the
/// notes off, names each message it did that to, and counts the mail it left out.
/// Paired: the recipient keeps its notes, and a box above the asker is not
/// answered.
#[tokio::test]
async fn the_rail_takes_the_recipients_notes_off_mail_the_asker_wrote() {
    let jojobot = mailbox_handler();
    let assistant = owning(&jojobot, "assistant").await;
    let epsilon_sid = owning(&jojobot, "epsilon").await;
    let delta_sid = owning(&jojobot, "delta").await;
    owning(&jojobot, "gamma").await;
    crate::memory::testing::capture_as(
        &jojobot,
        &assistant,
        crate::memory::capture::CaptureArgs {
            sets: Some([("reports_to".into(), "bot:epsilon".into())].into()),
            ..crate::memory::testing::capture_args("bot:gamma", "who manages this bot")
        },
    )
    .await;
    // Gamma wrote into delta's box (beside it) and into epsilon's (above it);
    // delta wrote into epsilon's box too, which gamma did not write.
    let beside = send(&jojobot, "delta", "gamma", "written beside").await;
    let above = send(&jojobot, "epsilon", "gamma", "written above").await;
    let strangers = send(&jojobot, "epsilon", "delta", "written by delta").await;
    for (sent, closer) in [
        (&beside, &delta_sid),
        (&above, &epsilon_sid),
        (&strangers, &epsilon_sid),
    ] {
        jojobot
            .mark_processed(Parameters(MarkProcessedArgs {
                request_id: None,
                message_id: sent["id"].as_str().expect("an id").into(),
                notes: Some("recipient only".into()),
                sid: Some(closer.clone()),
                quarantine: None,
                message_ids: None,
            }))
            .await
            .expect("the recipient closes it");
    }
    let id = |sent: &serde_json::Value| MessageId(sent["id"].as_str().expect("an id").to_string());
    let read = rail(jojobot.reads.clone(), jojobot.mailboxes.clone());

    let as_gamma = read
        .messages(&Actor::Bot(EntityId("bot:gamma".into())), None)
        .await
        .expect("messages");
    let held: Vec<(&MessageId, Option<&str>)> = as_gamma
        .messages
        .iter()
        .map(|message| (&message.id, message.notes.as_deref()))
        .collect();
    assert_eq!(
        held,
        [(&id(&beside), None), (&id(&above), None)],
        "the author reads what it wrote, without the recipient's notes"
    );
    assert_eq!(as_gamma.notes_withheld, [id(&beside), id(&above)]);
    assert_eq!(as_gamma.left_out, 1, "delta's mail in the box above");

    let as_epsilon = read
        .messages(&Actor::Bot(EntityId("bot:epsilon".into())), None)
        .await
        .expect("messages");
    let own = as_epsilon
        .messages
        .iter()
        .find(|message| message.id == id(&strangers))
        .expect("epsilon reads its own box");
    assert_eq!(own.notes.as_deref(), Some("recipient only"));
    assert!(!as_epsilon.notes_withheld.contains(&id(&strangers)));
}
