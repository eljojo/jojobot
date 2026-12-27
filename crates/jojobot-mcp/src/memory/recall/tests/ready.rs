//! The shipped `ready` and `plan` views: which work can start, what blocks the rest,
//! and the room the blockers take.

use super::*;
use crate::harness::with_args;
use serde_json::json;

// ---------------------------------------------------------------------------
// The shipped `ready` view: what can be started next.
// ---------------------------------------------------------------------------

/// **Work whose dependencies are all finished is listed, and the finished ones are
/// not.** Two finished items and one that depends on both: only the third is
/// ready, so the list says what to start and not what is over.
#[tokio::test]
async fn ready_lists_work_whose_dependencies_are_finished() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:sigma", &[("status", "done")]).await;
    work_with(&jojobot, "work:tau", &[("status", "done")]).await;
    work_with(
        &jojobot,
        "work:phi",
        &[("status", "next"), ("depends_on", "work:sigma, work:tau")],
    )
    .await;
    let body = ready_view(&jojobot, None).await;
    assert_eq!(listed(&body), ["work:phi"], "{body}");
    assert_eq!(body["objects"][0]["ready"], true, "{body}");
    assert!(
        body["objects"][0].get("blocked_by").is_none(),
        "a ready item has nothing blocking it: {body}"
    );
}

/// **An unfinished dependency keeps the work off the list, the answer counts what
/// it left out and names the read that shows why, and that read says what
/// blocks.** The unfinished dependency is itself ready, so it is listed: the
/// positive beside the negative.
#[tokio::test]
async fn an_unfinished_dependency_blocks_and_the_left_out_count_names_the_read() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:sigma", &[("status", "done")]).await;
    work_with(&jojobot, "work:loop-check-in", &[("status", "now")]).await;
    work_with(
        &jojobot,
        "work:first-mix",
        &[
            ("status", "next"),
            ("depends_on", "work:sigma, work:loop-check-in"),
        ],
    )
    .await;
    let body = ready_view(&jojobot, None).await;
    assert_eq!(listed(&body), ["work:loop-check-in"], "{body}");
    // The finished one and the blocked one are both left out.
    assert_eq!(body["ready_left_out"]["count"], 2, "{body}");
    let how = body["ready_left_out"]["how_to_read"]
        .as_str()
        .expect("the count names the read");
    assert!(
        how.contains("view") && how.contains("subject"),
        "the count must name the call that shows why: {how}"
    );

    let named = ready_view(&jojobot, Some("work:first-mix")).await;
    assert_eq!(listed(&named), ["work:first-mix"], "{named}");
    let object = &named["objects"][0];
    assert_eq!(object["ready"], false, "{named}");
    assert_eq!(
        object["blocked_by"],
        serde_json::json!([
            {"blocker": "dependency", "handle": "work:loop-check-in", "why": "unfinished"}
        ]),
        "{named}"
    );
}

/// **A held waiting_on blocks, and the read names what it waits on.**
#[tokio::test]
async fn a_held_waiting_on_blocks_and_is_named() {
    let jojobot = crate::harness::handler_shipped();
    ensure(&jojobot, "person:milhouse").await;
    work_with(
        &jojobot,
        "work:phi",
        &[("status", "waiting"), ("waiting_on", "person:milhouse")],
    )
    .await;
    work_with(&jojobot, "work:sigma", &[("status", "next")]).await;
    let body = ready_view(&jojobot, None).await;
    assert_eq!(listed(&body), ["work:sigma"], "{body}");
    let named = ready_view(&jojobot, Some("work:phi")).await;
    assert_eq!(named["objects"][0]["ready"], false, "{named}");
    assert_eq!(
        named["objects"][0]["blocked_by"],
        serde_json::json!([{"blocker": "waiting_on", "handle": "person:milhouse"}]),
        "{named}"
    );
}

/// **Work with no dependencies is ready**, and so is work with an empty list.
#[tokio::test]
async fn work_with_no_dependencies_is_listed() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:sigma", &[("status", "next")]).await;
    let body = ready_view(&jojobot, None).await;
    assert_eq!(listed(&body), ["work:sigma"], "{body}");
}

