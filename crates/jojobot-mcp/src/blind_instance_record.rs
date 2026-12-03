//! **A read of the instance's record that fails is never a record that says
//! nothing** (rule 130). Each case runs two handlers over one store, the second
//! reading through a handle whose State cannot answer: its rail is uncertain and
//! unfilled, so the instance's record cannot be read.

use crate::harness::*;
use crate::mailboxes::testing::name_the_operator;
use crate::memory::testing::*;
use crate::orientation::start_here::OrientArgs;
use rmcp::handler::server::wrapper::Parameters;

fn blind_and_healthy() -> (crate::Jojobot, crate::Jojobot) {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    let blind = blind.with_reads(jojobot_domain::log::claims::Reads::new(
        healthy
            .reads
            .claims_lender()
            .expect("the fake lends a State"),
        std::sync::Arc::new(|| {
            Err(jojobot_domain::memory::MemoryError::Store(
                "the rail is uncertain".into(),
            ))
        }),
    ));
    (healthy, blind)
}

async fn ask_for_code(jojobot: &crate::Jojobot) -> serde_json::Value {
    json_of(
        &jojobot
            .start_here(Parameters(OrientArgs {
                agent: None,
                request_id: None,
                compacted: None,
                claim: None,
                timezone: None,
                bot: Some("gamma".into()),
                brief: None,
                skill: None,
                section: None,
                resume: None,
                sid: None,
                today: None,
                ask_for_code: Some(true),
                challenge: None,
                code: None,
                offer_code: None,
            }))
            .await
            .expect("an answer"),
    )
}

/// **Asking for a code over an unreadable instance record fails as a failed
/// read and writes no challenge.** Healthy, the same ask writes one: the ask
/// that follows the blind one is not turned back for a challenge already
/// standing.
#[tokio::test]
async fn an_ask_for_a_code_over_an_unreadable_instance_record_writes_no_challenge() {
    let (healthy, blind) = blind_and_healthy();
    name_the_operator(&healthy, "milhouse").await;
    make_bot(&healthy, "gamma").await;

    let failed = ask_for_code(&blind).await;
    assert_eq!(failed["status"], "blocked", "{failed}");
    assert_eq!(failed["fix_by"], "retry", "{failed}");
    assert!(failed["challenge"].is_null(), "{failed}");

    let asked = ask_for_code(&healthy).await;
    assert!(asked["challenge"]["handle"].is_string(), "{asked}");
}

/// **No operator recorded and an unreadable record are told apart in one
/// boot.** Healthy, an instance that names no operator is told to name one, by
/// the route that does it. With the record unreadable the same boot says the
/// record could not be read and never says to name an operator. Once an operator
/// is named, the healthy boot names the person.
#[tokio::test]
async fn the_boot_tells_no_operator_recorded_from_an_unreadable_record() {
    let (healthy, blind) = blind_and_healthy();
    let blind = blind.with_reads(healthy.reads.clone().with_subject_fault(|read, subject| {
        if read == "fields" && subject == "topic:instance" {
            return Err(jojobot_domain::memory::MemoryError::Store(
                "the instance record is unavailable".into(),
            ));
        }
        Ok(())
    }));
    crate::mailboxes::testing::owning(&healthy, "epsilon").await;

    let absent = boot_answering_dated(&healthy, "epsilon", "new", None, None).await;
    let said = absent["operator"].as_str().unwrap_or_default();
    assert!(said.contains("add_entity"), "{absent}");

    let unread = boot_answering_dated(&blind, "epsilon", "new", None, None).await;
    let said = unread["operator"].as_str().unwrap_or_default();
    assert!(
        said.contains("topic:instance") && !said.contains("add_entity"),
        "{unread}"
    );

    name_the_operator(&healthy, "milhouse").await;
    let named = boot_answering_dated(&healthy, "epsilon", "new", None, None).await;
    assert_eq!(named["operator"], "person:milhouse", "{named}");
}

/// **Asking after the operator before their box opens, over an unreadable
/// record, is a failed read and never an empty list.** An empty list says
/// nothing was sent, so a sender would send the report again. Healthy, the same
/// ask lists nothing and is not blocked.
/// Judge PORT: list_sent_to_an_unopened_box_over_an_unreadable_instance_record_is_a_failed_read.
/// Sabotage: classify the failed operator question as change or as an unknown addressee.
#[tokio::test]
async fn a_list_sent_to_the_operator_over_an_unreadable_record_is_a_failed_read() {
    let (healthy, blind) = blind_and_healthy();
    let blind = blind.with_reads(healthy.reads.clone().with_subject_fault(|read, subject| {
        if read == "fields" && subject == "topic:instance" {
            return Err(jojobot_domain::memory::MemoryError::Store(
                "operator record unavailable".into(),
            ));
        }
        Ok(())
    }));
    let sender = crate::mailboxes::testing::owning(&healthy, "epsilon").await;
    name_the_operator(&healthy, "milhouse").await;
    let ask = |jojobot: crate::Jojobot| {
        let sender = sender.clone();
        async move {
            json_of(
                &jojobot
                    .list_sent(Parameters(crate::mailboxes::list_sent::ListSentArgs {
                        limit: None,
                        offset: None,
                        sender: None,
                        to: Some("person:milhouse".into()),
                        include_bodies: None,
                        sid: Some(sender),
                    }))
                    .await
                    .expect("an answer"),
            )
        }
    };

    let listed = ask(healthy).await;
    assert_ne!(listed["status"], "blocked", "{listed}");
    assert_eq!(listed["count"], 0, "{listed}");

    let failed = ask(blind).await;
    assert_eq!(failed["status"], "blocked", "{failed}");
    assert_eq!(failed["fix_by"], "retry", "{failed}");
    assert!(
        failed["how_to_proceed"]
            .as_str()
            .is_some_and(|said| said.contains("operator") && !said.contains("No such addressee")),
        "{failed}"
    );
    assert!(failed["count"].is_null(), "{failed}");
}
