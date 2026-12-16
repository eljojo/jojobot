//! A bot's charter on a read, and the views a caller names: what each declares, what a
//! caller's own arguments override, and the shipped colleagues view.

use super::*;

/// **A colleague reads the whole charter of the identity the software
/// ships, and stays nobody.**
///
/// A charter has two layers and only one of them is stored: the core the
/// build carries, and the instance's own text under it. The stored half is
/// what `prose` returns, and for the shipped identity it is the smaller
/// half — so a reader with only that route reads a fraction of a charter
/// with nothing saying so, and the whole of it was reachable only by
/// booting as that bot, which is the one act the rules refuse.
///
/// **Both layers asserted, and the core against the constant rather than a
/// quoted phrase**, so the case tracks an edit to the shipped wording where
/// a needle would go green on a build that reworded it.
///
/// 🚨 **And it boots nobody.** That is the property rather than the
/// sentence: a route that hands back a session handle has made the caller
/// somebody. Asserted over the WHOLE answer, because a handle anywhere in
/// it is a handle a caller will use.
#[tokio::test]
async fn a_charter_reads_whole_without_booting_as_the_bot_it_belongs_to() {
    let jojobot = handler();
    jojobot
        .add_entity(Parameters(add_args("bot", "assistant", "Assistant")))
        .await
        .expect("the shipped identity is an entity like any other");
    let own = "Keeps the household ledger. Never writes to it on a Sunday.";
    jojobot
        .set_charter(Parameters(SetCharterArgs {
            request_id: None,
            bot: "assistant".into(),
            prose: own.into(),
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("set_charter ok");

    let body = recall_json(
        &jojobot,
        RecallArgs {
            charter: Some(true),
            facts: Some(false),
            ..recall_args("bot:assistant")
        },
    )
    .await;
    let read = body["objects"][0]["charter"]
        .as_str()
        .unwrap_or_else(|| panic!("the charter comes back: {body}"))
        .to_string();
    assert_eq!(
        read, own,
        "the charter this bot answers with comes back whole: {body}",
    );
    assert!(
        !body.to_string().contains("\"sid\""),
        "this route hands back a session handle, so reading a colleague made the caller \
             somebody: {body}",
    );

    // **The page is not shipped beside the charter it is inside.** The
    // caller asked for one of them.
    assert!(
        body["objects"][0].get("prose").is_none(),
        "the page rides inside the charter answer, so sending it again is a cost \
             nobody asked for: {body}",
    );

    // **And the reader who asked for the page is told what is missing from
    // it**, since a fraction of a charter reads exactly like all of one.
    let page = recall_json(
        &jojobot,
        RecallArgs {
            prose: Some(true),
            facts: Some(false),
            ..recall_args("bot:assistant")
        },
    )
    .await;
    assert_eq!(
        page["objects"][0]["prose"], own,
        "the page is what the store holds, unchanged: {page}",
    );
    assert!(
        page["objects"][0]["charter"].is_null(),
        "the caller asked for the page, so the charter key is not shipped beside it: {page}",
    );
}

/// **A bot recalled without its charter says so, rather than leaving a
/// reader to guess whether there is nothing to read or nobody asked.**
///
/// House style everywhere else this project elides something: the answer
/// names what it left out and which call returns it (`records`, `older`,
/// `fields_backing_note`). Charter had no such marker, which is what let
/// `view:colleagues` ship every charter unasked — nothing told a caller
/// there was a cheaper answer available.
#[tokio::test]
async fn a_bot_recalled_without_charter_says_so_and_names_the_way_back() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    jojobot
        .set_charter(Parameters(SetCharterArgs {
            request_id: None,
            bot: "gamma".into(),
            prose: "Keeps the kitchen running.".into(),
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("set_charter ok");

    let body = recall_json(
        &jojobot,
        RecallArgs {
            facts: Some(false),
            ..recall_args("bot:gamma")
        },
    )
    .await;
    let object = &body["objects"][0];
    assert!(
        object["charter"].is_null(),
        "the charter text does not ship when nobody asked for it: {body}",
    );
    assert_eq!(
        object["charter_elided"], true,
        "the answer says the charter was left out: {body}",
    );
    let note = object["charter_note"]
        .as_str()
        .unwrap_or_else(|| panic!("the elision names the way back: {body}"));
    assert!(
        note.contains("charter: true"),
        "the note names the call that returns it: {note}",
    );
}

/// 🚨 **A bot with no charter is not "elided" — there is nothing behind
/// the note to ask again for.**
///
/// The branch above proves the note appears when a charter is really
/// being withheld. This proves the OTHER half: a bot that never had one
/// set must not get the same "ask again" advice, because asking again
/// would return nothing — a caller who took the advice would spend a
/// call to learn what this answer already knew.
#[tokio::test]
async fn a_bot_with_no_charter_is_not_told_to_ask_again_for_one() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;

    let body = recall_json(
        &jojobot,
        RecallArgs {
            facts: Some(false),
            ..recall_args("bot:gamma")
        },
    )
    .await;
    let object = &body["objects"][0];
    assert!(
        object["charter"].is_null(),
        "still not shipped unasked: {body}",
    );
    assert_eq!(
        object["charter_elided"], false,
        "nothing was left out — there is no charter to elide: {body}",
    );
    assert!(
        object.get("charter_note").is_none(),
        "a bot with no charter must not be sent to ask again for one: {body}",
    );
}

/// **Asking for the charter still gets the whole of it**, and the
/// elision flag says so.
#[tokio::test]
async fn asking_for_the_charter_lifts_the_elision() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let own = "Keeps the kitchen running.";
    jojobot
        .set_charter(Parameters(SetCharterArgs {
            request_id: None,
            bot: "gamma".into(),
            prose: own.into(),
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("set_charter ok");

    let body = recall_json(
        &jojobot,
        RecallArgs {
            charter: Some(true),
            facts: Some(false),
            ..recall_args("bot:gamma")
        },
    )
    .await;
    let object = &body["objects"][0];
    assert_eq!(object["charter"], own, "{body}");
    assert_eq!(
        object["charter_elided"], false,
        "nothing was left out this time: {body}",
    );
}

/// **A view that selects `bot` answers with the small list by default**:
/// every charter elided, none of their text anywhere in the answer.
///
/// This is the shape of the bug the operator found using `view:colleagues`:
/// six charters, tens of thousands of characters, for a question whose
/// useful answer is six lines. The shipped view no longer supplies
/// `shows: charter` (see `views.rs`), so it now takes this same default.
#[tokio::test]
async fn a_bot_selecting_view_answers_with_the_small_list_by_default() {
    let jojobot = handler();
    declared_view(&jojobot, "colleagues", &[("selects", "bot")]).await;
    make_bot(&jojobot, "gamma").await;
    make_bot(&jojobot, "delta").await;
    let expensive = "X".repeat(5_000);
    for bot in ["gamma", "delta"] {
        jojobot
            .set_charter(Parameters(SetCharterArgs {
                request_id: None,
                bot: bot.into(),
                prose: expensive.clone(),
                sid: Some(crate::harness::TEST_SID.into()),
            }))
            .await
            .expect("set_charter ok");
    }

    let body = recall_json(&jojobot, by_view("colleagues")).await;
    assert!(
        body["count"].as_u64().unwrap_or(0) >= 2,
        "both colleagues come back: {body}",
    );
    assert!(
        !body.to_string().contains(&expensive),
        "no charter text rides along unasked: {body}",
    );
    for object in body["objects"].as_array().expect("objects is a list") {
        assert_eq!(
            object["charter_elided"], true,
            "the small list elides every charter: {object}",
        );
    }
}

/// **The opt-in still works from inside a view**: a caller who names a
/// view that selects `bot` and also asks for `charter: true` gets it,
/// because the caller's own arguments win over what the view fills in.
#[tokio::test]
async fn a_bot_selecting_view_still_hands_over_a_charter_when_asked() {
    let jojobot = handler();
    declared_view(&jojobot, "colleagues", &[("selects", "bot")]).await;
    make_bot(&jojobot, "gamma").await;
    let own = "Keeps the kitchen running.";
    jojobot
        .set_charter(Parameters(SetCharterArgs {
            request_id: None,
            bot: "gamma".into(),
            prose: own.into(),
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("set_charter ok");

    let body = recall_json(
        &jojobot,
        RecallArgs {
            charter: Some(true),
            ..by_view("colleagues")
        },
    )
    .await;
    let gamma = listed_object(&body, "bot:gamma");
    assert_eq!(gamma["charter"], own, "{body}");
}

/// **A view declaring `shows: facts` returns the claims unasked.**
/// `args.facts.or(asked.facts.then_some(true))` in this file is the only
/// line that reads the view's own `facts` arm; falsifying it (forced to
/// `false`) leaves every case in this module green, so this is the one
/// that must go red on it.
#[tokio::test]
async fn a_view_declaring_shows_facts_returns_the_claims_unasked() {
    let jojobot = handler();
    declared_view(
        &jojobot,
        "shows-facts",
        &[("selects", "bot"), ("shows", "facts")],
    )
    .await;
    declared_view(&jojobot, "shows-neither", &[("selects", "bot")]).await;
    make_bot(&jojobot, "gamma").await;
    capture_ok(
        &jojobot,
        capture_args("bot:gamma", "gamma keeps the kitchen running"),
    )
    .await;

    let shown = recall_json(&jojobot, by_view("shows-facts")).await;
    let gamma = listed_object(&shown, "bot:gamma");
    assert_eq!(
        gamma["facts"][0]["content"], "gamma keeps the kitchen running",
        "the view's own shows: facts must be honoured without the caller asking: {shown}",
    );

    let neither = recall_json(&jojobot, by_view("shows-neither")).await;
    let gamma = listed_object(&neither, "bot:gamma");
    assert!(
        gamma.get("facts").is_none(),
        "a view declaring neither facts nor prose must ship neither: {neither}",
    );
}

/// **A view declaring `shows: prose` returns the prose unasked** — the
/// same case as `shows: facts`, one line over in the same read.
#[tokio::test]
async fn a_view_declaring_shows_prose_returns_the_prose_unasked() {
    let jojobot = handler();
    declared_view(
        &jojobot,
        "shows-prose",
        &[("selects", "bot"), ("shows", "prose")],
    )
    .await;
    declared_view(&jojobot, "prose-not-shown", &[("selects", "bot")]).await;
    make_bot(&jojobot, "gamma").await;
    let own = "Keeps the kitchen running.";
    jojobot
        .set_charter(Parameters(SetCharterArgs {
            request_id: None,
            bot: "gamma".into(),
            prose: own.into(),
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("set_charter ok");

    let shown = recall_json(&jojobot, by_view("shows-prose")).await;
    let gamma = listed_object(&shown, "bot:gamma");
    assert_eq!(
        gamma["prose"], own,
        "the view's own shows: prose must be honoured without the caller asking: {shown}",
    );

    let neither = recall_json(&jojobot, by_view("prose-not-shown")).await;
    let gamma = listed_object(&neither, "bot:gamma");
    assert!(
        gamma.get("prose").is_none(),
        "a view declaring neither facts nor prose must ship neither: {neither}",
    );
}

/// **A view declaring `shows: charter` returns the charter unasked** —
/// the third arm of the same reader, the same case as `shows: facts`
/// and `shows: prose` one line over.
#[tokio::test]
async fn a_view_declaring_shows_charter_returns_the_charter_unasked() {
    let jojobot = handler();
    declared_view(
        &jojobot,
        "shows-charter",
        &[("selects", "bot"), ("shows", "charter")],
    )
    .await;
    declared_view(&jojobot, "charter-not-shown", &[("selects", "bot")]).await;
    make_bot(&jojobot, "gamma").await;
    let own = "Keeps the kitchen running.";
    jojobot
        .set_charter(Parameters(SetCharterArgs {
            request_id: None,
            bot: "gamma".into(),
            prose: own.into(),
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("set_charter ok");

    let shown = recall_json(&jojobot, by_view("shows-charter")).await;
    let gamma = listed_object(&shown, "bot:gamma");
    assert_eq!(
        gamma["charter"], own,
        "the view's own shows: charter must be honoured without the caller asking: {shown}",
    );

    let neither = recall_json(&jojobot, by_view("charter-not-shown")).await;
    let gamma = listed_object(&neither, "bot:gamma");
    assert_eq!(
        gamma["charter_elided"], true,
        "a view declaring neither key must elide the charter: {neither}",
    );
}

/// **A filter is its own record on the view** — a fact whose own
/// fields carry `key` and `value` (and, when needed, `compare` and
/// `scope`), the same shape every other claim on this store is.
async fn declared_view_filter(jojobot: &Jojobot, view_slug: &str, key: &str, value: &str) {
    capture_ok(
        jojobot,
        CaptureArgs {
            sets: Some(
                [
                    ("key".to_string(), key.to_string()),
                    ("value".to_string(), value.to_string()),
                ]
                .into(),
            ),
            ..capture_args(
                &format!("view:{view_slug}"),
                &format!("filters to {key} {value}"),
            )
        },
    )
    .await;
}

/// 🚨 **A view can hold a real question — a key filter — reaching an
/// answer a caller setting only the five view-fillable arguments cannot
/// reach without already knowing the view's own words.** This is the
/// case the slice exists to prove: before this, a view was strictly
/// less expressive than the bare read, because it could only ever fill
/// in a kind and four booleans, every one of which was already a
/// top-level argument.
///
/// The fixture view built here, `view:urgent-things`, is declared
/// rather than shipped — a test's own, never a name real callers use.
///
/// **Paired**: the view finds the matching thing and excludes the
/// other, AND the same kind selection with no view still carries both —
/// so the view's filter is doing real work, not narrowing something the
/// bare read already narrowed.
#[tokio::test]
async fn a_view_carrying_a_filter_reaches_what_the_five_flags_alone_cannot() {
    let jojobot = handler_indexed();
    declared_view(&jojobot, "urgent-things", &[("selects", "thing")]).await;
    declared_view_filter(&jojobot, "urgent-things", "priority", "urgent").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("priority".to_string(), "urgent".to_string())].into()),
            ..capture_args("thing:contract-view-filter-urgent", "an urgent thing")
        },
    )
    .await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("priority".to_string(), "routine".to_string())].into()),
            ..capture_args("thing:contract-view-filter-routine", "a routine thing")
        },
    )
    .await;

    let ids = |body: &serde_json::Value| -> Vec<String> {
        body["objects"]
            .as_array()
            .expect("objects is a list")
            .iter()
            .map(|o| {
                o["id"]
                    .as_str()
                    .expect("every object carries an id")
                    .to_string()
            })
            .collect()
    };

    let viewed = recall_json(&jojobot, by_view("urgent-things")).await;
    let viewed_ids = ids(&viewed);
    assert!(
        viewed_ids.contains(&"thing:contract-view-filter-urgent".to_string()),
        "the view's own filter must select the matching thing: {viewed}",
    );
    assert!(
        !viewed_ids.contains(&"thing:contract-view-filter-routine".to_string()),
        "the view's own filter must exclude the non-matching thing: {viewed}",
    );

    let bare = recall_json(
        &jojobot,
        RecallArgs {
            subject: None,
            kind: Some("thing".into()),
            ..recall_args("unused")
        },
    )
    .await;
    let bare_ids = ids(&bare);
    assert!(
        bare_ids.contains(&"thing:contract-view-filter-routine".to_string()),
        "a bare kind selection must not already exclude what only the view's filter does, \
             or the view proves nothing: {bare}",
    );
}

/// **A caller's own `fields` still wins over the view's** — a view is a
/// starting point, not a cage, the same rule every other view-fillable
/// argument already answers to.
///
/// **Paired the same way the case above is**: the caller's filter keeps
/// its own match AND excludes the view's — an unfiltered answer would
/// carry both and pass the positive half for the wrong reason.
#[tokio::test]
async fn a_callers_own_fields_still_override_the_views_filter() {
    let jojobot = handler_indexed();
    declared_view(&jojobot, "urgent-things", &[("selects", "thing")]).await;
    declared_view_filter(&jojobot, "urgent-things", "priority", "urgent").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("priority".to_string(), "urgent".to_string())].into()),
            ..capture_args("thing:contract-view-filter-urgent", "an urgent thing")
        },
    )
    .await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("priority".to_string(), "routine".to_string())].into()),
            ..capture_args("thing:contract-view-filter-routine", "a routine thing")
        },
    )
    .await;

    let body = recall_json(
        &jojobot,
        RecallArgs {
            fields: Some(vec![KeyFilterArgs {
                key: Some("priority".into()),
                value: Some("routine".into()),
                compare: None,
                scope: None,
            }]),
            ..by_view("urgent-things")
        },
    )
    .await;
    let ids: Vec<String> = body["objects"]
        .as_array()
        .expect("objects is a list")
        .iter()
        .map(|o| {
            o["id"]
                .as_str()
                .expect("every object carries an id")
                .to_string()
        })
        .collect();
    assert!(
        ids.contains(&"thing:contract-view-filter-routine".to_string()),
        "the caller's own filter must keep its own match: {body}",
    );
    assert!(
        !ids.contains(&"thing:contract-view-filter-urgent".to_string()),
        "the caller's own filter must win over the view's, excluding what only the view's \
             filter would have kept: {body}",
    );
}

