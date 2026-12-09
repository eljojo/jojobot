//! "I declared a rule on a type, and was told it is not offered."
//!
//! Declaring a type with a rule is refused and says so; the type is not declared.
//! The same type without the rule is declared, and what the rule would have turned
//! away is written.

use serde_json::json;

use super::dsl::Story;

fn pledge_type(must: &str) -> serde_json::Value {
    json!({
        "name": "pledge",
        "fields": [{"key": "witness"}, {"key": "receipt_note"}],
        "must": must,
    })
}

/// **A type's rule is not offered** (rules 634 and 636). **Paired**: the same type
/// without the rule is declared, and a claim the rule would have turned away is
/// written.
#[tokio::test]
async fn a_type_declared_with_a_rule_is_refused_and_one_without_it_refuses_nothing() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:kettle", "Kettle").await;
    let refused = s
        .refused(
            "declare_type",
            pledge_type("!(purpose = pledge) || witness || receipt_note"),
        )
        .await;
    refused.says("not offered");

    s.call(
        "declare_type",
        json!({"name": "pledge", "fields": [{"key": "witness"}, {"key": "receipt_note"}]}),
    )
    .await;
    s.call(
        "capture",
        json!({"subject": "thing:kettle", "content": "will bring the cups",
               "provenance": "testimony", "fields": {"purpose": "pledge"}}),
    )
    .await;
}
