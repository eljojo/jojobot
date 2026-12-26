//! **A bot request's claim keeps its address through a rename, proven against any
//! [`Memory`] adapter.** The rules of a request (who writes its spec, which merge
//! it takes, how its generation is numbered) are rows at the functions that decide
//! them; this file holds what only a store can show.

use super::support::{add, capture, state};
use super::*;
use crate::memory::bot_request::{DESIRED, GENERATION, TARGET_BOT};
use crate::testing::*;

/// **A claim taken back under the handle its request wore before a rename is
/// stored under the handle it wears now.** The retraction resolves the address as
/// the plain retraction does, and the companion claim names the same request by the
/// spelling the caller typed; both land on the renamed thing.
pub async fn a_retraction_under_a_former_handle_carries_its_generation_claim(store: &LogMemory) {
    let request = EntityId("bot-request:contract-former-ask".into());
    let renamed = EntityId("bot-request:contract-former-now".into());
    let manager = EntityId("bot:contract-former-manager".into());
    let target = EntityId("bot:contract-former-target".into());
    for (id, name) in [
        (&request, "Former Ask"),
        (&manager, "Former Manager"),
        (&target, "Former Target"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let held = |pairs: &[(&str, &str)], about: &EntityId, day: i8| {
        let mut fact = state(
            build_new_fact(about.clone(), "a spec", date(2026, 10, day)).with_fields(
                pairs
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
            ),
        );
        fact.derived.insert(GENERATION.to_string());
        fact
    };
    capture(
        store,
        state(
            build_new_fact(
                target.clone(),
                "target reports to manager",
                date(2026, 10, 1),
            )
            .with_fields([(crate::memory::REPORTS_TO.to_string(), manager.to_string())].into()),
        ),
    )
    .await;
    capture(
        store,
        held(
            &[
                (TARGET_BOT, target.as_str()),
                (DESIRED, "running"),
                (GENERATION, "1"),
            ],
            &request,
            2,
        ),
    )
    .await;
    let second = capture(
        store,
        held(&[(DESIRED, "stopped"), (GENERATION, "2")], &request, 3),
    )
    .await;
    store
        .rename_entity(
            &request,
            &renamed,
            None,
            date(2026, 10, 4),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing collides with the new handle");

    let (retraction, claim) = store
        .retract_with_claim(
            &second.address(),
            Some("written in error"),
            date(2026, 10, 5),
            &manager,
            None,
            held(&[(GENERATION, "3")], &request, 5),
        )
        .await
        .expect("the call answers")
        .written()
        .expect("nothing blocks it");
    assert_eq!(retraction.retracted.subject, renamed);
    assert_eq!(
        claim.subject, renamed,
        "the companion is served under the handle now"
    );
    let fold = store.fields(&renamed).await.expect("readable");
    assert_eq!(fold.get(DESIRED).map(String::as_str), Some("running"));
    assert_eq!(fold.get(GENERATION).map(String::as_str), Some("3"));
}