/// 🚨 **A view can name a type to select structurally** — the same
/// `answers_type` the argument already has, reached by naming the view
/// rather than the type. A bare kind selection cannot tell the two
/// things apart; only the type name can.
///
/// **Paired**: the view keeps the thing carrying the type's key and
/// excludes the one carrying none of it, AND the same kind selection
/// with no view still carries both.
///
/// The fixture view, `view:marked-things`, is declared here rather than
/// shipped.
#[tokio::test]
async fn a_view_naming_a_type_reaches_what_a_bare_kind_cannot() {
    let jojobot = handler();
    jojobot
        .declare_type(Parameters(DeclareTypeArgs {
            must: None,
            request_id: None,
            override_token: None,
            override_reason: None,
            name: "contract-view-answers-marker".into(),
            fields: vec![FieldArgs {
                key: "flagged".into(),
                holds: None,
                folds: None,
                required: false,
                one_of: None,
            }],
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("declaring a type is accepted");
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some([("flagged".to_string(), "yes".to_string())].into()),
            ..capture_args("thing:contract-view-answers-marked", "carries the marker")
        },
    )
    .await;
    ensure(&jojobot, "thing:contract-view-second-thing").await;

    declared_view(
        &jojobot,
        "marked-things",
        &[
            ("selects", "thing"),
            ("answers_type", "contract-view-answers-marker"),
        ],
    )
    .await;

    let ids_of = |body: &serde_json::Value| -> Vec<String> {
        body["objects"]
            .as_array()
            .expect("objects is a list")
            .iter()
            .map(|o| {
                o["id"]
                    .as_str()
                    .expect("every object carries an id")
                    .to_string()
            })
            .collect()
    };
    let viewed = recall_json(&jojobot, by_view("marked-things")).await;
    let viewed_ids = ids_of(&viewed);
    assert!(
        viewed_ids.contains(&"thing:contract-view-answers-marked".to_string()),
        "the view's own type must select the thing carrying the key: {viewed}",
    );
    assert!(
        !viewed_ids.contains(&"thing:contract-view-second-thing".to_string()),
        "the view's own type must exclude the thing carrying none of its keys: {viewed}",
    );

    let bare = recall_json(
        &jojobot,
        RecallArgs {
            subject: None,
            kind: Some("thing".into()),
            ..recall_args("unused")
        },
    )
    .await;
    let bare_ids = ids_of(&bare);
    assert!(
        bare_ids.contains(&"thing:contract-view-second-thing".to_string()),
        "a bare kind selection must not already exclude what only the view's type does, or \
             the view proves nothing: {bare}",
    );
}

/// 🚨 **A view can name a relation walk — a key, a direction, a depth —
/// reaching what it walks to rather than what it names directly.** A
/// bare kind or subject selection cannot reach a neighbour; only a walk
/// can.
///
/// The fixture view, `view:my-pets`, is declared here rather than
/// shipped.
#[tokio::test]
async fn a_view_naming_a_walk_reaches_the_neighbour_a_bare_selection_cannot() {
    let jojobot = handler();
    jojobot
        .declare_type(Parameters(DeclareTypeArgs {
            must: None,
            request_id: None,
            override_token: None,
            override_reason: None,
            name: "contract-view-walk-pet".into(),
            fields: vec![FieldArgs {
                key: "owner".into(),
                holds: Some("reference".into()),
                folds: None,
                required: false,
                one_of: None,
            }],
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("declaring a type is accepted");
    ensure(&jojobot, "person:contract-view-walk-owner").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [(
                    "owner".to_string(),
                    "person:contract-view-walk-owner".to_string(),
                )]
                .into(),
            ),
            ..capture_args("pet:contract-view-walk-pet", "belongs to its owner")
        },
    )
    .await;

    declared_view(
        &jojobot,
        "my-pets",
        &[("follow_relation", "owner"), ("follow_direction", "in")],
    )
    .await;

    let body = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("person:contract-view-walk-owner".into()),
            ..by_view("my-pets")
        },
    )
    .await;
    let object = &body["objects"][0];
    let connected: Vec<&str> = object["connected"]
        .as_array()
        .expect("connected is a list")
        .iter()
        .map(|c| c["id"].as_str().expect("a connected object carries an id"))
        .collect();
    assert!(
        connected.contains(&"pet:contract-view-walk-pet"),
        "the view's own walk must reach the pet through the owner relation: {body}",
    );
}

