//! **What may differ between what the last deployed build served and what this build serves.**
//! Every other difference fails. Each allowance names what a release does on purpose.
use serde_json::{Value, json};

use super::upgrade_sweep::Answers;

/// The forms the store must hold, each with the key prefix it is filed under. A recording
/// without one proves nothing about it.
pub(super) const FORMS: [&str; 9] = [
    "thing/",
    "claim/",
    "claim-history/",
    "thing-history/",
    "document/",
    "message/",
    "message-history/",
    "run/",
    "run-chronology/",
];

/// The sender of a release note. **A release posts its own notes**, so this build adds
/// messages under this sender that the old build never posted.
const RELEASE_NOTES_SENDER: &str = "jojobot";

/// **The release-note pass records what it told a bot**, as a claim and a key on the bot.
const RELEASE_NOTES_KEY: &str = "release_notes_told";

fn is_a_release_note(value: &Value) -> bool {
    value["sender"] == RELEASE_NOTES_SENDER
}

/// The note ids that a ledger value lists.
fn ids(value: &Value) -> Option<std::collections::BTreeSet<&str>> {
    Some(value.as_str()?.split(',').map(str::trim).collect())
}

/// The ids of the notes this build ships: the names of the files in its release folders.
pub(super) fn shipped_notes() -> std::collections::BTreeSet<String> {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../jojobot-mcp/release-notes");
    let entries = |folder: &std::path::Path| {
        std::fs::read_dir(folder)
            .unwrap_or_else(|e| panic!("reading {}: {e}", folder.display()))
            .map(|entry| entry.expect("a directory entry reads").path())
    };
    entries(&root)
        .flat_map(|release| entries(&release).collect::<Vec<_>>())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_string()))
        .collect()
}

/// Whether `now` lists every note `was` listed, and more, each of them a note this build
/// ships. A release ships any number of notes.
fn gained_notes(was: &Value, now: &Value) -> bool {
    let shipped = shipped_notes();
    ids(was).zip(ids(now)).is_some_and(|(was, now)| {
        now.is_superset(&was)
            && now.len() > was.len()
            && now.difference(&was).all(|id| shipped.contains(*id))
    })
}

/// The bot that a claim key is filed on.
fn bot_of_claim(key: &str) -> Option<&str> {
    let (bot, _) = key.strip_prefix("claim/")?.split_once('#')?;
    bot.starts_with("bot:").then_some(bot)
}

/// **The release-note records a store holds**, by claim key. A record is a claim on a bot
/// that sets the ledger.
fn records(held: &Answers) -> impl Iterator<Item = &String> {
    held.iter()
        .filter(|(key, claim)| {
            bot_of_claim(key).is_some() && !claim["sets"][RELEASE_NOTES_KEY].is_null()
        })
        .map(|(key, _)| key)
}

/// The ids that the last line of a release-note message lists.
fn notes_carried(message: &Value) -> Option<std::collections::BTreeSet<&str>> {
    let line = message["body"].as_str()?.trim_end().lines().last()?;
    let listed = line.strip_prefix("Notes: ")?;
    Some(listed.split(',').map(str::trim).collect())
}

/// **What this release may add.** It posts its notes to a box, in as many messages as they take,
/// and a bot that had no record gets one, with one write.
struct Added {
    notes: std::collections::BTreeSet<String>,
    /// How many messages a box got, for each box that got some.
    to_a_box: std::collections::BTreeSet<u64>,
    records: std::collections::BTreeSet<String>,
}

fn added(old: &Answers, new: &Answers) -> Added {
    let mut boxes = std::collections::BTreeMap::<String, Vec<Option<_>>>::new();
    let shipped = shipped_notes();
    let notes = new
        .iter()
        .filter(|(key, value)| !old.contains_key(*key) && is_a_release_note(value))
        .filter_map(|(key, value)| Some((key.strip_prefix("message/")?, value)))
        .filter(|(_, value)| {
            let posted = boxes.entry(value["mailbox"].to_string()).or_default();
            let carried = notes_carried(value);
            // A message after the first carries notes of this build that no other one carries.
            let another = |carried: &std::collections::BTreeSet<&str>| {
                carried.iter().all(|id| shipped.contains(*id))
                    && posted.iter().all(|before: &Option<_>| {
                        before
                            .as_ref()
                            .is_some_and(|before| carried.is_disjoint(before))
                    })
            };
            let allowed = posted.is_empty() || carried.as_ref().is_some_and(another);
            if allowed {
                posted.push(carried);
            }
            allowed
        })
        .map(|(id, _)| id.to_string())
        .collect();
    let to_a_box = boxes.values().map(|posted| posted.len() as u64).collect();
    let mut bots: std::collections::BTreeSet<&str> =
        records(old).filter_map(|key| bot_of_claim(key)).collect();
    let records = records(new)
        .filter(|key| !old.contains_key(*key))
        .filter(|key| bot_of_claim(key).is_some_and(|bot| bots.insert(bot)))
        .map(|key| key.trim_start_matches("claim/").to_string())
        .collect();
    Added {
        notes,
        to_a_box,
        records,
    }
}

