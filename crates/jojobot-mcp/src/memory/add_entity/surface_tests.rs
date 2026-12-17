//! Contracts on the text this verb serves.

use crate::served::teaches::{Pin, Place, check};

use crate::*;

const REPARENT_ROUTE: Pin = Pin {
    absent: &["no reparenting verb"],
    ..Pin::new(
        Place::Argument("add_entity", "parent"),
        &["rename_entity"],
        "A caller can find the operation that changes a parent.",
    )
};

const CREATION_RECEIPT: Pin = Pin::new(
    Place::Tool("add_entity"),
    &["`success`", "`id`", "`derived`", "`changed`"],
    "Creation names the receipt keys it returns.",
);

/// **`add_entity`'s own description names the argument that sets a new thing.**
/// A new argument the verb's description does not mention is the commonest way a
/// capability goes unfound. The argument is `sets`: what this call sets on the
/// new thing, in the same word every write verb uses for it. It is read out of
/// the published schema, so a rename fails here, the old name `fields` is
/// asserted absent, and the description is pinned on the argument's name and on
/// the verb it follows the guards of.
#[test]
fn add_entity_names_the_argument_that_gives_a_new_thing_its_first_fields() {
    let tools = Jojobot::tool_router().list_all();
    let add_entity = tools
        .iter()
        .find(|t| t.name.as_ref() == "add_entity")
        .expect("the surface offers add_entity");
    let schema = serde_json::to_value(&add_entity.input_schema).expect("the schema serializes");
    assert!(
        schema["properties"]["sets"].is_object(),
        "add_entity publishes no `sets`: {schema}"
    );
    assert!(
        schema["properties"].get("fields").is_none(),
        "add_entity still publishes `fields`, which is the record's own word: {schema}"
    );
    let description = add_entity.description.as_deref().unwrap_or_default();
    // The argument counts only in backticks, as the identifier it is: the word
    // `sets` is also in the sentence that explains it.
    // The claim is inference, so a field that needs the operator's word is
    // written with `capture` and testimony: the description says so, or nobody
    // files testimony as inference by accident.
    for word in ["`sets`", "capture", "testimony"] {
        assert!(
            description.contains(word),
            "add_entity's description does not name {word}: {description}"
        );
    }
}

const VOUCHER_DOOR: Pin = Pin::new(
    Place::Argument("add_entity", "kind"),
    &[
        super::descriptions::pins::VOUCHER_DOOR,
        "start_here",
        "ask_for_code",
    ],
    "A refused voucher write points to the door that issues one.",
);

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(REPARENT_ROUTE), REPARENT_ROUTE),
        (stringify!(CREATION_RECEIPT), CREATION_RECEIPT),
        (stringify!(VOUCHER_DOOR), VOUCHER_DOOR),
    ]);
}
