//! **A post to the operator that cites a claim never goes out unchecked.** When the
//! kinds cannot be read, the citation cannot be told from plain text, so the post is
//! refused with a retry and nothing is written; it is never read as "no address is
//! quoted".

use super::post_message::PostMessageArgs;
use super::testing::*;
use crate::harness::{as_bot, json_of};
use crate::memory::testing::{capture_args, capture_ok};
use jojobot_domain::memory::{EntityId, MemoryError};
use rmcp::handler::server::wrapper::Parameters;

const SAID: &str = "Prefers the window seat";

/// A world with an operator, a bot that writes to them and one claim of theirs.
/// Returns the address of the claim.
async fn a_world_with_a_claim_of_the_operator(jojobot: &crate::Jojobot) -> String {
    owning(jojobot, "epsilon").await;
    name_the_operator(jojobot, "milhouse").await;
    capture_ok(
        jojobot,
        crate::memory::capture::CaptureArgs {
            provenance: Some("testimony".into()),
            ..capture_args("person:milhouse", SAID)
        },
    )
    .await;
    let facts = jojobot
        .reads
        .recall(&EntityId("person:milhouse".into()))
        .await
        .expect("the claim reads");
    let fact = facts
        .iter()
        .find(|fact| fact.content == SAID)
        .expect("the claim is held");
    format!("@person:milhouse#{}", fact.id)
}

async fn post_citing(
    jojobot: &crate::Jojobot,
    address: &str,
) -> Result<crate::answer::compose::Answer, rmcp::ErrorData> {
    jojobot
        .post_message(Parameters(PostMessageArgs {
            request_id: None,
            to: "person:milhouse".into(),
            body: format!("They said it: {address}"),
            in_reply_to: None,
            subject: None,
            sid: as_bot(jojobot, "epsilon"),
            supersedes: None,
        }))
        .await
}

#[tokio::test]
async fn a_citation_is_expanded_when_the_kinds_read() {
    let jojobot = mailbox_handler();
    let address = a_world_with_a_claim_of_the_operator(&jojobot).await;
    let landed = json_of(
        &post_citing(&jojobot, &address)
            .await
            .expect("the post lands"),
    );
    assert_ne!(landed["status"], "blocked", "{landed}");
    let id = jojobot_domain::mailbox::MessageId(landed["id"].as_str().expect("an id").to_string());
    let stored = jojobot
        .mailboxes
        .message_by_id(&id)
        .await
        .expect("the board reads")
        .expect("the message exists");
    assert!(
        stored.body.contains(&format!("\"{SAID}\"")),
        "the words are written beside the citation: {}",
        stored.body
    );
}

#[tokio::test]
async fn a_citation_is_refused_with_a_retry_when_the_kinds_cannot_be_read() {
    let jojobot = mailbox_handler();
    let address = a_world_with_a_claim_of_the_operator(&jojobot).await;
    let before = a_persons_box(&jojobot, "milhouse").await;
    let held_before = store_counts(&jojobot, &before).await;
    // The first read of the kinds names the addressee and answers; the read that
    // checks the citation, and every one after it, fails.
    let asked = std::sync::atomic::AtomicUsize::new(0);
    let blind = jojobot
        .clone()
        .with_reads(jojobot.reads.clone().with_read_fault(move |read| {
            let earlier = match read {
                "kind_set" => asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst),
                _ => return Ok(()),
            };
            match earlier {
                0 => Ok(()),
                _ => Err(MemoryError::Store("the kinds cannot be read".into())),
            }
        }));
    let refused = post_citing(&blind, &address)
        .await
        .expect_err("a post whose citations cannot be checked is refused");
    let data = refused.data.expect("the refusal carries its word");
    assert_eq!(data["fix_by"], "retry", "{data}");
    assert_eq!(data["refusal_code"], "Store", "{data}");
    assert_eq!(
        store_counts(&jojobot, &before).await,
        held_before,
        "nothing was written"
    );
}