/// The bytes that the notice to the asker takes in an answer: its name, its value and the
/// comma that parts it from the next.
fn notice_size(answer: &Value) -> u64 {
    answer
        .get("status_bar")
        .map_or(0, |bar| "\"status_bar\":,".len() + bar.to_string().len()) as u64
}

/// **The notice to the asker may count the new messages of a box, and do nothing else.** The
/// size of an answer past the ceiling may then grow by what the notice grew, exactly.
/// What holds to this is taken off both sides; what does not stays, and reads as a change.
fn without_the_new_mail(before: &mut Value, after: &mut Value, added: &Added) {
    let count = |answer: &Value| answer["status_bar"]["mail_waiting"].as_u64().unwrap_or(0);
    let rest = |answer: &Value| {
        let mut bar = answer["status_bar"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        bar.remove("mail_waiting");
        bar
    };
    let more = count(after).checked_sub(count(before));
    if !more.is_some_and(|more| added.to_a_box.contains(&more)) || rest(after) != rest(before) {
        return;
    }
    let grown = notice_size(after).checked_sub(notice_size(before));
    let over = before["over_budget"]
        .as_u64()
        .zip(after["over_budget"].as_u64());
    let by_the_notice = over.is_some_and(|(was, now)| now.checked_sub(was) == grown);
    for answer in [before, after] {
        if let Some(map) = answer.as_object_mut() {
            map.remove("status_bar");
            if by_the_notice {
                map.remove("over_budget");
            }
        }
    }
}

/// What two writes of one record may differ in: its place, its moment and its writer.
const OF_THE_WRITE: [&str; 4] = ["nth", "written_at", "run", "recorded_at"];

/// **The history of the release-note record may gain one write with the same words.** That
/// write is taken off. Anything else stays, and reads as a change.
fn without_the_new_write(before: &Value, after: &mut Value) {
    let was = &before["objects"][0]["record_history"];
    let Some(held) = was["writes"].as_array() else {
        return;
    };
    let Some(last) = held.last() else {
        return;
    };
    let words = |write: &Value| {
        let mut write = write.clone();
        if let Some(map) = write.as_object_mut() {
            for key in OF_THE_WRITE {
                map.remove(key);
            }
        }
        write
    };
    let history = &mut after["objects"][0]["record_history"];
    let Some(writes) = history["writes"].as_array_mut() else {
        return;
    };
    if writes.len() != held.len() + 1 || words(&writes[held.len()]) != words(last) {
        return;
    }
    writes.truncate(held.len());
    for count in ["count", "shown"] {
        if history[count].as_u64() == was[count].as_u64().map(|n| n + 1) {
            history[count] = was[count].clone();
        }
    }
}

/// The writes that a claim history holds.
fn writes(answer: Option<&Value>) -> usize {
    answer
        .and_then(|a| a["objects"][0]["record_history"]["writes"].as_array())
        .map_or(0, Vec::len)
}

/// **The record claim may list the new notes**, and then reads as written once more.
/// What holds to this is made equal; anything else stays, and reads as a change.
fn without_the_new_note(before: &Value, after: &mut Value) {
    let was = &before["sets"][RELEASE_NOTES_KEY];
    if !gained_notes(was, &after["sets"][RELEASE_NOTES_KEY]) {
        return;
    }
    after["sets"][RELEASE_NOTES_KEY] = was.clone();
    let revisions = before["revision_count"].as_u64().unwrap_or(1);
    if after["revision_count"].as_u64() == Some(revisions + 1)
        && let Some(map) = after.as_object_mut()
    {
        for key in ["revised", "revision_count"] {
            match before.get(key) {
                Some(value) => map.insert(key.into(), value.clone()),
                None => map.remove(key),
            };
        }
    }
}

/// **The day of a bot's newest write moves when this build wrote its record.** No read of a
/// bot serves the ledger itself, so a ledger there is a change.
fn without_the_write_day(before: &mut Value, after: &mut Value) {
    for value in [before, after] {
        if let Some(map) = value.as_object_mut() {
            map.remove("as_of");
        }
    }
}

/// **A folded thing's write history also serves the writes of its row** (path 4, line 24).
/// They are taken off only when the thing says it was merged and the release served none.
fn without_the_row_writes(before: &mut Value, after: &mut Value) {
    let was = &before["objects"][0];
    if was["status"] != "merged" || was.get("entity_history").is_some() {
        return;
    }
    if let Some(thing) = after["objects"][0].as_object_mut() {
        thing.remove("entity_history");
    }
}

/// **A thing's row history past the answer ceiling is cut and read on with an `offset`**
/// (path 4, line 10). It is allowed only when the old answer was over the ceiling, the new
/// one keeps the newest versions unchanged, and `not_shown` counts each version it left.
fn without_the_cut_of_a_row_history(before: &mut Value, after: &mut Value) {
    let was = &before["objects"][0]["entity_history"];
    let now = &after["objects"][0]["entity_history"];
    let (Some(all), Some(kept)) = (was["versions"].as_array(), now["versions"].as_array()) else {
        return;
    };
    let cut = before.get("over_budget").is_some()
        && after.get("over_budget").is_none()
        && was.get("not_shown").is_none()
        && was["shown"] == all.len()
        && now["shown"] == kept.len()
        && now["not_shown"]["offset"] == kept.len()
        && all.len().checked_sub(kept.len()).is_some_and(|left| {
            left > 0 && now["not_shown"]["count"] == left && all[left..] == kept[..]
        });
    if !cut {
        return;
    }
    if let Some(answer) = before.as_object_mut() {
        answer.remove("over_budget");
    }
    for answer in [before, after] {
        if let Some(history) = answer["objects"][0]["entity_history"].as_object_mut() {
            for key in ["shown", "versions", "not_shown"] {
                history.remove(key);
            }
        }
    }
}

/// **The words of a refused read moved to the rule that refuses it**, and every refusal says what
/// it could offer instead, here nothing (the document refusals-in-the-domain-what-differs). Which
/// refusal it is and who can fix it stay, and so does that it says how to proceed: each reads as
/// a change when it does not. The refusal of private mail is held to its own words.
fn without_the_words_of_a_refusal(before: &mut Value, after: &mut Value) {
    let both = |key: &str, value: &str| before[key] == value && after[key] == value;
    if !both("status", "blocked") || both("refusal_code", "PrivateBox") {
        return;
    }
    let words = after["how_to_proceed"].as_str();
    let advises = words.is_some_and(|words| !words.trim().is_empty());
    for answer in [before, after] {
        if let Some(refusal) = answer.as_object_mut() {
            if advises {
                refusal.remove("how_to_proceed");
            }
            refusal.retain(|key, held| key != "candidates" || *held != json!([]));
        }
    }
}

/// A private mail history refusal uses the common read envelope (mail without a box, line 36).
/// The explanation after the opening and all other fields must still agree.
fn without_the_private_mail_envelope_change(before: &Value, after: &mut Value) {
    let was = before["how_to_proceed"]
        .as_str()
        .and_then(|text| text.strip_prefix("Nothing was delivered and nothing moved. Message "));
    let now = after["how_to_proceed"]
        .as_str()
        .and_then(|text| text.strip_prefix("Nothing ran: message "));
    if before["refusal_code"] == "PrivateBox"
        && after["refusal_code"] == "PrivateBox"
        && before.get("candidates").is_none()
        && after["candidates"].as_array().is_some_and(Vec::is_empty)
        && was.zip(now).is_some_and(|(was, now)| was == now)
    {
        after["how_to_proceed"] = before["how_to_proceed"].clone();
        after
            .as_object_mut()
            .expect("the refusal has fields")
            .remove("candidates");
    }
}

/// One line for each field that differs, so a reader of a red gate sees the field and not
/// the two whole answers. A long value is cut.
fn parts(path: &str, was: &Value, now: &Value) -> String {
    let under = |name: &str, was: Option<&Value>, now: Option<&Value>| {
        let path = format!("{path}/{name}");
        match (was, now) {
            (Some(was), Some(now)) if was == now => String::new(),
            (Some(was), Some(now)) => parts(&path, was, now),
            (Some(was), None) => format!("\n  {path}: was {} now absent", cut(was)),
            (None, Some(now)) => format!("\n  {path}: was absent now {}", cut(now)),
            (None, None) => String::new(),
        }
    };
    match (was, now) {
        (Value::Object(was), Value::Object(now)) => was
            .keys()
            .chain(now.keys().filter(|key| !was.contains_key(*key)))
            .map(|key| under(key, was.get(key), now.get(key)))
            .collect(),
        (Value::Array(was), Value::Array(now)) => (0..was.len().max(now.len()))
            .map(|at| under(&at.to_string(), was.get(at), now.get(at)))
            .collect(),
        _ => format!("\n  {path}: was {} now {}", cut(was), cut(now)),
    }
}

fn cut(value: &Value) -> String {
    value.to_string().chars().take(200).collect()
}

/// Every difference, one line each. Empty means the two sides hold the same.
pub(super) fn differences(old: &Answers, new: &Answers) -> Vec<String> {
    let added = added(old, new);
    let mut found = Vec::new();
    for (key, before) in old {
        match new.get(key) {
            None => found.push(format!("lost: {key}")),
            Some(after) => {
                let (mut before, mut after) = (before.clone(), after.clone());
                without_the_new_mail(&mut before, &mut after, &added);
                without_the_words_of_a_refusal(&mut before, &mut after);
                if key.starts_with("thing-history/") {
                    without_the_row_writes(&mut before, &mut after);
                    without_the_cut_of_a_row_history(&mut before, &mut after);
                }
                if key.starts_with("message-history/") {
                    without_the_private_mail_envelope_change(&before, &mut after);
                }
                if records(old).any(|record| record == key) {
                    without_the_new_note(&before, &mut after);
                }
                if let Some(address) = key.strip_prefix("claim-history/")
                    && records(old).any(|record| record.strip_prefix("claim/") == Some(address))
                {
                    without_the_new_write(&before, &mut after);
                }
                if let Some(bot) = key.strip_prefix("thing/")
                    && bot.starts_with("bot:")
                {
                    let recorded = added
                        .records
                        .iter()
                        .any(|address| address.split('#').next() == Some(bot));
                    let written = recorded
                        || records(old)
                            .filter(|record| bot_of_claim(record) == Some(bot))
                            .any(|record| {
                                let history = record.replacen("claim/", "claim-history/", 1);
                                writes(new.get(&history)) > writes(old.get(&history))
                            });
                    if written {
                        without_the_write_day(&mut before, &mut after);
                    }
                }
                if before != after {
                    found.push(format!("changed: {key}{}", parts("", &before, &after)));
                }
            }
        }
    }
    for (key, value) in new {
        if old.contains_key(key) {
            continue;
        }
        let allowed = key
            .strip_prefix("message/")
            .or_else(|| key.strip_prefix("message-history/"))
            .is_some_and(|id| added.notes.contains(id))
            || key
                .strip_prefix("claim/")
                .is_some_and(|address| added.records.contains(address))
            || key
                .strip_prefix("claim-history/")
                .is_some_and(|address| added.records.contains(address) && writes(Some(value)) <= 1);
        if !allowed {
            found.push(format!("added: {key}: {value}"));
        }
    }
    found
}

fn held() -> Answers {
    Answers::from([
        ("claim/thing:alpha#f1".into(), json!({"content": "beta"})),
        (
            "thing/thing:alpha".into(),
            json!({"fields": {"gamma": "1"}}),
        ),
        ("message/delta".into(), json!({"sender": "bot:alpha"})),
    ])
}

#[test]
fn a_dropped_claim_a_changed_field_and_a_lost_message_are_each_a_difference() {
    assert!(differences(&held(), &held()).is_empty());
    for (key, change) in [
        ("claim/thing:alpha#f1", None),
        ("message/delta", None),
        ("thing/thing:alpha", Some(json!({"fields": {"gamma": "2"}}))),
    ] {
        let mut after = held();
        match change {
            None => after.remove(key),
            Some(value) => after.insert(key.into(), value),
        };
        let found = differences(&held(), &after);
        assert_eq!(found.len(), 1, "{key}: {found:?}");
        assert!(found[0].contains(key), "{found:?}");
    }
}

#[test]
fn a_refused_read_may_say_it_in_other_words_and_nothing_else() {
    let refused = |refusal: Value| Answers::from([("message-history/delta".into(), refusal)]);
    let was = refused(json!({"status": "blocked", "reason": "Kept", "how_to_proceed": "a"}));
    let now = json!({
        "status": "blocked", "reason": "Kept", "how_to_proceed": "b", "candidates": []
    });
    assert_eq!(
        differences(&was, &refused(now.clone())),
        Vec::<String>::new()
    );
    for (key, value) in [
        ("reason", json!("Unknown")),
        ("status", json!("success")),
        ("candidates", json!(["thing:alpha"])),
        ("how_to_proceed", json!("")),
        ("how_to_proceed", Value::Null),
    ] {
        let mut other = now.clone();
        other[key] = value;
        let found = differences(&was, &refused(other));
        assert_eq!(found.len(), 1, "{key}: {found:?}");
    }
}

#[test]
fn only_a_release_note_and_its_record_may_be_added() {
    let mut after = held();
    after.insert("message/epsilon".into(), json!({"sender": "jojobot"}));
    after.insert("message-history/epsilon".into(), json!({}));
    after.insert(
        "claim/bot:alpha#f1".into(),
        json!({"sets": {"release_notes_told": "1"}}),
    );
    assert!(differences(&held(), &after).is_empty());
    after.insert("message/zeta".into(), json!({"sender": "bot:alpha"}));
    after.insert("claim/thing:alpha#f2".into(), json!({"content": "eta"}));
    assert_eq!(differences(&held(), &after).len(), 2);
}

/// **The notes of a release may take several messages in a box.** Each one after the first carries
/// notes that this build ships and that no other message there carries, and the notice counts them.
#[test]
fn the_notes_of_a_release_may_take_several_messages() {
    let member = "a-member-whose-number-was-taken-back-can-leave-its-collection";
    let start = "a-start-needs-a-store-that-release-9-3-6-has-started-over";
    let message = |last_line: String| json!({"sender": "jojobot", "mailbox": "alpha", "body": format!("eta\n\n{last_line}")});
    let bar = |waiting: u64| json!({"content": "beta", "status_bar": {"mail_waiting": waiting}});
    let mut before = held();
    before.insert("claim/thing:alpha#f1".into(), bar(1));
    let after = |second: Value, waiting: u64| {
        let mut after = before.clone();
        after.insert("claim/thing:alpha#f1".into(), bar(waiting));
        let first = message(format!("Notes: {member}"));
        for (id, told) in [("epsilon", first), ("zeta", second)] {
            after.insert(format!("message/{id}"), told);
            after.insert(format!("message-history/{id}"), json!({}));
        }
        after
    };
    let another = message(format!("Notes: {start}"));
    let found = differences(&before, &after(another.clone(), 3));
    assert_eq!(found, Vec::<String>::new());
    // The notice counts one more, or one less, than the box got.
    for waiting in [2, 4] {
        let found = differences(&before, &after(another.clone(), waiting));
        assert_eq!(found.len(), 1, "{waiting}: {found:?}");
    }
    // The second message repeats a note, carries one of no release, or lists none.
    for line in [
        format!("Notes: {member}"),
        format!("Notes: {start}, {member}"),
        format!("Notes: {start}, no-note-has-this-id"),
        String::new(),
    ] {
        let found = differences(&before, &after(message(line.clone()), 2));
        assert_eq!(found.len(), 2, "{line}: {found:?}");
        assert!(found.iter().all(|one| one.contains("zeta")), "{found:?}");
    }
}

#[test]
fn a_private_mail_history_refusal_may_gain_only_the_common_read_envelope() {
    let key = "message-history/delta";
    let mut before = held();
    let mut after = held();
    let old = json!({
        "status": "blocked",
        "refusal_code": "PrivateBox",
        "wrote": false,
        "attempted": "delta",
        "how_to_proceed": "Nothing was delivered and nothing moved. Message 'delta' is not one any bot reads."
    });
    let mut new = old.clone();
    new["how_to_proceed"] = "Nothing ran: message 'delta' is not one any bot reads.".into();
    new["candidates"] = json!([]);
    before.insert(key.into(), old);
    after.insert(key.into(), new.clone());
    assert!(differences(&before, &after).is_empty());

    for (field, changed) in [
        ("candidates", json!(["gamma"])),
        ("attempted", json!("gamma")),
        ("refusal_code", json!("UnknownMessage")),
        (
            "how_to_proceed",
            json!("Nothing ran: message 'delta' has no history."),
        ),
    ] {
        let mut changed_answer = new.clone();
        changed_answer[field] = changed;
        after.insert(key.into(), changed_answer);
        assert_eq!(differences(&before, &after).len(), 1, "{field}");
    }
}

/// **A release may ship any number of notes**, and a record then lists each of them.
/// A listed id that is gone, or an id that no note of this build has, is a difference.
#[test]
fn a_record_may_list_each_new_note_that_this_build_ships() {
    let record = |told: &str| {
        Answers::from([(
            "claim/bot:alpha#f1".into(),
            json!({"sets": {"release_notes_told": told}}),
        )])
    };
    let was = record("release-notes");
    let member = "a-member-whose-number-was-taken-back-can-leave-its-collection";
    let start = "a-start-needs-a-store-that-release-9-3-6-has-started-over";
    let more = record(&format!("release-notes, {member}, {start}"));
    assert_eq!(differences(&was, &more), Vec::<String>::new());
    for told in [
        format!("{member}, {start}"),
        format!("release-notes, {member}, no-note-has-this-id"),
    ] {
        assert_eq!(differences(&was, &record(&told)).len(), 1, "{told}");
    }
}

/// **The write history of a folded thing also serves the writes of its row** (path 4, line 24).
/// Only that is allowed: a thing that was not folded gains nothing, the `held` block stays, and
/// a history that lost its writes is a difference.
#[test]
fn a_folded_things_history_may_gain_its_row_writes_and_keeps_its_held_block() {
    let history = |object: Value| {
        Answers::from([(
            "thing-history/thing:alpha".into(),
            json!({"count": 1, "objects": [object]}),
        )])
    };
    let held = json!({"count": 0, "items": []});
    let writes = json!({"count": 2});
    let folded = |blocks: Value| {
        let mut thing = json!({"id": "thing:alpha", "status": "merged"});
        let into = thing.as_object_mut().expect("a thing");
        into.extend(blocks.as_object().expect("blocks").clone());
        history(thing)
    };
    let was = folded(json!({"held": held}));
    let both = folded(json!({"held": held, "entity_history": writes}));
    assert_eq!(differences(&was, &both), Vec::<String>::new());
    // The writes were there and are gone.
    let lost = differences(&both, &was);
    assert_eq!(lost.len(), 1, "{lost:?}");
    // The block was there and is gone.
    let found = differences(&was, &folded(json!({"entity_history": writes})));
    assert_eq!(found.len(), 1, "{found:?}");
    // The thing is not folded.
    let live = |blocks: Value| {
        let mut thing = json!({"id": "thing:alpha"});
        let into = thing.as_object_mut().expect("a thing");
        into.extend(blocks.as_object().expect("blocks").clone());
        history(thing)
    };
    let found = differences(
        &live(json!({"held": held})),
        &live(json!({"held": held, "entity_history": writes})),
    );
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn a_cut_row_history_passes_only_when_the_newest_versions_are_kept_and_the_rest_counted() {
    let versions = |from: u64| -> Vec<Value> {
        (from..=3)
            .map(|nth| json!({"nth": nth, "prose": "beta"}))
            .collect()
    };
    let history = |answer: Value| Answers::from([("thing-history/bot:alpha".into(), answer)]);
    let old = history(json!({
        "objects": [{"entity_history": {"shown": 3, "versions": versions(1)}}],
        "over_budget": 7,
    }));
    let cut = |kept: Vec<Value>, count: u64| {
        history(json!({"objects": [{"entity_history": {
            "shown": kept.len(),
            "versions": kept,
            "not_shown": {"count": count, "offset": 1},
        }}]}))
    };
    assert!(differences(&old, &cut(versions(3), 2)).is_empty());
    assert_eq!(differences(&old, &cut(versions(3), 1)).len(), 1);
    assert_eq!(
        differences(&old, &cut(versions(1)[..1].to_vec(), 2)).len(),
        1
    );
}
