//! Account-free room queries. This module is absent from production builds.

use crate::*;
use rmcp::handler::server::wrapper::Parameters;
use serde_json::Value;

mod seed;
pub use seed::SeedWrite;

/// A grader holds the same ports as the occupant, but never enters dispatch.
/// It creates no caller and never finishes an answer into a session's ledgers.
pub struct Harness {
    handler: Jojobot,
}

impl Harness {
    pub async fn changes(&self, position: Value) -> Result<Value, String> {
        self.handler.harness_changes(position).await
    }

    pub fn new(mut handler: Jojobot) -> Self {
        handler.grading = true;
        Self { handler }
    }

    pub async fn read(&self, verb: &str, arguments: Value) -> Result<Value, String> {
        if arguments.get("sid").is_some() {
            return Err("a grader has no session".into());
        }
        let result = match verb {
            "ping" => self.handler.ping(Parameters(decode(arguments)?)).await,
            "search" => self.handler.search(Parameters(decode(arguments)?)).await,
            "recall" => self.handler.recall(Parameters(decode(arguments)?)).await,
            "read_document" => {
                self.handler
                    .read_document(Parameters(decode(arguments)?))
                    .await
            }
            "list_entities" => {
                self.handler
                    .list_entities(Parameters(decode(arguments)?))
                    .await
            }
            "start_here" => return self.orientation(arguments).await,
            _ => return Err(format!("{verb} is not a room observation")),
        }
        .map_err(|error| error.to_string())?;
        body(result)
    }

    async fn orientation(&self, arguments: Value) -> Result<Value, String> {
        let mut view = body(
            self.handler
                .start_here(Parameters(decode(serde_json::json!({"brief":true}))?))
                .await
                .map_err(|error| error.to_string())?,
        )?;
        let Some(bot) = arguments["bot"].as_str() else {
            return Ok(view);
        };
        let bot = crate::memory::parse::bot_id(bot).map_err(|error| error.to_string())?;
        let entities = self
            .handler
            .reads
            .list_entities(Some(EntityKind::BOT))
            .await
            .map_err(|error| error.to_string())?;
        let today = crate::memory::parse::parse_day(arguments["today"].as_str())
            .map_err(|error| error.to_string())?;
        let instance_zone = self.handler.instance_zone().await;
        let zone = crate::memory::parse::parse_zone(
            arguments["timezone"]
                .as_str()
                .map(str::trim)
                .filter(|zone| !zone.is_empty())
                .or(instance_zone.name()),
        )
        .map_err(|error| error.to_string())?;
        let day = today.unwrap_or_else(|| self.handler.clock.today_in(&zone));
        let layers = self
            .handler
            .identity_answer_layers(
                &entities,
                &bot,
                crate::orientation::Answering::Nothing,
                day,
                crate::orientation::identity::Repair::No,
            )
            .await
            .map_err(|error| error.to_string())?
            .map_err(|_| "the observed bot does not exist")?;
        view["identity"] = Value::Object(
            layers
                .into_iter()
                .map(|layer| (layer.name.into(), layer.body))
                .collect(),
        );
        let board = self
            .handler
            .session_log
            .read(|view| {
                let owner = crate::session::owner_of(&view, &bot)?;
                jojobot_domain::log::sessions::find_without_sweeping(
                    view.sessions,
                    &owner,
                    self.handler.clock.now(),
                    today,
                )
            })
            .ok_or("the sessions State is not available")?
            .map_err(|error| error.to_string())?;
        let choices: Vec<_> = board
            .live
            .iter()
            .chain(board.offerable.iter())
            .map(crate::orientation::in_flight::choice_json)
            .collect();
        view["session"] = serde_json::json!({"choices":choices});
        Ok(view)
    }
}

fn decode<T: serde::de::DeserializeOwned>(arguments: Value) -> Result<T, String> {
    serde_json::from_value(arguments).map_err(|error| error.to_string())
}

fn body(result: rmcp::model::CallToolResult) -> Result<Value, String> {
    if let Some(value) = result.structured_content {
        return Ok(value);
    }
    let text = result.content.iter().find_map(|block| block.as_text());
    serde_json::from_str(&text.ok_or("the query returned no JSON")?.text)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests;
