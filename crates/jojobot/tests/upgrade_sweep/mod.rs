//! **Everything a store holds, asked for through the served surface.** The recorder asks the
//! last deployed build and this build is asked again over the same store. Both use this
//! one walk, so a difference between the answers is a difference between the builds.
//!
//! Each answer is filed under a key that names what it is about, so that a thing, a claim or
//! a message that one side does not hold is a key that side lacks.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::testing::{Scratch, free_port, load_dump, scratch_path};
use jojobot_exercise::surface::Surface;
use serde_json::{Value, json};

/// The answers by key, for example `claim/thing:alpha#f1`.
pub type Answers = BTreeMap<String, Value>;

/// What an object carries that depends on the session that asks.
const OF_THE_ASKER: [&str; 4] = ["held", "held_collapsed", "related", "facts"];

/// What the observer's own run is replaced by, so two sweeps of one store compare equal.
const OBSERVER: &str = "<observer>";

/// A fresh store that holds `dump`, with no server over it.
pub async fn restore(dump: &Path, label: &str) -> (Scratch, u16) {
    let scratch = Scratch(scratch_path(&format!("jojobot-sweep-{label}")));
    let home = scratch.0.join("dolt-home");
    std::fs::create_dir_all(&home).expect("a scratch directory");
    let port = free_port();
    let mut store = Dolt::start(&scratch.0.join("db"), port)
        .await
        .expect("a fresh store comes up to receive the dump");
    load_dump(store.port(), &home, dump).await;
    store.stop().await;
    (scratch, port)
}

async fn answer(surface: &Surface, verb: &str, args: Value) -> Value {
    let text = surface.call(verb, args).await;
    let answer: Value =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{verb} answers JSON: {e}: {text}"));
    assert!(
        answer["transport_error"].is_null(),
        "{verb} broke rather than answered: {text}"
    );
    answer
}

/// The offset that reads the next part, when the answer names one past `offset`.
fn next_part(answer: &Value, offset: u64) -> Option<u64> {
    answer["not_shown"]["offset"]
        .as_u64()
        .or_else(|| answer["next_offset"].as_u64())
        .filter(|next| *next > offset)
}

/// Every part of a listing, joined.
async fn every_part(surface: &Surface, verb: &str, args: Value, list: &str) -> Vec<Value> {
    let mut all = Vec::new();
    let mut offset = 0;
    loop {
        let mut args = args.clone();
        args["offset"] = offset.into();
        let part = answer(surface, verb, args).await;
        let held = part[list]
            .as_array()
            .unwrap_or_else(|| panic!("{verb} serves {list}: {part}"));
        all.extend(held.iter().cloned());
        match next_part(&part, offset) {
            Some(next) => offset = next,
            None => return all,
        }
    }
}

struct Observer {
    bot: String,
    sid: String,
    run: String,
}

/// Boot every bot that can boot. A bot that is refused is an answer and is kept.
async fn boot_every_bot(
    surface: &Surface,
    today: &str,
    handles: &BTreeSet<String>,
    out: &mut Answers,
) -> Vec<Observer> {
    let mut observers = Vec::new();
    for handle in handles.iter().filter(|handle| handle.starts_with("bot:")) {
        let slug = handle.trim_start_matches("bot:");
        let booted = answer(
            surface,
            "start_here",
            json!({"bot": slug, "brief": true, "resume": "new", "today": today}),
        )
        .await;
        match (
            booted["session"]["sid"].as_str(),
            booted["session"]["run"].as_str(),
        ) {
            (Some(sid), Some(run)) => observers.push(Observer {
                bot: handle.clone(),
                sid: sid.into(),
                run: run.into(),
            }),
            _ => {
                out.insert(format!("boot-refused/{handle}"), booted["status"].clone());
            }
        }
    }
    observers
}

async fn inventory(surface: &Surface, seeds: &BTreeSet<String>) -> BTreeSet<String> {
    every_part(
        surface,
        "list_entities",
        json!({"reship": true}),
        "entities",
    )
    .await
    .iter()
    .map(|entity| entity["id"].as_str().expect("a handle").to_string())
    .chain(seeds.iter().cloned())
    .collect()
}

