//! **This file is a contract, not a story.** It is the shape of one row of the
//! refusal tables and the walk that checks a row from outside: what the store
//! needs first, the call, the code of the refusal, who can fix it, what was
//! attempted, the candidates, and that the log holds nothing new.
//!
//! Each `contract_refusals_*` file is a table of one area of the surface.

use serde_json::Value;

use super::dsl::{Session, Story};

/// Which session makes a call: the first run of `bot:otto`, a second run of the
/// same bot, or `bot:marge`, another bot.
#[derive(Clone, Copy)]
pub enum By {
    First,
    Second,
    Marge,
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
    /// `retry`, `change` or `person`.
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
    let (story, one) = Story::begin_with_session("bot:otto").await;
    let two = story.session().await;
    let asks_marge = row
        .needs
        .iter()
        .chain([&row.call])
        .any(|call| matches!(call.by, By::Marge));
    let other = if asks_marge {
        one.add("bot:marge", "Marge").await;
        Some(story.as_bot("bot:marge").await)
    } else {
        None
    };
    let session = |by: By| -> &Session {
        match by {
            By::First => &one,
            By::Second => &two,
            By::Marge => other
                .as_ref()
                .expect("a row that asks for marge boots marge"),
        }
    };
    for need in row.needs {
        let answer = session(need.by).attempt(need.tool, need.args).await;
        if answer["status"] == "blocked" {
            return Err(format!(
                "the setup call {} was refused: {answer}",
                need.tool
            ));
        }
    }
    let before = story.log_events().await;
    let answer = session(row.call.by)
        .refused(row.call.tool, row.call.args)
        .await
        .json();
    let after = story.log_events().await;

    let mut wrong = Vec::new();
    if answer["refusal_code"] != row.code {
        wrong.push(format!("the code is {}", answer["refusal_code"]));
    }
    if answer["fix_by"] != row.fix_by {
        wrong.push(format!("fix_by is {}", answer["fix_by"]));
    }
    if answer.get("attempted") != row.attempted.as_ref() {
        wrong.push(format!("attempted is {:?}", answer.get("attempted")));
    }
    let candidates: Vec<&str> = answer["candidates"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c.as_str().or_else(|| c["id"].as_str()))
        .collect();
    if candidates != row.candidates {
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
