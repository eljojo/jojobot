//! **This file is a contract, not a story.** The refusals whose store is no list
//! of calls: a commit that fails, stored damage, an app's claim. Each is still
//! met by a call from outside.
//!
//! These codes have no case, because no caller can get them.
//! - `LookupFailed` and `MailboxRead` carry another error, and the answer names
//!   that error's code (`memory_declined`, `jojobot-mcp/src/memory/declined.rs`).
//! - `Blocked` is answered as `NearName`, `HandleTaken` or `UnknownEntity`
//!   (`answered`, `jojobot-domain/src/log/claims/writes_handle.rs`).
//! - `UnknownOwner`: the sender's and the addressee's things are read before the
//!   box is made, and no verb removes a thing
//!   (`jojobot-domain/src/log/mail/handle.rs`).
//! - `OwnerHasMultipleBoxes`: a post to a bot is `NoSuchAddressee` first, a post
//!   to the operator `OperatorsBox` and a read `NoBoxFor`, and a rename refuses it
//!   as `InvalidEntity` (`move_box`, `jojobot-domain/src/log/claims/turn/thing.rs`).
//! - `InvalidName`: a box is named from a handle, and no verb takes a box name
//!   (`MailboxName::named_for`, `jojobot-domain/src/mailbox.rs`).
//! - `RoleTaken`: a claim at the door answers `refused` in its claim block and
//!   no refusal, and a write of the lease fields is `RoleFieldGuarded` first
//!   (`refuses_role_write`, `jojobot-domain/src/memory/claim.rs`).
//! - `RoleNotHeld`: only the lease renewal moves a role, and it answers for
//!   itself (`jojobot-mcp/src/session/journal.rs`).
//! - `InvalidId` and `UnknownSession`: a session is named by the key the server
//!   issued, and a key that names none is `HandleDeclined`.
//! - `NoEntries`: `amend_journal` answers `SessionNothingToAmend` before it
//!   (`jojobot-mcp/src/session/amend_journal.rs`).
//! - `NotABeat`: only jojobot's own beat writer names an entry, and it names one
//!   it wrote (`jojobot-mcp/src/beat.rs`).
//! - `NotWrapped`: a window is offered only on a run that was just wrapped or
//!   read as wrapped (`jojobot-mcp/src/orientation/attach.rs`).
//! - `KindsNeverLoaded`: the startup passes load the kinds before anything serves
//!   (`run_startup_passes`).
//! - `UnknownRight`: every voucher is built by the server
//!   (`jojobot-mcp/src/session/voucher_write.rs`).
//! - `BoxMoved` needs a rename that lands between two reads of one call
//!   (`privacy_refusal`, `jojobot-mcp/src/mailboxes/private.rs`). No call from
//!   outside can place it there.

use std::time::Duration;

use serde_json::json;

use super::contract_refusal_table::{carries, refuses};
use super::dsl::{Stopped, Story};

async fn a_thing() -> (Story, super::dsl::Session) {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    one.add("thing:gamma", "Gamma").await;
    (story, one)
}

fn a_capture() -> serde_json::Value {
    json!({"subject": "thing:gamma", "content": "the rigging holds"})
}

#[tokio::test]
async fn a_commit_that_fails_is_refused_by_how_it_failed() {
    for (how, code, fix_by) in [
        (Stopped::Store, "Store", "retry"),
        (Stopped::Refused, "Refused", "change"),
        (Stopped::Conflict, "Conflict", "retry"),
        (Stopped::Indeterminate, "Indeterminate", ""),
    ] {
        let (story, one) = a_thing().await;
        story.stops_the_log(how);
        let answer = refuses(&story, &one, ("capture", a_capture()), code, fix_by).await;
        carries(&answer, None, &[]);
    }
}

