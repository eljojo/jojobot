//! **Mail posted to a bot that was folded into another reaches the survivor**
//! and the receipt names the fold (rule 466). A fold leaves the folded bot's
//! handle answering, so a sender who wrote the old handle must not send mail to
//! a box nobody reads.

use super::*;
use crate::harness::{as_bot, json_of};
use crate::mailboxes::testing::{
    counts, mail_of, mailbox_handler, mailbox_world, name_the_operator, owning, send,
};
use crate::memory::testing::healthy_and_failing_reads;
use jojobot_domain::memory::{EntityId, EntityKind};
use serde_json::json;

/// Judge PORT: a_fold_without_an_event_whose_survivor_was_renamed_still_routes_the_post.
/// The old SQL edits are represented by imported identities and a retained former handle.
/// Sabotage: route an unnumbered redirect by its former spelling rather than its object.
#[tokio::test]
async fn a_fold_without_an_event_whose_survivor_was_renamed_still_routes_the_post() {
    use jojobot_domain::log::ObjectId;
    use jojobot_domain::log::claims::import::{EntityRow, FormerHandleRow, Rows, import};
    let harness = crate::harness::served(&Default::default());
    let rows = Rows {
        entities: [("lisa", "lisa"), ("delta", "gamma"), ("bart", "bart")]
            .into_iter()
            .map(|(identity, handle)| EntityRow {
                key: ObjectId(format!("bot:{identity}")),
                handle: format!("bot:{handle}"),
                kind: "bot".into(),
                name: handle.into(),
                source: "legacy fixture".into(),
                boot: Some("on-demand".into()),
                parent: None,
                aliases: Vec::new(),
                crm: None,
                prose: String::new(),
                badge: None,
                archived: None,
                merged_into: (identity == "lisa").then(|| ObjectId("bot:delta".into())),
                taken_in: None,
            })
            .collect(),
        former_handles: vec![FormerHandleRow {
            former: "bot:delta".into(),
            object: ObjectId("bot:delta".into()),
            ordinal: 1,
            day: jiff::civil::date(2026, 10, 22),
        }],
        ..Rows::default()
    };
    assert!(
        rows.merges.is_empty(),
        "the historical fold has no event row"
    );
    harness
        .submit_events(import(&rows).expect("the renamed forwarding identities import"))
        .await;
    let world = crate::harness::Served::of(harness);
    let jojobot = crate::harness::handler_on(&world);
    assert!(world.reads.merge_events(None).is_empty());
    let bots = world
        .reads
        .list_entities(Some(EntityKind::BOT))
        .expect("the imported bots read");
    assert_eq!(
        bots.iter()
            .find(|bot| bot.id.as_str() == "bot:lisa")
            .expect("the folded bot remains")
            .merged_into,
        Some(EntityId("bot:gamma".into())),
        "the imported forwarding row serves the renamed survivor",
    );
    let receipt = send(&jojobot, "bot:lisa", "bart", "your turn on the damper").await;
    assert_eq!(receipt["mailbox"], "gamma", "{receipt}");
    assert_eq!(receipt["folded"]["sent_to"], "bot:lisa", "{receipt}");
    assert_eq!(receipt["folded"]["folded_into"], "bot:gamma", "{receipt}");
    let direct = send(&jojobot, "bot:gamma", "bart", "and again").await;
    assert_eq!(direct["mailbox"], "gamma", "{direct}");
    assert!(direct.get("folded").is_none(), "{direct}");
}

