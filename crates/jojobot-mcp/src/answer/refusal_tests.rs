use super::*;

#[test]
fn refusal_scaffold_keeps_the_lane_fields_and_way_forward_metadata() {
    let body = crate::harness::json_of(&refuse::<crate::Answer>(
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
    let body = crate::harness::json_of(&refuse::<crate::Answer>(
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
    let body = crate::harness::json_of(&refuse::<crate::Answer>(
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
    let body = crate::harness::json_of(&refuse::<crate::Answer>(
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
    let body = crate::harness::json_of(&refuse::<crate::Answer>(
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
    let body = crate::harness::json_of(&refuse::<crate::Answer>(
        "InvalidArguments",
        WayForward::retry("alpha").classified(None),
        None,
        serde_json::json!({}),
    ));
    assert!(body.get("fix_by").is_none());
}

#[test]
fn a7c_native_protocol_constructor_keeps_wire_fields_and_partial_write_data() {
    let error = protocol_error(
        rmcp::model::ErrorCode::INTERNAL_ERROR,
        "alpha",
        Some(serde_json::json!({"landed":{"id":"thing:kettle"}})),
        "ProtocolError",
        Some(FixBy::Retry),
    );
    assert_eq!(error.code, rmcp::model::ErrorCode::INTERNAL_ERROR);
    assert_eq!(error.message, "alpha");
    assert_eq!(
        error.data,
        Some(
            serde_json::json!({"landed":{"id":"thing:kettle"}, "refusal_code":"ProtocolError", "fix_by":"retry"})
        )
    );
    let wrapped = protocol_error(error.code, "beta", error.data, "ProtocolError", None);
    assert_eq!(wrapped.message, "beta");
    assert_eq!(
        wrapped.data.as_ref().unwrap()["landed"]["id"],
        "thing:kettle"
    );
    assert_eq!(wrapped.data.as_ref().unwrap()["fix_by"], "retry");
}

#[test]
fn a7c_sdk_parameter_error_is_built_with_its_code_and_original_text() {
    let CallToolResponse::Complete(result) = parameter_error("alpha") else {
        panic!("a complete parameter error")
    };
    assert_eq!(result.is_error, Some(true));
    assert_eq!(result.content[0].as_text().unwrap().text, "alpha");
    assert_eq!(
        result.structured_content,
        Some(serde_json::json!({"refusal_code":"InvalidArguments"}))
    );
}
