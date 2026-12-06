//! `read_document` — Read a document back as the markdown it was put as.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

use super::documents::{live_sections, section_text};
use super::*;
use crate::answer::compose::{Answer, Kind, Layer, Page, PageItem, Tier};
use jojobot_domain::memory::document;

/// Arguments to `read_document`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct ReadDocumentArgs {
    /// The document, `document:homer`.
    pub(crate) document: String,
    /// **The record to start from, counting from 0**, when a document is too
    /// long for one answer; a section cut for size is one record per piece. The
    /// answer names the next in `next_offset`.
    #[serde(default)]
    pub(crate) offset: Option<usize>,
    /// **Read the document as it stood then**: a day, `YYYY-MM-DD`, meaning the
    /// end of that day in your zone, or an instant such as
    /// `2026-08-03T12:00:00Z`. Each section reads in the wording, place and
    /// archive state it had at that moment; a section made later is absent and
    /// one archived later is there. The answer names the moment it used. Leave it
    /// off to read the document as it stands.
    #[serde(default)]
    pub(crate) as_of: Option<String>,
    /// **Your session id**, exactly as the boot door returned it. Pass it on
    /// every call — it is what tells jojobot which bot is asking. Reads are
    /// attributed, never journalled.
    #[serde(default)]
    pub(crate) sid: Option<String>,
}

/// Read a document as one markdown page, or as many parts as it takes.
#[tool_router(router = read_document_router, vis = "pub(crate)")]
impl Jojobot {
    #[tool(
        description = "Read a document as markdown: its live sections joined in order, byte \
                       for byte as they were put, as one markdown string, with the `addresses` \
                       of the sections shown, in order: the address update_fact edits and put_document places after. \
                       Archived sections are left out and counted as \
                       `archived_sections_left_out`; recall the document with facts reads them. A document longer than one answer comes back in parts: \
                       the sections from `offset` that fit, with `next_offset` and a \
                       not_shown block naming the call that reads the rest. The document's \
                       own name and its keys ride beside the text, never inside it: one_liner \
                       says what it is, stale_after the day past which it promises nothing, \
                       resource the page it mirrors. `as_of` (a day or an instant) reads the document as \
                       it stood then: each section in the wording, place and archive state it \
                       had, a section made later absent, and the answer names the moment it \
                       used. A document that does not exist is a blocked result with \
                       candidates."
    )]
    pub(crate) async fn read_document(
        &self,
        Parameters(args): Parameters<ReadDocumentArgs>,
    ) -> Result<CallToolResult, McpError> {
        let caller = match self.caller(args.sid.as_deref()) {
            Ok(caller) => caller,
            Err(refused) => return Ok(refused),
        };
        // **Resolved before the kind is judged**: a document that is a member of a
        // numbered collection is read by its number, as `recall` reads it.
        let subject = match self.current_handle(&EntityId::person(&args.document)).await {
            Ok(subject) => subject,
            Err(e) => return memory_declined("read_document", e),
        };
        if subject.kind() != Some(EntityKind::DOCUMENT) {
            return memory_declined(
                "read_document",
                MemoryError::InvalidQuery(format!(
                    "'{}' is not a document: read_document reads a `document:homer` thing",
                    args.document
                )),
            );
        }
        let as_of = match args.as_of.as_deref() {
            None => None,
            Some(asked) => {
                let moment = match self.moment_of(asked, caller.as_ref()).await {
                    Ok(moment) => moment,
                    Err(e) => return memory_declined("read_document", e),
                };
                match self.facts_as_of(&subject, moment).await {
                    Ok(then) => Some((asked.trim().to_string(), then)),
                    Err(e) => return memory_declined("read_document", e),
                }
            }
        };
        let facts = match &as_of {
            Some((_, then)) => then.facts.clone(),
            None => match self.reads.recall(&subject).await {
                Ok(facts) => facts,
                Err(e) => return memory_declined("read_document", e),
            },
        };
        let thing = match self.reads.scan_entity(&subject).await {
            Ok(Some(scanned)) => scanned,
            Ok(None) => {
                return memory_declined(
                    "read_document",
                    MemoryError::UnknownEntity {
                        attempted: subject.to_string(),
                        nearest: Vec::new(),
                    },
                );
            }
            Err(e) => return memory_declined("read_document", e),
        };
        let live = live_sections(&facts);
        // Every record that is a section and is not live: archived on its own, or
        // the chunk of a section whose heading was.
        let archived = facts
            .iter()
            .filter(|fact| document::is_section(fact))
            .count()
            - live.len();
        let offset = args.offset.unwrap_or(0).min(live.len());

        let mut body = serde_json::json!({
            "document": subject.as_str(),
            "name": thing.entity.as_ref().map(|entity| entity.name.clone()),
            "sections": live.len(),
            "archived_sections_left_out": (archived > 0).then_some(archived),
        });
        let fields: serde_json::Map<String, serde_json::Value> = thing
            .fields
            .iter()
            .filter(|(key, _)| ["one_liner", "stale_after", "resource"].contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), serde_json::Value::from(value.as_str())))
            .collect();
        if !fields.is_empty() {
            body["fields"] = fields.into();
        }
        if offset > 0 {
            body["offset"] = offset.into();
        }
        if let Some((asked, then)) = &as_of {
            body["as_of"] = serde_json::json!({
                "asked": asked,
                "moment": then.moment.to_string(),
            });
            if !then.unplaced.is_empty() {
                // **Named, never vouched for**: these sections rest on a write
                // the store kept before it stamped its writes.
                body["as_of"]["unplaced"] = then
                    .unplaced
                    .iter()
                    .map(|id| serde_json::Value::from(id.0.as_str()))
                    .collect::<Vec<_>>()
                    .into();
            }
        }

        // Each section is charged what it adds to the served `markdown` and
        // `addresses`: its text as the JSON string it rides in, and its address.
        // The page serves the addresses; the text is read back from the kept ones.
        let texts: std::collections::HashMap<String, String> = live[offset..]
            .iter()
            .map(|held| (held.fact.address().to_string(), section_text(held)))
            .collect();
        let items: Vec<PageItem> = live[offset..]
            .iter()
            .map(|held| {
                let address = held.fact.address().to_string();
                let text = &texts[&address];
                let cost = serde_json::Value::from(text.as_str())
                    .to_string()
                    .chars()
                    .count()
                    - 2
                    + answer::served_len(&serde_json::Value::from(address.as_str()));
                PageItem::new(serde_json::Value::from(address)).served_as(cost)
            })
            .collect();
        body["markdown"] = "".into();
        // The pointer to the next part is reserved at its widest.
        body["next_offset"] = usize::MAX.into();
        let page = Layer::items(
            "addresses",
            Kind::Core,
            Tier::High,
            "read_document",
            Page {
                items,
                what: "sections",
                offset,
                limit: usize::MAX,
                total: live.len(),
                not_shown: "not_shown",
                by_id: None,
            },
        );
        let mut body = answer::compose_read(&Answer::new(body, vec![page])).served;
        let shown: Vec<String> = body["addresses"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|address| address.as_str().map(str::to_string))
            .collect();
        body["markdown"] = shown
            .iter()
            .map(|address| texts[address].as_str())
            .collect::<String>()
            .into();
        let end = offset + shown.len();
        if end < live.len() {
            body["next_offset"] = end.into();
        } else if let Some(served) = body.as_object_mut() {
            served.remove("next_offset");
        }
        answer::mark_over_read(&mut body);
        json_result(&body)
    }
}
