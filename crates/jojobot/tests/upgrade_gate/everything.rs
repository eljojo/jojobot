//! **The upgrade keeps everything saved and reads it the same.** The recorder asked the last
//! deployed build for everything in a store. This build starts on that store and is asked
//! the same.
use super::super::*;
use crate::{same_everything, upgrade_sweep};
use std::io::Write;

/// What the last deployed build served, as the recorder kept it.
fn recorded() -> (serde_json::Value, upgrade_sweep::Answers) {
    let path = std::path::PathBuf::from(fixture_dir()).join("everything.json");
    let recorded: serde_json::Value = serde_json::from_slice(
        &std::fs::read(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display())),
    )
    .expect("the recorded answers are JSON");
    let answers = serde_json::from_value(recorded["answers"].clone()).expect("the answers by key");
    (recorded, answers)
}

/// **The comparison sees a loss in what was really recorded.** It takes the recorded
/// answers, removes one claim, changes one field and drops one message, one at a time.
/// Each is one difference that names what was damaged.
#[test]
fn a_loss_in_the_recorded_answers_is_a_difference() {
    let (_, old) = recorded();
    assert!(same_everything::differences(&old, &old).is_empty());
    let first = |prefix: &str| {
        old.keys()
            .find(|key| key.starts_with(prefix))
            .unwrap_or_else(|| panic!("the recording holds no {prefix}"))
            .clone()
    };
    let (claim, message) = (first("claim/"), first("message/"));
    let (thing, field) = old
        .iter()
        .filter(|(key, _)| key.starts_with("thing/") && !key.starts_with("thing/bot:"))
        .find_map(|(key, held)| {
            let field = held["fields"].as_object()?.keys().next()?;
            Some((key.clone(), field.clone()))
        })
        .expect("a recorded thing holds a field");

    let mut without_the_claim = old.clone();
    without_the_claim.remove(&claim);
    let mut with_a_changed_field = old.clone();
    with_a_changed_field.get_mut(&thing).expect("the thing")["fields"][&field] = "changed".into();
    let mut without_the_message = old.clone();
    without_the_message.remove(&message);
    for (damaged, new) in [
        (claim, without_the_claim),
        (thing, with_a_changed_field),
        (message, without_the_message),
    ] {
        let found = same_everything::differences(&old, &new);
        assert_eq!(found.len(), 1, "{damaged}: {found:?}");
        assert!(found[0].contains(&damaged), "{damaged}: {found:?}");
    }
}

