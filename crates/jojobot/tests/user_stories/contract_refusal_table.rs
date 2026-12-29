//! **This file is a contract, not a story.** It is the shape of one row of the
//! refusal tables and the walk that checks a row from outside: what the store
//! needs first, the call, the code of the refusal, who can fix it, what was
//! attempted, the candidates, and that the log holds nothing new.
//!
//! Each `contract_refusals_*` file is a table of one area of the surface.

use serde_json::Value;

use super::dsl::{Session, Story};

/// Which session makes a call: the first run of `bot:otto`, a second run of the
/// same bot, `bot:marge`, another bot, or the assistant.
#[derive(Clone, Copy)]
pub enum By {
    First,
    Second,
    Marge,
    Assistant,
}

/// One call of the store a row needs, or the call that is refused.
pub struct Call {
    pub by: By,
    pub tool: &'static str,
    pub args: Value,
}

pub fn first(tool: &'static str, args: Value) -> Call {
    Call {
        by: By::First,
        tool,
        args,
    }
}

pub fn marge(tool: &'static str, args: Value) -> Call {
    Call {
        by: By::Marge,
        tool,
        args,
    }
}

pub fn assistant(tool: &'static str, args: Value) -> Call {
    Call {
        by: By::Assistant,
        tool,
        args,
    }
}

pub fn second(tool: &'static str, args: Value) -> Call {
    Call {
        by: By::Second,
        tool,
        args,
    }
}

/// One refusal, got by a call from outside.
pub struct Row {
    pub code: &'static str,
    /// The calls that make the store this refusal needs.
    pub needs: Vec<Call>,
    /// The call that is refused.
    pub call: Call,
    /// `retry`, `change` or `person`; empty where the answer names nobody.
    pub fix_by: &'static str,
    /// What the answer says was attempted; `None` where it says nothing.
    pub attempted: Option<Value>,
    /// The handles the answer offers instead; empty where it offers none.
    pub candidates: &'static [&'static str],
}

/// **Run every row, each over its own store, and report all the rows that do not
/// hold at once.** A row that stops at the first failure would hide the others.
pub async fn check(rows: Vec<Row>) {
    let mut failed = Vec::new();
    for row in rows {
        let code = row.code;
        if let Err(why) = check_row(row).await {
            failed.push(format!("{code}: {why}"));
        }
    }
    assert!(
        failed.is_empty(),
        "{} rows do not hold:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

async fn check_row(row: Row) -> Result<(), String> {
    let (story, one) = Story::begin_without_posting_permission("bot:otto").await;
    let two = story.session().await;
    // `bot:marge` boots at the first call that is its own, and is added first
    // when no earlier call of the row added it.
    let mut other: Option<Session> = None;
    // The id of the newest message the row posted, which `$id` stands for.
    let mut posted = String::new();
    let mut marge_added = false;
    let chief = story.as_bot("bot:assistant").await;
    for need in row.needs {
        let session = match need.by {
            By::First => &one,
            By::Second => &two,
            By::Marge => boot_marge(&story, &one, &mut other, marge_added).await,
            By::Assistant => &chief,
        };
        marge_added |= need.tool == "add_entity" && need.args["handle"] == "marge";
        let answer = session
            .attempt(need.tool, with_id(need.args, &posted))
            .await;
        if answer["status"] == "blocked" {
            return Err(format!(
                "the setup call {} was refused: {answer}",
                need.tool
            ));
        }
        if need.tool == "post_message" {
            posted = answer["id"]
                .as_str()
                .ok_or_else(|| format!("the post answered no id: {answer}"))?
                .to_string();
        }
    }
    let session = match row.call.by {
        By::First => &one,
        By::Second => &two,
        By::Marge => boot_marge(&story, &one, &mut other, marge_added).await,
        By::Assistant => &chief,
    };
    let before = story.log_events().await;
    let answer = session
        .refusal_body(row.call.tool, with_id(row.call.args, &posted))
        .await;
    let attempted = row.attempted.map(|expected| with_id(expected, &posted));
    let after = story.log_events().await;

    let mut wrong = Vec::new();
    if answer["refusal_code"] != row.code {
        wrong.push(format!("the code is {}", answer["refusal_code"]));
    }
    if answer["fix_by"].as_str().unwrap_or_default() != row.fix_by {
        wrong.push(format!("fix_by is {}", answer["fix_by"]));
    }
    if answer.get("attempted") != attempted.as_ref() {
        wrong.push(format!("attempted is {:?}", answer.get("attempted")));
    }
    if candidates_of(&answer) != row.candidates {
        wrong.push(format!("candidates are {}", answer["candidates"]));
    }
    // A protocol error carries no body and so no `wrote`; the log says it.
    if answer.get("wrote").is_some_and(|wrote| wrote != false) {
        wrong.push(format!("wrote is {}", answer["wrote"]));
    }
    if before != after {
        wrong.push(format!("the log gained {:?}", &after[before.len()..]));
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("{} — {answer}", wrong.join("; ")))
    }
}

fn candidates_of(answer: &Value) -> Vec<&str> {
    answer["candidates"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            c.as_str()
                .or_else(|| c["id"].as_str())
                .or_else(|| c["handle"].as_str())
        })
        .collect()
}

/// **What a refusal says was attempted, and what it offers instead**, for a case
/// that is no row of a table.
pub fn carries(answer: &Value, attempted: Option<Value>, candidates: &[&str]) {
    assert_eq!(answer.get("attempted"), attempted.as_ref(), "{answer}");
    assert_eq!(candidates_of(answer), candidates, "{answer}");
}

async fn boot_marge<'a>(
    story: &Story,
    one: &Session,
    other: &'a mut Option<Session>,
    added: bool,
) -> &'a Session {
    if other.is_none() {
        if !added {
            one.add("bot:marge", "Marge").await;
        }
        *other = Some(story.as_bot("bot:marge").await);
    }
    other.as_ref().expect("booted above")
}

/// `value` with every string that is `$id` replaced by `id`.
fn with_id(value: Value, id: &str) -> Value {
    match value {
        Value::String(text) if text == "$id" => Value::String(id.to_string()),
        Value::Array(items) => items.into_iter().map(|item| with_id(item, id)).collect(),
        Value::Object(fields) => fields
            .into_iter()
            .map(|(key, value)| (key, with_id(value, id)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        other => other,
    }
}

/// **One refusal met by a session**, for a case whose setup is no list of calls:
/// the code, who can fix it, and that the log gains nothing.
pub async fn refuses(
    story: &Story,
    session: &Session,
    (tool, args): (&str, Value),
    code: &str,
    fix_by: &str,
) -> Value {
    let before = story.log_events().await;
    let answer = session.refusal_body(tool, args).await;
    assert_eq!(answer["refusal_code"], code, "{answer}");
    assert_eq!(
        answer["fix_by"].as_str().unwrap_or_default(),
        fix_by,
        "{answer}"
    );
    assert_ne!(answer["wrote"], true, "{answer}");
    assert_eq!(before, story.log_events().await, "{answer}");
    answer
}