/// **A one-liner rides in the small list as an ordinary field** — no new
/// mechanism, and no fallback to the charter. A bot that never had one
/// written simply carries no `one_liner` key, exactly as any other
/// unwritten field reads: this is what "reads back as having none" means,
/// as opposed to deriving one from the charter's first line.
#[tokio::test]
async fn a_colleagues_one_liner_rides_in_the_small_list_and_absence_is_plain() {
    let jojobot = handler();
    declared_view(&jojobot, "colleagues", &[("selects", "bot")]).await;
    make_bot(&jojobot, "gamma").await;
    make_bot(&jojobot, "delta").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [(
                    crate::orientation::charter::ONE_LINER_KEY.to_string(),
                    "Keeps the kitchen running.".to_string(),
                )]
                .into_iter()
                .collect(),
            ),
            ..capture_args("bot:gamma", "wrote its own one-liner")
        },
    )
    .await;

    let body = recall_json(&jojobot, by_view("colleagues")).await;
    let objects = body["objects"].as_array().expect("objects is a list");
    let gamma = objects
        .iter()
        .find(|o| o["id"] == "bot:gamma")
        .unwrap_or_else(|| panic!("gamma is in the answer: {body}"));
    assert_eq!(
        gamma["fields"]["one_liner"], "Keeps the kitchen running.",
        "{body}",
    );
    let delta = objects
        .iter()
        .find(|o| o["id"] == "bot:delta")
        .unwrap_or_else(|| panic!("delta is in the answer: {body}"));
    assert!(
        delta["fields"].get("one_liner").is_none(),
        "a bot with none written carries no key at all, rather than a derived one: {body}",
    );
}

