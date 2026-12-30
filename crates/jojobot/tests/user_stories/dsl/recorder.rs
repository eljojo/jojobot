//! **Every call a story makes and the answer it got**, over the tool surface and
//! the app routes, written down when `ANSWERS_RECORD` names a directory, so
//! another build's run of the same story can be compared with it. When
//! `ANSWERS_TIMES` names a file, each tool call's time goes there.
//!
//! The recording step lays this file over the last deployed release, so it may
//! use only what that release's test crate already has.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

use rmcp::model::{CallToolRequestParams, CallToolResult, ClientInfo, ListToolsResult};
use rmcp::service::{RunningService, ServiceError};
use serde_json::{Value, json};

/// Names the directory a run writes its exchanges to.
const RECORD: &str = "ANSWERS_RECORD";

/// Names the file a run writes its calls' times to.
const TIMES: &str = "ANSWERS_TIMES";

/// How many calls each story has started.
static CALLS: LazyLock<Mutex<HashMap<String, usize>>> = LazyLock::new(Default::default);

/// The client a story talks through.
pub struct Client {
    inner: RunningService<rmcp::RoleClient, ClientInfo>,
    story: String,
}

impl Client {
    /// The story is the test that connects: the harness names the thread after it.
    pub fn new(inner: RunningService<rmcp::RoleClient, ClientInfo>) -> Self {
        Self {
            inner,
            story: story(),
        }
    }

    pub async fn call_tool(
        &self,
        params: CallToolRequestParams,
    ) -> Result<CallToolResult, ServiceError> {
        let tool = params.name.to_string();
        let args = json!(params.arguments);
        let number = begin(&self.story);
        let sent = Instant::now();
        let answered = self.inner.call_tool(params).await;
        took(&self.story, number, &tool, sent.elapsed());
        let answer = match &answered {
            Ok(result) => json!(result),
            Err(ServiceError::McpError(error)) => json!({ "error": error }),
            Err(other) => json!({ "failed": other.to_string() }),
        };
        end(&self.story, number, &tool, args, answer);
        answered
    }

    pub async fn list_tools(
        &self,
        params: Option<rmcp::model::PaginatedRequestParams>,
    ) -> Result<ListToolsResult, ServiceError> {
        let number = begin(&self.story);
        let listed = self.inner.list_tools(params).await;
        if let Ok(tools) = &listed {
            end(&self.story, number, "tools/list", Value::Null, json!(tools));
        }
        listed
    }

    pub async fn cancel(self) -> Result<(), tokio::task::JoinError> {
        self.inner.cancel().await.map(|_| ())
    }
}

/// The story is the test that is running: the harness names the thread after it.
fn story() -> String {
    std::thread::current()
        .name()
        .unwrap_or_default()
        .to_string()
}

/// **An app's request and the answer it got**, handed back unchanged.
pub fn posted(route: &str, body: &Value, answered: (u16, Value)) -> (u16, Value) {
    let story = story();
    let number = begin(&story);
    let answer = json!({"status": answered.0, "body": answered.1});
    end(&story, number, route, body.clone(), answer);
    answered
}

fn begin(story: &str) -> usize {
    let mut calls = CALLS.lock().expect("the call counts");
    let count = calls.entry(story.to_string()).or_default();
    *count += 1;
    *count
}

/// Story, call, tool and microseconds, one line written at once.
fn took(story: &str, number: usize, tool: &str, time: Duration) {
    let Some(file) = std::env::var_os(TIMES) else {
        return;
    };
    let line = format!("{story}\t{number}\t{tool}\t{}\n", time.as_micros());
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .and_then(|mut file| file.write_all(line.as_bytes()))
        .expect("the time writes");
}

fn end(story: &str, number: usize, tool: &str, args: Value, answer: Value) {
    let Some(directory) = std::env::var_os(RECORD).map(PathBuf::from) else {
        return;
    };
    assert!(
        !["", "main", "tokio-runtime-worker"].contains(&story),
        "a recording needs one test thread for each story, and this call is on {story:?}"
    );
    let at = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("a clock after 1970")
        .as_secs();
    let mut line =
        json!({"n": number, "at": at, "tool": tool, "args": args, "answer": answer}).to_string();
    line.push('\n');
    std::fs::create_dir_all(&directory).expect("the recording directory");
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join(format!("{}.jsonl", story.replace("::", "."))))
        .and_then(|mut file| file.write_all(line.as_bytes()))
        .expect("the recording writes");
}
