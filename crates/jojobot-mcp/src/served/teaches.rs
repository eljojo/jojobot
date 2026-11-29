//! Lessons the complete served surface must keep teaching.

use crate::served::corpus::{argument_description, assert_description_names, tool_description};
use crate::*;

/// **The `@kind:slug` mention spelling reaches a caller where they are
/// already standing, not only in the domain crate that resolves it.**
///
/// A year-long paid run wrote twenty-nine handle-shaped mentions and not one
/// carried the `@`: nothing an agent reads before writing named the syntax,
/// so a bare `person:milhouse` is a string that resembles a pointer and is
/// not one. This pins that every argument which actually resolves a mention
/// teaches the spelling, and that the door's own orientation shows it worked.
///
/// **Cites rather than restates.** The full mechanism — the badge, the
/// rename, what renders when a link is broken — is written once in
/// `jojobot_domain::memory::mention` (rule 51); a second explanation here
/// would be the second copy that drifts.
#[test]
fn the_mention_spelling_is_taught_on_every_argument_that_resolves_one() {
    let tools = Jojobot::tool_router().list_all();
    for (tool, field) in [
        ("capture", "content"),
        ("capture", "details"),
        ("update_fact", "content"),
        ("update_fact", "details"),
        ("set_charter", "prose"),
        ("journal", "entry"),
        ("journal", "focus"),
        ("amend_journal", "entry"),
        ("wrap_session", "story"),
        ("post_message", "body"),
        ("post_message", "subject"),
        ("mark_processed", "notes"),
    ] {
        let found = tools
            .iter()
            .find(|t| t.name.as_ref() == tool)
            .unwrap_or_else(|| panic!("the surface offers {tool}"));
        let schema = serde_json::to_value(&found.input_schema).expect("the schema serializes");
        let described = schema["properties"][field]["description"]
            .as_str()
            .unwrap_or_else(|| panic!("{tool}'s {field} argument carries its own description"));
        assert!(
            described.contains("@kind:slug"),
            "{tool}'s {field} argument does not teach the @kind:slug mention spelling: {described}",
        );
    }

    assert!(
        crate::orientation::essay::orientation().contains("@person:milhouse and @person:nelson"),
        "the orientation essay's worked example for writing a mention is missing",
    );
}

/// **The descriptions say what the role-object gate does**, in the places a
/// caller reads before it acts: `start_here` says what a refused claim can mean,
/// and the verbs that archive, rename or merge a thing say that a role object is
/// only the owner's or the chart head's to act on. They were written before the
/// gate, and a caller told nothing of it learns it from a refusal.
#[test]
fn the_descriptions_say_what_the_role_object_gate_does() {
    let tools = Jojobot::tool_router().list_all();
    let describing = |name: &str| -> String {
        tools
            .iter()
            .find(|t| t.name.as_ref() == name)
            .unwrap_or_else(|| panic!("the surface offers {name}"))
            .description
            .as_deref()
            .unwrap_or_default()
            .to_string()
    };
    let start_here = describing("start_here");
    assert!(
        start_here.contains("role object") && start_here.contains("archive_entity"),
        "start_here does not say a claim is refused while the role object is archived, and \
         which call restores it: {start_here}"
    );
    for verb in ["archive_entity", "rename_entity", "merge_entities"] {
        let description = describing(verb);
        assert!(
            description.contains("role object") && description.contains("heading the chart"),
            "{verb} does not say a role object is the owner's or the chart head's to act on: \
             {description}"
        );
    }
}

/// **The two verbs that take a day-grained argument define it in one voice.**
/// `capture` and `update_fact` each took `stale_after` and `happened_at` and
/// worded the definition on their own, so the two drifted. The defining clause
/// is written once in `memory::clauses` and each argument carries it; what a
/// verb teaches around the clause stays its own.
#[test]
fn capture_and_update_fact_define_the_day_arguments_in_the_same_words() {
    use crate::memory::clauses::{HAPPENED_AT_CLAUSE, STALE_AFTER_CLAUSE};
    for (argument, clause) in [
        ("stale_after", STALE_AFTER_CLAUSE),
        ("happened_at", HAPPENED_AT_CLAUSE),
    ] {
        for verb in ["capture", "update_fact"] {
            let described = argument_description(verb, argument);
            assert!(
                described.contains(clause),
                "{verb}'s {argument} does not carry the shared defining clause: {described}"
            );
        }
    }
}

/// **A wrap is how work moves to another agent now; a resume note is for a run
/// that goes quiet.** The rotation line used to say work continuing elsewhere is
/// a resume note, which sent a live handover to a pick-up that needs the run's
/// key or a lease to pass. The sentence that offers the rotation now says a live
/// handover is a wrap, and `journal` names the note where a beat is described.
#[test]
fn wrap_session_and_journal_name_the_resume_note() {
    let wrap = tool_description("wrap_session");
    let after_rotate = wrap
        .split_once("ROTATE")
        .expect("wrap_session offers the rotation")
        .1;
    assert!(
        after_rotate.contains("resume note") && after_rotate.contains("lease"),
        "the rotation does not name the resume note and the lease it waits for: {after_rotate}"
    );
    let journal = tool_description("journal");
    assert!(
        journal.contains("resume note"),
        "journal does not name the resume note as its one exception: {journal}"
    );
}