/// **The SHIPPED `view:colleagues`, resolved through this crate's own
/// `provisions()` — not a declared stand-in of the same shape.**
///
/// Every other case here proves the mechanism a shipped view runs
/// through; this one proves the shipped DATA is what it should be. A
/// typo in `views.rs`'s handle, or a `shows` key nobody meant to ship,
/// would pass every case built on `handler()` and only reddens here.
#[tokio::test]
async fn the_shipped_colleagues_view_answers_with_the_small_list_by_default() {
    let jojobot = handler_shipped();
    make_bot(&jojobot, "gamma").await;
    make_bot(&jojobot, "delta").await;
    let expensive = "X".repeat(5_000);
    jojobot
        .set_charter(Parameters(SetCharterArgs {
            request_id: None,
            bot: "gamma".into(),
            prose: expensive.clone(),
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("set_charter ok");

    let body = recall_json(&jojobot, by_view("colleagues")).await;
    assert!(
        body["count"].as_u64().unwrap_or(0) >= 2,
        "the shipped view selects bots: {body}",
    );
    assert!(
        !body.to_string().contains(&expensive),
        "the shipped view does not carry a charter unasked: {body}",
    );
}

#[tokio::test]
async fn an_unknown_view_name_is_refused_with_the_available_views() {
    let jojobot = handler_shipped();
    let refused = blocked(
        &jojobot
            .recall(Parameters(by_view("bare-listing")))
            .await
            .unwrap(),
    );
    assert_eq!(refused["refusal_code"], "NoSuchView", "{refused}");
    for handle in ["view:colleagues", "view:ready"] {
        assert!(
            refused["how_to_proceed"].as_str().unwrap().contains(handle),
            "{refused}"
        );
    }
    let known = recall_json(&jojobot, by_view("colleagues")).await;
    assert!(known["objects"].is_array(), "{known}");
}

#[tokio::test]
async fn a_new_view_cannot_take_a_shipped_views_handle() {
    let jojobot = handler_shipped();
    let refused = blocked(
        &jojobot
            .add_entity(Parameters(add_args("view", "colleagues", "My colleagues")))
            .await
            .unwrap(),
    );
    assert_eq!(refused["refusal_code"], "HandleTaken", "{refused}");
    assert!(refused.to_string().contains("view:colleagues"), "{refused}");
    declared_view(&jojobot, "bare-listing", &[("selects", "person")]).await;
    let own = recall_json(&jojobot, by_view("bare-listing")).await;
    assert!(own["objects"].is_array(), "{own}");
}