/// **An archived dependency blocks and is named as archived**, although it was
/// done when it was archived.
#[tokio::test]
async fn an_archived_dependency_blocks_and_is_named() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:sigma", &[("status", "done")]).await;
    work_with(
        &jojobot,
        "work:phi",
        &[("status", "next"), ("depends_on", "work:sigma")],
    )
    .await;
    assert_eq!(listed(&ready_view(&jojobot, None).await), ["work:phi"]);
    jojobot
        .call("archive_entity", json!({"handle": "work:sigma","reason": "no longer tracked","sid": writing_as(&jojobot)}))
        .await
        .expect("archive ok");
    let body = ready_view(&jojobot, None).await;
    assert!(listed(&body).is_empty(), "{body}");
    let named = ready_view(&jojobot, Some("work:phi")).await;
    assert_eq!(
        named["objects"][0]["blocked_by"],
        serde_json::json!([{"blocker": "dependency", "handle": "work:sigma", "why": "archived"}]),
        "{named}"
    );
}

/// **Finished work is not listed, and a read of it says it is finished.**
#[tokio::test]
async fn finished_work_is_not_ready() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:phi", &[("status", "done")]).await;
    let body = ready_view(&jojobot, None).await;
    assert!(listed(&body).is_empty(), "{body}");
    let named = ready_view(&jojobot, Some("work:phi")).await;
    assert_eq!(
        named["objects"][0]["blocked_by"],
        serde_json::json!([{"blocker": "finished"}]),
        "{named}"
    );
}

/// **Readiness is computed on the view's answer only.** An ordinary read of work
/// carries neither `ready` nor `blocked_by`, so no other read pays for it.
#[tokio::test]
async fn an_ordinary_read_of_work_carries_no_readiness() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:sigma", &[("status", "next")]).await;
    let body = recall_json(
        &jojobot,
        with_args(
            recall_args("work:sigma"),
            json!({"kind": "work","subject": null,"facts": null,"sid": writing_as(&jojobot)}),
        ),
    )
    .await;
    assert_eq!(listed(&body), ["work:sigma"], "{body}");
    let object = &body["objects"][0];
    assert!(object.get("ready").is_none(), "{body}");
    assert!(object.get("blocked_by").is_none(), "{body}");
    assert!(body["ready_left_out"].is_null(), "{body}");
}

/// **A piece of work naming hundreds of unfinished dependencies still answers
/// under the ceiling, and says how many blockers it left out.** The slugs are
/// long, so a count alone would not bound the object.
#[tokio::test]
async fn a_hostile_dependency_list_is_cut_to_a_room_and_the_rest_counted() {
    let jojobot = crate::harness::handler_shipped();
    let depends_on = hostile_dependencies(&jojobot, 60).await;
    work_with(
        &jojobot,
        "work:phi",
        &[("status", "next"), ("depends_on", &depends_on.join(", "))],
    )
    .await;
    let named = ready_view(&jojobot, Some("work:phi")).await;
    let object = &named["objects"][0];
    assert_eq!(object["ready"], false, "{named}");
    let shown = object["blocked_by"].as_array().expect("blockers").len();
    let left_out = object["blocked_by_left_out"]["count"]
        .as_u64()
        .expect("the rest is counted") as usize;
    assert!((1..60).contains(&shown), "{shown} of 60 shown");
    assert!(
        object["blocked_by"].to_string().len() <= crate::memory::ready::BLOCKED_BY_ROOM,
        "the blockers stay inside their room: {named}"
    );
    assert_eq!(shown + left_out, 60, "{named}");
    assert!(
        named.to_string().len() < jojobot_domain::text::ANSWER_CEILING,
        "the answer is {} characters",
        named.to_string().len()
    );
    // Paired: a short list is shown whole and says nothing was left out.
    work_with(
        &jojobot,
        "work:sigma",
        &[
            ("status", "next"),
            ("depends_on", &depends_on[..3].join(", ")),
        ],
    )
    .await;
    let short = ready_view(&jojobot, Some("work:sigma")).await;
    assert_eq!(
        short["objects"][0]["blocked_by"]
            .as_array()
            .expect("blockers")
            .len(),
        3,
        "{short}"
    );
    assert!(
        short["objects"][0]["blocked_by_left_out"].is_null(),
        "{short}"
    );
}

