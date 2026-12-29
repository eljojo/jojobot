//! **The words and small decisions the operator's window and the verbs share**
//! (rule 498: one wording, never two copies). Each takes plain values and returns
//! text or a decision, so a page can call it without the store and without the MCP
//! crate; the MCP crate re-exports them from where they used to live.

use jojobot_domain::memory::document::{self, Section};
use jojobot_domain::memory::{EntityId, Fact, FactStatus};

/// The record that holds the instance's own settings.
const INSTANCE_RECORD: &str = jojobot_domain::memory::INSTANCE_RECORD;

/// The key on the instance record that holds the operator, as the handle of a
/// person.
const INSTANCE_OPERATOR_KEY: &str = jojobot_domain::memory::OPERATOR;

pub use jojobot_domain::memory::instance::{ZONE_KEY, frame_of_fields};

/// **The sentence for a record that names something other than a person as the
/// operator.** The operator is a person, so the handle the record holds does not
/// count, and the sentence says what it holds, its kind, and where a person is
/// written. The entity exists, so it never says there is none. The boot and a
/// post to that handle both carry this one sentence, so they cannot disagree.
pub fn operator_is_not_a_person(held: &EntityId) -> String {
    let kind = held.kind().map_or("unknown kind", |kind| kind.as_token());
    format!(
        "the instance's record holds '{held}' as its operator, which is a {kind} and not a \
         person, so there is no operator yet: capture {INSTANCE_OPERATOR_KEY} in sets with a \
         person's handle on {INSTANCE_RECORD}"
    )
}

/// One live section of a document: the record, its order key and the section it
/// holds.
pub struct Held<'a> {
    pub order: String,
    pub section: Section,
    pub fact: &'a Fact,
    /// For a chunk that carries a section on: the local id of the record that
    /// holds that section's heading.
    pub head: Option<&'a str>,
}

/// **The live sections among a document's records, in reading order.** A section
/// that was archived or taken back is not live: it stays readable by its address
/// and is left out of the page. **A chunk whose heading is not live is not live
/// either**: archiving a section takes the whole of it out. Ties in the order
/// key, which only a hand-written key can make, fall back to the record's id so
/// the page is still the same page every time it is read.
pub fn live_sections(facts: &[Fact]) -> Vec<Held<'_>> {
    let mut held: Vec<Held<'_>> = document::placed_in_order(facts)
        .into_iter()
        .filter(|fact| fact.status == FactStatus::Active)
        .filter_map(|fact| {
            let (order, section) =
                document::from_record(&fact.content, fact.details.as_deref(), &fact.fields)?;
            Some(Held {
                order,
                section,
                fact,
                head: fact
                    .fields
                    .get(document::CONTINUES)
                    .map(String::as_str)
                    .filter(|_| facts_continue(fact)),
            })
        })
        .collect();
    let heads: std::collections::BTreeSet<&str> = held
        .iter()
        .filter(|h| h.head.is_none())
        .map(|h| h.fact.id.0.as_str())
        .collect();
    held.retain(|h| h.head.is_none_or(|head| heads.contains(head)));
    held
}

/// **The markdown of one live section**, joined from its parts. This is the one
/// join of a section's text: `read_document` pages over it and the web page
/// concatenates it, so the two cannot disagree about what a document says.
pub fn section_text(held: &Held<'_>) -> String {
    document::join(std::slice::from_ref(&held.section))
}

/// **A document's whole live text**, as `read_document` returns it when it
/// fits in one answer: the live sections in reading order, each joined by
/// [`section_text`]. For a reader that is not a verb, such as the web page.
pub fn live_text(facts: &[Fact]) -> String {
    live_sections(facts).iter().map(section_text).collect()
}

fn facts_continue(fact: &Fact) -> bool {
    fact.fields
        .get(document::CONTINUES)
        .is_some_and(|value| !value.is_empty() && value != "false")
}

/// **What the words of a question promise.** A list of hits is what matched and never all that is
/// there, except for a handle: it is matched whole, so no hit under one means no such thing.
pub fn matching_note(is_a_handle: bool) -> &'static str {
    if is_a_handle {
        "this is a handle, matched whole — an empty answer means jojobot holds no such thing"
    } else {
        "words are matched loosely, by stem, and a query needs at least half of its terms, \
         rounded up, rather than all of them. So these are the records that MATCHED, not everything that \
         is here: an empty or thin answer can mean the wording missed rather than that \
         nothing was ever recorded. Try fewer words, or the words the record itself \
         would use, before concluding jojobot was never told."
    }
}

/// **What a reader that lists only entities and claims says of the hits it holds and does
/// not list**: how many, and where they are read. The count leads, so a reader can take it
/// off the line. The reader asks for no mail and no asker, so the only hits it holds and
/// does not list are in prose, and prose is the one source the line names. The way to read
/// them is the search verb, whose answer lists every hit kind, so the page and the verb name
/// one place.
pub fn not_listed_note(count: usize) -> String {
    format!(
        "{count} found in prose, which this page does not list. The search verb returns each \
         of them as a hit."
    )
}

/// **What that reader says when more was found than the answer it holds**: how many hits it
/// does not list, of every kind, so no source is named.
pub fn more_found_note(count: usize) -> String {
    format!(
        "{count} more found, which this page does not list. The search verb reads on past its \
         first hits."
    )
}

/// A day as a caller writes it. A blank is no day, and one that is no day is refused.
pub fn parse_date(raw: Option<&str>) -> Result<Option<jiff::civil::Date>, String> {
    let Some(named) = raw.map(str::trim).filter(|day| !day.is_empty()) else {
        return Ok(None);
    };
    named
        .parse()
        .map(Some)
        .map_err(|error| format!("date must be YYYY-MM-DD, got '{named}': {error}"))
}
