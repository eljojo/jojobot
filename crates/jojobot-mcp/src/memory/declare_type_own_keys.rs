//! **jojobot alone says how its own keys add up.** A type a caller declares
//! gives no key that the build names a counter, whether the declaration comes
//! through the verb or the log already holds it.

use jojobot_adapters::testing::log_harness::LogHarness;
use jojobot_domain::memory::INSTANCE_RECORD;
use jojobot_domain::memory::kinds::{every_row, shipped_declarations};
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::types::{DeclaredType, Field, Fold, ValueType, fold_of};
use serde_json::{Value, json};

use crate::Jojobot;
use crate::harness::{Served, handler_on, on_a_runtime, writing_as, writing_as_bot};
use crate::memory::testing::{add_fixture, fields_of};

/// The three rights a counter took over.
#[derive(Clone, Copy)]
enum Act {
    PostsToTheOperator,
    PassesTheCeiling,
    MovesAsAFormerManager,
}

const ACTS: [(Act, &str); 3] = [
    (Act::PostsToTheOperator, "operator_posters"),
    (Act::PassesTheCeiling, "record_capacity"),
    (Act::MovesAsAFormerManager, "reports_to"),
];

/// One call, as the text it answered.
async fn say(jojobot: &Jojobot, verb: &str, args: Value) -> String {
    match jojobot.call(verb, args).await {
        Err(error) => format!("ERR {error:?}"),
        Ok(answer) => crate::harness::json_of(&answer).to_string(),
    }
}

/// Whether `by`'s write of one key on `on` landed.
async fn set(jojobot: &Jojobot, by: &str, on: &str, key: &str, value: &str) -> bool {
    let sid = writing_as_bot(jojobot, by);
    let answer = say(
        jojobot,
        "capture",
        json!({"subject": on, "content": format!("{key} is now {value}"),
               "sets": {(key.to_string()): value}, "sid": sid}),
    )
    .await;
    !answer.starts_with("ERR") && !answer.contains("\"status\":\"blocked\"")
}

async fn add(jojobot: &Jojobot, kind: &str, name: &str) {
    add_fixture(
        jojobot,
        json!({"kind": kind, "handle": name, "name": name, "source": "test-fixture",
               "sid": writing_as(jojobot)}),
    )
    .await;
}

/// A world where the right of `act` is held back from the bot that will ask.
async fn staged(act: Act) -> (Jojobot, Served) {
    let served = Served::plain();
    let jojobot = handler_on(&served);
    crate::seed::ensure_instance_record(&jojobot.writes, &jojobot.reads).await;
    for bot in ["assistant", "lisa", "bart", "marge", "milhouse"] {
        add(&jojobot, "bot", bot).await;
    }
    add(&jojobot, "person", "alpha").await;
    add(&jojobot, "thing", "beta").await;
    let by = "bot:assistant";
    let writes: &[(&str, &str, &str, &str)] = match act {
        Act::PostsToTheOperator => &[
            (by, INSTANCE_RECORD, "operator", "person:alpha"),
            (by, INSTANCE_RECORD, "operator_posters", "bot:bart"),
            (by, INSTANCE_RECORD, "operator_posters", "bot:marge"),
        ],
        Act::PassesTheCeiling => &[
            ("bot:lisa", "thing:beta", "record_capacity", "3"),
            ("bot:lisa", "thing:beta", "record_capacity", "3"),
            ("bot:milhouse", "thing:beta", "mood", "quiet"),
        ],
        Act::MovesAsAFormerManager => &[
            (by, "bot:bart", "reports_to", "bot:lisa"),
            ("bot:lisa", "bot:bart", "reports_to", "bot:marge"),
        ],
    };
    for (by, on, key, value) in writes {
        assert!(set(&jojobot, by, on, key, value).await, "staging {key}");
    }
    (jojobot, served)
}

/// Whether the act that the right holds back lands.
async fn lands(jojobot: &Jojobot, act: Act) -> bool {
    match act {
        Act::PostsToTheOperator => {
            let sid = writing_as_bot(jojobot, "bot:bart");
            let answer = say(
                jojobot,
                "post_message",
                json!({"to": "person:alpha", "body": "probe", "sid": sid}),
            )
            .await;
            !answer.starts_with("ERR") && !answer.contains("\"status\":\"blocked\"")
        }
        Act::PassesTheCeiling => set(jojobot, "bot:milhouse", "thing:beta", "tone", "low").await,
        Act::MovesAsAFormerManager => {
            set(jojobot, "bot:lisa", "bot:bart", "reports_to", "bot:lisa").await
        }
    }
}