/// **A dependency finished by a status word the instance maps to done counts as
/// finished.** The same dependency, before the word is mapped, does not: the
/// negative comes first and the positive follows the mapping.
#[tokio::test]
async fn a_dependency_finished_by_a_mapped_status_word_does_not_block() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:sigma", &[("status", "shipped")]).await;
    work_with(
        &jojobot,
        "work:phi",
        &[("status", "next"), ("depends_on", "work:sigma")],
    )
    .await;
    let before = ready_view(&jojobot, Some("work:phi")).await;
    assert_eq!(before["objects"][0]["ready"], false, "{before}");
    let mapped = capture_ok(
        &jojobot,
        with_args(
            capture_args("topic:instance", "how this instance words its statuses"),
            json!({"provenance": "testimony","sets": {"status_word/shipped": "done"}}),
        ),
    )
    .await;
    assert_ne!(mapped["status"], "blocked", "{mapped}");
    let after = ready_view(&jojobot, None).await;
    assert_eq!(listed(&after), ["work:phi"], "{after}");
}

/// **A blocked answer keeps its first blocker when that entry alone is larger
/// than the blockers' room.** A thing that is not work holds any sentence in
/// `waiting_on`, and naming it asks the view about it. The pair holds a short
/// blocker first, so the oversized second one is left out and counted.
#[tokio::test]
async fn one_blocker_larger_than_the_room_is_still_named() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:sigma", &[("status", "next")]).await;
    let waits_on = "the signed form ".repeat(200).trim().to_string();
    assert!(waits_on.len() > crate::memory::ready::BLOCKED_BY_ROOM);
    thing_with(&jojobot, "tau", &[("waiting_on", &waits_on)]).await;
    thing_with(
        &jojobot,
        "phi",
        &[("depends_on", "work:sigma"), ("waiting_on", &waits_on)],
    )
    .await;

    let alone = ready_view(&jojobot, Some("thing:tau")).await;
    assert_eq!(
        alone["objects"][0]["blocked_by"],
        serde_json::json!([{"blocker": "waiting_on", "handle": waits_on}]),
        "{alone}"
    );
    assert!(
        alone["objects"][0]["blocked_by_left_out"].is_null(),
        "{alone}"
    );
    let behind = ready_view(&jojobot, Some("thing:phi")).await;
    assert_eq!(
        behind["objects"][0]["blocked_by"][0]["handle"], "work:sigma",
        "{behind}"
    );
    assert_eq!(
        behind["objects"][0]["blocked_by_left_out"]["count"], 1,
        "{behind}"
    );
    assert_eq!(
        behind["objects"][0]["blocked_by_left_out"]["held_in"],
        serde_json::json!(["waiting_on"]),
        "{behind}"
    );
}

/// A thing with its first fields, made through the surface.
async fn thing_with(jojobot: &Jojobot, slug: &str, sets: &[(&str, &str)]) {
    let made = jojobot
        .call(
            "add_entity",
            with_args(
                add_args("thing", slug, slug),
                json!({"sets": (sets.iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect::<std::collections::BTreeMap<_, _>>()),"sid": writing_as(jojobot)}),
            ),
        )
        .await
        .expect("add_entity call ok");
    let made = json_of(&made);
    assert_ne!(made["status"], "blocked", "{made}");
}

