//! Contracts on the text this verb serves.

use crate::served::corpus::{argument_description, tool_description};
use crate::served::teaches::{Pin, Place, check};
use crate::*;

/// **The `claim` argument names all three outcomes a claim can come back
/// as** — `taken`, `refused` and `conflict` — so a caller reading the
/// argument before ever making the call already knows a collision is a
/// real, named outcome and not a surprise the answer alone explains.
#[test]
fn the_claim_argument_names_its_three_outcomes() {
    let tools = Jojobot::tool_router().list_all();
    let start_here = tools
        .iter()
        .find(|t| t.name.as_ref() == "start_here")
        .expect("the surface offers start_here");
    let schema = serde_json::to_value(&start_here.input_schema).expect("the schema serializes");
    let described = schema["properties"]["claim"]["description"]
        .as_str()
        .expect("the claim argument carries its own description");
    for outcome in ["`taken`", "`refused`", "`conflict`"] {
        assert!(
            described.contains(outcome),
            "the claim argument does not name the {outcome} outcome: {described}"
        );
    }
    assert!(
        described.to_lowercase().contains("retry"),
        "the claim argument does not say a conflict is answered by retrying: {described}"
    );
}

/// **The `timezone` argument tells a boot to omit it and offers no city.** The
/// instance holds the operator's zone, and a zone a model picks silently moves
/// what today means for its run. An example zone is the thing a model copies, so
/// the description carries none: no word of the form `Area/City`.
#[test]
fn the_timezone_argument_says_to_omit_it_and_names_no_city() {
    let tools = Jojobot::tool_router().list_all();
    let start_here = tools
        .iter()
        .find(|t| t.name.as_ref() == "start_here")
        .expect("the surface offers start_here");
    let schema = serde_json::to_value(&start_here.input_schema).expect("the schema serializes");
    let described = schema["properties"]["timezone"]["description"]
        .as_str()
        .expect("the timezone argument carries its own description");
    assert!(
        described.to_lowercase().contains("omit"),
        "the timezone argument does not say to omit it: {described}"
    );
    let chars: Vec<char> = described.chars().collect();
    assert!(
        !chars
            .windows(3)
            .any(|w| w[0].is_alphabetic() && w[1] == '/' && w[2].is_alphabetic()),
        "the timezone argument names a zone, which a model copies: {described}"
    );
}

/// **The `claim` argument names how a lease is kept and given up**: every
/// write renews it, not only a journal beat, the lease is 45 minutes, and
/// wrapping releases it. A caller deciding whether it is safe to stay quiet
/// between beats, or whether wrapping costs it the role, needs this in the
/// argument it is reading before it acts — not only in this crate's own
/// engineering notes.
#[test]
fn the_claim_argument_names_how_the_lease_is_kept_and_given_up() {
    let tools = Jojobot::tool_router().list_all();
    let start_here = tools
        .iter()
        .find(|t| t.name.as_ref() == "start_here")
        .expect("the surface offers start_here");
    let schema = serde_json::to_value(&start_here.input_schema).expect("the schema serializes");
    let described = schema["properties"]["claim"]["description"]
        .as_str()
        .expect("the claim argument carries its own description");
    assert!(
        described.contains("Every write"),
        "the claim argument does not say every write renews the lease: {described}"
    );
    assert!(
        described.contains("45 minutes"),
        "the claim argument does not name the lease's own length: {described}"
    );
    assert!(
        described.to_lowercase().contains("wrapping releases"),
        "the claim argument does not say wrapping releases the claim: {described}"
    );
}

/// **The `claim` argument names the key a bot carries its role in** and says a
/// different identity writes it. A boot that names no claim claims that role
/// for a bot that carries one, so an argument that called naming none "the
/// ordinary boot, unchanged" would tell a caller the opposite of what the
/// door does.
#[test]
fn the_claim_argument_names_the_role_a_bot_carries() {
    let tools = Jojobot::tool_router().list_all();
    let start_here = tools
        .iter()
        .find(|t| t.name.as_ref() == "start_here")
        .expect("the surface offers start_here");
    let schema = serde_json::to_value(&start_here.input_schema).expect("the schema serializes");
    let described = schema["properties"]["claim"]["description"]
        .as_str()
        .expect("the claim argument carries its own description");
    assert!(
        described.contains("claims_role"),
        "the claim argument does not name the key a bot carries its role in: {described}"
    );
    assert!(
        described.contains("different identity"),
        "the claim argument does not say a different identity writes that key: {described}"
    );
}

