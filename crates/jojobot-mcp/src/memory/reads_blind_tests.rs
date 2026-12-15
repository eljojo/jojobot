//! **A verb that reads through the Reads handle answers a State that cannot answer**
//! as the verb always answered a failed read, and answers a text edit on a merged or
//! supplied home as the store did.

use super::testing::*;
use super::update_fact::UpdateFactArgs;
use super::*;
use crate::harness::*;
use rmcp::handler::server::wrapper::Parameters;

const WORDS: &str = "first paragraph\n\nsecond paragraph has a typo in it\n\nthird paragraph";

#[tokio::test]
async fn current_and_former_handle_read_builds_stay_constant_when_the_world_doubles() {
    use jojobot_domain::log::claims::State;

    let handler = handler();
    ensure(&handler, "thing:alpha").await;
    let renamed = json_of(
        &handler
            .rename_entity(Parameters(super::rename_entity::RenameEntityArgs {
                request_id: None,
                handle: "thing:alpha".into(),
                to: "thing:beta".into(),
                parent: None,
                recorded_at: None,
                override_token: None,
                override_reason: None,
                sid: Some(writing_as(&handler)),
            }))
            .await
            .expect("rename answers"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");
    let neighbours = [
        "gamma", "delta", "epsilon", "kappa", "lambda", "omicron", "upsilon", "sigma", "theta",
        "zeta", "iota", "mu", "nu", "xi", "rho",
    ];
    let mut measured = Vec::new();
    for (size, half) in [(8, &neighbours[..7]), (16, &neighbours[7..])] {
        for name in half {
            let args = AddEntityArgs {
                sid: Some(writing_as(&handler)),
                ..add_args("thing", name, name)
            };
            let mut added = json_of(
                &handler
                    .add_entity(Parameters(args.clone()))
                    .await
                    .expect("fixture creation answers"),
            );
            if added["status"] == "blocked" {
                let advice = added["how_to_proceed"].as_str().expect("override advice");
                let marker = "override_token: \"";
                let from = advice.find(marker).expect("the refusal offers a token") + marker.len();
                let token = advice[from..].split('"').next().unwrap().to_string();
                added = json_of(
                    &handler
                        .add_entity(Parameters(AddEntityArgs {
                            override_token: Some(token),
                            override_reason: Some(
                                "distinct fixture for the read cost population".into(),
                            ),
                            ..args
                        }))
                        .await
                        .expect("fixture override answers"),
                );
            }
            assert_ne!(added["status"], "blocked", "{name}: {added}");
        }
        let things = handler
            .reads
            .list_entities(Some(EntityKind::THING))
            .await
            .unwrap();
        assert_eq!(things.len(), size, "the fixture really doubles");
        let mut costs = Vec::new();
        for (sent, expected) in [
            ("thing:alpha", "thing:beta"),
            ("thing:beta", "thing:beta"),
            ("thing:omega", "thing:omega"),
        ] {
            State::reset_read_builds();
            let answer = handler
                .current_handle(&EntityId(sent.into()))
                .await
                .unwrap();
            assert_eq!(answer.as_str(), expected);
            costs.push(State::read_builds());
        }
        measured.push(costs);
    }
    assert_eq!(
        measured[0], measured[1],
        "resolving one handle does not scale with the world"
    );
    assert!(
        measured.iter().flatten().all(|cost| *cost <= 2),
        "{measured:?}"
    );
}

fn typo_fix(address: &str) -> UpdateFactArgs {
    UpdateFactArgs {
        provenance: Some("inference".into()),
        find: Some("a typo".into()),
        replace: Some("a fix".into()),
        field: Some("details".into()),
        ..update_args(address)
    }
}

async fn claim_on(jojobot: &Jojobot, handle: &str) -> String {
    ensure(jojobot, handle).await;
    let claim = capture_ok(
        jojobot,
        CaptureArgs {
            details: Some(WORDS.into()),
            provenance: Some("inference".into()),
            ..capture_args(handle, "a line")
        },
    )
    .await;
    claim["address"].as_str().expect("an address").to_string()
}

/// **A text edit aimed at the address a merged-away thing had reaches the claim the
/// merge moved**: the edit lands on the survivor's claim.
#[tokio::test]
async fn a_text_edit_at_a_merged_away_address_lands_on_the_moved_claim() {
    let jojobot = handler_with_mentions();
    writing_as(&jojobot);
    ensure(&jojobot, "topic:pegs").await;
    let address = claim_on(&jojobot, "topic:tarps").await;
    jojobot
        .merge_entities(Parameters(crate::memory::merge_entities::MergeArgs {
            request_id: None,
            duplicate: "topic:tarps".into(),
            survivor: "topic:pegs".into(),
            reason: None,
            recorded_at: None,
            sid: Some(TEST_SID.into()),
        }))
        .await
        .expect("the merge answers");

    let edited = json_of(
        &jojobot
            .update_fact(Parameters(typo_fix(&address)))
            .await
            .expect("an answer"),
    );
    assert_ne!(edited["status"], "blocked", "{edited}");
    let survivor = jojobot
        .reads
        .recall(&EntityId("topic:pegs".into()))
        .await
        .expect("readable");
    assert!(
        survivor
            .iter()
            .any(|fact| fact.details.as_deref() == Some(&WORDS.replace("a typo", "a fix"))),
        "the survivor's claim holds the edited details: {survivor:?}"
    );
}

/// **A text edit on a claim written on a record the build supplies is answered**, as
/// the claim on any other record is.
#[tokio::test]
async fn a_text_edit_on_a_claim_of_a_supplied_record_is_answered() {
    let jojobot = handler_shipped();
    writing_as(&jojobot);
    let address = {
        let claim = capture_ok(
            &jojobot,
            CaptureArgs {
                details: Some(WORDS.into()),
                provenance: Some("inference".into()),
                ..capture_args("view:colleagues", "a line")
            },
        )
        .await;
        claim["address"].as_str().expect("an address").to_string()
    };
    let edited = json_of(
        &jojobot
            .update_fact(Parameters(typo_fix(&address)))
            .await
            .expect("an answer"),
    );
    assert_ne!(edited["status"], "blocked", "{edited}");
    let held = jojobot
        .reads
        .recall(&EntityId("view:colleagues".into()))
        .await
        .expect("readable");
    assert!(
        held.iter()
            .any(|fact| fact.details.as_deref() == Some(&WORDS.replace("a typo", "a fix"))),
        "the claim holds the edited details: {held:?}"
    );
}

/// **A text edit whose claim history cannot be read is refused and writes nothing.**
#[tokio::test]
async fn a_text_edit_whose_claim_cannot_be_read_is_refused_and_writes_nothing() {
    let (healthy, store) = handler_staged();
    writing_as(&healthy);
    let address = claim_on(&healthy, "person:alpha").await;
    let blind = handler_on(&store).with_reads(blind_reads(&healthy));
    writing_as(&blind);
    let refused = blind
        .update_fact(Parameters(typo_fix(&address)))
        .await
        .expect_err("a read that failed is an error, not a write");
    let data = refused.data.expect("the refusal says who fixes it");
    assert_eq!(data["fix_by"], "retry", "{data}");
    let held = healthy
        .reads
        .recall(&EntityId("person:alpha".into()))
        .await
        .expect("readable");
    assert!(
        held.iter()
            .all(|fact| fact.details.as_deref() == Some(WORDS)),
        "nothing was written: {held:?}"
    );
}

/// **The target of a cut edit is found over a State that answers and named as unreadable
/// over one that cannot**: the owner on the receipt is a private badge, and only a read
/// of the things turns it back into the thing.
#[tokio::test]
async fn the_target_of_a_cut_edit_is_found_only_by_a_state_that_answers() {
    let (healthy, store) = handler_staged();
    writing_as(&healthy);
    let captured = capture_ok(&healthy, capture_args("work:handcart", "the cart is due")).await;
    let address = captured["address"].as_str().expect("the claim address");
    let entity = healthy
        .entity_now(&EntityId("work:handcart".into()))
        .await
        .expect("the thing reads");
    let recorded = jojobot_domain::request::Recorded {
        landed: serde_json::json!({"address": address, "entity": entity.badge}).to_string(),
        note: None,
    };
    let (found, _) = healthy
        .recorded_claim_target(&recorded)
        .await
        .expect("a State that answers finds the thing");
    assert_eq!(found.id.as_str(), "work:handcart");

    let blind = handler_on(&store).with_reads(blind_reads(&healthy));
    let refused = blind
        .recorded_claim_target(&recorded)
        .await
        .expect_err("a State that cannot answer finds nothing");
    assert!(
        !refused.is_empty() && refused != crate::request::LEGACY_RECEIPT_REPAIR,
        "the refusal says the thing cannot be read, not that the receipt is old: {refused}"
    );
}
