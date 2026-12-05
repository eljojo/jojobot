//! Claim addresses as a selection: `built_on`, `history_record` and `records` beside a
//! subject, and an address a later write accepts.

use super::*;

/// 🚨 **`built_on` alone is a complete selection, the same shape
/// `history_record` already has.** An address names the entity its
/// source claim is filed under, so a call naming only `built_on` is not
/// naming nothing — it was refused before this, on the domain's own
/// narrows-nothing check, because `built_on` filled no subject in.
#[tokio::test]
async fn built_on_alone_is_selection_enough_and_returns_the_derived_claims() {
    let jojobot = handler();
    let source = address_of(&capture_ok(&jojobot, capture_args("alpha", "the source claim")).await);
    capture_ok(
        &jojobot,
        CaptureArgs {
            derived_from: Some(source.clone()),
            ..capture_args("alpha", "built on the source claim")
        },
    )
    .await;

    let alone = recall_json(
        &jojobot,
        RecallArgs {
            built_on: Some(source.clone()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        alone["objects"][0]["id"], "person:alpha",
        "the address names its own subject and the read did not use it: {alone}"
    );
    assert_eq!(alone["built_on"]["count"], 1, "{alone}");
    assert!(
        alone["built_on"]["claims"][0]["content"] == "built on the source claim",
        "the derived claim itself is not in the answer: {alone}"
    );
}

/// **A subject that agrees with `built_on`'s own address changes
/// nothing** — the positive this mechanism rests on: filling the subject
/// in is only ever a convenience for the caller who left it out, never a
/// different answer than naming it explicitly would give.
#[tokio::test]
async fn built_on_with_a_matching_subject_gives_the_same_answer() {
    let jojobot = handler();
    let source = address_of(&capture_ok(&jojobot, capture_args("alpha", "the source claim")).await);
    capture_ok(
        &jojobot,
        CaptureArgs {
            derived_from: Some(source.clone()),
            ..capture_args("alpha", "built on the source claim")
        },
    )
    .await;

    let named = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("alpha".into()),
            built_on: Some(source.clone()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(named["built_on"]["count"], 1, "{named}");
    assert!(
        named["built_on"]["claims"][0]["content"] == "built on the source claim",
        "{named}"
    );
}

/// **`built_on`'s address is refused against a contradicting subject the
/// same way `history_record`'s is** — one shared path, not two guards
/// that could come to disagree about what counts as a contradiction.
#[tokio::test]
async fn built_on_with_a_contradicting_subject_is_refused() {
    let jojobot = handler();
    let source = address_of(&capture_ok(&jojobot, capture_args("alpha", "the source claim")).await);
    ensure(&jojobot, "person:beta").await;

    let refused = blocked(
        &jojobot
            .recall(Parameters(RecallArgs {
                subject: Some("beta".into()),
                built_on: Some(source.clone()),
                ..of_nothing()
            }))
            .await
            .expect("a malformed query is an answer, not a protocol failure"),
    );
    let way = refused["how_to_proceed"]
        .as_str()
        .unwrap_or_else(|| panic!("a refusal says the way out: {refused}"));
    assert!(
        way.contains("person:alpha") && way.contains("person:beta"),
        "the refusal names both things the call pointed at: {way}"
    );
}

/// 🚨 **Two addresses on two different things, and no subject at all —
/// the refusal must not claim the caller asked for either entity.**
///
/// `history_record` fills the subject from its own address first, and
/// `built_on`'s address then disagrees with that FILLED-IN subject —
/// not with anything the caller actually sent. Wording the refusal as
/// "…and asks for {subject}" is true when a caller-supplied subject
/// disagrees and false here: nobody asked for the first address's
/// entity, the second loop iteration invented that claim.
#[tokio::test]
async fn two_addresses_on_different_things_are_named_without_inventing_a_subject() {
    let jojobot = handler();
    let alpha = address_of(&capture_ok(&jojobot, capture_args("alpha", "alpha's claim")).await);
    let beta = address_of(&capture_ok(&jojobot, capture_args("beta", "beta's claim")).await);

    let refused = blocked(
        &jojobot
            .recall(Parameters(RecallArgs {
                history_record: Some(alpha.clone()),
                built_on: Some(beta.clone()),
                ..of_nothing()
            }))
            .await
            .expect("a malformed query is an answer, not a protocol failure"),
    );
    let way = refused["how_to_proceed"]
        .as_str()
        .unwrap_or_else(|| panic!("a refusal says the way out: {refused}"));
    assert!(
        way.contains(&alpha) && way.contains(&beta),
        "the refusal names both addresses the call pointed at: {way}"
    );
    assert!(
        !way.contains("asks for"),
        "nobody asked for a subject — the caller sent none, and the wording must not \
             invent one: {way}"
    );
}

/// 🚨 **An address is a selection: tracing a record needs no subject beside
/// it.**
///
/// The address contains its subject, and the call demanded the subject
/// anyway — so the first two callers of the trace were both refused on
/// their first use, each having read the argument's own description
/// (rule 236).
///
/// ⚠️ **Paired, and the negative is what gives it meaning:** a subject that
/// names something else is refused rather than quietly answered. The
/// positive alone passes against a build that ignores the subject
/// entirely, and a caller whose two arguments disagree has made a mistake
/// worth hearing about.
#[tokio::test]
async fn a_traced_record_is_selection_enough_and_a_contradicting_subject_is_refused() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "works at the old place")).await;
    jojobot
        .update_fact(Parameters(UpdateFactArgs {
            provenance: Some("inference".to_string()),
            content: Some("works at the new place".into()),
            ..update_args("person:alpha#f1")
        }))
        .await
        .expect("update ok");
    ensure(&jojobot, "person:beta").await;

    // **The address alone.** No subject, no kind, no filter.
    let alone = recall_json(
        &jojobot,
        RecallArgs {
            history_record: Some("person:alpha#f1".into()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        alone["objects"][0]["id"], "person:alpha",
        "the address names its own subject and the read did not use it: {alone}"
    );
    assert_eq!(
        alone["objects"][0]["record_history"]["count"], 2,
        "the chain the caller asked for is not here: {alone}"
    );

    // ⚠️ **A subject that contradicts the address.**
    let refused = blocked(
        &jojobot
            .recall(Parameters(RecallArgs {
                subject: Some("beta".into()),
                history_record: Some("person:alpha#f1".into()),
                ..of_nothing()
            }))
            .await
            .expect("a malformed query is an answer, not a protocol failure"),
    );
    let way = refused["how_to_proceed"]
        .as_str()
        .unwrap_or_else(|| panic!("a refusal says the way out: {refused}"));
    assert!(
        way.contains("person:alpha") && way.contains("person:beta"),
        "the refusal names both things the call pointed at: {way}"
    );
}

/// **A record on a thing this call did not select comes back said, not
/// silently missing.**
///
/// The chain hangs on the object the record is filed under, so a call that
/// selected somebody else gets no chain anywhere — which a reader takes as
/// *this claim has no trace*. Both halves: the answer says nothing when the
/// record WAS reached, so the marker is not noise on every ordinary call.
#[tokio::test]
async fn a_traced_record_the_call_never_selected_is_said_rather_than_missing() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "works at the old place")).await;
    ensure(&jojobot, "org:contract-guild").await;

    // **A selection that does not contradict the address and does not
    // reach it either.** A subject naming something else is a refusal —
    // the two arguments point at different things — where a KIND is a
    // legitimate question whose answer simply does not include the record's
    // home.
    let elsewhere = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("org".into()),
            history_record: Some("person:alpha#f1".into()),
            facts: Some(false),
            ..of_nothing()
        },
    )
    .await;
    let said = elsewhere["record_history_unreached"]
        .as_str()
        .unwrap_or_else(|| panic!("the answer says the record was not reached: {elsewhere}"));
    assert!(
        said.contains("person:alpha#f1"),
        "the answer names the record and the handle to ask under: {said}"
    );
    // **A sentence whose whole purpose is to be read**: one line, and no
    // run of spaces where a wrapped literal lost its continuation.
    assert!(
        !said.contains('\n') && !said.contains("  "),
        "the sentence does not read as one: {said:?}"
    );

    let reached = recall_json(
        &jojobot,
        RecallArgs {
            history_record: Some("person:alpha#f1".into()),
            facts: Some(false),
            ..of_nothing()
        },
    )
    .await;
    assert!(
        reached["record_history_unreached"].is_null(),
        "a chain that came back carries no marker saying it did not: {reached}"
    );
}