/// **The status bar is taught where every boot reads it.** Every answer may
/// carry one, and no session learns that from the answers, so the core of the
/// essay, which a named boot keeps whole, names it and its one entry, says that
/// no block is unknown and not zero, and says it carries a count and no
/// instruction.
#[test]
fn the_core_of_the_essay_teaches_the_status_bar() {
    let core = crate::orientation::essay::ORIENTATION_CORE.as_str();
    assert!(
        core.contains("status_bar") && core.contains("mail_waiting"),
        "the core of the essay does not teach the status bar and its mail count"
    );
}

/// **The receipts say what persisted and not that the write was "verified".**
/// The brief of the status bar bans the word for persistence: it reads as though
/// a claim were true. `capture` and `update_fact` said the write was still
/// verified against the store.
#[test]
fn neither_write_receipt_text_calls_the_write_verified() {
    let tools = Jojobot::tool_router().list_all();
    for verb in ["capture", "update_fact"] {
        let description = tools
            .iter()
            .find(|t| t.name.as_ref() == verb)
            .unwrap_or_else(|| panic!("the surface offers {verb}"))
            .description
            .as_deref()
            .unwrap_or_default();
        assert!(
            !description.contains("verified"),
            "{verb}'s description calls the write verified: {description}"
        );
        assert!(
            description.contains("read back"),
            "{verb}'s description does not say the write is read back from the store"
        );
    }
}

/// **The orientation essay explains claiming a role**, in the Sessions
/// section where it already explains what a session is — the same place a
/// caller reads to understand `start_here`'s `claim` argument, so the
/// explanation is not left to the argument's own text alone.
#[test]
fn the_orientation_essay_explains_claiming_a_role() {
    let essay = crate::orientation::essay::orientation();
    assert!(
        essay.contains("Claim a role"),
        "the orientation essay does not explain claiming a role"
    );
    assert!(
        essay.contains("45 minutes"),
        "the orientation essay does not name the lease's own length"
    );
}

/// **Three lines of the essay stay true to the briefs they summarise.** One
/// bot ships with the software, so the essay may not say nothing about a bot is
/// built in. A session that compacts is the same run without its context, and
/// the essay says to report it with `compacted: true` rather than to start a
/// fresh one, so it does not send a resume note across "a context reset". And the
/// journal records what happened, not what was decided, on the essay and on
/// the verb's own description. A phrase absence is all a removal can pin, so
/// each is paired with the surrounding line that proves the text was read.
#[test]
fn the_essay_and_the_journal_verb_keep_to_their_briefs() {
    let essay = crate::orientation::essay::orientation();
    assert!(
        essay.contains("An **identity** is an entity of kind `bot`")
            && !essay.contains("is built into jojobot"),
        "the essay says no bot is built in, and one ships"
    );
    assert!(
        essay.contains("CLEAR AND RESUME")
            && essay.contains("compacted: true")
            && !essay.contains("context reset"),
        "the essay sends a resume note across a context reset, or does not say how a \
         compacted run reports it"
    );
    assert!(
        essay.contains("Record a beat") && !essay.contains("what you decided"),
        "the essay tells a beat to record a decision"
    );
    let tools = Jojobot::tool_router().list_all();
    let journal = tools
        .iter()
        .find(|t| t.name.as_ref() == "journal")
        .and_then(|t| t.description.as_deref())
        .unwrap_or_default();
    assert!(
        journal.contains("literal journal") && !journal.contains("what you decided"),
        "the journal verb tells a beat to record a decision: {journal}"
    );
}

/// **The verbs whose answers carry `written_by_other_run` name it**, since the
/// key is absent on a message the reader's own run posted and an agent that was
/// never told it exists reads the absence as nothing.
#[test]
fn the_mailbox_verbs_name_written_by_other_run() {
    for verb in ["read_mailbox", "read_message", "post_message"] {
        assert_description_names(verb, &["written_by_other_run"]);
    }
}

/// **`wrap_session` names `closing_focus`, and `recall` points at it.** A run's
/// closing focus rides the closing entry beside the story and never inside its
/// text, and a read of the run's prose does not carry it.
#[test]
fn wrap_session_names_closing_focus_and_recall_points_at_it() {
    assert_description_names("wrap_session", &["closing_focus"]);
    assert_description_names("recall", &["wrap_session", "closing_focus"]);
}

/// **`read_mailbox` and `list_sent` name how an answer past the ceiling is cut.**
/// `read_mailbox` still takes every message and says which bodies it left out;
/// `list_sent` names the `offset` that reads the next page.
#[test]
fn the_mail_descriptions_name_how_an_answer_past_the_ceiling_is_cut() {
    assert_description_names("read_mailbox", &["not_shown", "body_elided"]);
    assert_description_names("list_sent", &["not_shown", "offset"]);
}

/// **`capture` and `merge_entities` say that only a bot's own connection
/// claims are its thoughts.** A claim another bot writes on the handle is
/// ordinary and takes no seat in the room, on capture and in a merge alike.
#[test]
fn capture_and_merge_say_another_bots_claim_takes_no_seat() {
    assert_description_names("capture", &["Another bot's such claim is ordinary"]);
    assert_description_names(
        "capture",
        &["takes no seat and a full room does not refuse"],
    );
    assert_description_names(
        "merge_entities",
        &["the survivor's own bot wrote", "takes no seat"],
    );
}

