//! Contracts on the text this verb serves.

use crate::served::corpus::tool_description;
use crate::served::teaches::{Pin, Place, check};
use crate::*;

const CLAIM_LIFECYCLE: Pin = Pin::new(
    Place::Argument("start_here", "claim"),
    &[super::descriptions::pins::CLAIM_LIFECYCLE, "45 minutes"],
    "Every write renews the claim; a wrap releases it and another identity sets its role.",
);
const TIMEZONE_LESSON: Pin = Pin::new(
    Place::Argument("start_here", "timezone"),
    &[super::descriptions::pins::TIMEZONE_LESSON],
    "A boot omits the zone unless the run works elsewhere; the city-shape check stays separate.",
);
const SID_READS: Pin = Pin {
    absent: &["you booted as"],
    ..Pin::new(
        Place::Tool("start_here"),
        &[super::descriptions::pins::SID_READS],
        "The sid rides reads as well as writes.",
    )
};
const SKILL_READ: Pin = Pin::new(
    Place::Argument("start_here", "skill"),
    &["`sid`"],
    "A skill read with a sid records the fetch.",
);
const SECTION_FETCH: Pin = Pin {
    absent: &["pure fetch"],
    ..Pin::new(
        Place::Argument("start_here", "section"),
        &[],
        "The section argument does not claim the skill fetch is pure.",
    )
};

const CLAIM_RETRY: Pin = Pin {
    case_sensitive: false,
    ..Pin::new(
        Place::Argument("start_here", "claim"),
        &["retry"],
        "A claim collision names the retry route; CLAIM_OUTCOMES retains all four outcomes.",
    )
};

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
    let chars: Vec<char> = described.chars().collect();
    assert!(
        !chars
            .windows(3)
            .any(|w| w[0].is_alphabetic() && w[1] == '/' && w[2].is_alphabetic()),
        "the timezone argument names a zone, which a model copies: {described}"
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

const CODE_MAILBOX: Pin = Pin {
    absent: &["phone", "web page"],
    ..Pin::new(
        Place::Argument("start_here", "ask_for_code"),
        &["mailbox"],
        "A code names its mailbox without assuming a device that reads it.",
    )
};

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
            crate::orientation::essay::testing::orientation().to_string(),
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

    // **A quiet run keeps its stored role through a boot**, so the account of a
    // boot's writes names no release.
    crate::harness::make_bot(&jojobot, "delta").await;
    for args in [
        serde_json::json!({"bot": "delta", "claim": "delta", "today": "2026-01-12"}),
        serde_json::json!({"bot": "delta", "resume": "new", "today": "2026-06-01"}),
    ] {
        let args = serde_json::from_value(args).expect("boot arguments");
        jojobot
            .start_here(rmcp::handler::server::wrapper::Parameters(args))
            .await
            .expect("start_here ok");
    }
    let role = jojobot
        .reads
        .fields(&jojobot_domain::memory::EntityId("role:delta".into()))
        .expect("fields ok");
    assert!(
        role.contains_key("holder"),
        "the role keeps its holder: {role:?}"
    );
    let described = tool_description("start_here");
    let (_, writes) = described
        .split_once("A boot writes")
        .expect("the description says what a boot writes");
    assert!(
        !writes.contains("release"),
        "a boot releases no role, so its writes name no release: {writes}"
    );
}

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(CLAIM_LIFECYCLE), CLAIM_LIFECYCLE),
        (stringify!(TIMEZONE_LESSON), TIMEZONE_LESSON),
        (stringify!(SID_READS), SID_READS),
        (stringify!(SKILL_READ), SKILL_READ),
        (stringify!(SECTION_FETCH), SECTION_FETCH),
        (stringify!(CLAIM_RETRY), CLAIM_RETRY),
        (stringify!(CODE_MAILBOX), CODE_MAILBOX),
        (stringify!(CLAIM_ROLE_KEY), CLAIM_ROLE_KEY),
        (stringify!(CLAIM_SELECTOR), CLAIM_SELECTOR),
        (stringify!(CLAIM_OUTCOMES), CLAIM_OUTCOMES),
    ]);
}