/// **The two halves of the history axis are one question, so naming both is
/// refused** — with nothing written and the way out named.
///
/// Answering whichever the code checked first would hand back a chain the
/// caller cannot tell from the one they did not get.
#[tokio::test]
async fn naming_a_key_and_a_record_to_trace_is_refused() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "works at the old place")).await;

    let refused = blocked(
        &jojobot
            .recall(Parameters(RecallArgs {
                history: Some("donuts_eaten".into()),
                history_record: Some("person:alpha#f1".into()),
                ..recall_args("alpha")
            }))
            .await
            .expect("a malformed query is an answer, not a protocol failure"),
    );
    assert!(
        refused["how_to_proceed"]
            .as_str()
            .is_some_and(|way| way.contains("history_record")),
        "the refusal names the argument to drop: {refused}"
    );
}

/// Every recalled fact carries its address, and that address is what
/// `update_fact` takes — the pairing that makes editing possible.
#[tokio::test]
async fn recall_returns_addresses_that_update_fact_accepts() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("alpha", "works at the old place")).await;

    let body = recall_json(&jojobot, recall_args("alpha")).await;
    let address = body["objects"][0]["facts"][0]["address"]
        .as_str()
        .expect("every fact carries an address");
    assert_eq!(address, "person:alpha#f1");

    let updated = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                provenance: Some("inference".to_string()),
                content: Some("works at the new place".into()),
                details: Some("changed jobs in July".into()),
                ..update_args(address)
            }))
            .await
            .expect("update ok"),
    );
    // **The address recall handed over is the address the edit landed on**,
    // which is the whole claim of this case. The claim itself is read back
    // through the verb that reads, since the edit answers with a receipt.
    assert_eq!(updated["address"], "person:alpha#f1");
    assert_eq!(updated["content_elided"], true, "{updated}");
    let read = recall_json(
        &jojobot,
        RecallArgs {
            details: Some(true),
            ..recall_args("person:alpha")
        },
    )
    .await;
    let claim = &read["objects"][0]["facts"][0];
    assert_eq!(claim["content"], "works at the new place", "{read}");
    assert_eq!(claim["details"], "changed jobs in July", "{read}");
}
