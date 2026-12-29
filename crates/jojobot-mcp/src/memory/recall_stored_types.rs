//! **A type stored with a describing key still answers a read** (rules 342 and
//! 466): `recall` by `answers_type`, bare and as the `of-type` view asks it, say what a thing
//! lacks, and are never refused for the stored declaration.

use crate::harness::*;
use crate::memory::testing::*;
use jojobot_domain::memory::types::{DeclaredType, Field, Fold, ValueType};
use jojobot_domain::memory::{Writer, written_by};
use serde_json::json;

/// A pantry as an older build kept it: the describing `key` with a fold of its
/// own, and `donuts`.
fn stored_pantry(key: &str) -> DeclaredType {
    DeclaredType::new(
        "legacy-pantry",
        vec![
            Field {
                folds: Fold::Newest,
                ..Field::new(key, ValueType::Text)
            },
            Field::new("donuts", ValueType::Number),
        ],
    )
}

/// **For each of the six keys: the stored pantry names the key as lacking, the
/// same calls over a clean stored type fit the thing, and the view agrees.**
#[tokio::test]
async fn a_stored_type_with_a_describing_key_answers_recall_by_type() {
    for key in written_by(Writer::Label) {
        let (jojobot, world) = handler_staged();
        ensure(&jojobot, "thing:tau").await;
        jojobot
            .call(
                "capture",
                json!({
                    "subject": "thing:tau",
                    "content": "ate two",
                    "sets": {"donuts": "2"},
                    "sid": TEST_SID,
                }),
            )
            .await
            .expect("capture ok");
        world.stored_type_past_the_guard(stored_pantry(key));
        world.stored_type_past_the_guard(DeclaredType::new(
            "legacy-clean",
            vec![Field::new("donuts", ValueType::Number)],
        ));

        for (what, call) in [
            ("answers_type", json!({"answers_type": "legacy-pantry"})),
            // What the of-type view expands to: it selects things and binds its
            // input into `answers_type`.
            (
                "the of-type view's own selection",
                json!({"kind": "thing", "answers_type": "legacy-pantry"}),
            ),
        ] {
            let found = json_of(
                &jojobot
                    .call("recall", call)
                    .await
                    .unwrap_or_else(|e| panic!("{key}, {what}: {e:?}")),
            );
            assert_ne!(found["status"], "blocked", "{key}, {what}: {found}");
            let object = &found["objects"][0];
            assert_eq!(object["id"], "thing:tau", "{key}, {what}: {found}");
            assert!(
                object.to_string().contains(&format!("\"{key}\"")),
                "{key}, {what} names the key as lacking: {object}"
            );
        }
        let clean = json_of(
            &jojobot
                .call(
                    "recall",
                    json!({"kind": "thing", "answers_type": "legacy-clean"}),
                )
                .await
                .expect("recall ok"),
        );
        assert_eq!(clean["objects"][0]["id"], "thing:tau", "{key}: {clean}");
        assert!(
            !clean["objects"][0]
                .to_string()
                .contains(&format!("\"{key}\"")),
            "{key}: a clean stored type lacks nothing: {clean}"
        );
    }
}
