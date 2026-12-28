//! **A hit as the answer serves it**: what was found, the words around the match, and what
//! surrounds it in the moment the question was asked of.

use jojobot_domain::memory::document;
use jojobot_domain::memory::search::Found;

use super::*;

/// The keys of a hit that lead from it to other things, which a call asks for.
const LINKS: [&str; 6] = [
    "edge",
    "edges",
    "refs",
    "derived_from",
    "stands_for",
    "superseded_by",
];

impl Shown<'_> {
    /// **Every hit says what it is** under `hit`, and carries what makes it actionable: the handle
    /// of a thing, the address of a claim, the id that takes a message.
    pub(super) fn row(&self, hit: &Hit) -> Value {
        let (now, passage) = (self.now, &hit.passage);
        let links = self.args.include_links == Some(true);
        let edges = |thing: &Entity| {
            let edges = links.then(|| now.edges_drawn_by(&thing.id));
            let edges = edges.unwrap_or_default();
            Value::from_iter(edges.iter().map(edge_json))
        };
        let mut row = match &hit.found {
            Found::Thing(thing) => {
                let holds = Reads::fields_from(now, &thing.id).unwrap_or_default();
                let typed = self.query.typed.as_ref();
                let answers = typed.and_then(|(declared, _)| declared.matched_by(&holds));
                let mut row = entity_json(thing);
                row["hit"] = "entity".into();
                row["edges"] = edges(thing);
                row["answers_type"] = answers.as_ref().map(answers_json).into();
                row[guard::TOLD_APART_BY] = holds.get(guard::TOLD_APART_BY).cloned().into();
                row
            }
            Found::Page(thing) => json!({
                "hit": "prose",
                "entity": entity_json(thing),
                "edges": edges(thing),
                "snippet": passage,
            }),
            Found::Claim(claim) => self.claim(claim, passage),
            // The body is not here: read_message takes the message whole.
            Found::Letter(message) => {
                let mut row = json!({
                    "hit": "message",
                    "id": message.id.as_str(),
                    "mailbox": box_name(&message.to),
                    "state": message.state.as_token(),
                    "sender": message.sender,
                    "subject": message.subject,
                    "sent_at": message.sent_at.to_string(),
                    "notes": message.notes,
                    "snippet": passage,
                });
                // A sender that finds its own mail in a box above it reads no notes the reader of
                // that box wrote (rule 139).
                let reader = self.query.mail.as_ref();
                if !reader.is_some_and(|reader| reader.reads_all_of(&message.to)) {
                    crate::mailboxes::wire::withhold_notes(&mut row);
                }
                row
            }
            Found::Beat {
                run,
                bot,
                working_on,
            } => json!({
                "hit": "session",
                "session": run.0,
                "bot": bot.as_str(),
                "working_on": working_on,
                "snippet": passage,
            }),
        };
        if let Some(said) = row.as_object_mut() {
            said.retain(|key, _| links || !LINKS.contains(&key.as_str()));
        }
        drop_empty(&mut row);
        row
    }

    /// A claim, with the thing it is filed on, the document it is a section of, and what became
    /// of the claim it was worked out from and of itself.
    fn claim(&self, claim: &Fact, passage: &str) -> Value {
        let (now, details) = (self.now, self.args.details == Some(true));
        let mut row = wire::listed_json(claim, self.as_of, None, details);
        if !details {
            row["content"] = passage.into();
        }
        for key in ["inserted_at", "subject"] {
            row[key] = Value::Null;
        }
        // Where a section stands in its document says nothing to a reader of a hit.
        for key in ["edges", document::ORDER, document::LEVEL] {
            row["fields"][key] = Value::Null;
        }
        let home = now.entity(&claim.home);
        let name = home.as_ref().map(|home| &home.name);
        row["hit"] = "fact".into();
        row["parent"] = json!({
            "id": claim.home.as_str(),
            "type": claim.home.kind().map(type_name),
            "name": name,
            "alternateName": home.as_ref().map(|home| &home.aliases),
        });
        if document::is_section(claim) {
            let holds = Reads::fields_from(now, &claim.home).unwrap_or_default();
            row["document"] = json!({
                "handle": claim.home.as_str(),
                "name": name,
                "one_liner": holds.get("one_liner"),
            });
        }
        // A source that cannot be read is never said to stand.
        let stands = |source: &FactAddress| {
            let source = now.claim_at(&source.to_string());
            match source.and_then(|at| Some(now.record(&at.record)?.claim.status)) {
                Some(FactStatus::Active) => "stands",
                Some(FactStatus::Archived) => "archived",
                None => "unreadable",
            }
        };
        row["source_standing"] = claim.derived_from.as_ref().map(stands).into();
        if claim.status == FactStatus::Archived {
            // Of the claims worked out from this one, one that stands took its place first.
            let later = now.built_on(&claim.address());
            let later = later.iter();
            let by = later.max_by_key(|later| later.status == FactStatus::Active);
            row["superseded_by"] = by.map(|by| by.address().to_string()).into();
        }
        row
    }
}

/// Drops every key and item that holds nothing.
fn drop_empty(value: &mut Value) -> bool {
    match value {
        Value::Object(fields) => {
            fields.retain(|_, value| !drop_empty(value));
            fields.is_empty()
        }
        Value::Array(items) => {
            items.retain_mut(|value| !drop_empty(value));
            items.is_empty()
        }
        Value::String(text) => text.is_empty(),
        Value::Null => true,
        _ => false,
    }
}

/// **The hits as they are read**: those on sections of one document together, where the first of
/// them stood. The page itself is cut in the order of the ranking.
pub(super) fn grouped(hits: &[&Value]) -> Value {
    let document = |at: usize| hits[at]["document"]["handle"].as_str();
    let place = |at: &usize| {
        let mut before = 0..*at;
        let first = document(*at).and_then(|own| before.find(|at| document(*at) == Some(own)));
        first.unwrap_or(*at)
    };
    let mut order: Vec<_> = (0..hits.len()).collect();
    order.sort_by_key(place);
    order.into_iter().map(|at| hits[at].clone()).collect()
}