/// **Every key a shipped carrier reads is named where a write is described.**
///
/// At the moment a model writes, everything it reads says a key it invents is
/// kept as written. Nothing said which keys make a thing fall due, so a model
/// wrote a key no carrier reads and told the operator the thing would come up.
/// The two write verbs' `fields` descriptions and the served instructions name
/// the keys, and they are built from the shipped carriers, so a carrier added
/// later is named with no edit here.
///
/// ⚠️ **It fails when the corpus comes back empty**, because a sweep over
/// nothing reports success: the keys are counted before they are looked for.
#[test]
fn every_key_a_shipped_carrier_reads_is_named_where_a_write_is_described() {
    // **Read off each carrier's own interface, never through the function the
    // published text is built with**: a key that function dropped would then be
    // missing from the corpus too, and the sweep would agree with the bug.
    let keys: Vec<String> = jojobot_domain::attention::shipped()
        .iter()
        .flat_map(|carrier| carrier.interface().fields)
        .map(|field| field.key)
        .collect();
    assert!(
        keys.len() >= 7,
        "the shipped carriers name {} keys, which is too few to be the carriers — the corpus is \
         not being read: {keys:?}",
        keys.len(),
    );

    let tools = Jojobot::tool_router().list_all();
    let mut places: Vec<(String, String)> = vec![(
        "Instructions sent at connection".into(),
        crate::instructions(),
    )];
    for verb in ["capture", "update_fact"] {
        let tool = tools
            .iter()
            .find(|t| t.name.as_ref() == verb)
            .unwrap_or_else(|| panic!("the surface offers {verb}"));
        let schema = serde_json::to_value(&tool.input_schema).expect("the schema serializes");
        // **The `sets` argument**, the bag that makes a key act on a thing: a date
        // under `fields` stays on the claim and moves nothing.
        let described = schema["properties"]["sets"]["description"]
            .as_str()
            .unwrap_or_else(|| panic!("{verb}'s sets argument carries a description"));
        places.push((format!("{verb}'s sets argument"), described.to_string()));
    }
    assert_eq!(places.len(), 3, "three places describe a write");
    for (place, text) in &places {
        for key in &keys {
            assert!(
                text.contains(&format!("`{key}`")),
                "{place} does not name `{key}`, a key a shipped carrier reads: {text}",
            );
        }
    }
}

/// 🚨 **What makes a thing fall due is taught on `sets` and nowhere on
/// `fields`.** A date sent under `fields` stays on the claim and moves nothing, so
/// a paragraph on `fields` that named the keys sent a bot to write them there and
/// nothing came up. The served instructions' copy names the bag too.
#[test]
fn the_falls_due_paragraph_is_on_sets_and_says_so() {
    let tools = Jojobot::tool_router().list_all();
    let carriers = jojobot_domain::attention::shipped();
    let key = carriers
        .iter()
        .flat_map(|carrier| carrier.interface().fields)
        .map(|field| field.key)
        .next()
        .expect("a carrier reads a key");
    for verb in ["capture", "update_fact"] {
        let tool = tools
            .iter()
            .find(|t| t.name.as_ref() == verb)
            .unwrap_or_else(|| panic!("the surface offers {verb}"));
        let schema = serde_json::to_value(&tool.input_schema).expect("the schema serializes");
        let on = |property: &str| {
            schema["properties"][property]["description"]
                .as_str()
                .unwrap_or_else(|| panic!("{verb}'s {property} argument is described"))
                .to_string()
        };
        let sets = on("sets");
        assert!(
            sets.contains(&format!("`{key}`")),
            "{verb}'s sets does not name `{key}`"
        );
        assert!(
            sets.contains("in `sets`"),
            "{verb}'s paragraph does not say the bag: {sets}"
        );
        assert!(
            !on("fields").contains(&format!("`{key}`")),
            "{verb}'s fields argument still names `{key}`, a key that does nothing there"
        );
    }
    let instructions = crate::instructions();
    let at = instructions
        .find("WHAT FALLS DUE")
        .expect("the instructions say what falls due");
    assert!(
        instructions[at..].contains("in `sets`"),
        "the instructions copy does not say the bag: {instructions}"
    );
}

/// **The scope of a key filter says that a claim's own field is found with
/// `scope: record`**, because no thing holds it.
#[test]
fn the_scope_of_a_key_filter_names_the_claims_own_fields() {
    let schema = serde_json::to_value(schemars::schema_for!(crate::memory::recall::KeyFilterArgs))
        .expect("the schema serializes");
    let scope = schema["properties"]["scope"]["description"]
        .as_str()
        .expect("scope is described");
    assert!(
        scope.contains("`fields`") && scope.contains("record"),
        "{scope}"
    );
}

/// **The keys that describe their claim are taught where a write is described,
/// and so is what a handle in a field does.** A model writing a rule or a
/// check-in read that a key it invents is kept and folds onto the thing, and
/// nothing told it six keys stay on the claim, how to read them back, or that a
/// value that is a handle is a link refused when it names nothing.
///
/// The six names are read off the shipped `record-labels` type, never through
/// the function that builds the text, so a seventh is named with no edit here.
///
/// ⚠️ **It fails when the corpus comes back empty**: the keys are counted
/// before they are looked for.
#[test]
fn the_write_descriptions_teach_the_describing_keys_and_the_handle_link() {
    let labels: Vec<String> = crate::seed::shipped_types()
        .into_iter()
        .find(|declared| declared.name == "record-labels")
        .expect("the build ships the record-labels type")
        .fields
        .into_iter()
        .map(|field| field.key)
        .collect();
    assert!(
        labels.len() >= 6,
        "the shipped record-labels type names {} keys, too few to be the six: {labels:?}",
        labels.len(),
    );
    let tools = Jojobot::tool_router().list_all();
    let mut places: Vec<(String, String)> = Vec::new();
    for verb in ["capture", "update_fact"] {
        let tool = tools
            .iter()
            .find(|t| t.name.as_ref() == verb)
            .unwrap_or_else(|| panic!("the surface offers {verb}"));
        let schema = serde_json::to_value(&tool.input_schema).expect("the schema serializes");
        let described = schema["properties"]["fields"]["description"]
            .as_str()
            .unwrap_or_else(|| panic!("{verb}'s fields argument carries a description"));
        places.push((format!("{verb}'s fields argument"), described.to_string()));
    }
    assert_eq!(places.len(), 2, "two verbs write fields");
    for (place, text) in &places {
        for key in &labels {
            assert!(
                text.contains(&format!("`{key}`")),
                "{place} does not name `{key}`, a key that describes its claim: {text}",
            );
        }
        for word in ["facts", "scope"] {
            assert!(text.contains(word), "{place} does not say `{word}`: {text}");
        }
    }
    assert!(
        places[0].1.contains("link"),
        "capture's fields argument does not say a handle is a link: {}",
        places[0].1
    );
    let instructions = crate::instructions();
    for word in ["link", "counter"] {
        assert!(
            instructions.contains(word),
            "the served instructions do not say `{word}` where fields are described: \
             {instructions}"
        );
    }
}

