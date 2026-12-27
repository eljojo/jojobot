//! `put_document` — Write a markdown file onto a document, one record per section.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

use super::claim_room::RecordRoom;
use super::declined::TokenSlot;
use super::documents::{document_receipt, keys_behind, live_sections, run_of};
use super::writing::{Halt, Writing};
use super::written::{Refused, scan};
use super::*;
use crate::changed::Changed;
use jojobot_domain::log::RecordId;
use jojobot_domain::log::claims::{Reads, State, turn::Turn};
use jojobot_domain::memory::document::{self, Section};
use jojobot_domain::memory::{mention, numbered};

/// **The widest order key a section can be minted.** The size check measures a
/// section's record with a key this long, so a key that is shorter once minted
/// never takes a record that passed over the line.
const WIDEST_ORDER_KEY: usize = 32;

/// Arguments to `put_document`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct PutDocumentArgs {
    /// The document to write onto, `document:homer`. **It must already exist**:
    /// a document jojobot does not know comes back with candidates and nothing
    /// is written. Make it with `add_entity` first, kind `document`; its `name`
    /// is its title.
    pub(crate) document: String,
    /// **The whole markdown file**, as it should read back. It is split at its
    /// headings (`#` to `######`, not inside a fenced block of code) and each
    /// heading with what sits under it becomes one claim on the document. A
    /// section too long for one claim is cut into pieces that read back whole.
    /// Reading it back with `read_document` returns these exact bytes.
    ///
    /// A `@kind:slug` outside a code span or fence links to a thing that exists
    /// and is refused when it names nothing; inside code it is literal.
    /// Use `@<collection>/<N>` to link the member holding N; a missing number
    /// is refused with the numbers held.
    #[serde(default)]
    pub(crate) markdown: Option<String>,
    /// **Put the document back as it stood at a moment, instead of writing a
    /// file**: a day, `YYYY-MM-DD`, meaning the end of that day in your zone, or
    /// an instant. Send this OR `markdown`, never both; with this, `after` and
    /// `markdown` are not needed. A section that differs is edited back to its
    /// old wording. One archived since, or with testimony in either version,
    /// comes back as a new claim that names the old one in `derived_from`, and
    /// a standing one is archived. A section made since is archived. History is
    /// never rewritten. Read the moment first with `read_document` and `as_of`.
    #[serde(default)]
    pub(crate) restore_to: Option<String>,
    /// **The operator has confirmed a restore over their own words.** A restore
    /// that would change a section whose wording is testimony is refused whole
    /// without this, naming those sections. Only meaningful with `restore_to`.
    #[serde(default)]
    pub(crate) confirmed_by_user: Option<bool>,
    /// **A section's address**, `document:homer#local-id`: write the new sections
    /// right after it. **Required when the document already has sections**, so
    /// that putting an edited file again cannot silently double the document.
    /// To change a section that is there, edit its claim with `update_fact`;
    /// to take one away, archive its claim.
    #[serde(default)]
    pub(crate) after: Option<String>,
    /// `testimony` (the operator said these words), `observation` (you READ
    /// them in a system of record, so `source` is required) or `inference`
    /// (you wrote or derived them; the default). One provenance covers every
    /// section of the call.
    #[serde(default)]
    pub(crate) provenance: Option<String>,
    /// **The system the document was read from**, for an `observation`: stored on
    /// every section as its `read_from`, the same field `capture` takes under that
    /// name. It is not where an entity came from, which is `add_entity`'s `source`.
    #[serde(default)]
    pub(crate) source: Option<String>,
    /// **What was read there**, when it has a reference: an id, a path, a line.
    /// Stored on every section as its `read_ref`, the field `capture` takes under
    /// that name.
    #[serde(default)]
    pub(crate) source_ref: Option<String>,
    /// The day the sections were made, `YYYY-MM-DD`. Defaults to the day your
    /// run is in.
    #[serde(default)]
    pub(crate) recorded_at: Option<String>,
    #[schemars(description = crate::arguments::clauses::sid_clause!())]
    #[serde(default)]
    pub(crate) sid: Option<String>,
    #[schemars(description = concat!(crate::arguments::clauses::request_id_clause!(), " For a put of markdown, whose sections commit together; restore_to takes none because restoring twice writes nothing the second time."))]
    // Read by the dispatch from the raw arguments, before the verb runs; the field
    // is here so the verb publishes the argument.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) request_id: Option<String>,
}