async fn declare(jojobot: &Jojobot, key: &str) -> String {
    let sid = writing_as_bot(jojobot, "bot:milhouse");
    say(
        jojobot,
        "declare_type",
        json!({"name": "tally", "fields": [{"key": key, "folds": "sum"}], "sid": sid}),
    )
    .await
}

fn counter(key: &str) -> DeclaredType {
    DeclaredType::new(
        "tally",
        vec![Field {
            folds: Fold::Sum,
            ..Field::new(key, ValueType::Number)
        }],
    )
}

fn shipped() -> Vec<DeclaredType> {
    shipped_declarations()
        .into_iter()
        .chain(crate::seed::shipped_types())
        .collect()
}

#[tokio::test]
async fn a_counter_on_a_key_of_ours_is_refused_and_the_right_stays() {
    for (act, key) in ACTS {
        let (jojobot, _served) = staged(act).await;
        let answer = declare(&jojobot, key).await;

        assert!(!answer.contains("override_token"), "{key}: {answer}");
        let declared = jojobot.reads.declared_types();
        assert!(
            !declared.iter().any(|held| held.name == "tally"),
            "{key}: {answer}"
        );
        assert!(!lands(&jojobot, act).await, "{key}: the right moved");
    }
}

#[tokio::test]
async fn a_counter_already_in_the_log_does_not_count_a_key_of_ours() {
    for (act, key) in ACTS {
        let (jojobot, served) = staged(act).await;
        let on = match act {
            Act::PostsToTheOperator => INSTANCE_RECORD,
            Act::PassesTheCeiling => "thing:beta",
            Act::MovesAsAFormerManager => "bot:bart",
        };
        let before = fields_of(&jojobot, on).await[key].clone();

        served.stored_type_past_the_guard(counter(key));
        assert_eq!(fields_of(&jojobot, on).await[key], before, "{key}");
        assert!(!lands(&jojobot, act).await, "{key}: the right moved");

        let restarted = on_a_runtime(LogHarness::boot_over(
            served.beneath().log().clone(),
            &Provisions::default(),
            &shipped(),
        ));
        let restarted = handler_on(&Served::of(restarted));
        assert_eq!(fields_of(&restarted, on).await[key], before, "{key}");
        assert!(!lands(&restarted, act).await, "{key}: after a restart");
    }
}

/// The tables are walked, so a key added later is held too.
#[test]
fn a_callers_counter_moves_the_fold_of_no_key_the_build_names() {
    let shipped = shipped();
    let declared = shipped
        .iter()
        .flat_map(|held| held.fields.iter().map(|field| field.key.as_str()));
    let mut keys: Vec<&str> = every_row().map(|row| row.key).chain(declared).collect();
    keys.sort_unstable();
    keys.dedup();

    let moved: Vec<&str> = keys
        .into_iter()
        .filter(|key| {
            let mut with = shipped.clone();
            with.push(counter(key));
            fold_of(key, &with) != fold_of(key, &shipped)
        })
        .collect();

    assert_eq!(moved, Vec::<&str>::new());
}

#[tokio::test]
async fn a_counter_on_a_callers_own_key_still_asks_first_and_then_sums() {
    let jojobot = crate::harness::handler();
    add(&jojobot, "bot", "milhouse").await;
    add(&jojobot, "thing", "beta").await;
    for value in ["2", "3"] {
        assert!(set(&jojobot, "bot:milhouse", "thing:beta", "donuts", value).await);
    }

    let refused = declare(&jojobot, "donuts").await;
    let token = refused
        .split("override_token: ")
        .nth(1)
        .unwrap_or_else(|| panic!("a held key is refused with a token first: {refused}"))
        .chars()
        .skip_while(|c| !c.is_ascii_alphanumeric())
        .take_while(char::is_ascii_alphanumeric)
        .collect::<String>();
    let sid = writing_as_bot(&jojobot, "bot:milhouse");
    say(
        &jojobot,
        "declare_type",
        json!({"name": "tally", "fields": [{"key": "donuts", "folds": "sum"}], "sid": sid,
               "override_token": token, "override_reason": "a counter of my own"}),
    )
    .await;

    assert_eq!(fields_of(&jojobot, "thing:beta").await["donuts"], "5");
}