/// **A work item or project at its finishing status is not owed, and every place
/// a write is described says so.** The closing sentence of the description says
/// no other key acts on what is owed, and `status` on those two kinds does.
///
/// The kinds and the word are read off the shipped kinds here, not out of the
/// text, so a kind added to the rule is named with no edit.
///
/// ⚠️ **It fails when the corpus comes back empty**: the kinds are counted
/// before they are looked for.
#[test]
fn every_place_a_write_is_described_says_a_finished_piece_of_work_is_not_owed() {
    use jojobot_domain::memory::kinds;
    let finishing: Vec<&str> = kinds::SHIPPED
        .iter()
        .copied()
        .filter(|kind| kinds::holds_columns(kind))
        .collect();
    assert!(
        finishing.len() >= 2,
        "the shipped kinds that finish are {finishing:?}, too few to be work and project"
    );

    let tools = Jojobot::tool_router().list_all();
    let mut places: Vec<(String, String)> = vec![(
        "Instructions sent at connection".into(),
        crate::instructions(),
    )];
    for verb in ["capture", "update_fact"] {
        let tool = tools
            .iter()
            .find(|t| t.name.as_ref() == verb)
            .unwrap_or_else(|| panic!("the surface offers {verb}"));
        let schema = serde_json::to_value(&tool.input_schema).expect("the schema serializes");
        // The paragraph that says what is owed is on `sets`, the bag that acts.
        let described = schema["properties"]["sets"]["description"]
            .as_str()
            .unwrap_or_else(|| panic!("{verb}'s sets argument carries a description"));
        places.push((format!("{verb}'s sets argument"), described.to_string()));
    }
    for (place, text) in &places {
        for named in finishing
            .iter()
            .copied()
            .chain([kinds::STATUS, kinds::FINISHED])
        {
            assert!(
                text.contains(&format!("`{named}`")),
                "{place} does not name `{named}` where it says what is owed: {text}",
            );
        }
    }
}

/// **Every served place that teaches the provenance vocabulary teaches all
/// three values.**
///
/// A session acts on what it is told, so text that still says a claim is either
/// the operator's word or a guess does not merely go stale: it teaches a
/// session to file a claim it read out of a system of record as one of the two
/// wrong things.
///
/// **The corpus is the essay and every served description**, and a block
/// counts when it names both of the older values — the vocabulary is what is
/// being taught there, and a passage naming one of them in passing is not.
///
/// ⚠️ **It fails when the corpus comes back empty**, because a sweep over
/// nothing reports success: the count of teaching blocks is asserted before
/// they are read.
#[tokio::test]
async fn every_served_place_that_teaches_provenance_names_all_three_values() {
    let corpus = crate::served::corpus::texts(&[
        crate::served::corpus::Origin::Orientation,
        crate::served::corpus::Origin::Tool,
        crate::served::corpus::Origin::Argument,
    ])
    .await;

    let teaching: Vec<&(String, String)> = corpus
        .iter()
        .filter(|(_, text)| text.contains("testimony") && text.contains("inference"))
        .collect();
    assert!(
        teaching.len() >= 3,
        "the sweep found {} places teaching the provenance vocabulary, which is too few to be          the surface — the corpus is not being read",
        teaching.len(),
    );
    for (what, text) in teaching {
        assert!(
            text.contains("observation"),
            "{what} teaches that a claim is testimony or inference and no third thing, so a              session reading it files a claim it read out of a system of record as one of the              two wrong ones",
        );
    }
}

/// **Every verb whose miss is blocked says so where a caller reads it.**
///
/// A description that promises an error for a miss is worse than one that
/// says nothing: a client written against it branches on the wrong thing
/// and handles the answer exactly wrong. The whole class is pinned here
/// rather than one verb at a time, because a description drifts from the
/// answer it describes one verb at a time.
#[test]
fn the_verbs_whose_misses_are_blocked_all_say_so() {
    let tools = Jojobot::tool_router().list_all();
    for name in [
        "recall",
        "retract",
        "update_entity",
        "update_fact",
        "mark_processed",
        "journal",
        "amend_journal",
        "wrap_session",
        "list_runs",
        "read_message",
        "set_charter",
        "start_here",
    ] {
        let tool = tools
            .iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("{name} is a tool"));
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(
            description.contains("blocked"),
            "{name} must tell a caller its miss is a blocked result: {description}"
        );
        assert!(
            !description.contains("is an error"),
            "{name} promises an error for a miss it answers as blocked: {description}"
        );
    }
}

