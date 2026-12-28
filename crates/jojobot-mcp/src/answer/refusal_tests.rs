use super::*;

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
