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

/// **A section comes back with its own keys and none that jojobot wrote on its record**: the reason
/// it was archived for, and the day its document falls due.
#[tokio::test]
async fn a_section_that_jojobot_wrote_keys_on_is_restored() {
    let jojobot = handler();
    put_ok(&jojobot, "document:alpha", "# One\n\nfirst\n").await;
    let one = address_of(&jojobot, "document:alpha", "# One").await;
    let edit = async |change| {
        let args = with_args(update_args(&one), change);
        jojobot.call("update_fact", args).await.expect("an edit");
    };
    edit(json!({"sets": {"runs_out": "2027-03-01"}})).await;
    let then = jiff::Timestamp::now().to_string();
    edit(json!({"status": "archived", "details": "gone"})).await;
    let held = records(&jojobot, "document:alpha").await;
    let wrote = |held: &serde_json::Value| {
        let holds = |key| !held["fields"][key].is_null() || !held["sets"][key].is_null();
        ["archive_reason", "due_on"].map(holds)
    };
    assert_eq!(wrote(&held[0]), [true, true], "{held:?}");

    let back = json!({"document": "document:alpha", "restore_to": then, "sid": TEST_SID});
    let done = json_of(&put(&jojobot, back).await);

    let copy = &done["restored"]["recreated"][0]["to"];
    let held = records(&jojobot, "document:alpha").await;
    let copy = held.iter().find(|held| held["address"] == *copy);
    let copy = copy.unwrap_or_else(|| panic!("the section comes back: {done}"));
    assert_eq!(copy["status"], "active", "{copy}");
    assert_eq!(copy["fields"]["runs_out"], "2027-03-01", "{copy}");
    assert_eq!(wrote(copy), [false, false], "{copy}");
}

/// **A section that holds a key no caller may write is restored, whichever key it is**, and the copy
/// holds the key again unless jojobot alone writes it. The keys come from the table of writers, so
/// one added later is asked here too. No write puts the last four on a section.
#[tokio::test]
async fn a_section_that_holds_any_known_key_is_restored() {
    use jojobot_domain::memory::{
        EntityId, MERGED_FROM, RETRACTS, Writer, kinds, owned, readiness, writer_of,
    };
    let accounts = [RETRACTS, MERGED_FROM];
    let nowhere = [owned::OVERLAY_NAME, owned::OVERLAY_ALIASES];
    let known = kinds::every_row().map(|row| row.key);
    let known = known.chain([readiness::NEEDED_BY]);
    let known: std::collections::BTreeSet<_> = known.chain(accounts).chain(nowhere).collect();
    let document = "document:alpha";
    let mut wrong = Vec::new();
    for key in known {
        let world = Served::plain();
        let jojobot = handler_on(&world);
        ensure(&jojobot, "bot:gamma").await;
        put_ok(&jojobot, document, "# One\n\nfirst\n").await;
        let value = match writer_of(key) {
            Some(Writer::Due) => "2027-03-01",
            Some(Writer::Ceiling(_)) => "3",
            _ => "bot:gamma",
        };

        let subject = EntityId(document.to_string());
        let day = jiff::civil::date(2026, 1, 1);
        let mut said = jojobot_domain::testing::build_new_fact(subject.clone(), "# Two", day);
        let one = world.reads.scan_entity(&subject).expect("the document");
        said.fields = one.facts[0].fields.clone();
        said.fields.insert("order".into(), "x".into());
        said.fields.insert(key.into(), value.into());
        let planted = match world.writes.capture(said).await {
            Ok(planted) => planted,
            Err(_) if accounts.contains(&key) || nowhere.contains(&key) => continue,
            Err(refused) => {
                wrong.push(format!("{key} is not on the section: {refused}"));
                continue;
            }
        };
        let two = planted.written().expect("the section stands").address();
        let two = two.to_string();
        let then = jiff::Timestamp::now().to_string();
        let gone = with_args(
            update_args(&two),
            json!({"status": "archived", "details": "gone"}),
        );
        jojobot.call("update_fact", gone).await.expect("archived");

        let back = json!({"document": document, "restore_to": then, "sid": TEST_SID});
        let done = json_of(&put(&jojobot, back).await);
        let landed = &done["restored"]["recreated"][0];
        let held = records(&jojobot, document).await;
        let copy = held.iter().find(|held| held["address"] == landed["to"]);
        let ours = matches!(writer_of(key), Some(Writer::Jojobot | Writer::Due));
        let holds = copy.map(|copy| copy["fields"][key] == *value);
        if landed["from"] != *two || holds != Some(!ours) {
            wrong.push(format!("{key}: {copy:?} {done}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