/// **The recipe for marking a synthesis says the shape is inference.** Nobody
/// said it, something worked it out, so it reads as a hypothesis and is not
/// testimony; the brief says so and the essay's recipe for `stands_for` did not.
#[test]
fn the_stands_for_recipe_says_the_shape_is_inference() {
    let essay = crate::orientation::essay::orientation();
    let recipe = essay
        .lines()
        .find(|line| line.contains("`stands_for` naming the older claims"))
        .expect("the essay carries the stands_for recipe");
    assert!(
        recipe.contains("inference"),
        "the stands_for recipe does not say the shape is inference: {recipe}"
    );
}

/// **Every write verb that publishes `sets` names it in its own description.**
/// A caller reads the description to learn what a verb can do and the argument
/// docs only to learn how; an argument only the docs mention goes unfound. Each
/// verb is read from the published schema, so a verb that gains `sets` later
/// is held to the same rule without being listed here.
#[test]
fn every_verb_that_takes_sets_names_it_in_its_description() {
    let tools = Jojobot::tool_router().list_all();
    let takers: Vec<_> = tools
        .iter()
        .filter(|tool| {
            serde_json::to_value(&tool.input_schema).expect("the schema serializes")
                ["properties"]["sets"]
                .is_object()
        })
        .collect();
    let names: Vec<&str> = takers.iter().map(|t| t.name.as_ref()).collect();
    for verb in ["add_entity", "capture", "update_fact", "update_entity"] {
        assert!(
            names.contains(&verb),
            "{verb} publishes no `sets`: {names:?}"
        );
    }
    for tool in takers {
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(
            description.contains("`sets`"),
            "{}'s description does not name `sets`: {description}",
            tool.name
        );
    }
}

/// **The operator's box is taught where a caller meets it.** A bot reads
/// `post_message` to learn whom it may write to, `read_message` to learn what
/// it may open, and `list_sent` to learn what it may see of its own outbox. Each
/// says what is different about the one person who has a box: they are
/// addressed by their handle, no bot reads their mail back, and an outbox
/// listing shows only the id, time and subject.
///
/// Pinned on the words only those sentences carry, read from the published
/// descriptions and the `to` argument's schema, which is where a client reads
/// them.
#[test]
fn the_operators_box_is_taught_where_a_bot_posts_reads_and_lists() {
    let tools = Jojobot::tool_router().list_all();
    let tool = |name: &str| {
        tools
            .iter()
            .find(|t| t.name.as_ref() == name)
            .unwrap_or_else(|| panic!("the surface offers {name}"))
    };
    let described = |name: &str| {
        tool(name)
            .description
            .as_deref()
            .unwrap_or_default()
            .to_string()
    };

    let post = described("post_message");
    // `code request` is the clause that says a post is not the only door to their
    // box; `operator` alone also sits in the argument's own backticks.
    for word in ["operator", "person:", "handle", "code request"] {
        assert!(
            post.contains(word),
            "post_message does not say `{word}`: {post}"
        );
    }
    let schema = serde_json::to_value(&*tool("post_message").input_schema).expect("schema");
    let to = schema["properties"]["to"]["description"]
        .as_str()
        .expect("`to` carries a description");
    for word in ["operator", "person:"] {
        assert!(
            to.contains(word),
            "post_message's `to` does not say `{word}`: {to}"
        );
    }
    let read = described("read_message");
    assert!(
        read.to_lowercase().contains("operator"),
        "read_message does not say the operator's box is never opened: {read}"
    );
    let listed = described("list_sent");
    // The sentence about mail to the operator is the first place the word
    // appears, and `subject` must sit within it.
    let lower = listed.to_lowercase();
    let at = lower
        .find("operator")
        .expect("list_sent names the operator");
    let window: String = lower[at..].chars().take(120).collect();
    assert!(
        window.contains("subject"),
        "list_sent does not say mail to the operator is listed by subject: {listed}"
    );
}

/// **The second call for who reports to a bot is named where `reports_to` is
/// taught.** The colleagues view says only whom each bot reports to, so the
/// surface that tells a bot to write the key also says how to read the other
/// direction: `recall` of the manager with `reports_to` followed inward. The
/// argument names are pinned against the published schema, so a rename fails
/// here and not in a session's call.
#[test]
fn the_call_that_lists_who_reports_to_a_bot_is_named_where_reports_to_is_taught() {
    let tools = Jojobot::tool_router().list_all();
    let described = |name: &str| -> (String, serde_json::Value) {
        let tool = tools
            .iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("{name} is a tool"));
        (
            tool.description.as_deref().unwrap_or_default().to_string(),
            serde_json::Value::Object((*tool.input_schema).clone()),
        )
    };
    let (recall_description, recall_schema) = described("recall");
    assert!(
        recall_schema["properties"].get("follow").is_some(),
        "recall publishes no `follow`: {recall_description}"
    );
    let (description, _) = described("set_charter");
    for word in ["recall", "follow", "relation", "direction"] {
        assert!(
            description.contains(word),
            "the description of set_charter does not name `{word}`, so the call that lists \
             who reports to a bot is not where reports_to is taught: {description}"
        );
    }
}