/// **Each allowance stops at its cause.** On the recorded answers, a new release note with
/// what it brings is no difference. One step past any of those is one.
#[test]
fn each_allowance_on_the_recorded_answers_has_a_limit() {
    use serde_json::{Value, json};

    let (_, mut old) = recorded();
    // A record claim, its history and its bot.
    let (claim, told) = old
        .iter()
        .filter(|(key, _)| key.starts_with("claim/bot:"))
        .find_map(|(key, claim)| {
            let told = claim["sets"]["release_notes_told"].as_str()?;
            Some((key.clone(), told.to_string()))
        })
        .expect("the recording holds a release-note record");
    let record = claim.replacen("claim/", "claim-history/", 1);
    let bot = claim.replacen("claim/", "thing/", 1);
    let bot = bot.split('#').next().expect("a bot").to_string();
    // The record as the old build held it, without one note that this build ships.
    let shipped = same_everything::shipped_notes();
    let listed: Vec<_> = told.split(',').map(str::trim).collect();
    let new_note = *listed
        .iter()
        .find(|id| shipped.contains(**id))
        .expect("the record lists a note that this build ships");
    let told_before = listed
        .iter()
        .copied()
        .filter(|id| *id != new_note)
        .collect::<Vec<_>>()
        .join(", ");
    old.get_mut(&claim).expect("the record claim")["sets"]["release_notes_told"] =
        told_before.clone().into();
    let told_more = format!("{told_before}, {new_note}");
    let large = old
        .iter()
        .find(|(_, answer)| answer["over_budget"].is_u64())
        .map(|(key, _)| key.clone())
        .expect("the recording holds an answer past the ceiling");
    let plain = old
        .keys()
        .find(|key| key.starts_with("claim-history/") && **key != record)
        .expect("the recording holds a second claim history")
        .clone();
    // What the new release note brings.
    let mut allowed = old.clone();
    allowed.insert(
        "message/note".into(),
        json!({"sender": "jojobot", "mailbox": "alpha"}),
    );
    allowed.insert("message-history/note".into(), json!({}));
    let bar = json!({"mail_waiting": 1});
    allowed.get_mut(&plain).expect("a history")["status_bar"] = bar.clone();
    let over = old[&large]["over_budget"].as_u64().expect("a size");
    let grown = allowed.get_mut(&large).expect("a large answer");
    grown["status_bar"] = bar;
    grown["over_budget"] = (over + 32).into();
    let history =
        &mut allowed.get_mut(&record).expect("the record")["objects"][0]["record_history"];
    let count = history["writes"].as_array().expect("its writes").len();
    let mut again = history["writes"][count - 1].clone();
    again["nth"] = (count + 1).into();
    again["written_at"] = "later".into();
    again.as_object_mut().expect("a write").remove("run");
    history["writes"]
        .as_array_mut()
        .expect("its writes")
        .push(again);
    for total in ["count", "shown"] {
        if history[total].is_u64() {
            history[total] = (count + 1).into();
        }
    }
    let held = allowed.get_mut(&claim).expect("the record claim");
    let revisions = held["revision_count"].as_u64().unwrap_or(1);
    held["sets"]["release_notes_told"] = told_more.clone().into();
    held["revised"] = true.into();
    held["revision_count"] = (revisions + 1).into();
    allowed.get_mut(&bot).expect("the bot")["as_of"] = "later".into();
    let found = same_everything::differences(&old, &allowed);
    assert!(found.is_empty(), "{found:?}");

    let past = |key: &str, change: &dyn Fn(&mut Value)| {
        let mut new = allowed.clone();
        change(new.get_mut(key).expect("an answer"));
        let found = same_everything::differences(&old, &new);
        assert_eq!(found.len(), 1, "{key}: {found:?}");
        assert!(found[0].contains(key), "{found:?}");
    };
    // One more waiting message than the release posted, and another notice beside it.
    past(&plain, &|answer| {
        answer["status_bar"]["mail_waiting"] = 2.into()
    });
    past(&plain, &|answer| {
        answer["status_bar"]["charter_changed"] = "x".into()
    });
    // One byte more than the notice takes.
    past(&large, &|answer| answer["over_budget"] = (over + 33).into());
    // A second write of the record, and other words.
    past(&record, &|answer| {
        let writes = &mut answer["objects"][0]["record_history"]["writes"];
        let last = writes[count].clone();
        writes.as_array_mut().expect("its writes").push(last);
    });
    past(&record, &|answer| {
        answer["objects"][0]["record_history"]["writes"][count]["content"] = "other".into();
    });
    // The record claim with other words, and with two more notes.
    past(&claim, &|answer| answer["content"] = "other".into());
    past(&claim, &|answer| {
        answer["sets"]["release_notes_told"] = format!("{told_more}, another").into();
    });
    // A ledger on the bot, which no read of a bot serves, and another field.
    past(&bot, &|answer| {
        answer["fields"]["release_notes_told"] = told_more.clone().into()
    });
    past(&bot, &|answer| answer["fields"]["gamma"] = "other".into());
    // A second note in one box, and a claim on a thing that only names the ledger.
    let extra = |key: &str, value: Value| {
        let mut new = allowed.clone();
        new.insert(key.into(), value);
        let found = same_everything::differences(&old, &new);
        assert_eq!(found.len(), 1, "{key}: {found:?}");
        assert!(found[0].contains(key), "{found:?}");
    };
    extra(
        "message/second",
        json!({"sender": "jojobot", "mailbox": "alpha"}),
    );
    extra(
        "claim/thing:alpha#f99",
        json!({"sets": {"release_notes_told": "1"}}),
    );
    // A second record for a bot that holds one.
    extra(
        &format!("{claim}9"),
        json!({"sets": {"release_notes_told": "1"}}),
    );
    // A new message from anyone but jojobot.
    let mut new = allowed.clone();
    new.insert(
        "message/other".into(),
        json!({"sender": "bot:alpha", "mailbox": "alpha"}),
    );
    let found = same_everything::differences(&old, &new);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("message/other"), "{found:?}");
    // The bot's day moved with no write of its record to cause it.
    let mut new = old.clone();
    new.get_mut(&bot).expect("the bot")["as_of"] = "later".into();
    let found = same_everything::differences(&old, &new);
    assert_eq!(found.len(), 1, "{found:?}");
    // The notice with no new release note to cause it.
    let mut new = old.clone();
    new.get_mut(&plain).expect("a history")["status_bar"] = json!({"mail_waiting": 1});
    let found = same_everything::differences(&old, &new);
    assert_eq!(found.len(), 1, "{found:?}");
}