#[tokio::test]
async fn a_write_to_a_thing_in_a_merge_loop_is_stored_damage() {
    let (story, one) = a_thing().await;
    one.add("thing:theta", "Theta").await;
    story.merge_loop("thing:gamma", "thing:theta").await;
    let answer = refuses(
        &story,
        &one,
        ("capture", a_capture()),
        "StoredDamage",
        "person",
    )
    .await;
    carries(&answer, None, &[]);
}

/// The record refuses a bot as the operator, and a merge of the operator is
/// refused, so only a merge from before that rule leaves a bot there.
#[tokio::test]
async fn an_operator_that_an_old_merge_folded_into_a_bot_gets_no_mail() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    one.add("bot:theta", "Theta").await;
    one.add("person:milhouse", "Milhouse").await;
    one.call(
        "capture",
        json!({"subject": "topic:instance", "content": "who runs this",
               "sets": {"operator": "person:milhouse"}}),
    )
    .await;
    story
        .merge_listing_no_claims("person:milhouse", "bot:theta")
        .await;
    let answer = refuses(
        &story,
        &one,
        (
            "post_message",
            json!({"to": "bot:theta", "body": "the kiln is cold"}),
        ),
        "RefusesANonPersonOperator",
        "change",
    )
    .await;
    carries(&answer, Some(json!("bot:theta")), &[]);
}

#[tokio::test]
async fn a_run_whose_counts_do_not_add_up_is_unreadable_and_so_is_the_list_of_runs() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    let two = story.session().await;
    one.call("journal", json!({"entry": "the kiln is cold"}))
        .await;
    story.damage_the_counts_of_the_run_of("bot:otto").await;
    let answer = refuses(
        &story,
        &two,
        ("start_here", json!({"bot": "otto", "sid": null})),
        "BoardUnread",
        "person",
    )
    .await;
    carries(&answer, Some(json!("bot:otto")), &[]);
    // The run still writes: an entry reads none of the counts.
    one.call("journal", json!({"entry": "the kiln is hot"}))
        .await;
}

#[tokio::test]
async fn an_app_claim_is_not_rewritten() {
    let (story, token) =
        Story::begin_with_an_app("bot:marge", "alpha-deployer", "thread:alpha", &["host"]).await;
    let s = story.session().await;
    s.add("thread:alpha", "Alpha").await;
    let (status, landed) = story
        .app_posts(
            &token,
            json!({"attempt_id": "attempt-1", "fields": {"host": "springfield-ci"}}),
        )
        .await;
    assert_eq!(status, 201, "{landed}");
    let answer = refuses(
        &story,
        &s,
        (
            "update_fact",
            json!({"address": landed["address"], "content": "rewritten"}),
        ),
        "AppClaimRewritten",
        "change",
    )
    .await;
    carries(&answer, Some(landed["address"].clone()), &[]);
}

#[tokio::test]
async fn a_message_that_was_replaced_is_not_quarantined() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    one.add("bot:marge", "Marge").await;
    let marge = story.as_bot("bot:marge").await;
    let post = |body: &str, supersedes: &serde_json::Value| json!({"to": "marge", "body": body, "supersedes": supersedes});
    let first = one
        .attempt("post_message", post("the kiln is cold", &json!(null)))
        .await;
    one.attempt("post_message", post("the kiln is hot", &first["id"]))
        .await;
    let answer = refuses(
        &story,
        &marge,
        (
            "mark_processed",
            json!({"message_id": first["id"], "quarantine": "old"}),
        ),
        "AlreadySuperseded",
        "change",
    )
    .await;
    carries(&answer, Some(first["id"].clone()), &[]);
}

#[tokio::test]
async fn a_message_the_store_cannot_read_is_quarantined() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    one.add("bot:marge", "Marge").await;
    let marge = story.as_bot("bot:marge").await;
    one.attempt("post_message", json!({"to": "marge", "body": "the box"}))
        .await;
    story.mail_is_unreadable_in("bot:marge", "4213").await;
    let answer = refuses(
        &story,
        &marge,
        ("read_message", json!({"message_id": "4213"})),
        "Quarantined",
        "person",
    )
    .await;
    carries(&answer, Some(json!("4213")), &[]);
}