/// **`retract` and `update_fact`'s `clear_edge` used to both claim the same
/// case — a past event that turned out never to have happened.** `retract`
/// names itself the move for it; `clear_edge`'s own worked example, until
/// this fix, was exactly that case restated, with no mention of `retract` at
/// all — so a caller reading `update_fact` alone met an endorsement and no
/// fork.
///
/// **The deliverable is agreement, not either sentence alone**, so this reads
/// both: `retract` still claims the case (unchanged, and worth pinning so a
/// future edit there cannot silently drop it), and `update_fact` now names
/// `retract` as the verb for it rather than explaining how to do it with
/// `clear_edge`.
#[test]
fn retract_and_clear_edge_no_longer_claim_the_same_case() {
    let tools = Jojobot::tool_router().list_all();
    let described = |name: &str| -> String {
        tools
            .iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("{name} is a tool"))
            .description
            .as_deref()
            .unwrap_or_default()
            .to_string()
    };
    let retract = described("retract");
    let update_fact = described("update_fact");
    assert!(
        retract.contains("past EVENT") && retract.contains("retract it"),
        "retract must still claim a past event that turned out not to have happened: {retract}"
    );
    assert!(
        update_fact.contains("past EVENT") && update_fact.contains("retract it"),
        "update_fact's clear_edge advice must name retract as the verb for that case rather \
         than explaining how to do it here: {update_fact}"
    );
}

/// **A description may not name a parameter its verb does not take.**
///
/// `bot` and `session` are both gone from these verbs' schemas — one address
/// rides every call now, and it is the `sid`. The descriptions are the half
/// of the surface a model actually reads, so one still saying "pass `bot`,
/// the name you booted as" produces exactly the call the schema refuses,
/// from a caller who has no reason to doubt the sentence.
///
/// **Pinned per verb rather than swept over the whole surface**, because two
/// verbs keep a legitimate `bot` and neither is the caller's identity:
/// `start_here` takes the name to boot AS, and `set_charter`'s names the bot
/// its write is ABOUT, exactly as a capture names a subject.
#[test]
fn the_session_verbs_are_described_by_the_one_address_they_take() {
    let tools = Jojobot::tool_router().list_all();
    for name in [
        "journal",
        "amend_journal",
        "wrap_session",
        "list_runs",
        "read_mailbox",
        "post_message",
    ] {
        let tool = tools
            .iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("{name} is a tool"));
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(
            description.contains("`sid`"),
            "{name} must name the address it takes: {description}"
        );
        // `sender` joins the list for the same reason the other two are on
        // it: `post_message` derives it from the handle and takes no such
        // parameter, so a sentence describing one sends a caller to emit a
        // field that is silently dropped.
        for gone in ["`bot`", "`session`", "`sender`", "you booted as"] {
            assert!(
                !description.contains(gone),
                "{name} still describes {gone}, which is no parameter of it: {description}"
            );
        }
    }
}

/// **The essay teaches the address, and what jojobot writes down about you.**
///
/// Two claims that moved with the model. What makes two connections one
/// session is the `sid` the caller carries, not an identity the connection
/// remembers — nothing remembers anything between calls. And jojobot's own
/// beats follow the WRITES: every call site of [`Jojobot::beat`] is a write
/// verb and [`BEAT_CLASSES`] holds no read, so an essay promising "one per
/// verb class you use" tells a session to expect a tally of its reads that
/// will never appear.
#[test]
fn the_orientation_teaches_the_sid_as_the_address_and_leaves_reads_untallied() {
    let essay = crate::orientation::essay::orientation();
    assert!(
        essay.contains("`sid` you carry"),
        "the essay must name what makes two connections one session"
    );
    assert!(
        !essay.contains("the identity that booted them"),
        "the essay still says a connection carries the identity, which nothing does"
    );
    assert!(
        essay.contains("Reads are not journalled"),
        "the essay must say which calls jojobot beats about"
    );
    assert!(
        !essay.contains("one per verb class you use"),
        "the essay still promises a beat per verb class, reads included"
    );
}

/// **The norms a session cannot derive from the tool list are taught.**
/// Each of these was a real session getting it wrong or having no way to
/// know: handing a live session's work over by resume note instead of a wrap,
/// treating `abandoned` as an ordinary ending, and reading a
/// flat box listing as an invitation to survey a shared namespace.
///
/// Deliberately **engine-generic**: how long a given role's session should
/// run, or which box a particular bot drains, is that bot's charter at
/// seeding — not prose compiled into a user-agnostic server.
#[test]
fn the_orientation_teaches_the_two_endings_and_the_own_box_norm() {
    let essay = crate::orientation::essay::orientation();
    // The two endings, and that they are a choice about the WORK.
    assert!(
        essay.contains("CLEAR AND RESUME"),
        "the continuing case is named"
    );
    let handover = essay
        .split_once("**CLEAR AND RESUME")
        .map_or("", |(before, _)| before);
    assert!(
        handover.contains("wrap") && handover.contains("`sid`"),
        "…and says a live handover is a wrap, and that the sid is not passed on"
    );
    assert!(
        essay.contains("resume note"),
        "…and names the thing you leave for whoever picks it up"
    );
    assert!(
        essay.contains("exception to journal leanness"),
        "…and exempts it from the leanness rule, or the rule suppresses it"
    );
    // **`abandoned` is not a failure**, and the essay must not teach it as
    // one: it means the run was never wrapped up, and picking one back up
    // is ordinary rather than recovery. What the essay still has to draw is
    // the distinction that survives — a run that ENDED against one that
    // merely STOPPED.
    assert!(
        essay.contains("not a failure"),
        "abandoned is a run nobody wrapped up, not a run that broke"
    );
    assert!(
        !essay.contains("failure path"),
        "…so the old framing must be gone, not merely balanced by the new one"
    );
    assert!(
        essay.contains("merely stopped"),
        "…and the distinction that does survive is ended against stopped"
    );

    // The own-box norm, and the affordance that tempted otherwise. It is no
    // longer a norm a caller can decline — the read side takes no box name —
    // so what the essay owes is that the reader knows which box opens.
    assert!(essay.contains("read your OWN mailbox"));
    assert!(
        essay.contains("no name to pass"),
        "the essay has to say the choice is gone, not merely discouraged"
    );
    assert!(
        essay.contains("not an invitation"),
        "the flat listing is what posed the access question, so it is what gets answered"
    );
    assert!(
        essay.contains("post_message"),
        "…and there is a sanctioned way to reach another box: write to it"
    );
}