/// Write a markdown file onto a document, one record per section.
impl Jojobot {
    pub(crate) fn put_document_router() -> ToolRouter<Self> {
        ToolRouter::new().with_route((Self::put_document_tool_attr(), Self::put_document))
    }

    #[tool(
        description = "Write a whole markdown file onto a document: it is split at its \
                       headings and every heading with what sits under it is stored as one \
                       claim on the document, in order, each with its own address, history and \
                       provenance. read_document returns the file byte for byte; update_fact \
                       edits one section and leaves the others untouched. A section too long \
                       for one claim is cut at the last blank line, else line end, else \
                       character that fits, never inside a fenced block. The document \
                       must already exist (add_entity, kind document). Onto a document with \
                       sections the call is refused unless it names `after`, a section's \
                       address, so an edited file put twice cannot double the text. \
                       `restore_to` (a day or an instant) instead of `markdown` puts the \
                       document back as `read_document` showed it then: a section that differs is \
                       edited back to its old wording; one archived since, or with testimony in \
                       either version, comes back as a new claim that names the old one as what it \
                       derives from, and a standing one is archived; one made since is \
                       archived; over testimony it needs \
                       `confirmed_by_user`. Every \
                       section's size and links are checked before any is written. \
                       The sections commit together or none are written. Answers with a receipt, \
                       not the text. The receipt's `changed` lists changes, or is `nothing` or \
                       `not_read`. A `request_id` returns the first receipt on a resend and \
                       writes no section twice."
    )]
    pub(crate) async fn put_document(
        &self,
        Parameters(args): Parameters<PutDocumentArgs>,
    ) -> Result<Answer, McpError> {
        Halt::settle(self.put_document_call(args).await)
    }

    async fn put_document_call(&self, args: PutDocumentArgs) -> Result<Answer, Halt> {
        let call = self.writing("put_document", args.sid.as_deref()).await?;
        match (args.markdown.as_deref(), args.restore_to.as_deref()) {
            (Some(markdown), None) => self.put_markdown(&call, &args, markdown).await,
            (None, Some(asked)) => {
                let day = call.day(args.recorded_at.as_deref()).await?;
                let confirmed = args.confirmed_by_user.unwrap_or(false);
                self.restore_document(&call, &args.document, asked, confirmed, day)
                    .await
            }
            (Some(markdown), None) => markdown,
        };
        let provenance = parse_provenance(args.provenance.as_deref())?;
        let mut read_fields = std::collections::BTreeMap::new();
        for (key, sent) in [
            (jojobot_domain::memory::READ_FROM, args.source.as_deref()),
            (jojobot_domain::memory::READ_REF, args.source_ref.as_deref()),
        ] {
            if let Some(value) = sent.filter(|v| !v.trim().is_empty()) {
                read_fields.insert(key.to_string(), value.to_string());
            }
        }
        // A badly formed address is an error of the call, not a blocked write.
        let after = match args.after.as_deref() {
            None => None,
            Some(named) => Some((
                named.to_string(),
                FactAddress::parse(named).map_err(crate::answer::lane_error)?,
            )),
        };
        let asked = Asked {
            document: args.document.clone(),
            markdown: markdown.to_string(),
            after,
            provenance,
            read_fields,
            recorded_at: call.day(args.recorded_at.as_deref()).await?,
            session: call.caller.sid.as_str().to_string(),
        };
        let me = self.clone();
        let put = self
            .in_a_turn(call, move |turn| me.sections_put(turn, asked))
            .await;
        let put = put.map_err(|refused| refused.halt(call.verb, &TokenSlot::default()))?;
        call.beat(put.subject.as_str()).await;
        let mut body = serde_json::json!({
            "document": put.subject.as_str(),
            "sections": put.addresses.len(),
            "first": put.addresses.first(),
            "last": put.addresses.last(),
            "addresses": &put.addresses,
            "bytes": markdown.len(),
        });
        if put.cut_for_size > 0 {
            body["cut_for_size"] = put.cut_for_size.into();
        }
        let holds = format!(
            "{} written on {}, in order, at the `addresses` listed. read_document returns the \
             file; update_fact on a section's address edits that section alone, and with \
             `after` moves it.",
            crate::answer::counted(put.addresses.len(), "section", "sections"),
            put.subject
        );
        Ok(document_receipt(call, body, put.changed, holds))
    }

    /// The decision of a put: see [`Self::put_markdown`].
    fn sections_put(&self, turn: &mut Turn<'_>, asked: Asked) -> Result<(Put, String), Refused> {
        let subject = document_named(&turn.now, &asked.document)?;
        let held = Reads::recall_from(&turn.now, &subject)?;
        let live = live_sections(&held);
        // What the new sections sit behind and before: the order keys, and the edges whose
        // seams the put joins.
        let mut behind: Option<(document::Edges, Option<String>)> = None;
        // Which section they follow, `None` for a document that holds none.
        let follows = match &asked.after {
            None if live.is_empty() => None,
            None => {
                return Err(MemoryError::InvalidFact(format!(
                    "{} already has {} live sections, and putting a file onto it with no \
                     `after` would write its text a second time. Two ways forward: name \
                     `after`, the address of the section the new ones follow (`after` adds \
                     and replaces nothing; read_document lists the addresses), or edit a \
                     section that is there with update_fact on its address",
                    asked.document,
                    live.len()
                ))
                .into());
            }
            Some((named, address)) => {
                let Some(at) = live
                    .iter()
                    .position(|h| h.fact.home == address.home && h.fact.id == address.local)
                else {
                    return Err(MemoryError::InvalidFact(format!(
                        "'{named}' is not a live section of {}: `after` names the address \
                         of one of its sections. {}",
                        asked.document,
                        if live.is_empty() {
                            "It has none yet, so leave `after` off".to_string()
                        } else {
                            format!("Its sections start at {}", live[0].fact.address())
                        }
                    ))
                    .into());
                };
                // Behind the whole section `after` names: its chunks stay with it.
                let end = *run_of(&live, at).last().expect("a run holds its section");
                behind = Some((
                    live[end].section.edges.clone(),
                    live.get(end + 1)
                        .map(|next| next.section.edges.lead.clone()),
                ));
                Some(end)
            }
        };

        let sections = document::split(&asked.markdown)
            .map_err(|e| MemoryError::InvalidFact(e.to_string()))?;
        if sections.is_empty() {
            return Err(MemoryError::InvalidFact(
                "the markdown is empty: there is nothing to put".into(),
            )
            .into());
        }

        // **Each section is cut to what one claim on this document can carry**, measured by
        // the write guard's own arithmetic, before any of them is written.
        let room = scan(&turn.now, &subject)?.and_then(RecordRoom::of);
        let ordinal = held.len() + asked.markdown.len().min(99_999);
        let widest = "z".repeat(WIDEST_ORDER_KEY);
        let record_of = |section: &Section, order: &str| {
            let mut new = NewFact::about(
                subject.clone(),
                section.first_line.clone(),
                asked.recorded_at,
            );
            new.details = (!section.body.is_empty()).then(|| section.body.clone());
            new.provenance = asked.provenance;
            new.fields = document::record_fields(section, order);
            if section.continues {
                // The longest id a heading's own record could wear.
                new.fields
                    .insert(document::CONTINUES.to_string(), "f99999".to_string());
            }
            new.fields.extend(asked.read_fields.clone());
            new.session = Some(asked.session.clone());
            new
        };
        let mut chunks: Vec<Section> = Vec::new();
        let sections_in_all = sections.len();
        for (at, section) in sections.into_iter().enumerate() {
            let pieces = match &room {
                Some(room) => document::fit(section.clone(), &mut |piece| {
                    self.record_passes(room, &record_of(piece, &widest), ordinal)
                }),
                None => Ok(vec![section.clone()]),
            };
            let pieces = pieces.map_err(|too_big| {
                let sizes = room
                    .as_ref()
                    .map(|room| {
                        self.record_size_and_room(room, &record_of(&too_big.unit, &widest), ordinal)
                    })
                    .unwrap_or_default();
                section_too_big(
                    &asked.document,
                    (at + 1, sections_in_all),
                    &section.first_line,
                    &too_big,
                    sizes,
                )
            })?;
            chunks.extend(pieces);
        }
        let orders =
            keys_behind(&live.iter().collect::<Vec<_>>(), follows, chunks.len()).map_err(|e| {
                MemoryError::InvalidFact(format!(
                    "no room is left to place the new sections there: {e}"
                ))
            })?;
        let mut facts: Vec<NewFact> = chunks
            .iter()
            .zip(&orders)
            .map(|(chunk, order)| record_of(chunk, order))
            .collect();
        // Every mention in the whole file is checked before a word is written.
        let words: Vec<&str> = facts
            .iter()
            .flat_map(|new| std::iter::once(&new.content).chain(new.details.as_ref()))
            .map(String::as_str)
            .collect();
        words_resolve(&turn.now, &facts, &words)?;
        // The sections of one put are one write.
        let together = words.iter().map(ToString::to_string).collect();
        turn.holds_together(together);
        // The new sections meet the ones already there at both ends, and the existing bytes
        // are never touched.
        if let Some((old, next_lead)) = behind {
            let edges_of = |new: &NewFact| {
                new.fields
                    .get(document::EDGES)
                    .and_then(|encoded| document::Edges::decode(encoded))
            };
            if let Some(mut edges) = facts.first().and_then(edges_of) {
                edges.lead = document::lead_behind(Some(&old.tail), &edges.lead);
                facts[0]
                    .fields
                    .insert(document::EDGES.to_string(), edges.encode());
            }
            let last = facts.len() - 1;
            if let Some(mut edges) = edges_of(&facts[last]) {
                edges.tail = document::tail_before(&edges.tail, next_lead.as_deref());
                facts[last]
                    .fields
                    .insert(document::EDGES.to_string(), edges.encode());
            }
        }
        // **The document as it stands before the first section is written**,
        // for the receipt's account of which sections the write added.
        let before = self.as_it_stands(&subject).await;
        let mut continuation_of = std::collections::BTreeMap::new();
        let mut heading = 0;
        for (at, chunk) in chunks.iter().enumerate() {
            if chunk.continues {
                continuation_of.insert(at, heading);
            } else {
                heading = at;
            }
        }
        let job = self.capture_job(
            &jojobot_domain::actor::Actor::Bot(caller.bot.clone()),
            std::sync::Arc::new(super::reads_left::ReadsLeft::default()),
        );
        let written = jojobot_domain::log::claims::job::within(
            job,
            self.writes.capture_many(facts, continuation_of),
        )
        .await;
        let facts = match written {
            Ok(Guarded::Written(facts)) => facts,
            Ok(Guarded::Blocked {
                attempted,
                candidates,
            }) => {
                return Ok(blocked_result(
                    &attempted,
                    &candidates,
                    Blocked::MustExist("put_document"),
                ));
            }
            Err(error) => return memory_declined("put_document", error),
        };
        let landed: Vec<FactAddress> = facts.iter().map(|fact| fact.address()).collect();

        let before = scan(&turn.now, &subject)?;
        let mut addresses = Vec::with_capacity(facts.len());
        let mut heading = None;
        for (mut new, chunk) in facts.into_iter().zip(&chunks) {
            if chunk.continues {
                let heading: &RecordId = heading.as_ref().ok_or_else(|| {
                    MemoryError::InvalidFact("a continuation must follow its heading".into())
                })?;
                let heading = turn.fact(heading)?.id.0;
                new.fields.insert(document::CONTINUES.to_string(), heading);
            }
            let record = turn.capture(new)?;
            addresses.push(turn.fact(&record)?.address().to_string());
            if !chunk.continues {
                heading = Some(record);
            }
        }
        let changed = Changed::of_thing(before.as_ref(), scan(&turn.now, &subject)?.as_ref());
        let landed = serde_json::json!({ "addresses": &addresses }).to_string();
        let cut_for_size = chunks.iter().filter(|c| c.continues).count();
        Ok((
            Put {
                subject,
                addresses,
                cut_for_size,
                changed,
            },
            landed,
        ))
    }
}