/// **It is also the first start after the upgrade.** The store keeps the snapshot that the
/// deployed build left. This build loads it, or says once that the State's shape changed and
/// replays the log. The start after it loads the snapshot that this build saved. The case
/// writes what the first start cost: the batches it replayed, its time and the server's peak
/// memory.
#[tokio::test]
async fn everything_the_last_deployed_build_served_reads_the_same() {
    let directory = std::path::PathBuf::from(fixture_dir());
    let (recorded, old) = recorded();
    for form in same_everything::FORMS {
        assert!(
            old.keys().any(|key| key.starts_with(form)),
            "the recording holds no {form}, so nothing is proven about it"
        );
    }
    let seeds: std::collections::BTreeSet<String> =
        serde_json::from_value(recorded["seeds"].clone()).expect("the seed handles");
    let today = recorded["today"].as_str().expect("the recorded day");
    let git_ref = std::fs::read_to_string(directory.join("ref.txt")).expect("the recorded ref");

    let (scratch, port) =
        upgrade_sweep::restore(&directory.join("everything_dump.sql"), "new").await;
    let mut store = open_the_store(&scratch.0, port).await;
    let snapshots: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM log_snapshot")
        .fetch_one(store.pool())
        .await
        .expect("the store counts its snapshots");
    store.stop().await;
    assert_eq!(
        snapshots, 1,
        "the store holds the snapshot the deployed build left"
    );

    let booted = boot_current(&scratch.0, port, git_ref.trim()).await;
    let first = event_log_boot(&booted.log);
    let changed = booted
        .log
        .iter()
        .filter(|line| line.contains("reason=\"fingerprint\""))
        .count();
    let loaded = first.contains("from_snapshot=true");
    assert_eq!(changed, usize::from(!loaded), "{first}: {:?}", booted.log);
    // The shape of the State changed after this release, so its snapshot is not trusted.
    let tag = std::fs::read_to_string(directory.join("tag.txt")).expect("the recorded tag");
    if tag.trim() == "deploy-9.3.6.1" {
        assert!(!loaded, "{first}");
    }
    writeln!(
        std::io::stderr(),
        "upgrade first start over {}: {}; server {}",
        tag.trim(),
        &first[first.find("event log boot").expect("the boot line")..],
        peak_memory(&booted)
    )
    .expect("the cost of the first start is written");
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", booted.http_port))
        .await
        .expect("connecting to the current binary");
    let new = upgrade_sweep::sweep(&surface, today, &seeds).await;
    surface.finish().await;
    stop_in_order(booted).await;
    let again = boot_current(&scratch.0, port, git_ref.trim()).await;
    let second = event_log_boot(&again.log);
    assert!(
        second.contains("from_snapshot=true") && second.contains("tail_batches=0"),
        "the second start did not load this build's snapshot alone: {second}"
    );
    again.stop().await;

    let found = same_everything::differences(&old, &new);
    assert!(
        found.is_empty(),
        "{} differences between what {} served and what this build serves over one store \
         ({} answers then, {} now):\n{}",
        found.len(),
        git_ref.trim(),
        old.len(),
        new.len(),
        found.join("\n")
    );
}

/// Stop as a deploy stops it, with SIGTERM, so the server saves its last snapshot.
async fn stop_in_order(mut booted: Booted) {
    let pid = booted.child.id().expect("the server runs").to_string();
    let signalled = tokio::process::Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .await
        .expect("kill runs");
    assert!(signalled.success(), "the server takes the signal");
    let ended = tokio::time::timeout(std::time::Duration::from_secs(60), booted.child.wait())
        .await
        .expect("the server ends")
        .expect("the server is waited for");
    assert!(ended.success(), "the server ended in order: {ended}");
    wait_for_the_store_lock_to_release(&booted.state_dir).await;
}

/// The line in which a boot says how it read the event log.
fn event_log_boot(log: &[String]) -> &str {
    log.iter()
        .find(|line| line.contains("event log boot"))
        .unwrap_or_else(|| panic!("the boot says how it read the event log: {log:?}"))
}

/// The most memory the server has held, as the kernel says it.
fn peak_memory(booted: &Booted) -> String {
    let pid = booted.child.id().expect("the server runs");
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find(|line| line.starts_with("VmHWM:"))
                .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        })
        .unwrap_or_else(|| "VmHWM unread".to_string())
}