/// **The rule for archive, retract or rewrite is worded the same in the three
/// places a caller meets it**: update_fact's description, update_fact's `status`
/// argument and retract's description. A rule stated three ways is three rules,
/// and the one a caller reads first is the one it follows.
#[test]
fn the_archive_or_retract_rule_is_worded_the_same_everywhere() {
    let squash = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let tools = Jojobot::tool_router().list_all();
    let tool = |name: &str| {
        tools
            .iter()
            .find(|t| t.name.as_ref() == name)
            .unwrap_or_else(|| panic!("{name} is a tool"))
    };
    let rule_in = |text: &str| -> String {
        let text = squash(text);
        let from = text
            .find("ARCHIVE, RETRACT OR REWRITE")
            .expect("the rule is stated");
        let end = text[from..]
            .find("restore: true).")
            .expect("the rule ends where an archived entity comes back")
            + "restore: true).".len();
        text[from..from + end].to_string()
    };
    let retract = rule_in(tool("retract").description.as_deref().unwrap_or_default());
    let update_fact = tool("update_fact");
    let update_fact_description = rule_in(update_fact.description.as_deref().unwrap_or_default());
    let status_argument =
        rule_in(
            serde_json::Value::Object((*update_fact.input_schema).clone())["properties"]["status"]
                ["description"]
                .as_str()
                .expect("update_fact's status argument is described"),
        );
    assert!(
        retract.len() > 300,
        "the rule is a paragraph, or this compares nothing: {retract}"
    );
    assert_eq!(
        update_fact_description, retract,
        "`update_fact` — description"
    );
    assert_eq!(status_argument, retract, "update_fact's status argument");
}

/// **Each window is stated where a caller decides on it, and the number is the
/// constant's.** The lease where a role is claimed, the offer where a stopped
/// run is described, the code's window where a code is asked for.
#[test]
fn the_windows_are_stated_where_a_caller_acts_on_them() {
    use crate::windows::{code, lease, offer, renewal};
    let essay = crate::orientation::essay::orientation();
    for (what, text, number) in [
        ("start_here", tool_description("start_here"), lease()),
        (
            "start_here's bot",
            argument_description("start_here", "bot"),
            offer(),
        ),
        (
            "start_here's claim",
            argument_description("start_here", "claim"),
            lease(),
        ),
        (
            "start_here's ask_for_code",
            argument_description("start_here", "ask_for_code"),
            code(),
        ),
        ("journal", tool_description("journal"), offer()),
        ("wrap_session", tool_description("wrap_session"), offer()),
        ("the orientation essay", essay.clone(), lease()),
        ("the orientation essay", essay.clone(), renewal()),
        (
            "start_here's claim",
            argument_description("start_here", "claim"),
            renewal(),
        ),
        ("start_here", tool_description("start_here"), renewal()),
    ] {
        assert!(
            text.contains(&number),
            "{what} does not state {number:?}: {text}"
        );
    }
}

/// 🚨 **Every text that says what narrows a view names each key of the one list.**
/// The asking skill and the `view` argument of `recall` each carry the sentence,
/// and the list is `Narrowing::view_keys()`, which the refusal reads too. Pinned
/// by the identifiers a caller writes in `sets`, never by the sentence around
/// them; each text is cut to the paragraph that carries the sentence, because
/// `parent` and `where` are words the same texts spend elsewhere.
#[test]
fn the_texts_that_say_what_narrows_a_view_name_every_key_of_the_one_list() {
    // Each spelling is a whole key as a caller writes it in `sets` (`asks:
    // unreviewed`, not `asks`), and a spelling that holds two ways is split into
    // them, so the shared word `asks` cannot stand for every ask.
    let keys: Vec<String> = jojobot_domain::memory::graph::Narrowing::view_keys()
        .into_iter()
        .flat_map(|spelled| spelled.split(" or "))
        .map(str::to_string)
        .collect();
    let skill = crate::orientation::skills::named(crate::orientation::skills::SKILLS, "asking")
        .expect("the asking skill ships")
        .body;
    let argument = argument_description("recall", "view");
    for (text, opening) in [
        (skill, "A view that narrows nothing as it is asked"),
        (argument.as_str(), "A view needs something that narrows"),
    ] {
        let start = text
            .find(opening)
            .unwrap_or_else(|| panic!("the text carries the sentence `{opening}`: {text}"));
        // The sentence that lists the keys: up to the first full stop that ends a
        // word, so a key named again in the sentence after it does not count.
        let rest = &text[start..];
        let end = rest
            .char_indices()
            .find(|(at, c)| {
                *c == '.'
                    && rest[at + 1..]
                        .chars()
                        .next()
                        .is_none_or(char::is_whitespace)
            })
            .map_or(rest.len(), |(at, _)| at);
        let sentence = &rest[..end];
        for key in &keys {
            assert!(
                sentence.contains(key.as_str()),
                "the sentence at `{opening}` names `{key}`: {sentence}"
            );
        }
    }
}