/// What a put asks, in the types the decision reads.
struct Asked {
    document: String,
    markdown: String,
    /// The address as sent, and what it parses to.
    after: Option<(String, FactAddress)>,
    provenance: Provenance,
    read_fields: std::collections::BTreeMap<String, String>,
    recorded_at: jiff::civil::Date,
    session: String,
}

/// What a put wrote.
struct Put {
    subject: EntityId,
    addresses: Vec<String>,
    cut_for_size: usize,
    changed: Changed,
}

/// **The document a caller named**, under the handle it wears now: a former
/// name or a member's number lands on it, and any other kind of thing is refused.
pub(super) fn document_named(state: &State, named: &str) -> Result<EntityId, MemoryError> {
    let sent = EntityId::person(named);
    // A member's number names the member that holds it.
    let subject = match numbered::numbered_handle(&sent) {
        Some(_) => state.resolved_entity(&sent).map(|held| held.id),
        None => state.canonical_handle(sent.as_str()),
    }
    .unwrap_or(sent);
    if subject.kind() != Some(EntityKind::DOCUMENT) {
        return Err(MemoryError::InvalidFact(format!(
            "'{named}' is not a document: put_document writes onto a `document:homer` thing, \
             made with add_entity (kind document)"
        )));
    }
    Ok(subject)
}