/// Judge PORT: a_fold_from_before_events_reaches_the_survivor_after_its_rename.
/// Sabotage: resolve the legacy redirect by its old survivor spelling after rename.
#[tokio::test]
async fn a_fold_from_before_events_reaches_the_survivor_after_its_rename() {
    use jojobot_domain::log::ObjectId;
    use jojobot_domain::log::claims::import::{EntityRow, Rows, import};
    let harness = crate::harness::served(&Default::default());
    let rows = Rows {
        entities: ["marge", "bart", "lisa"]
            .into_iter()
            .map(|slug| EntityRow {
                key: ObjectId(format!("k-{slug}")),
                handle: format!("bot:{slug}"),
                kind: "bot".into(),
                name: slug.into(),
                source: "legacy fixture".into(),
                boot: Some("on-demand".into()),
                parent: None,
                aliases: Vec::new(),
                crm: None,
                prose: String::new(),
                badge: Some(format!("k-{slug}")),
                archived: None,
                merged_into: (slug == "lisa").then(|| ObjectId("k-marge".into())),
                taken_in: None,
            })
            .collect(),
        ..Rows::default()
    };
    assert!(
        rows.merges.is_empty(),
        "the legacy input has no merge event"
    );
    harness
        .submit_events(import(&rows).expect("the old forwarding row imports"))
        .await;
    let memory = crate::harness::Served::of(harness);
    let jojobot = crate::harness::handler_on(&memory);
    assert!(memory.reads.merge_events(None).is_empty());
    let renamed = json_of(
        &jojobot
            .call(
                "rename_entity",
                serde_json::json!({
                    "handle": "bot:marge", "to": "bot:delta", "sid": as_bot(&jojobot, "marge"),
                }),
            )
            .await
            .expect("the survivor is renamed"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");
    assert!(memory.reads.merge_events(None).is_empty());
    let bots = memory.reads.list_entities(Some(EntityKind::BOT)).unwrap();
    assert_eq!(
        bots.iter()
            .find(|bot| bot.id.as_str() == "bot:lisa")
            .unwrap()
            .merged_into,
        Some(EntityId("bot:delta".into())),
        "the forwarding row serves the survivor's current handle",
    );
    let receipt = send(&jojobot, "bot:lisa", "bart", "after the rename").await;
    assert_eq!(receipt["mailbox"], "delta", "{receipt}");
    assert_eq!(receipt["folded"]["folded_into"], "bot:delta", "{receipt}");
    assert_eq!(waiting(&counts(&jojobot, "delta").await), 1);
    let direct = send(&jojobot, "bot:delta", "bart", "directly").await;
    assert!(direct.get("folded").is_none(), "{direct}");
    assert_eq!(waiting(&counts(&jojobot, "delta").await), 2);
}

/// Fold `duplicate` into `survivor`, as the survivor's own bot.
async fn fold(jojobot: &Jojobot, duplicate: &str, survivor: &str) {
    let landed = json_of(
        &jojobot
            .call("merge_entities", json!({"duplicate": duplicate,"survivor": survivor,"sid": as_bot(jojobot, survivor.trim_start_matches("bot:"))}))
            .await
            .expect("merge ok"),
    );
    assert_eq!(landed["merged"], duplicate, "the merge landed: {landed}");
}

fn waiting(counts: &serde_json::Value) -> u64 {
    counts["counts"]["new"].as_u64().expect("a count")
}

/// **A message to the folded handle reaches the survivor**, and the receipt
/// says which bot it was sent to and which it reached. The survivor also holds
/// the folded bot's earlier mail. Paired with a message to the survivor by its
/// own handle, which carries no fold.
#[tokio::test]
async fn mail_to_a_folded_bot_lands_in_the_survivors_box_and_the_receipt_names_the_fold() {
    let jojobot = mailbox_handler();
    let lisa = owning(&jojobot, "lisa").await;
    owning(&jojobot, "delta").await;
    owning(&jojobot, "bart").await;
    let retained = send(&jojobot, "bot:lisa", "bart", "retentionneedle").await;
    fold(&jojobot, "bot:lisa", "bot:delta").await;

    assert_eq!(mail_of(&jojobot).of("bot:delta").len(), 1);
    let retained = json_of(
        &jojobot
            .call("read_message", json!({"message_id": retained["id"].as_str().expect("a retained message"),"sid": lisa}))
            .await
            .expect("an answer"),
    );
    // A run of a folded bot acts as the bot it was folded into, which holds its mail.
    assert_eq!(retained["body"], "retentionneedle", "{retained}");
    assert_eq!(retained["mailbox"], "delta", "{retained}");

    let receipt = send(&jojobot, "bot:lisa", "bart", "your turn on the damper").await;
    assert_eq!(receipt["mailbox"], "delta", "{receipt}");
    assert_eq!(receipt["folded"]["sent_to"], "bot:lisa", "{receipt}");
    assert_eq!(receipt["folded"]["folded_into"], "bot:delta", "{receipt}");
    assert_eq!(waiting(&counts(&jojobot, "delta").await), 1);
    let direct = send(&jojobot, "bot:delta", "bart", "and again").await;
    assert_eq!(direct["mailbox"], "delta", "{direct}");
    assert!(direct.get("folded").is_none(), "{direct}");
    assert_eq!(waiting(&counts(&jojobot, "delta").await), 2);
}

#[tokio::test]
async fn mail_addressing_refuses_a_renamed_bot_by_its_former_handle() {
    let jojobot = mailbox_handler();
    let marge = owning(&jojobot, "marge").await;
    let bart = owning(&jojobot, "bart").await;
    let retained = send(&jojobot, "marge", "bart", "The kiln is ready.").await;
    let renamed = json_of(
        &jojobot
            .call(
                "rename_entity",
                json!({"handle": "bot:marge", "to": "bot:delta", "sid": marge}),
            )
            .await
            .expect("rename answers"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");

    let post = json_of(
        &jojobot
            .call(
                "post_message",
                json!({"to": "marge", "body": "The kiln has cooled.", "sid": bart}),
            )
            .await
            .expect("post answers"),
    );
    let sent = json_of(
        &jojobot
            .call("list_sent", json!({"to": "marge", "sid": bart}))
            .await
            .expect("list answers"),
    );
    for answer in [&post, &sent] {
        assert_eq!(
            answer["refusal_code"], "NoSuchAddressee",
            "post: {post} list: {sent}"
        );
        assert!(
            answer["how_to_proceed"]
                .as_str()
                .unwrap()
                .contains("bot:delta"),
            "{answer}"
        );
    }

    let current = json_of(
        &jojobot
            .call("list_sent", json!({"to": "delta", "sid": bart}))
            .await
            .expect("list answers"),
    );
    assert_eq!(current["count"], 1, "{current}");
    assert_eq!(current["messages"][0]["id"], retained["id"], "{current}");
}

/// **A bot archived, not folded, is answered as before**: the mail lands in its
/// own box and the receipt names no fold.
#[tokio::test]
async fn mail_to_an_archived_bot_is_answered_as_before() {
    let jojobot = mailbox_handler();
    owning(&jojobot, "marge").await;
    owning(&jojobot, "bart").await;
    jojobot
        .call(
            "archive_entity",
            json!({"handle": "bot:marge","reason": "retired","sid": as_bot(&jojobot, "bart")}),
        )
        .await
        .expect("archive ok");

    let receipt = send(&jojobot, "bot:marge", "bart", "still here?").await;
    assert_eq!(receipt["mailbox"], "marge", "{receipt}");
    assert!(receipt.get("folded").is_none(), "{receipt}");
    assert_eq!(
        jojobot
            .reads
            .list_entities(Some(EntityKind::BOT))
            .expect("list ok")
            .iter()
            .filter(|bot| bot.merged_into.is_some())
            .count(),
        0
    );
}

/// **A chain of folds is followed to its end.**
#[tokio::test]
async fn mail_to_a_bot_folded_twice_reaches_the_last_survivor() {
    let jojobot = mailbox_handler();
    for bot in ["lisa", "marge", "delta", "bart"] {
        owning(&jojobot, bot).await;
    }
    fold(&jojobot, "bot:lisa", "bot:marge").await;
    fold(&jojobot, "bot:marge", "bot:delta").await;

    let receipt = send(&jojobot, "bot:lisa", "bart", "down the line").await;
    assert_eq!(receipt["mailbox"], "delta", "{receipt}");
    assert_eq!(receipt["folded"]["folded_into"], "bot:delta", "{receipt}");
}

/// **A post to a folded bot over a State that cannot answer is refused with retry**
/// (rule 130). It is never read as a bot that was not folded, which would post to the
/// folded bot's own box. Each turn of the sweep fails one read of the State, so one of
/// them fails the read that looks the bot up.
#[tokio::test]
async fn a_post_to_a_folded_bot_with_a_read_that_fails_reaches_the_survivor_or_writes_nothing() {
    let (mut landed, mut refused) = (0, 0);
    for failing in 0..30 {
        let (jojobot, blind, _) = healthy_and_failing_reads(move |read| read == failing);
        for bot in ["lisa", "delta", "bart"] {
            owning(&jojobot, bot).await;
        }
        fold(&jojobot, "bot:lisa", "bot:delta").await;

        let posted = blind
            .call(
                "post_message",
                json!({"to": "bot:lisa","sid": as_bot(&jojobot, "bart"),"body": "the damper is stuck"}),
            )
            .await;
        let said = format!("{posted:?}");
        let fix_by = match posted {
            Ok(answer) => {
                let body = json_of(&answer);
                if body["status"] != "blocked" {
                    assert_eq!(body["mailbox"], "delta", "read {failing}: {body}");
                    landed += 1;
                    continue;
                }
                body["fix_by"].clone()
            }
            Err(error) => error
                .data
                .as_ref()
                .map_or_else(Default::default, |data| data["fix_by"].clone()),
        };
        assert_eq!(fix_by, "retry", "read {failing}: {said}");
        refused += 1;
    }
    assert!(
        landed > 0 && refused > 0,
        "the sweep met both ends: {landed} landed, {refused} refused"
    );
}

/// **A bot folded into itself through others is damage**, and a post to it is
/// refused with nothing written. No verb writes such a loop, so the second merge
/// is planted in the log. The same post before the planting is the positive.
#[tokio::test]
async fn a_post_to_a_bot_folded_into_itself_through_others_is_refused_as_damage() {
    let (jojobot, served) = mailbox_world();
    for bot in ["lisa", "marge", "bart"] {
        owning(&jojobot, bot).await;
    }
    let object = |handle: &str| {
        served
            .beneath()
            .read_claims(|state| state.resolve(handle).expect("the bot is there").clone())
    };
    let (lisa, marge) = (object("bot:lisa"), object("bot:marge"));
    name_the_operator(&jojobot, "milhouse").await;
    fold(&jojobot, "bot:lisa", "bot:marge").await;
    let landed = send(&jojobot, "bot:lisa", "bart", "before the loop").await;
    assert_eq!(landed["mailbox"], "marge", "{landed}");

    served
        .beneath()
        .submit_events(vec![jojobot_domain::log::claims::emit::merge(
            marge,
            lisa,
            Vec::new(),
            Vec::new(),
            &Default::default(),
        )])
        .await;
    let answer = jojobot
        .call(
            "post_message",
            json!({"to": "bot:lisa","sid": as_bot(&jojobot, "bart"),"body": "after the loop"}),
        )
        .await;
    let fix_by = match &answer {
        Ok(answer) => json_of(answer)["fix_by"].clone(),
        Err(refused) => refused
            .data
            .as_ref()
            .map(|data| data["fix_by"].clone())
            .unwrap_or_default(),
    };
    assert_eq!(fix_by, "person", "{answer:?}");
    assert_eq!(mail_of(&jojobot).all().len(), 1, "nothing more is written");

    // A code to start a session as the bot goes out as a letter too.
    let asked = jojobot
        .ask_for_code(&EntityId("bot:lisa".into()), jiff::civil::date(2026, 1, 1))
        .await
        .expect("an ask is answered");
    let asked = json_of(&asked);
    assert_eq!(asked["status"], "blocked", "{asked}");
    assert_eq!(asked["wrote"], false, "{asked}");
    assert_eq!(mail_of(&jojobot).all().len(), 1, "no code is sent");
}

/// Lisa has written to Homer and is then folded into Bart. Homer, Bart and Marge are
/// peers, so the chart gives none of them another's box. Returns the handler, the id of
/// what Lisa sent, and the keys of Bart and Marge.
async fn a_folded_senders_mail() -> (Jojobot, String, String, String) {
    let jojobot = mailbox_handler();
    for bot in ["lisa", "homer"] {
        owning(&jojobot, bot).await;
    }
    let bart = owning(&jojobot, "bart").await;
    let marge = owning(&jojobot, "marge").await;
    let sent = send(&jojobot, "bot:homer", "lisa", "needlesent").await;
    let id = sent["id"].as_str().expect("a sent message").to_string();
    fold(&jojobot, "bot:lisa", "bot:bart").await;
    (jojobot, id, bart, marge)
}

async fn answer(
    jojobot: &Jojobot,
    tool: &'static str,
    args: serde_json::Value,
) -> serde_json::Value {
    json_of(&jojobot.call(tool, args).await.expect("an answer"))
}

#[tokio::test]
async fn the_survivor_of_a_fold_reads_what_the_folded_bot_sent_under_its_name() {
    let (jojobot, id, bart, _) = a_folded_senders_mail().await;

    let read = answer(
        &jojobot,
        "read_message",
        json!({"message_id": id, "sid": bart}),
    )
    .await;
    assert_eq!(read["body"], "needlesent", "{read}");
    assert_eq!(read["sender"], "bot:lisa", "{read}");
}

#[tokio::test]
async fn the_survivor_of_a_fold_lists_what_the_folded_bot_sent() {
    let (jojobot, id, bart, _) = a_folded_senders_mail().await;

    let listed = answer(
        &jojobot,
        "list_sent",
        json!({"sender": "bot:lisa", "include_bodies": true, "sid": bart}),
    )
    .await;

    assert_eq!(listed["sent_total"], 1, "{listed}");
    assert_eq!(listed["messages"][0]["id"], id.as_str(), "{listed}");
    assert_eq!(listed["messages"][0]["body"], "needlesent", "{listed}");
}

#[tokio::test]
async fn the_survivor_of_a_fold_replaces_what_the_folded_bot_sent() {
    let (jojobot, id, bart, _) = a_folded_senders_mail().await;

    let replaced = answer(
        &jojobot,
        "post_message",
        json!({"to": "homer", "body": "needlecorrected", "supersedes": id, "sid": bart}),
    )
    .await;

    assert_ne!(replaced["status"], "blocked", "{replaced}");
    let old = answer(
        &jojobot,
        "read_message",
        json!({"message_id": id, "sid": bart}),
    )
    .await;
    assert_eq!(old["superseded_by"], replaced["id"], "{old}");
}

#[tokio::test]
async fn a_third_bot_gets_nothing_of_a_folded_bots_mail() {
    let (jojobot, id, _, marge) = a_folded_senders_mail().await;

    let read = answer(
        &jojobot,
        "read_message",
        json!({"message_id": id, "sid": marge}),
    )
    .await;
    assert_eq!(read["status"], "blocked", "{read}");
    let listed = answer(
        &jojobot,
        "list_sent",
        json!({"sender": "bot:lisa", "include_bodies": true, "sid": marge}),
    )
    .await;
    assert_eq!(listed["sent_total"], 0, "{listed}");
    let replaced = answer(
        &jojobot,
        "post_message",
        json!({"to": "homer", "body": "needlecorrected", "supersedes": id, "sid": marge}),
    )
    .await;
    assert_eq!(replaced["status"], "blocked", "{replaced}");
}

#[tokio::test]
async fn the_survivor_of_a_fold_cannot_replace_a_message_somebody_read() {
    let (jojobot, id, bart, _) = a_folded_senders_mail().await;
    let homer = as_bot(&jojobot, "homer");
    answer(
        &jojobot,
        "read_message",
        json!({"message_id": id, "sid": homer}),
    )
    .await;

    let replaced = answer(
        &jojobot,
        "post_message",
        json!({"to": "homer", "body": "needlecorrected", "supersedes": id, "sid": bart}),
    )
    .await;

    assert_eq!(replaced["status"], "blocked", "{replaced}");
}
