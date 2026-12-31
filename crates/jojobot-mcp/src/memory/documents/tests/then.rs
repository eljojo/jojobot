//! What a document read at an earlier moment takes from that moment and what it takes from
//! today, and what an offset past the last section answers.

use super::*;

#[tokio::test]
async fn a_read_as_of_an_earlier_moment_gives_that_text_under_todays_name_and_one_liner() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    put_ok(&jojobot, "document:alpha", "# One\n\nfirst\n").await;
    capture_ok(
        &jojobot,
        with_args(
            capture_args("document:alpha", "says what it is"),
            json!({"sets": {"one_liner": "notes about the green gate"},"sid": sid}),
        ),
    )
    .await;
    let then = jiff::Timestamp::now().to_string();
    let one = address_of(&jojobot, "document:alpha", "# One").await;
    let added = json_of(
        &put(
            &jojobot,
            json!({"document": "document:alpha","markdown": "# Two\n\nsecond\n","after": one,"sid": sid}),
        )
        .await,
    );
    assert_ne!(added["status"], "blocked", "{added}");
    capture_ok(
        &jojobot,
        with_args(
            capture_args("document:alpha", "says what it is now"),
            json!({"sets": {"one_liner": "notes about the blue gate"},"sid": sid}),
        ),
    )
    .await;
    let renamed = json_of(
        &jojobot
            .call(
                "update_entity",
                json!({"handle": "document:alpha","name": "Sigma","sid": sid}),
            )
            .await
            .expect("update_entity answers"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");

    let read = json_of(
        &jojobot
            .call(
                "read_document",
                json!({"document": "document:alpha","as_of": then,"sid": sid}),
            )
            .await
            .expect("read_document answers"),
    );
    assert_eq!(read["markdown"], "# One\n\nfirst\n", "{read}");
    assert_eq!(read["name"], "Sigma", "{read}");
    assert_eq!(
        read["fields"]["one_liner"], "notes about the blue gate",
        "{read}"
    );
}

#[tokio::test]
async fn an_offset_past_the_last_section_is_clamped_and_the_clamped_number_is_named() {
    let jojobot = handler();
    put_ok(
        &jojobot,
        "document:alpha",
        "# One\n\nfirst\n\n# Two\n\nsecond\n",
    )
    .await;

    let past = read_part(&jojobot, "document:alpha", Some(99)).await;
    assert_eq!(past["sections"], 2, "{past}");
    assert_eq!(past["offset"], 2, "{past}");
    assert_eq!(past["markdown"], "", "{past}");
}

/// **A section that was archived with a reason comes back**, and its new record does not carry the
/// reason.
#[tokio::test]
async fn a_section_archived_with_a_reason_is_restored() {
    let jojobot = handler();
    put_ok(&jojobot, "document:alpha", "# One\n\nfirst\n").await;
    let one = address_of(&jojobot, "document:alpha", "# One").await;
    let then = jiff::Timestamp::now().to_string();
    let change = json!({"status": "archived", "details": "gone"});
    let archive = with_args(update_args(&one), change);
    jojobot
        .call("update_fact", archive)
        .await
        .expect("archived");

    let back = json!({"document": "document:alpha", "restore_to": then, "sid": TEST_SID});
    let done = json_of(&put(&jojobot, back).await);

    let copy = &done["restored"]["recreated"][0]["to"];
    let held = records(&jojobot, "document:alpha").await;
    let copy = held.iter().find(|held| held["address"] == *copy);
    let copy = copy.unwrap_or_else(|| panic!("the section comes back: {done}"));
    assert_eq!(copy["status"], "active", "{copy}");
    assert!(copy["fields"].get("archive_reason").is_none(), "{copy}");
}