#[tokio::test]
async fn a_wrap_that_cannot_void_its_vouchers_is_refused() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    let two = story.session().await;
    one.call(
        "add_entity",
        json!({"kind": "person", "handle": "milhouse", "name": "Milhouse",
               "source": "user-named", "root": true}),
    )
    .await;
    one.call(
        "capture",
        json!({"subject": "topic:instance", "content": "who runs this",
               "sets": {"operator": "person:milhouse"}}),
    )
    .await;
    let asked = two
        .attempt(
            "start_here",
            json!({"bot": "otto", "ask_for_code": true, "sid": null}),
        )
        .await;
    let mail = story.operators_mail("person:milhouse").await;
    let code = mail
        .first()
        .and_then(|(_, body)| body.lines().find_map(|line| line.strip_prefix("Code: ")))
        .unwrap_or_else(|| panic!("the operator's mail holds the code: {mail:?}"));
    let (_, vouched) = story
        .call_either(
            "start_here",
            json!({"bot": "otto", "challenge": asked["challenge"]["handle"], "code": code,
                   "resume": "new"}),
        )
        .await;
    let vouched = vouched.expect("the right code starts a session");
    story.stops_the_log(Stopped::Claims);
    let before = story.log_events().await;
    let answer = vouched
        .refusal_body("wrap_session", json!({"story": "done"}))
        .await;
    // The story, the vouchers and the close are one save, so none of it landed.
    assert_eq!(story.log_events().await, before);
    assert_eq!(answer["refusal_code"], "Store", "{answer}");
    assert_eq!(answer["fix_by"], "retry", "{answer}");
}

/// **The words the software already says are not written again** as the
/// instance's own half of a charter.
#[tokio::test]
async fn a_charter_that_repeats_the_shipped_one_is_refused() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    let assistant = story.as_bot("bot:assistant").await;
    let read = one
        .attempt(
            "recall",
            json!({"subject": "bot:assistant", "charter": true}),
        )
        .await;
    let answer = refuses(
        &story,
        &assistant,
        (
            "set_charter",
            json!({"bot": "bot:assistant", "prose": read["objects"][0]["charter"]}),
        ),
        "RepeatsShipped",
        "change",
    )
    .await;
    carries(&answer, Some(json!("")), &[]);
}

/// **An edit of part of a text is made over the text as it stands when it is saved.** A write
/// of the claim lands first and takes the words away, so the edit is refused. The held write
/// keeps the writer busy while the two calls queue behind it in order.
#[tokio::test]
async fn an_edit_of_a_text_that_changed_under_it_is_refused() {
    let (story, store) = Story::begin_over_a_store_that_can_go_away("bot:otto").await;
    let held = story.session().await;
    let first = story.session().await;
    let second = story.session().await;
    held.add("thing:gamma", "Gamma").await;
    held.add("thing:theta", "Theta").await;
    let captured = held
        .attempt(
            "capture",
            json!({"subject": "thing:gamma", "content": "the rigging holds"}),
        )
        .await;
    let claim = captured["address"].clone();

    let gate = store.holds_the_next_write();
    let before = story.log_events().await;
    let busy = held.call(
        "capture",
        json!({"subject": "thing:theta", "content": "the kiln is cold"}),
    );
    let edits = async {
        gate.reached().await;
        let other = first.attempt(
            "update_fact",
            json!({"address": claim, "content": "the rigging is loose"}),
        );
        let mine = async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            second
                .refusal_body(
                    "update_fact",
                    json!({"address": claim, "field": "content",
                           "find": "holds", "replace": "is new"}),
                )
                .await
        };
        let release = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            gate.release();
        };
        let (_, answer, ()) = tokio::join!(other, mine, release);
        answer
    };
    let (_, answer) = tokio::join!(busy, edits);
    assert_eq!(answer["refusal_code"], "TextEditMatches", "{answer}");
    assert_eq!(answer["fix_by"], "change", "{answer}");
    assert_eq!(answer["wrote"], false, "{answer}");
    carries(&answer, Some(claim), &[]);
    // What the log gained is the two writes that landed, and nothing of the
    // refused edit.
    assert_eq!(
        story.log_events().await[before.len()..],
        [
            "ClaimsRecordCreated",
            "ClaimsRecordRevised",
            "SessionsJournalEntryRevised",
            "SessionsSessionStarted",
            "SessionsSessionChanged",
            "SessionsJournalEntryWritten",
        ]
    );
}