/// **The blockers' room comes out of the answer ceiling, not on top of it.** A
/// piece of work whose own row nearly fills the answer gets the blockers that
/// still fit, and the rest are counted; the same dependencies on a piece of work
/// with room are shown in the full blockers room. The first blocker is always
/// kept, because an object naming none would say it is ready.
#[tokio::test]
async fn the_blockers_share_the_ceiling_with_the_row_they_ride_on() {
    let jojobot = crate::harness::handler_shipped();
    let depends_on = hostile_dependencies(&jojobot, 40).await;
    let list = depends_on.join(", ");
    work_with(
        &jojobot,
        "work:phi",
        &[("status", "next"), ("depends_on", &list)],
    )
    .await;
    // Grow the row a piece at a time, as far as the write guard lets it go: one
    // write cannot, because the guard counts the record beside the row. The
    // row ends with less room under it than the blockers' own room.
    let mut grown = 0;
    for part in [1_500, 200, 20] {
        loop {
            let landed = json_of(
                &jojobot
                    .call("capture", with_args(capture_args("work:phi", "a part of the row"), json!({"sets": {(format!("part_{grown}")): "x".repeat(part)},"sid": writing_as(&jojobot)})))
                    .await
                    .expect("capture call ok"),
            );
            if landed["status"] == "blocked" {
                break;
            }
            grown += 1;
            assert!(grown < 80, "the write guard never stopped the row");
        }
    }
    assert!(grown >= 8, "only {grown} parts landed");
    work_with(
        &jojobot,
        "work:sigma",
        &[("status", "next"), ("depends_on", &list)],
    )
    .await;
    let tight = ready_view(&jojobot, Some("work:phi")).await;
    let roomy = ready_view(&jojobot, Some("work:sigma")).await;
    let shown_of = |body: &serde_json::Value| {
        body["objects"][0]["blocked_by"]
            .as_array()
            .expect("blockers")
            .len()
    };
    let left_of = |body: &serde_json::Value| {
        body["objects"][0]["blocked_by_left_out"]["count"]
            .as_u64()
            .unwrap_or(0) as usize
    };
    // The positive: with room, the blockers take the full room and the rest are counted.
    assert!(shown_of(&roomy) > 1, "{roomy}");
    assert_eq!(shown_of(&roomy) + left_of(&roomy), 40, "{roomy}");
    // The negative: beside a row that fills the answer, fewer blockers are shown,
    // at least one, none of the 40 are lost from the count, and the whole answer
    // is under the ceiling.
    assert!(
        (1..=shown_of(&roomy)).contains(&shown_of(&tight)),
        "tight {} of roomy {}",
        shown_of(&tight),
        shown_of(&roomy)
    );
    assert_eq!(shown_of(&tight) + left_of(&tight), 40, "{tight}");
    let served = crate::answer::served_len(&tight);
    assert!(
        served <= jojobot_domain::text::ANSWER_CEILING,
        "the answer is {served} characters as served ({} before null stripping)",
        tight.to_string().chars().count()
    );
}

/// **The ready view spends its window on ready work.** Forty finished pieces of
/// work, each carrying a long note, fill an answer by themselves; the one piece
/// of work that can be started sorts after all of them. It is on the first page
/// all the same, the work that cannot start is left out and counted, and the
/// answer holds nothing it would have to page to.
#[tokio::test]
async fn the_ready_view_spends_its_window_on_ready_work_only() {
    let jojobot = crate::harness::handler_shipped();
    let note = "x".repeat(1_000);
    for n in 0..40 {
        let slug = unlike_slug(n, Some('a'));
        work_with_slug(&jojobot, &slug, &[("status", "done"), ("notes", &note)]).await;
    }
    work_with(&jojobot, "work:phi", &[("status", "next")]).await;
    work_with(
        &jojobot,
        "work:sigma",
        &[("status", "next"), ("depends_on", "work:phi")],
    )
    .await;

    let body = ready_view(&jojobot, None).await;

    assert_eq!(listed(&body), ["work:phi"], "{body}");
    assert!(
        body["not_shown"].is_null(),
        "the window is spent on ready work, so nothing ready waits on a later page: {body}"
    );
    assert!(
        body["ready_left_out"]["count"].as_u64() >= Some(1),
        "and the work left out is still counted: {body}"
    );
}

/// **Paging through the ready view counts ready work.** Forty finished pieces of
/// work and forty ready ones, each with a long note, so the ready ones take
/// several pages. Following the offset the answer names serves every ready piece
/// once, in handle order, and no finished one.
#[tokio::test]
async fn paging_the_ready_view_walks_ready_work_only() {
    let jojobot = crate::harness::handler_shipped();
    let note = "x".repeat(1_000);
    let mut ready = Vec::new();
    for n in 0..40 {
        let done = unlike_slug(n, Some('a'));
        work_with_slug(&jojobot, &done, &[("status", "done"), ("notes", &note)]).await;
        let open = unlike_slug(n + 1_000, Some('b'));
        work_with_slug(&jojobot, &open, &[("status", "next"), ("notes", &note)]).await;
        ready.push(format!("work:{open}"));
    }
    ready.sort();

    let mut served: Vec<String> = Vec::new();
    let mut next = Some(0_u64);
    let mut pages = 0;
    while let Some(offset) = next {
        pages += 1;
        assert!(pages < 20, "the pages never ended: served {}", served.len());
        let part = recall_json(
            &jojobot,
            with_args(recall_args("work:phi"), json!({"view": "ready","subject": null,"offset": offset as u32,"facts": null,"sid": writing_as(&jojobot)})),
        )
        .await;
        let objects = listed(&part);
        assert!(!objects.is_empty(), "page at {offset} was empty: {part}");
        served.extend(objects);
        next = part["not_shown"]["offset"].as_u64();
    }

    assert!(
        pages > 1,
        "the ready work fits one page; the case proves nothing"
    );
    assert_eq!(
        served, ready,
        "every ready piece once, in handle order, none finished"
    );
}