const CLAIM_ROLE_KEY: Pin = Pin::new(
    Place::Argument("start_here", "claim"),
    &["claims_role"],
    "A caller can find the role key that selects its claim.",
);

const CLAIM_SELECTOR: Pin = Pin::new(
    Place::Tool("start_here"),
    &["`claim`"],
    "Boot names the selector for an exclusive role.",
);

const CLAIM_OUTCOMES: Pin = Pin::new(
    Place::Argument("start_here", "claim"),
    &["`taken`", "`refused`", "`conflict`", "`unavailable`"],
    "The claim argument names each possible outcome.",
);

/// **The door says what to carry away from it, and how far it reaches.**
///
/// A boot that hands back an address and then tells the caller to identify
/// itself some other way has spent the answer it just gave. The reach is the
/// part a caller cannot infer: `sid` rides the reads too — they are
/// attributed, never journalled — and a caller who passes it only on the
/// session verbs is anonymous for every other call it makes.
#[test]
fn the_boot_door_says_the_sid_rides_every_call_including_the_reads() {
    let tools = Jojobot::tool_router().list_all();
    let door = tools
        .iter()
        .find(|t| t.name == "start_here")
        .expect("start_here is a tool");
    let description = door.description.as_deref().unwrap_or_default();
    assert!(
        !description.contains("you booted as"),
        "the door must not send a caller back to naming its bot: {description}"
    );
    assert!(
        description.contains("reads included"),
        "the door must say the sid rides the reads too: {description}"
    );
}

/// **`ask_for_code` says where the code shows without naming a phone or a web
/// page.** The code is written into the operator's own mailbox, and the operator
/// reads their mail wherever they read it; a named device is a claim about one
/// deployment.
#[test]
fn ask_for_code_does_not_name_where_the_operator_reads_their_mail() {
    let described = argument_description("start_here", "ask_for_code");
    assert!(
        described.contains("mailbox"),
        "ask_for_code does not say the code goes to the operator's mailbox: {described}"
    );
    for named in ["phone", "web page"] {
        assert!(
            !described.contains(named),
            "ask_for_code names {named:?}, a place that is one deployment's: {described}"
        );
    }
}

/// **No served text says a boot writes nothing.** A named boot keeps a note of the
/// key it hands out until the run writes, so the sentences that describe what a
/// boot writes name that note and never say the boot leaves nothing behind. The
/// positive is the boot itself: it hands out a key, and its own note says so.
#[tokio::test]
async fn no_served_text_says_a_boot_leaves_nothing_behind() {
    let jojobot = crate::harness::handler();
    crate::harness::make_bot(&jojobot, "gamma").await;
    let booted = crate::harness::boot(&jojobot, "gamma").await;
    assert!(
        booted["session"]["sid"]
            .as_str()
            .is_some_and(|sid| sid.starts_with("sk-")),
        "the boot hands out a key: {booted}"
    );
    let texts = [
        ("the boot's own note", booted["session"]["note"].to_string()),
        ("start_here", tool_description("start_here")),
        ("journal", tool_description("journal")),
        (
            "the essay",
            crate::orientation::essay::orientation().to_string(),
        ),
    ];
    for (what, text) in texts {
        assert!(
            !text.to_lowercase().contains("nothing behind"),
            "{what} says a boot leaves nothing behind: {text}"
        );
    }
    assert!(
        tool_description("start_here").contains("key"),
        "start_here's account of what a boot writes does not name the key's note"
    );
}

/// **A skill fetch is not described as writing nothing at all**: with a `sid` it
/// records that the session read the skill. The `skill` argument says so, and the
/// `section` argument, which records nothing, does not claim to read the way
/// `skill` does.
#[test]
fn the_skill_argument_says_a_fetch_records_the_read() {
    let skill = argument_description("start_here", "skill");
    assert!(
        skill.contains("`sid`"),
        "the skill argument does not say what a fetch with a sid records: {skill}"
    );
    let section = argument_description("start_here", "section");
    assert!(
        !section.contains("pure fetch"),
        "the section argument calls a skill-like fetch pure: {section}"
    );
}

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(CLAIM_ROLE_KEY), CLAIM_ROLE_KEY),
        (stringify!(CLAIM_SELECTOR), CLAIM_SELECTOR),
        (stringify!(CLAIM_OUTCOMES), CLAIM_OUTCOMES),
    ]);
}