/// **A wrap window ends when the clock has run it out**, and nothing has to write that: a store
/// that takes no write still tells the run that it is wrapped.
#[tokio::test]
async fn a_run_out_window_is_closed_without_a_write() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    // A boot of another bot ends none of this bot's windows.
    one.add("bot:marge", "Marge").await;
    one.call("journal", json!({"entry": "the kiln is cold"}))
        .await;
    let wrapped = one.call("wrap_session", json!({"story": "done"})).await;
    let (_, reopened) = story
        .call_either(
            "start_here",
            json!({"bot": "otto", "resume": wrapped.field("wrap_code")}),
        )
        .await;
    let reopened = reopened.expect("the wrap code reopens the run");
    let later = story
        .restarted_on_the_real_lease_pretending_it_is("2099-01-01")
        .await;
    let probe = later.as_bot("bot:marge").await;
    later.stops_the_log(Stopped::Store);
    let answer = refuses(
        &later,
        &probe,
        (
            "journal",
            json!({"entry": "the kiln is hot", "sid": reopened.sid()}),
        ),
        "Closed",
        "change",
    )
    .await;
    carries(&answer, Some(json!(reopened.run())), &[]);
}

#[tokio::test]
async fn a_start_whose_save_fails_says_the_claim_is_unavailable() {
    let story = Story::begin("bot:gamma").await;
    story.stops_the_log(Stopped::Store);
    let (booted, _) = story
        .call(
            "start_here",
            json!({"bot": "gamma", "claim": "dev-dispatch"}),
        )
        .await;
    let booted = booted.json();
    let claim = &booted["session"]["claim"];
    assert_eq!(claim["status"], "unavailable", "{booted}");
    assert_eq!(claim["fix_by"], "retry", "{booted}");
    let how = claim["how_to_proceed"].as_str().unwrap_or_default();
    assert!(how.contains("dev-dispatch"), "{booted}");
}

#[tokio::test]
async fn a_journal_whose_save_is_unknown_says_to_read_before_writing_again() {
    let (story, one) = Story::begin_with_session("bot:gamma").await;
    one.journal("opened the run").await;
    story.stops_the_log(Stopped::Indeterminate);
    let answer = one
        .refusal_body("journal", json!({"entry": "found the cause"}))
        .await;
    assert_eq!(answer["refusal_code"], "Indeterminate", "{answer}");
    assert!(
        answer.to_string().contains("read before writing again"),
        "{answer}"
    );
}

/// **A put is refused over a store that is out and over a damaged document**, as every write is,
/// and it does not pass for want of a size to measure.
#[tokio::test]
async fn a_put_is_refused_over_an_outage_and_over_stored_damage() {
    let put = || json!({"document": "document:gamma", "markdown": "# Kiln\n\nCold.\n"});
    let (story, one) = Story::begin_with_session("bot:otto").await;
    one.add("document:gamma", "Gamma manual").await;
    story.stops_the_log(Stopped::Store);
    let answer = refuses(&story, &one, ("put_document", put()), "Store", "retry").await;
    carries(&answer, None, &[]);

    let (story, one) = Story::begin_with_session("bot:otto").await;
    one.add("document:gamma", "Gamma manual").await;
    one.add("document:theta", "Theta manual").await;
    story.merge_loop("document:gamma", "document:theta").await;
    let answer = refuses(
        &story,
        &one,
        ("put_document", put()),
        "StoredDamage",
        "person",
    )
    .await;
    carries(&answer, None, &[]);
}
