//! Contracts on the text this verb serves.

use crate::served::corpus::argument_description;
use crate::*;

/// **Every kind the store accepts is a kind the surface lists.**
///
/// A kind the store accepts and the surface does not list is a kind a caller
/// reads as one an entity cannot be given. For `bot` that is the whole of how
/// an identity is made, because nothing about a bot is compiled in.
///
/// **The list lives in ONE place**, the `kind` argument, which is what makes
/// this checkable at all: a second copy in the verb description is how the
/// first one goes stale unnoticed. This pins the
/// surviving one against the enum, so a kind added to the store cannot be
/// missing from the only place a caller is told about it.
///
/// It pins tokens rather than phrasing — a rewrite of the sentence around them
/// is free, and dropping a kind out of it is not.
#[test]
fn every_kind_the_store_accepts_is_listed_where_a_caller_reads() {
    use jojobot_domain::memory::EntityKind;

    let tools = Jojobot::tool_router().list_all();
    let add_entity = tools
        .iter()
        .find(|t| t.name.as_ref() == "add_entity")
        .expect("the surface offers add_entity");
    // **The argument's own description, read out of the schema a client
    // receives** — not the whole schema as one string, where a token could be
    // satisfied by any other argument's prose.
    let schema = serde_json::to_value(&add_entity.input_schema).expect("the schema serializes");
    // **The opening paragraph, which is where the list is** — not the whole
    // description, where a token is satisfied by any sentence that happens to
    // mention it. That distinction is not academic: the prose below the list
    // says the word `bot` twice, so a check over the whole text passes with the
    // kind missing from the list a caller actually reads.
    let described = schema["properties"]["kind"]["description"]
        .as_str()
        .expect("the kind argument carries its own description")
        .to_string();
    let listed = described
        .split("\n\n")
        .next()
        .expect("a description has a first paragraph")
        .to_string();

    // ⛔️ **`usage` is not offered either**: a week of usage is computed at the
    // read and no call makes one.
    // ⛔️ **`session` is deliberately not offered.** A session is not created
    // through `add_entity` — it begins when a bot boots and its life is held by
    // the session verbs — so listing it would name a kind this argument cannot
    // make. It is addressable for READING, which is a different question from
    // what a caller may create.
    for kind in EntityKind::ALL
        .into_iter()
        .filter(|kind| !kind.is_projected())
    {
        let token = kind.as_token();
        assert!(
            listed.contains(&format!("`{token}`")),
            "the `kind` argument does not list `{token}`, which the store accepts: {listed}"
        );
    }
}

/// **`add_entity` does not say a thing cannot be moved.** `rename_entity` takes
/// a `parent`, and the argument that fixes a parent at creation used to say no
/// verb could change it.
#[test]
fn add_entity_points_at_the_verb_that_reparents() {
    let tools = Jojobot::tool_router().list_all();
    let add_entity = tools
        .iter()
        .find(|t| t.name.as_ref() == "add_entity")
        .expect("the surface offers add_entity");
    let schema = serde_json::to_value(&add_entity.input_schema).expect("the schema serializes");
    let described = schema["properties"]["parent"]["description"]
        .as_str()
        .expect("the parent argument carries its own description");
    assert!(
        described.contains("rename_entity") && !described.contains("no reparenting verb"),
        "the parent argument does not point at the verb that reparents: {described}"
    );
}

/// The creation description names the public receipt keys a caller receives.
#[test]
fn add_entity_says_what_it_answers_with_in_the_receipts_terms() {
    let tools = Jojobot::tool_router().list_all();
    let add_entity = tools
        .iter()
        .find(|tool| tool.name == "add_entity")
        .expect("add_entity is served");
    let description = add_entity.description.as_deref().unwrap_or_default();
    for key in ["success", "id", "derived", "changed"] {
        assert!(
            description.contains(&format!("`{key}`")),
            "missing {key}: {description}"
        );
    }
}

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

/// **The door that issues a voucher is named where a voucher is refused and
/// where one is described.** A caller that cannot write one reads, in the
/// argument that says so, that `start_here` with `ask_for_code` is how a
/// session gets one. Paired with the call it names: the story
/// `a_refused_voucher_write_names_the_door_that_issues_one` makes that call
/// and reads the answer.
#[test]
fn add_entity_names_the_door_that_issues_a_voucher() {
    let kind = argument_description("add_entity", "kind");
    assert!(
        kind.contains("start_here") && kind.contains("ask_for_code"),
        "add_entity's kind argument does not name start_here's ask_for_code: {kind}"
    );
}
