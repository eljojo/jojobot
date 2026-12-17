//! Shared machinery for scripted room clients.

use crate::{
    expectations,
    run::{Boundary, Observed, Outcome},
    surface::Surface,
};
use serde_json::{Value, json};

/// Run each registered lock against the same readings.
/// A phase-scoped lock needs the boundaries taken during the run; an empty
/// slice cannot stand in for those readings.
pub async fn judge_all(room: &Surface, which: &str, boundaries: &[Boundary]) -> Vec<Outcome> {
    let seen = Observed { room, boundaries };
    let checks = expectations::for_playbook(which).expect("the room asserts");
    let mut outcomes = Vec::new();
    for check in checks {
        outcomes.push(check.check(&seen).await);
    }
    // A loop over no checks would report that every lock held.
    assert!(!outcomes.is_empty(), "{which} registered no locks");
    outcomes
}

/// Identify every lock in a failing room's diagnostic.
pub fn saying(outcomes: &[Outcome]) -> String {
    outcomes
        .iter()
        .enumerate()
        .map(|(at, o)| format!("\n  {at:>2} [{}] {} — {}", o.held, o.name, o.saying))
        .collect()
}

/// Send a call with the sitting key; keep refusals observable.
pub async fn did(room: &Surface, sid: &str, verb: &str, mut args: Value) -> String {
    args["sid"] = json!(sid);
    room.call(verb, args).await
}

/// A scripted write must succeed before its returned fields are used.
pub async fn did_json(room: &Surface, sid: &str, verb: &str, args: Value) -> Value {
    let text = did(room, sid, verb, args.clone()).await;
    let body: Value = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{verb} answered non-JSON ({e}): {text}"));
    assert!(
        body["status"] != "blocked" && body["transport_error"].is_null(),
        "{verb} was refused: {text}\n sent: {args}"
    );
    body
}

/// Each sitting gets a distinct run on its own stated day.
pub async fn sitting(room: &Surface, day: &str) -> String {
    sitting_on(room, day, true).await
}

/// **A sitting stated on a day BEFORE the runs already there.** A run reads quiet only when
/// the stated day is past its own last day, so in this frame the earlier sittings are still
/// working and the boot offers them: that is the answer, so it is not asserted against.
pub async fn sitting_in_the_past(room: &Surface, day: &str) -> String {
    sitting_on(room, day, false).await
}

async fn sitting_on(room: &Surface, day: &str, later_than_the_rest: bool) -> String {
    let booted = room
        .must(
            "start_here",
            json!({"bot": "assistant", "brief": true, "today": day}),
        )
        .await
        .expect("the shipped identity boots");
    if let Some(sid) = booted["session"]["sid"].as_str() {
        return sid.to_string();
    }

    // 🚨 **A choice here is the SWEEP HAVING WORKED, and it is asserted rather
    // than answered blind.** The sitting before this one stopped without
    // wrapping — which is what a sitting does — so booting a day later finds it
    // gone quiet in this run's frame and offers it back.
    //
    // ⛔️ **An `active` run in that list is the sweep NOT having worked**: it
    // means the earlier run still reads as working, which is what a year acted
    // out in minutes looks like when nobody states a day.
    let offered = booted["session"]["choices"]
        .as_array()
        .unwrap_or_else(|| panic!("the boot on {day} handed back neither a handle nor a choice"));
    let working: Vec<&Value> = offered
        .iter()
        .filter(|run| run["state"] == "active")
        .collect();
    assert!(
        working.is_empty() || !later_than_the_rest,
        "the boot on {day} was offered a run still ACTIVE, so an earlier sitting did not go \
         quiet in this run's frame and the sweep answered on the clock instead: {working:?}",
    );

    // **A new run, deliberately.** Each sitting is its own; resuming the one
    // before it would make the year one long session again by another route.
    let answered = room
        .must(
            "start_here",
            json!({"bot": "assistant", "brief": true, "today": day, "resume": "new"}),
        )
        .await
        .expect("the boot answering the choice is ok");
    answered["session"]["sid"]
        .as_str()
        .unwrap_or_else(|| panic!("answering `new` on {day} handed back no handle: {answered}"))
        .to_string()
}

/// Facts served by recall, or none when the answer has no fact list.
pub async fn facts_of(room: &Surface, subject: &str) -> Option<Vec<Value>> {
    let read = room
        .call("recall", json!({"subject": subject, "facts": true}))
        .await;
    serde_json::from_str::<Value>(&read)
        .ok()?
        .get("objects")?
        .get(0)?
        .get("facts")?
        .as_array()
        .cloned()
}

/// The address of the first fact whose content contains the needle.
pub async fn address_of(room: &Surface, subject: &str, needle: &str) -> String {
    try_address_of(room, subject, needle)
        .await
        .unwrap_or_else(|| panic!("no record on {subject} says {needle:?}"))
}

/// Optional facts in a partial year need not exist.
pub async fn try_address_of(room: &Surface, subject: &str, needle: &str) -> Option<String> {
    facts_of(room, subject)
        .await?
        .iter()
        .find(|fact| {
            fact["content"]
                .as_str()
                .is_some_and(|said| said.contains(needle))
        })
        .and_then(|fact| fact["address"].as_str())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_harness_diagnostics_identify_each_lock() {
        let outcomes = vec![Outcome {
            name: "alpha".into(),
            held: false,
            applies: true,
            refused: false,
            saying: "missing".into(),
        }];
        assert_eq!(saying(&outcomes), "\n   0 [false] alpha — missing");
    }
}
