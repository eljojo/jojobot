use super::*;

#[test]
fn shared_argument_clauses_are_readable_on_every_tool() {
    let tools = Jojobot::tool_router().list_all();
    for (argument, clause) in [
        ("sid", clauses::sid_clause!()),
        ("request_id", clauses::request_id_clause!()),
        ("reship", clauses::reship_clause!()),
        ("limit", clauses::limit_clause!()),
        ("offset", clauses::offset_clause!()),
    ] {
        let mut examined = 0;
        for tool in &tools {
            let Some(field) = tool.input_schema["properties"].get(argument) else {
                continue;
            };
            let description = field["description"].as_str().expect("argument description");
            assert!(
                description.starts_with(clause),
                "{}.{argument} omits its shared clause: {description:?}",
                tool.name
            );
            assert!(
                !description.contains('\n') && !description.contains("  "),
                "{}.{argument} is not one readable line: {description:?}",
                tool.name
            );
            examined += 1;
        }
        assert!(examined > 0, "no tool published {argument}");
    }
}
