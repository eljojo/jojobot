//! **A clear whose holder cannot be read is refused**, whichever way the clear
//! would have gone. `clears_that_leave_the_thing` asks which claim holds a key.
//! When the State cannot answer, a bot request's generation clear refuses the write
//! with the store error, because a guess either way names a state that is not the
//! state held. The case is paired with the same call over a State that can read.

use super::testing::{InMemoryMemory, SpySearch, capture_args, capture_ok, ensure, update_args};
use super::*;
use crate::harness::*;
use rmcp::handler::server::wrapper::Parameters;
use std::sync::Arc;

const REQUEST: &str = "bot-request:theta";

/// A handler over `memory` whose State cannot answer (its rail is uncertain), so
/// it cannot read the backing, writing as the same run the healthy handler wrote as.
fn blind(memory: &Arc<InMemoryMemory>) -> Jojobot {
    let jojobot = Jojobot::new(
        crate::MemoryPorts::over(memory.clone()),
        Arc::new(SpySearch::default()),
        Arc::new(jojobot_domain::mailbox::testing::InMemoryMailboxes::knowing_any_owner()),
        Arc::new(jojobot_domain::session::testing::InMemorySessions::new()),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    );
    writing_as(&jojobot);
    let closed = jojobot_domain::log::claims::Reads::new(
        jojobot
            .reads
            .claims_lender()
            .expect("the fake lends a State"),
        Arc::new(|| Err(MemoryError::Store("the rail is uncertain".into()))),
    );
    jojobot.with_reads(closed)
}

async fn claim_address(jojobot: &Jojobot, args: CaptureArgs) -> String {
    capture_ok(jojobot, args).await["address"]
        .as_str()
        .expect("an address")
        .to_string()
}

fn setting(key: &str, value: &str) -> Option<std::collections::BTreeMap<String, String>> {
    Some([(key.to_string(), value.to_string())].into_iter().collect())
}

fn cleared(address: &str, key: &str) -> crate::memory::UpdateFactArgs {
    crate::memory::UpdateFactArgs {
        clear_fields: Some(vec![key.to_string()]),
        ..update_args(address)
    }
}

/// Whether the claim at `address` on `thing` still carries `key`.
async fn carries(memory: &Arc<InMemoryMemory>, thing: &str, address: &str, key: &str) -> bool {
    memory
        .recall(&EntityId::person(thing))
        .await
        .expect("the claims read")
        .into_iter()
        .find(|fact| fact.address().to_string() == address)
        .is_some_and(|fact| fact.fields.contains_key(key))
}

/// **A request whose spec was set twice: the older claim is cleared while the
/// store cannot read the backing, and the write is refused.** The spec and its
/// generation are as they were. **Paired**: the same clear over a store that can
/// read lands, and it leaves the generation where it was, because the newer claim
/// holds the spec.
#[tokio::test]
async fn a_spec_clear_over_an_unreadable_backing_is_refused_and_a_readable_one_lands() {
    let memory = Arc::new(InMemoryMemory::booted());
    let healthy = handler_over(memory.clone());
    writing_as(&healthy);
    for handle in ["bot:otto", "bot:lisa", REQUEST] {
        ensure(&healthy, handle).await;
    }
    healthy
        .writes
        .capture(jojobot_domain::memory::NewFact {
            fields: [("reports_to".to_string(), "bot:otto".to_string())].into(),
            sets: ["reports_to".to_string()].into(),
            ..jojobot_domain::memory::NewFact::about(
                EntityId::person("bot:lisa"),
                "reports to otto",
                jiff::civil::date(2026, 10, 1),
            )
        })
        .await
        .expect("the chart is placed");
    let mut first = capture_args(REQUEST, "the first spec");
    first.sets = Some(
        [
            ("target_bot".to_string(), "bot:lisa".to_string()),
            ("desired".to_string(), "running".to_string()),
        ]
        .into_iter()
        .collect(),
    );
    let older = claim_address(&healthy, first).await;
    let mut second = capture_args(REQUEST, "the second spec");
    second.sets = setting("desired", "stopped");
    claim_address(&healthy, second).await;
    let fields = |memory: &Arc<InMemoryMemory>| {
        let memory = memory.clone();
        async move {
            memory
                .fields(&EntityId::person(REQUEST))
                .await
                .expect("the fields read")
        }
    };
    let before = fields(&memory).await;
    assert_eq!(before.get("desired").map(String::as_str), Some("stopped"));

    let refused = blind(&memory)
        .update_fact(Parameters(cleared(&older, "desired")))
        .await;
    assert!(refused.is_err(), "a holder nobody can read is refused");
    assert_eq!(fields(&memory).await, before, "no write, no new number");
    assert!(
        carries(&memory, REQUEST, &older, "desired").await,
        "the refused clear withdrew nothing"
    );

    let landed = json_of(
        &healthy
            .update_fact(Parameters(cleared(&older, "desired")))
            .await
            .expect("the call answers"),
    );
    assert_ne!(landed["status"], "blocked", "{landed}");
    assert!(
        !carries(&memory, REQUEST, &older, "desired").await,
        "the readable clear withdrew the older claim's write"
    );
    assert_eq!(
        fields(&memory).await,
        before,
        "the newer claim holds the spec, so a clear of the older one moves no number"
    );
}
