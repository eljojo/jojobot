//! **Mail posted to a bot that was folded into another reaches the survivor**
//! and the receipt names the fold (rule 466). A fold leaves the folded bot's
//! handle answering, so a sender who wrote the old handle must not send mail to
//! a box nobody reads.

use super::*;
use crate::harness::{as_bot, json_of};
use crate::mailboxes::testing::{boxes_owned_by, counts, mailbox_handler, owning, send};
use crate::memory::testing::{Down, healthy_and_down};
use jojobot_domain::memory::{EntityId, EntityKind, MemoryError};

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
    assert!(
        world
            .reads
            .merge_events(None)
            .await
            .expect("merge history reads")
            .is_empty()
    );
    let bots = world
        .reads
        .list_entities(Some(EntityKind::BOT))
        .await
        .expect("the imported bots read");
    assert_eq!(
        bots.iter()
            .find(|bot| bot.id.as_str() == "bot:lisa")
            .expect("the folded bot remains")
            .merged_into,
        Some(EntityId("bot:gamma".into())),
        "the imported forwarding row serves the renamed survivor",
    );
    for slug in ["gamma", "bart"] {
        jojobot
            .mailboxes
            .create_mailbox(
                &jojobot_domain::mailbox::MailboxName(slug.into()),
                &EntityId(format!("bot:{slug}")),
                None,
            )
            .await
            .expect("the retained bot has its box");
    }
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
    for slug in ["marge", "bart"] {
        jojobot
            .mailboxes
            .create_mailbox(
                &jojobot_domain::mailbox::MailboxName(slug.into()),
                &EntityId(format!("bot:{slug}")),
                None,
            )
            .await
            .expect("the retained bot has its box");
    }
    assert!(memory.reads.merge_events(None).await.unwrap().is_empty());
    let renamed = json_of(
        &jojobot
            .rename_entity(Parameters(
                serde_json::from_value::<crate::memory::RenameEntityArgs>(serde_json::json!({
                    "handle": "bot:marge", "to": "bot:delta", "sid": as_bot(&jojobot, "marge"),
                }))
                .unwrap(),
            ))
            .await
            .expect("the survivor is renamed"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");
    assert!(memory.reads.merge_events(None).await.unwrap().is_empty());
    let bots = memory
        .reads
        .list_entities(Some(EntityKind::BOT))
        .await
        .unwrap();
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
            .merge_entities(Parameters(crate::memory::merge_entities::MergeArgs {
                request_id: None,
                duplicate: duplicate.into(),
                survivor: survivor.into(),
                reason: None,
                recorded_at: None,
                sid: Some(as_bot(jojobot, survivor.trim_start_matches("bot:"))),
            }))
            .await
            .expect("merge ok"),
    );
    assert_eq!(landed["merged"], duplicate, "the merge landed: {landed}");
}

fn waiting(counts: &serde_json::Value) -> u64 {
    counts["counts"]["new"].as_u64().expect("a count")
}

/// **A message to the folded handle lands in the survivor's box**, the receipt
/// says which bot it was sent to and which it reached, and the folded bot's own
/// box takes nothing. Paired with a message to the survivor by its own handle,
/// which carries no fold.
#[tokio::test]
async fn mail_to_a_folded_bot_lands_in_the_survivors_box_and_the_receipt_names_the_fold() {
    let jojobot = mailbox_handler();
    let lisa = owning(&jojobot, "lisa").await;
    owning(&jojobot, "delta").await;
    owning(&jojobot, "bart").await;
    let retained = send(&jojobot, "bot:lisa", "bart", "retentionneedle").await;
    fold(&jojobot, "bot:lisa", "bot:delta").await;

    assert_eq!(boxes_owned_by(&jojobot, "bot:delta").await.len(), 1);
    assert_eq!(boxes_owned_by(&jojobot, "bot:lisa").await.len(), 1);
    let retained = json_of(
        &jojobot
            .read_message(Parameters(crate::mailboxes::ReadMessageArgs {
                message_id: retained["id"].as_str().expect("a retained message").into(),
                sid: Some(lisa),
                history: None,
            }))
            .await
            .expect("the old owner can still read the retained mail"),
    );
    assert_eq!(retained["body"], "retentionneedle");
    assert_eq!(retained["mailbox"], "lisa");

    let receipt = send(&jojobot, "bot:lisa", "bart", "your turn on the damper").await;
    assert_eq!(receipt["mailbox"], "delta", "{receipt}");
    assert_eq!(receipt["folded"]["sent_to"], "bot:lisa", "{receipt}");
    assert_eq!(receipt["folded"]["folded_into"], "bot:delta", "{receipt}");
    assert_eq!(waiting(&counts(&jojobot, "delta").await), 1);
    assert_eq!(waiting(&counts(&jojobot, "lisa").await), 0);

    let direct = send(&jojobot, "bot:delta", "bart", "and again").await;
    assert_eq!(direct["mailbox"], "delta", "{direct}");
    assert!(direct.get("folded").is_none(), "{direct}");
    assert_eq!(waiting(&counts(&jojobot, "delta").await), 2);
}