/// **Every mention in the words of these new records names a thing**, asked
/// of all of them before the first is written.
pub(super) fn words_resolve<'a>(
    state: &State,
    facts: impl IntoIterator<Item = &'a NewFact>,
    beside: &[&str],
) -> Result<(), MemoryError> {
    facts
        .into_iter()
        .find_map(|new| {
            mention::refusal_for_words(
                &state.kind_set(),
                &new.content,
                new.details.as_deref(),
                beside,
                &jojobot_domain::log::claims::Written(state),
            )
        })
        .map_or(Ok(()), Err)
}

fn section_too_big(
    document: &str,
    at: (usize, usize),
    heading: &str,
    too_big: &document::TooBig,
    sizes: (usize, usize),
) -> MemoryError {
    let (place, of) = at;
    let (size, room) = sizes;
    let name = if heading.trim().is_empty() {
        format!("section {place} of {of} (the text before the first heading)")
    } else {
        format!("section {place} of {of} ('{}')", heading.trim())
    };
    MemoryError::InvalidFact(if too_big.fenced {
        format!(
            "{name} holds a fenced block that does not fit in one record: as a record reads \
             it, the block is {size} characters, and one record on {document} can carry \
             {room}. A fenced block is never cut. Two ways through: split the block into \
             several fenced blocks, each with its own opening and closing fence and each \
             under {room} characters; or keep the code as a page outside the store and put a \
             line in the section that says where it is"
        )
    } else {
        format!(
            "{name} cannot be stored: not one character of it fits beside the document's own \
             name, aliases and keys. A record on {document} would be {size} characters, and \
             one can carry {room}. Two ways through: shorten the name or the aliases of \
             {document} with update_entity; or take keys off it with update_fact and \
             clear_fields"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(too_big: &document::TooBig, heading: &str) -> String {
        match section_too_big("document:homer", (3, 7), heading, too_big, (4_000, 900)) {
            MemoryError::InvalidFact(said) => said,
            other => panic!("an invalid fact is what a caller is told: {other:?}"),
        }
    }

    fn unit(fenced: bool) -> document::TooBig {
        let section = document::split("# Unit\n\nbody\n")
            .expect("splits")
            .remove(0);
        document::TooBig {
            unit: Box::new(section),
            fenced,
        }
    }

    /// **One builder serves both causes, and each says its own.** A piece with no
    /// room even for its first character is the document's own name, aliases and
    /// keys, so the ways through shrink those; a fenced block is the section's own
    /// text, so the ways through change the block. Each names the section by place
    /// and heading and gives the size against the room.
    #[test]
    fn the_refusal_names_the_cause_the_section_and_the_sizes() {
        let name_and_keys = refusal(&unit(false), "## Setup");
        assert!(name_and_keys.contains("section 3 of 7"), "{name_and_keys}");
        assert!(name_and_keys.contains("## Setup"), "{name_and_keys}");
        assert!(
            name_and_keys.contains("4000") && name_and_keys.contains("900"),
            "{name_and_keys}"
        );
        assert!(name_and_keys.contains("update_entity"), "{name_and_keys}");
        assert!(name_and_keys.contains("clear_fields"), "{name_and_keys}");
        assert!(!name_and_keys.contains("fenced"), "{name_and_keys}");

        let block = refusal(&unit(true), "## Setup");
        assert!(block.contains("section 3 of 7"), "{block}");
        assert!(block.contains("4000") && block.contains("900"), "{block}");
        assert!(block.contains("split"), "{block}");
        assert!(block.contains("outside"), "{block}");
        assert!(!block.contains("update_entity"), "{block}");
    }

    /// A section with no heading of its own (the text before the first heading)
    /// is named by its place and says so, instead of an empty pair of quotes.
    #[test]
    fn a_section_with_no_heading_is_named_by_its_place() {
        let said = refusal(&unit(true), "  ");
        assert!(said.contains("section 3 of 7"), "{said}");
        assert!(said.contains("before the first heading"), "{said}");
        assert!(!said.contains("''"), "{said}");
    }
}