/// One thing: what it holds now, each of its claims, and the writes of both.
async fn thing(surface: &Surface, sid: &str, handle: &str, out: &mut Answers) {
    let mut offset = 0;
    loop {
        let mut args = json!({"sid": sid, "subject": handle, "facts": true, "details": true,
            "prose": true, "review_marks": true, "stood_for": true, "reship": true,
            "offset": offset});
        if handle.starts_with("list:") {
            args["ticks"] = true.into();
        }
        let part = answer(surface, "recall", args).await;
        let Some(object) = part["objects"].as_array().and_then(|held| held.first()) else {
            out.insert(format!("thing/{handle}"), part["status"].clone());
            return;
        };
        for claim in object["facts"].as_array().into_iter().flatten() {
            let address = claim["address"].as_str().expect("a claim has an address");
            out.insert(format!("claim/{address}"), claim.clone());
            let writes = answer(
                surface,
                "recall",
                json!({"sid": sid, "history_record": address, "reship": true}),
            )
            .await;
            out.insert(format!("claim-history/{address}"), writes);
        }
        if offset == 0 {
            let mut held = object.clone();
            for key in OF_THE_ASKER {
                held.as_object_mut().expect("an object").remove(key);
            }
            out.insert(format!("thing/{handle}"), held);
        }
        match next_part(&part, offset) {
            Some(next) => offset = next,
            None => break,
        }
    }
    let writes = answer(
        surface,
        "recall",
        json!({"sid": sid, "history_record": handle, "reship": true}),
    )
    .await;
    out.insert(format!("thing-history/{handle}"), writes);
    if handle.starts_with("document:") {
        let mut offset = 0;
        loop {
            let part = answer(
                surface,
                "read_document",
                json!({"sid": sid, "document": handle, "offset": offset}),
            )
            .await;
            let next = next_part(&part, offset);
            out.insert(format!("document/{handle}@{offset}"), part);
            match next {
                Some(next) => offset = next,
                None => break,
            }
        }
    }
}

/// Every message a bot sent, to every box, the operator's among them. A listing moves no
/// message, and neither does the read of a message's history. **Each is listed alone**: a
/// page that holds several leaves a long body out, and which one depends on its neighbours.
async fn mail(surface: &Surface, observer: &Observer, sender: &str, out: &mut Answers) {
    let sent = every_part(
        surface,
        "list_sent",
        json!({"sid": observer.sid, "sender": sender, "include_bodies": true, "limit": 1}),
        "messages",
    )
    .await;
    for message in sent {
        let id = message["id"].as_str().expect("a message has an id");
        let history = answer(
            surface,
            "read_message",
            json!({"sid": observer.sid, "message_id": id, "history": true}),
        )
        .await;
        out.insert(format!("message-history/{id}"), history);
        out.insert(format!("message/{id}"), message);
    }
}

/// Every run of one bot with its chronology, less the run that asks.
async fn runs(surface: &Surface, observer: &Observer, mine: &BTreeSet<String>, out: &mut Answers) {
    let listed = every_part(
        surface,
        "list_runs",
        json!({"sid": observer.sid, "limit": 100}),
        "runs",
    )
    .await;
    for held in listed {
        let run = held["run"].as_str().expect("a run has a name").to_string();
        if mine.contains(&run) {
            continue;
        }
        let read = answer(
            surface,
            "recall",
            json!({"sid": observer.sid, "kind": "session", "prose": true, "reship": true,
                   "fields": [{"key": "sid", "value": run}]}),
        )
        .await;
        let bot = &observer.bot;
        out.insert(format!("run/{bot}/{run}"), held);
        out.insert(
            format!("run-chronology/{bot}/{run}"),
            read["objects"][0].clone(),
        );
    }
}

fn hide(value: &mut Value, mine: &BTreeSet<String>) {
    match value {
        Value::String(text) if mine.contains(text) => *text = OBSERVER.into(),
        Value::Array(items) => items.iter_mut().for_each(|item| hide(item, mine)),
        Value::Object(map) => map.values_mut().for_each(|item| hide(item, mine)),
        _ => {}
    }
}

/// **Ask for everything.** `seeds` are handles a listing does not name, such as an archived
/// or folded thing. `today` pins the day the answers are worked out in.
pub async fn sweep(surface: &Surface, today: &str, seeds: &BTreeSet<String>) -> Answers {
    let mut out = Answers::new();
    let first = answer(
        surface,
        "list_entities",
        json!({"kind": "bot", "reship": true}),
    )
    .await;
    let bots: BTreeSet<String> = first["entities"]
        .as_array()
        .expect("the bots are listed")
        .iter()
        .map(|bot| bot["id"].as_str().expect("a handle").to_string())
        .chain(seeds.iter().cloned())
        .collect();
    let observers = boot_every_bot(surface, today, &bots, &mut out).await;
    let reader = observers.first().expect("some bot boots").sid.clone();
    let mine: BTreeSet<String> = observers.iter().map(|o| o.run.clone()).collect();
    for handle in inventory(surface, seeds).await {
        thing(surface, &reader, &handle, &mut out).await;
    }
    for observer in &observers {
        mail(surface, observer, &observer.bot, &mut out).await;
        mail(surface, observer, "jojobot", &mut out).await;
        runs(surface, observer, &mine, &mut out).await;
    }
    out.values_mut().for_each(|value| hide(value, &mine));
    out
}