/// **A bot archived, not folded, is answered as before**: the mail lands in its
/// own box and the receipt names no fold.
#[tokio::test]
async fn mail_to_an_archived_bot_is_answered_as_before() {
    let jojobot = mailbox_handler();
    owning(&jojobot, "marge").await;
    owning(&jojobot, "bart").await;
    jojobot
        .archive_entity(Parameters(
            crate::memory::archive_entity::ArchiveEntityArgs {
                handle: "bot:marge".into(),
                reason: "retired".into(),
                restore: None,
                sid: Some(as_bot(&jojobot, "bart")),
                request_id: None,
            },
        ))
        .await
        .expect("archive ok");

    let receipt = send(&jojobot, "bot:marge", "bart", "still here?").await;
    assert_eq!(receipt["mailbox"], "marge", "{receipt}");
    assert!(receipt.get("folded").is_none(), "{receipt}");
    assert_eq!(
        jojobot
            .reads
            .list_entities(Some(EntityKind::BOT))
            .await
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

/// Paired handlers over a store, the second reading through a handle whose State
/// cannot answer (its rail is uncertain and unfilled).
fn over_a_store_that_can_go_down() -> (Jojobot, Jojobot) {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    let blind = blind.with_reads(jojobot_domain::log::claims::Reads::new(
        healthy
            .reads
            .claims_lender()
            .expect("the fake lends a State"),
        Arc::new(|| {
            Err(jojobot_domain::memory::MemoryError::Store(
                "the rail is uncertain".into(),
            ))
        }),
    ));
    (healthy, blind)
}

/// **A bots listing that fails refuses the post with retry, and writes nothing**
/// (rule 130). It is never read as a bot that was not folded, which would post
/// to the folded bot's own box. Paired with the same post once the listing reads.
#[tokio::test]
async fn a_post_over_an_unreadable_bots_listing_is_refused_with_retry_and_writes_nothing() {
    let (jojobot, blind) = over_a_store_that_can_go_down();
    for bot in ["lisa", "delta", "bart"] {
        owning(&jojobot, bot).await;
    }
    fold(&jojobot, "bot:lisa", "bot:delta").await;

    let refused = blind
        .post_message(Parameters(PostMessageArgs {
            request_id: None,
            to: "bot:lisa".into(),
            sid: as_bot(&jojobot, "bart"),
            subject: None,
            body: "the damper is stuck".into(),
            in_reply_to: None,
            supersedes: None,
        }))
        .await
        .expect_err("a store that cannot be read is an error to retry");
    assert_eq!(
        refused
            .data
            .as_ref()
            .and_then(|data| data["fix_by"].as_str()),
        Some("retry"),
        "{refused:?}"
    );
    assert_eq!(waiting(&counts(&jojobot, "delta").await), 0);
    assert_eq!(waiting(&counts(&jojobot, "lisa").await), 0);

    let landed = send(&jojobot, "bot:lisa", "bart", "the damper is stuck").await;
    assert_eq!(landed["mailbox"], "delta", "{landed}");
}

/// **The bots a store holds, as the store serves them**, for the walk to follow.
async fn the_bots_of(jojobot: &Jojobot) -> Vec<jojobot_domain::memory::Entity> {
    jojobot
        .reads
        .list_entities(Some(EntityKind::BOT))
        .await
        .expect("list ok")
}

/// **A chain of folds that leads back to where it began is stored damage**, and
/// it is refused, never followed to whichever bot the walk stopped on. The loop
/// is planted on the bots a real store served; the unplanted folds are the
/// positive it rests on.
#[tokio::test]
async fn folds_that_lead_back_to_where_they_began_are_damage_not_an_addressee() {
    let jojobot = mailbox_handler();
    for bot in ["lisa", "marge"] {
        owning(&jojobot, bot).await;
    }
    fold(&jojobot, "bot:lisa", "bot:marge").await;
    let mut bots = the_bots_of(&jojobot).await;
    let lisa = EntityId("bot:lisa".into());

    let healthy = super::folded::follow(&lisa, &bots)
        .expect("the folds read")
        .expect("lisa was folded");
    assert_eq!(healthy.survivor.as_str(), "bot:marge");

    for bot in &mut bots {
        if bot.id.as_str() == "bot:marge" {
            bot.merged_into = Some(lisa.clone());
        }
    }
    let looped = super::folded::follow(&lisa, &bots);
    assert!(
        matches!(looped, Err(MemoryError::StoredDamage { .. })),
        "{:?}",
        looped.map(|fold| fold.map(|fold| fold.survivor))
    );
}

/// **A survivor that is no bot is damage too**, not a handle to post to.
#[tokio::test]
async fn a_fold_into_a_handle_that_is_no_bot_is_damage_not_an_addressee() {
    let jojobot = mailbox_handler();
    for bot in ["lisa", "marge"] {
        owning(&jojobot, bot).await;
    }
    fold(&jojobot, "bot:lisa", "bot:marge").await;
    let mut bots = the_bots_of(&jojobot).await;
    bots.retain(|bot| bot.id.as_str() != "bot:marge");
    let refused = super::folded::follow(&EntityId("bot:lisa".into()), &bots)
        .map(|fold| fold.map(|f| f.survivor));
    assert!(
        matches!(refused, Err(MemoryError::StoredDamage { .. })),
        "{refused:?}"
    );
}
