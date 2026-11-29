use super::*;

#[test]
fn refusal_scaffold_keeps_the_lane_fields_and_way_forward_metadata() {
    let body = crate::harness::json_of(&refuse(
        "MemoryRefusal",
        WayForward::retry("alpha").coded("UnknownEntity"),
        Some(serde_json::json!("bot:alpha")),
        serde_json::json!({"candidates": [], "count": 3}),
    ));
    assert_eq!(
        body,
        serde_json::json!({
            "status": "blocked", "refusal_code": "UnknownEntity", "wrote": false,
            "attempted": "bot:alpha", "candidates": [], "count": 3,
            "fix_by": "retry", "how_to_proceed": "alpha",
        })
    );
}

#[test]
fn refusal_scaffold_preserves_an_absent_attempted_field() {
    let body = crate::harness::json_of(&refuse(
        "InvalidArguments",
        "alpha",
        None,
        serde_json::json!({}),
    ));
    assert_eq!(body["status"], "blocked");
    assert_eq!(body["refusal_code"], "InvalidArguments");
    assert_eq!(body["wrote"], false);
    assert_eq!(body["fix_by"], "change");
    assert!(body.get("attempted").is_none());
}

#[test]
fn refusal_scaffold_preserves_an_explicit_null_attempted_field() {
    let body = crate::harness::json_of(&refuse(
        "SessionRefusal",
        WayForward::person("alpha"),
        Some(serde_json::Value::Null),
        serde_json::json!({"session": {"available": false}}),
    ));
    assert_eq!(body["status"], "blocked");
    assert_eq!(body["refusal_code"], "SessionRefusal");
    assert_eq!(body["wrote"], false);
    assert_eq!(body["fix_by"], "person");
    assert_eq!(body.get("attempted"), Some(&serde_json::Value::Null));
    assert_eq!(body["session"]["available"], false);
}

#[test]
fn refusal_scaffold_keeps_the_account_of_a_write_that_partly_landed() {
    let body = crate::harness::json_of(&refuse(
        "VerifyCode",
        WayForward::retry("alpha"),
        Some(serde_json::json!("bot:alpha")),
        serde_json::json!({"wrote": true, "recorded": {"wrong_tries": 1}}),
    ));
    assert_eq!(body["status"], "blocked");
    assert_eq!(body["wrote"], true);
    assert_eq!(body["recorded"]["wrong_tries"], 1);
}

#[test]
fn refusal_scaffold_uses_the_error_table_word_before_serializing() {
    let way = WayForward::retry("alpha").coded("UnknownEntity");
    let body = crate::harness::json_of(&refuse(
        "InvalidArguments",
        way.classified(Some(FixBy::Person)),
        None,
        serde_json::json!({}),
    ));
    assert_eq!(body["fix_by"], "person");
    assert_eq!(body["refusal_code"], "InvalidArguments");
}

#[test]
fn refusal_scaffold_keeps_an_error_table_without_a_word() {
    let body = crate::harness::json_of(&refuse(
        "InvalidArguments",
        WayForward::retry("alpha").classified(None),
        None,
        serde_json::json!({}),
    ));
    assert!(body.get("fix_by").is_none());
}