/// **The capabilities the range shipped are named where a caller already
/// reads.** A list, its placement and its ticks, and the delta forms of a list
/// key, are named in the verb's own description, which a client reads in full,
/// and not only in the argument that holds the detail. The identifiers are
/// pinned and the words around them are free.
#[test]
fn the_write_verbs_name_lists_and_list_deltas_in_their_descriptions() {
    for (verb, names) in [
        (
            "capture",
            &["`list`", "`after`", "`tick`", "`sets_add`"][..],
        ),
        ("update_fact", &["`sets_add`", "`after`"][..]),
    ] {
        let description = tool_description(verb);
        for name in names {
            assert!(
                description.contains(name),
                "{verb}'s description does not name {name}: {description}"
            );
        }
    }
}

/// **The `sets` argument points at the delta forms**, so a caller who is about to
/// send a whole list value sees that two sessions' additions both stay when the
/// items are sent as additions.
#[test]
fn the_sets_argument_points_at_the_list_delta_forms() {
    for verb in ["capture", "update_fact"] {
        let sets = argument_description(verb, "sets");
        assert!(
            sets.contains("`sets_add`"),
            "{verb}'s `sets` does not point at sets_add: {sets}"
        );
    }
}

/// **The core says where `held_changed` sits and what to do with it**, and
/// glosses the `list` kind as it does the other kinds that need one.
#[test]
fn the_core_says_what_held_changed_is_and_what_a_list_is() {
    let core = crate::orientation::essay::ORIENTATION_CORE.as_str();
    for name in ["`held_changed`", "`expected_revision`", "`claims_edited`"] {
        assert!(core.contains(name), "the core does not name {name}");
    }
    assert!(
        core.contains("A **list**"),
        "the core does not say what a list is"
    );
}

/// **A run that states its own days is swept on stated days, and the three
/// places that describe the sweep say so.** The clock's day is the threshold only
/// for a run that stated none; a reader who plans around "a day without a beat"
/// would keep a stated-day run alive a day too long.
#[test]
fn the_sweep_sentences_name_the_stated_day_threshold() {
    let essay = crate::orientation::essay::orientation();
    let paragraph = essay
        .lines()
        .find(|line| line.contains("Booting an identity starts or resumes"))
        .expect("the essay has the sessions paragraph");
    let bot = argument_description("start_here", "bot");
    let wrap = tool_description("wrap_session");
    for (what, text) in [
        ("the essay's sessions paragraph", paragraph.to_string()),
        ("start_here's bot argument", bot),
        ("`wrap_session` — description", wrap),
    ] {
        // One sentence carries both the stated day and the number of days, so a
        // text that mentions a stated day elsewhere does not pass for it.
        assert!(
            text.split(['.', ';'])
                .any(|sentence| sentence.contains("stated") && sentence.contains("two")),
            "{what} gives the clock threshold and not the stated-day one: {text}"
        );
    }
}

/// A place a caller reads before choosing a verb or filling an argument.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Place {
    Tool(&'static str),
    Argument(&'static str, &'static str),
}

impl Place {
    fn text(self) -> String {
        match self {
            Self::Tool(verb) => crate::served::corpus::tool_description(verb),
            Self::Argument(verb, argument) => {
                crate::served::corpus::argument_description(verb, argument)
            }
        }
    }
}

/// A lesson's identifiers and scope; the incident record points at its constant.
#[derive(Clone, Copy)]
pub(crate) struct Pin {
    pub(crate) place: Place,
    pub(crate) present: &'static [&'static str],
    pub(crate) absent: &'static [&'static str],
    pub(crate) near: Option<(&'static str, usize)>,
    pub(crate) case_sensitive: bool,
    pub(crate) why: &'static str,
}

impl Pin {
    pub(crate) const fn new(
        place: Place,
        present: &'static [&'static str],
        why: &'static str,
    ) -> Self {
        Self {
            place,
            present,
            absent: &[],
            near: None,
            case_sensitive: true,
            why,
        }
    }
}

pub(crate) fn check(pins: &[(&str, Pin)]) {
    assert!(!pins.is_empty(), "no teaching pin was supplied");
    for (name, pin) in pins {
        let text = pin.place.text();
        assert!(!text.is_empty(), "{name}: {:?} is empty", pin.place);
        assert!(
            !pin.present.is_empty() || !pin.absent.is_empty(),
            "{name}: no assertion"
        );
        let text = match pin.near {
            Some((anchor, width)) => {
                let at = text.find(anchor).unwrap_or_else(|| {
                    panic!(
                        "{name}: {:?} has no scope {anchor:?}: {}",
                        pin.place, pin.why
                    )
                });
                text[at..].chars().take(width).collect::<String>()
            }
            None => text,
        };
        let text = if pin.case_sensitive {
            text
        } else {
            text.to_lowercase()
        };
        for token in pin.present {
            assert!(
                !token.is_empty(),
                "{name}: an empty identifier pins nothing"
            );
            // Named clauses are compared after the same window fill as their source.
            let expected = crate::windows::fill(token);
            let expected = if pin.case_sensitive {
                expected
            } else {
                expected.to_lowercase()
            };
            assert!(
                text.contains(&expected),
                "{name}: {:?} misses {token:?}: {}",
                pin.place,
                pin.why
            );
        }
        for token in pin.absent {
            let forbidden = if pin.case_sensitive {
                (*token).to_string()
            } else {
                token.to_lowercase()
            };
            assert!(
                !text.contains(&forbidden),
                "{name}: {:?} still says {token:?}: {}",
                pin.place,
                pin.why
            );
        }
    }
}