/// **One call answers a whole plan.** Under one project: a piece of work that
/// can start, one under way with nothing in its way, two that wait on unfinished work, one that waits on a person, and
/// one that is finished. The answer lists the five unfinished, each with
/// whether it is ready and, when it is not, what stops it; the finished one is
/// left out and counted.
#[tokio::test]
async fn the_plan_view_answers_a_whole_plan_in_one_call() {
    let jojobot = crate::harness::handler_shipped();
    crate::memory::testing::ensure(&jojobot, "project:atlas").await;
    crate::memory::testing::ensure(&jojobot, "person:kenny").await;
    work_under(&jojobot, "sigma", "project:atlas", &[("status", "next")]).await;
    work_under(
        &jojobot,
        "tau",
        "project:atlas",
        &[("status", "next"), ("depends_on", "work:sigma")],
    )
    .await;
    work_under(
        &jojobot,
        "kappa",
        "project:atlas",
        &[("status", "next"), ("depends_on", "work:tau")],
    )
    .await;
    work_under(
        &jojobot,
        "theta",
        "project:atlas",
        &[("status", "waiting"), ("waiting_on", "person:kenny")],
    )
    .await;
    work_under(&jojobot, "delta", "project:atlas", &[("status", "now")]).await;
    work_under(&jojobot, "omega", "project:atlas", &[("status", "done")]).await;

    let body = recall_json(
        &jojobot,
        with_args(recall_args("work:kappa"), json!({"view": "plan","parent": "project:atlas","subject": null,"facts": null,"sid": writing_as(&jojobot)})),
    )
    .await;

    assert_eq!(
        listed(&body),
        [
            "work:delta",
            "work:kappa",
            "work:sigma",
            "work:tau",
            "work:theta"
        ],
        "{body}"
    );
    let object = |handle: &str| listed_object(&body, handle).clone();
    for ready in ["work:sigma", "work:delta"] {
        assert_eq!(object(ready)["ready"], true, "{ready}: {body}");
        assert!(object(ready).get("blocked_by").is_none(), "{ready}: {body}");
    }
    let blocked = |handle: &str| object(handle)["blocked_by"].clone();
    for (handle, why) in [
        (
            "work:tau",
            serde_json::json!([{"blocker": "dependency", "handle": "work:sigma", "why": "unfinished"}]),
        ),
        (
            "work:kappa",
            serde_json::json!([{"blocker": "dependency", "handle": "work:tau", "why": "unfinished"}]),
        ),
        (
            "work:theta",
            serde_json::json!([{"blocker": "waiting_on", "handle": "person:kenny"}]),
        ),
    ] {
        assert_eq!(object(handle)["ready"], false, "{handle}: {body}");
        assert_eq!(blocked(handle), why, "{handle}: {body}");
    }
    assert_eq!(
        body["ready_left_out"]["count"], 1,
        "the finished piece is left out and counted: {body}"
    );
}

/// **The plan's note is true of a piece of work named by subject.** A finished
/// piece the call names comes back whatever its state, with `ready: false` and the
/// blocker that says it is finished, and the note says that a named piece is the
/// exception to "not finished".
#[tokio::test]
async fn the_plan_note_is_true_of_a_finished_piece_named_by_subject() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:omega", &[("status", "done")]).await;

    let body = recall_json(
        &jojobot,
        with_args(recall_args("work:omega"), json!({"view": "plan","subject": "work:omega","facts": null,"sid": writing_as(&jojobot)})),
    )
    .await;

    assert_eq!(listed(&body), ["work:omega"], "{body}");
    assert_eq!(body["objects"][0]["ready"], false, "{body}");
    assert_eq!(
        body["objects"][0]["blocked_by"],
        serde_json::json!([{"blocker": "finished"}]),
        "{body}"
    );
    let note = body["ready_note"]
        .as_str()
        .expect("the plan carries its note");
    assert!(
        note.contains("subject"),
        "the note must say a piece named with subject is the exception: {note}"
    );
}

