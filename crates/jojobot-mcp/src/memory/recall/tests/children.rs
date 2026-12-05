//! A one-subject recall says whether the thing is a parent, and names the call that
//! lists its children.

use super::*;

// ---------------------------------------------------------------------------
// A one-subject recall says whether the thing is a parent.
// ---------------------------------------------------------------------------

/// A project with three live children and one archived, through the surface.
async fn project_with_children(jojobot: &Jojobot) {
    crate::memory::testing::ensure(jojobot, "project:atlas").await;
    for slug in ["sigma", "tau", "kappa", "omega"] {
        child_work(jojobot, slug, "project:atlas").await;
    }
    jojobot
        .archive_entity(Parameters(ArchiveEntityArgs {
            request_id: None,
            handle: "work:omega".into(),
            reason: "no longer part of the plan".into(),
            restore: None,
            sid: Some(writing_as(jojobot)),
        }))
        .await
        .expect("archive ok");
}

/// **A parent says it is one.** Recall of a project that three pieces of work
/// sit under, and a fourth that was archived, carries the count of the live
/// ones, the archived one counted apart, and the call that lists them.
#[tokio::test]
async fn a_one_subject_recall_of_a_parent_counts_its_children_and_names_the_call() {
    let jojobot = crate::harness::handler_shipped();
    project_with_children(&jojobot).await;

    let body = recall_subject(&jojobot, "project:atlas").await;

    let children = &body["objects"][0]["children"];
    assert_eq!(children["count"], 3, "{body}");
    assert_eq!(children["archived"], 1, "{body}");
    let call = children["how_to_list"]
        .as_str()
        .expect("the call that lists them");
    assert!(
        call.contains("parent") && call.contains("project:atlas"),
        "the answer names the parent call: {call}"
    );
}

/// **The call the count names returns those children.** The three live ones are
/// listed, and the archived one is left out and counted.
#[tokio::test]
async fn the_parent_call_a_children_count_names_lists_those_children() {
    let jojobot = crate::harness::handler_shipped();
    project_with_children(&jojobot).await;

    let body = recall_json(
        &jojobot,
        RecallArgs {
            parent: Some("project:atlas".into()),
            subject: None,
            facts: None,
            sid: Some(writing_as(&jojobot)),
            ..recall_args("project:atlas")
        },
    )
    .await;

    assert_eq!(
        listed(&body),
        ["work:kappa", "work:sigma", "work:tau"],
        "{body}"
    );
    assert_eq!(body["archived_excluded"], 1, "{body}");
}

/// **A leaf carries no children.** A piece of work nothing sits under has no
/// `children` field, rather than a field that says zero.
#[tokio::test]
async fn a_one_subject_recall_of_a_leaf_carries_no_children() {
    let jojobot = crate::harness::handler_shipped();
    project_with_children(&jojobot).await;

    let body = recall_subject(&jojobot, "work:sigma").await;

    assert!(body["objects"][0].get("children").is_none(), "{body}");
    assert_eq!(body["objects"][0]["id"], "work:sigma", "{body}");
}

/// **Only the subject says it is a parent.** A walk from a leaf that reaches the
/// project carries no child count on the project it reached.
#[tokio::test]
async fn a_thing_reached_by_a_walk_does_not_carry_a_child_count() {
    let jojobot = crate::harness::handler_shipped();
    project_with_children(&jojobot).await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            shape: Some("connection".into()),
            object: Some("project:atlas".into()),
            ..capture_args("work:sigma", "work connects to its project")
        },
    )
    .await;

    let body = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("work:sigma".into()),
            follow: Some(FollowArgs {
                shape: Some("connection".into()),
                relation: None,
                direction: None,
                depth: Some(1),
                keeping: None,
                fits_type: None,
            }),
            facts: None,
            sid: Some(writing_as(&jojobot)),
            ..recall_args("work:sigma")
        },
    )
    .await;

    let roots = body["objects"].as_array().expect("the root is returned");
    assert_eq!(roots.len(), 1, "{body}");
    assert_eq!(roots[0]["id"], "work:sigma", "{body}");
    assert!(roots[0].get("children").is_none(), "{body}");
    let connected = roots[0]["connected"]
        .as_array()
        .expect("the parent is reached");
    assert_eq!(connected.len(), 1, "{body}");
    assert_eq!(connected[0]["id"], "project:atlas", "{body}");
    assert!(connected[0].get("children").is_none(), "{body}");
}

/// **A child folded into another thing is neither counted nor listed under its
/// old parent, and a live sibling is both.** The count in a one-subject recall,
/// the children reader behind the parent listing, and the parent listing itself
/// agree about who is whose.
#[tokio::test]
async fn a_folded_child_is_neither_counted_nor_listed_and_a_live_sibling_is_both() {
    let jojobot = crate::harness::handler_shipped();
    project_with_children(&jojobot).await;
    let landed = json_of(
        &jojobot
            .merge_entities(Parameters(crate::memory::merge_entities::MergeArgs {
                request_id: None,
                duplicate: "work:tau".into(),
                survivor: "work:sigma".into(),
                reason: None,
                recorded_at: None,
                sid: Some(writing_as(&jojobot)),
            }))
            .await
            .expect("merge ok"),
    );
    assert_eq!(landed["merged"], "work:tau", "{landed}");

    let counted = recall_subject(&jojobot, "project:atlas").await;
    assert_eq!(counted["objects"][0]["children"]["count"], 2, "{counted}");

    let read = jojobot
        .reads
        .children(&EntityId("project:atlas".into()))
        .await
        .expect("children ok");
    let read: Vec<&str> = read.iter().map(EntityId::as_str).collect();
    assert_eq!(
        read,
        ["work:kappa", "work:omega", "work:sigma"],
        "the reader lists the live sibling and the archived one, and not the folded child"
    );

    let listed_under = recall_json(
        &jojobot,
        RecallArgs {
            parent: Some("project:atlas".into()),
            subject: None,
            facts: None,
            sid: Some(writing_as(&jojobot)),
            ..recall_args("project:atlas")
        },
    )
    .await;
    assert_eq!(
        listed(&listed_under),
        ["work:kappa", "work:sigma"],
        "{listed_under}"
    );
}
