//! Keep native answers across dispatch; MCP transport starts after selection.

use std::{borrow::Cow, collections::HashMap, future::Future, pin::Pin, sync::Arc};

use rmcp::{
    ErrorData,
    handler::server::{tool::ToolCallContext, wrapper::Parameters},
    model::Tool,
};

use super::compose::Answer;

pub(crate) type Answered<'a> = Pin<Box<dyn Future<Output = Result<Answer, ErrorData>> + Send + 'a>>;
type Handler<S> = dyn for<'a> Fn(ToolCallContext<'a, S>) -> Answered<'a> + Send + Sync;

#[derive(Clone)]
pub(crate) struct Route<S> {
    pub(crate) attr: Tool,
    pub(crate) call: Arc<Handler<S>>,
}

/// The tool metadata and its native handler share one registration.
#[derive(Clone)]
pub struct Router<S> {
    pub(crate) map: HashMap<Cow<'static, str>, Route<S>>,
}

impl<S: Send + Sync + 'static> Default for Router<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Send + Sync + 'static> Router<S> {
    pub fn new() -> Self {
        Self {
            map: HashMap::new(),
        }
    }

    pub(crate) fn with_route<A, H>(mut self, (attr, handler): (Tool, H)) -> Self
    where
        A: serde::de::DeserializeOwned + Send + 'static,
        H: for<'a> Fn(&'a S, Parameters<A>) -> Answered<'a> + Send + Sync + 'static,
    {
        let handler = Arc::new(handler);
        let call: Arc<Handler<S>> = Arc::new(move |context| {
            let handler = handler.clone();
            Box::pin(async move {
                let arguments = rmcp::handler::server::tool::parse_json_object(
                    context.arguments.unwrap_or_default(),
                )?;
                handler(context.service, Parameters(arguments)).await
            })
        });
        self.map.insert(attr.name.clone(), Route { attr, call });
        self
    }

    pub(crate) fn with_input_route<A, H>(mut self, (attr, handler): (Tool, H)) -> Self
    where
        A: serde::de::DeserializeOwned + Send + 'static,
        H: for<'a> Fn(&'a S, Parameters<A>, rmcp::model::JsonObject) -> Answered<'a>
            + Send
            + Sync
            + 'static,
    {
        let handler = Arc::new(handler);
        let call: Arc<Handler<S>> = Arc::new(move |context| {
            let handler = handler.clone();
            Box::pin(async move {
                let input = context.arguments.unwrap_or_default();
                let arguments = rmcp::handler::server::tool::parse_json_object(input.clone())?;
                handler(context.service, Parameters(arguments), input).await
            })
        });
        self.map.insert(attr.name.clone(), Route { attr, call });
        self
    }

    pub fn has_route(&self, name: &str) -> bool {
        self.map.contains_key(name)
    }

    pub fn get(&self, name: &str) -> Option<&Tool> {
        self.map.get(name).map(|route| &route.attr)
    }

    pub fn list_all(&self) -> Vec<Tool> {
        let mut tools: Vec<_> = self.map.values().map(|route| route.attr.clone()).collect();
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        tools
    }
}

impl<S> std::ops::Add for Router<S> {
    type Output = Self;

    fn add(mut self, other: Self) -> Self {
        self.map.extend(other.map);
        self
    }
}
