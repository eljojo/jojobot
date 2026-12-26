//! **Every call a story makes and the answer it got**, written down so another
//! build's run of the same story can be compared with it.
//!
//! The recording step lays this file over the last deployed release, so it may
//! use only what that release's test crate already has.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

use rmcp::model::{CallToolRequestParams, CallToolResult, ClientInfo, ListToolsResult};
use rmcp::service::{RunningService, ServiceError};
use serde_json::{Value, json};

#[path = "answers.rs"]
mod answers;

/// Names the directory a run writes its exchanges to.
const RECORD: &str = "ANSWERS_RECORD";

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
        let story = std::thread::current()
            .name()
            .unwrap_or_default()
            .to_string();
        Self { inner, story }
    }

    pub async fn call_tool(
        &self,
        params: CallToolRequestParams,
    ) -> Result<CallToolResult, ServiceError> {
        let tool = params.name.to_string();
        let args = json!(params.arguments);
        let number = self.begin();
        let answered = self.inner.call_tool(params).await;
        let answer = match &answered {
            Ok(result) => json!(result),
            Err(ServiceError::McpError(error)) => json!({ "error": error }),
            Err(other) => json!({ "failed": other.to_string() }),
        };
        self.end(number, &tool, args, answer);
        answered
    }

    pub async fn list_tools(
        &self,
        params: Option<rmcp::model::PaginatedRequestParams>,
    ) -> Result<ListToolsResult, ServiceError> {
        let number = self.begin();
        let listed = self.inner.list_tools(params).await;
        if let Ok(tools) = &listed {
            self.end(number, "tools/list", Value::Null, json!(tools));
        }
        listed
    }

    pub async fn cancel(self) -> Result<(), tokio::task::JoinError> {
        self.inner.cancel().await.map(|_| ())
    }

    fn begin(&self) -> usize {
        let mut calls = CALLS.lock().expect("the call counts");
        let count = calls.entry(self.story.clone()).or_default();
        *count += 1;
        *count
    }

    fn end(&self, number: usize, tool: &str, args: Value, answer: Value) {
        let exchange = json!({"tool": tool, "args": args, "answer": answer});
        let Some(directory) = std::env::var_os(RECORD).map(PathBuf::from) else {
            answers::check(&self.story, number, tool, &exchange);
            return;
        };
        assert!(
            !["", "main", "tokio-runtime-worker"].contains(&self.story.as_str()),
            "a recording needs one test thread for each story, and this call is on {:?}",
            self.story
        );
        let mut line = exchange;
        line["n"] = json!(number);
        let mut line = line.to_string();
        line.push('\n');
        std::fs::create_dir_all(&directory).expect("the recording directory");
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(directory.join(answers::file_of(&self.story)))
            .and_then(|mut file| file.write_all(line.as_bytes()))
            .expect("the recording writes");
    }
}
