use super::*;

use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};

/// **A call naming no kind judges each object by its own kind's type, and counts what a
/// kind without a licence left out.** The world declares a date for `due` on the type of
/// `place` and on no other kind. A call that names no kind and asks `due < 2026-10-15`
/// matches the place and leaves the person out, and says so by kind with the
/// declaration that would keep it. **Paired with the licensed half in the same answer**:
/// the place is listed beside the count, so a count that dropped the match would fail.
///
/// A caller cannot declare a type named for a kind (a shipped type is closed to callers),
/// so the world is declared as the build declares it.
#[tokio::test]
async fn a_call_naming_no_kind_counts_what_a_kind_without_a_licence_left_out() {
    let jojobot = crate::harness::handler_declaring(&[DeclaredType::new(
        "place",
        vec![Field::new("due", ValueType::Date)],
    )]);
    let sid = writing_as(&jojobot);
    for handle in ["place:daredevil-gorge", "person:milhouse"] {
        ensure(&jojobot, handle).await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                sid: Some(sid.clone()),
                sets: Some([("due".to_string(), "2026-10-01".to_string())].into()),
                ..capture_args(handle, "due long ago")
            },
        )
        .await;
    }

    let answer = recall_json(
        &jojobot,
        RecallArgs {
            sid: Some(sid.clone()),
            expression: Some("due < 2026-10-15".into()),
            ..Default::default()
        },
    )
    .await;

    let place = listed_object(&answer, "place:daredevil-gorge");
    assert_eq!(place["fields"]["due"], "2026-10-01", "{answer}");
    let left_out = &answer["left_out_unlicensed"];
    assert_eq!(left_out[0]["kind"], "person", "{answer}");
    assert_eq!(left_out[0]["count"], 1, "{answer}");
    assert!(
        left_out[0]["because"]
            .as_str()
            .is_some_and(|because| because.contains("declare_type")),
        "the count names the declaration that would keep it: {answer}"
    );
}

/// **A walk's `keeping` counts what a kind without a licence dropped, as a `where` does.**
/// The things that name `person:milhouse` as their owner are reached inbound; the one whose
/// kind licenses a date on `due` is kept, and the one whose kind does not is left out and
/// counted by kind. Paired in the same answer, so a walk that dropped both would fail.
#[tokio::test]
async fn a_walks_keeping_counts_what_a_kind_without_a_licence_dropped() {
    let jojobot = crate::harness::handler_declaring(&[DeclaredType::new(
        "place",
        vec![Field::new("due", ValueType::Date)],
    )]);
    let sid = writing_as(&jojobot);
    ensure(&jojobot, "person:milhouse").await;
    for handle in ["place:daredevil-gorge", "thing:sweep-the-porch"] {
        ensure(&jojobot, handle).await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                sid: Some(sid.clone()),
                sets: Some(
                    [
                        ("due".to_string(), "2026-10-01".to_string()),
                        ("owner".to_string(), "person:milhouse".to_string()),
                    ]
                    .into(),
                ),
                ..capture_args(handle, "owned, due long ago")
            },
        )
        .await;
    }

    let walked = recall_json(
        &jojobot,
        RecallArgs {
            sid: Some(sid.clone()),
            subject: Some("person:milhouse".into()),
            follow: Some(FollowArgs {
                shape: None,
                relation: None,
                direction: Some("in".into()),
                depth: None,
                keeping: Some(Keeping::Expression("due < 2026-10-15".into())),
                fits_type: None,
            }),
            ..of_nothing()
        },
    )
    .await;

    let kept = walked.to_string();
    assert!(kept.contains("place:daredevil-gorge"), "{walked}");
    assert!(
        !kept.contains("\"id\":\"thing:sweep-the-porch\""),
        "{walked}"
    );
    let left_out = &walked["left_out_unlicensed"];
    assert_eq!(left_out[0]["kind"], "thing", "{walked}");
    assert_eq!(left_out[0]["count"], 1, "{walked}");
}