/// **A record's address is no subject for the ready view, and through
/// `history_record` it selects nothing.** The address of a record on a piece of
/// work in `subject` is refused as no handle, as in every recall, and answers
/// for nothing. The address of a record on anything else in `subject` is
/// refused as its thing is. With the view and `history_record` alone the view's
/// own kind has already narrowed the call, so the address fills no subject and
/// the answer is the list of ready work, the same whichever thing the address
/// belongs to. The addresses are the ones captures answered with.
#[tokio::test]
async fn a_record_address_is_no_subject_for_the_ready_view_and_selects_nothing_beside_it() {
    let jojobot = crate::harness::handler_shipped();
    crate::memory::testing::ensure(&jojobot, "person:kenny").await;
    work_with(&jojobot, "work:sigma", &[("status", "next")]).await;
    work_with(
        &jojobot,
        "work:phi",
        &[("status", "next"), ("depends_on", "work:sigma")],
    )
    .await;
    let on_work = capture_ok(&jojobot, capture_args("work:phi", "a note on the work")).await;
    let on_person = capture_ok(&jojobot, capture_args("person:kenny", "a note on a person")).await;
    let work_address = on_work["address"].as_str().expect("an address").to_string();
    let person_address = on_person["address"]
        .as_str()
        .expect("an address")
        .to_string();
    assert!(work_address.starts_with("work:phi#"), "{on_work}");
    assert!(person_address.starts_with("person:kenny#"), "{on_person}");

    // As a subject: neither address answers,
    let work_subject = ready_view(&jojobot, Some(&work_address)).await;
    assert_eq!(work_subject["status"], "blocked", "{work_subject}");
    assert_eq!(work_subject["fix_by"], "change", "{work_subject}");
    assert!(work_subject.get("objects").is_none(), "{work_subject}");
    let person_subject = ready_view(&jojobot, Some(&person_address)).await;
    assert_eq!(person_subject["status"], "blocked", "{person_subject}");
    assert_eq!(person_subject["fix_by"], "change", "{person_subject}");

    // Through history_record alone: the same ready list for either address,
    // and the positive beside it, that the view does list ready work.
    for address in [&work_address, &person_address] {
        let listed_by_address = recall_json(
            &jojobot,
            with_args(recall_args("work:phi"), json!({"view": "ready","history_record": address.clone(),"subject": null,"facts": null,"sid": writing_as(&jojobot)})),
        )
        .await;
        assert_eq!(
            listed(&listed_by_address),
            ["work:sigma"],
            "{address}: {listed_by_address}"
        );
    }
}

/// **A recall by `needed_by` finds every thing that is needed.** The key is worked
/// out from the `depends_on` of other work and no write holds it, so the choice by
/// key has to work it out too: for the key, for one value of it and for its absence.
#[tokio::test]
async fn a_recall_by_needed_by_finds_every_needed_piece_of_work() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:sigma", &[("status", "next")]).await;
    work_with(&jojobot, "work:tau", &[("status", "next")]).await;
    work_with(&jojobot, "work:phi", &[("depends_on", "work:sigma")]).await;
    work_with(&jojobot, "work:omega", &[("depends_on", "work:tau")]).await;
    let of_work = async |narrowing: serde_json::Value| {
        let args = with_args(
            json!({"sid": writing_as(&jojobot), "kind": "work"}),
            narrowing,
        );
        listed(&recall_json(&jojobot, args).await)
    };

    assert_eq!(
        of_work(json!({"fields": [{"key": "needed_by"}]})).await,
        ["work:sigma", "work:tau"]
    );
    assert_eq!(
        of_work(json!({"fields": [{"key": "needed_by", "value": "work:phi"}]})).await,
        ["work:sigma"]
    );
    assert_eq!(
        of_work(json!({"where": "needed_by"})).await,
        ["work:sigma", "work:tau"]
    );
    assert_eq!(
        of_work(json!({"where": "!needed_by"})).await,
        ["work:omega", "work:phi"]
    );
}
