//! **How jojobot answers** — the success envelope, and the one refusal that
//! belongs to no context.
//!
//! `refuse` builds the common blocked envelope, and `misused` handles arguments that are each
//! fine and wrong together. The refusal's words and extra fields live with its context.

use super::*;

pub(crate) mod compose;
#[cfg(test)]
mod compose_tests;
mod delivery;
#[cfg(test)]
mod delivery_tests;
#[cfg(test)]
mod receipt_selection_tests;
#[cfg(test)]
#[path = "answer/refusal_tests.rs"]
mod refusal_tests;
pub mod routes;
#[cfg(test)]
mod selection_tests;

/// **The envelope of every refusal.** `extra` is what the context adds; what it says itself of
/// the envelope's own keys stands.
pub(crate) fn refuse(
    code: &'static str,
    way: impl Into<WayForward>,
    attempted: Option<serde_json::Value>,
    mut extra: serde_json::Value,
) -> compose::Answer {
    let fields = extra.as_object_mut().expect("refusal fields are an object");
    fields.entry("status").or_insert("blocked".into());
    fields.entry("refusal_code").or_insert(code.into());
    fields.entry("wrote").or_insert(false.into());
    if let Some(attempted) = attempted {
        fields.entry("attempted").or_insert(attempted);
    }
    let way = way.into();
    if let Some(fix_by) = way.fix_by {
        fields.insert(FixBy::KEY.into(), fix_by.as_token().into());
    }
    fields.insert("how_to_proceed".into(), way.text.into());
    compose::Answer::new(extra, Vec::new())
}

/// **What a refusal unlocks — never a deficit to avoid** (decision log 261,
/// 262). Every `status: "blocked"` body on this surface carries one, built
/// through this type rather than a bare `String`, so a caller sees a next
/// move and never a rejection with nothing behind it.
///
/// **The constructor is the only door, and it is the mechanism**: nothing
/// converts an empty or blank string into a `WayForward`. A refusal built
/// with no way forward is not a smaller answer — it is the exact failure
/// this type exists to make impossible, so it panics at the moment somebody
/// tries to build one rather than shipping it to a caller who has to notice
/// on their own. A session that has never read decision log 261 still
/// cannot write a bare rejection, because the type refuses to hold one.
pub(crate) struct WayForward {
    pub(crate) text: String,
    /// Who gets the call past the refusal, where that is known.
    pub(crate) fix_by: Option<FixBy>,
}

pub(crate) use jojobot_domain::memory::FixBy;

impl WayForward {
    pub(crate) fn new(fix_by: Option<FixBy>, text: impl Into<String>) -> Self {
        let text = text.into();
        assert!(
            !text.trim().is_empty(),
            "a refusal was built with no way forward — every blocked result must say what it \
             unlocks (decision log 261, 262)",
        );
        WayForward { text, fix_by }
    }

    /// A refusal only a person can resolve: stored damage, or a decision that
    /// is theirs. Sending the call again will not help.
    pub(crate) fn person(text: impl Into<String>) -> Self {
        Self::new(Some(FixBy::Person), text)
    }

    /// A refusal the same call gets past: what it judged moved while it ran, or a store could
    /// not be read.
    pub(crate) fn retry(text: impl Into<String>) -> Self {
        Self::new(Some(FixBy::Retry), text)
    }
}

/// A bare sentence means the call must change.
impl<T: Into<String>> From<T> for WayForward {
    fn from(text: T) -> Self {
        Self::new(Some(FixBy::Change), text)
    }
}

/// A call that is no call: an argument that does not parse.
pub(crate) fn malformed(message: impl Into<std::borrow::Cow<'static, str>>) -> McpError {
    let data = serde_json::json!({"refusal_code": "ProtocolError"});
    McpError::invalid_params(message, Some(data))
}

/// **The one backstop for a domain error** that a verb surfaces as a protocol error. A fault of
/// the store says the boundary's words, and its own account is logged; every other kind says its
/// own.
pub(crate) fn lane_error(error: MemoryError) -> McpError {
    use crate::boundary;
    let message = match &error {
        MemoryError::Store(why) => boundary::store_failed("this call", why),
        MemoryError::StoredDamage { what, .. } => boundary::damaged("this call", what),
        MemoryError::Refused(rule) => boundary::refused("this call", rule),
        MemoryError::Conflict => boundary::conflict("this call", &error.to_string()),
        _ => error.to_string(),
    };
    let (code, word, side) = crate::memory::declined::kind_of(&error);
    let mut data = serde_json::json!({"refusal_code": code});
    if let Some(word) = word {
        data[FixBy::KEY] = word.as_token().into();
    }
    McpError::new(side, message, Some(data))
}

/// The SDK's parameter failure stays an error result with its original text.
pub(crate) fn parameter_error(
    message: impl Into<std::borrow::Cow<'static, str>>,
) -> CallToolResponse {
    let message: std::borrow::Cow<'static, str> = message.into();
    let mut result = CallToolResult::error(vec![ContentBlock::text(message)]);
    result.structured_content = Some(serde_json::json!({"refusal_code":"InvalidArguments"}));
    result.into()
}

/// **What a refusal says first when the call did not run.** It is true of
/// every verb that reaches the gate or builder that says it, reads included: a
/// refusal shared by a read and a write cannot open with a claim about
/// writing. Where a refusal belongs to a write alone, it still says what was
/// not written.
pub(crate) const NOTHING_RAN: &str = "Nothing ran";

/// What a refusal says first when the verb writes and the call did not.
pub(crate) const NOTHING_WRITTEN: &str = "Nothing was written";

/// **What a refusal opens with, for the verb it is answering.** A builder that
/// serves a read and a write both says the true thing for each: the verbs that
/// write nothing never claim a write was skipped, and the rest still say what
/// was not written.
pub(crate) fn nothing_for(verb: &str) -> &'static str {
    match verb {
        "recall" | "search" | "list_entities" | "list_runs" | "list_sent" | "read_mailbox"
        | "read_message" | "read_document" | "start_here" => NOTHING_RAN,
        _ => NOTHING_WRITTEN,
    }
}

/// **The route from no handle to a handle**, in the door's own two steps. A
/// boot naming only the bot hands back a choice and no handle when the bot has
/// a run in flight, so naming the door alone sends a caller to a dead end.
pub(crate) const ROUTE_TO_A_SID: &str = "Call start_here with your bot name; if you were not told \
    one, call start_here with no bot, which boots nobody and lists the bots you could boot as. A \
    bot with a run in flight is handed a choice and no key: call start_here again with \
    resume set to the name of the run you are picking up, or to \"new\" for a fresh session.";

/// **A call whose arguments are each fine and wrong together.** Not a malformed
/// call — every token parsed — so it is not a protocol error: it is a caller
/// mistake, and those are answers here.
///
/// **No `attempted` and no `candidates`, deliberately.** There is nothing that
/// was nearly right to name and nothing that nearly matched; what a caller needs
/// is the other call to make. [`session_unbound`] is the precedent — the shape
/// has always carried a candidate-free refusal, so this fits it rather than
/// stretching it into something that reads like a near miss.
pub(crate) fn misused(how_to_proceed: impl Into<WayForward>) -> compose::Answer {
    refuse(
        "InvalidArguments",
        how_to_proceed,
        None,
        serde_json::json!({}),
    )
}

/// **Replace prose the caller just wrote with what the caller does not have.**
///
/// A write verb answers with a receipt: enough to know the write landed, to
/// recognize WHICH write it was, and to address it later — and none of the
/// body, because its author is the one reader it teaches nothing.
///
/// `post_message` is the shape this follows and the reason it is one function:
/// four keys in a fixed relation — the payload gone, a marker saying so, the
/// byte count of what was stored, and enough of the opening to tell two writes
/// apart. **Eliding is never silent**, so `how_to_read` names the call that
/// returns the whole thing; a reader that had to infer withheld-from-absent
/// would eventually infer wrong.
///
/// The byte count is of what was STORED, so a caller comparing it against what
/// it sent learns that the store trimmed it.
pub(crate) fn elide_prose(body: &mut serde_json::Value, key: &str, prose: &str, how_to_read: &str) {
    let Some(fields) = body.as_object_mut() else {
        return;
    };
    fields.insert(key.into(), serde_json::Value::Null);
    fields.insert(format!("{key}_elided"), true.into());
    fields.insert(format!("{key}_bytes"), prose.len().into());
    fields.insert(
        format!("{key}_head"),
        jojobot_domain::text::BODY_DIGEST.render(prose).into(),
    );
    fields.insert("how_to_read".into(), how_to_read.into());
}

/// **The one line an empty answer carries: what it looked through.**
///
/// An empty answer and a narrowed or withheld one look identical to a caller,
/// and a caller acts on "nothing among these" as if it were "nothing". The
/// line names the population searched, what the read left out and why, and the
/// call that widens it. A verb adds it only when it returns nothing, so an
/// answer that holds something carries no extra bytes.
pub(crate) fn population_line(
    looked_through: &str,
    left_out: &[impl std::borrow::Borrow<str>],
    widen: &str,
) -> String {
    let left_out = if left_out.is_empty() {
        "nothing".to_string()
    } else {
        left_out.join("; ")
    };
    format!("Looked through {looked_through}. Left out: {left_out}. To widen: {widen}")
}

/// **An answer as it goes on the wire.** A client of the agreed revision `2026-07-28` reads the
/// body as an object, and an older one as the text of a block. Never both: the whole body would
/// ship twice.
pub(crate) fn on_the_wire(body: serde_json::Value, structured: bool) -> CallToolResult {
    if !structured {
        return CallToolResult::success(vec![ContentBlock::text(body.to_string())]);
    }
    let mut result = CallToolResult::success(Vec::new());
    result.structured_content = Some(body);
    result
}

/// **The nulls that mean something, kept by the name of the key.** Every other
/// null-valued key is left out of an answer: an absent key says what a null one
/// said, and costs nothing. These stay because a reader is told what the null
/// means and an absent key would say something else:
///
/// - `sender_mail_waiting_at_send`: null is "could not tell", never zero.
/// - `overdue_by_days`: present and null on the one object the distance cannot
///   be measured for; absent would read as "you did not ask".
/// - `ended`: whether the posting run has ended, null when the store could not
///   say.
/// - `sid`: a boot's choice carries no handle until it is answered.
/// - `name`: a null name on a hit means the handle names nothing, a defect to
///   report.
pub(crate) const KEPT_NULLS: &[&str] = &[
    "sender_mail_waiting_at_send",
    "overdue_by_days",
    "ended",
    "sid",
    "name",
];

/// **Remove every null-valued key, at every depth, except [`KEPT_NULLS`].** A null
/// inside an array is a position and stays.
pub(crate) fn strip_nulls(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(fields) => {
            fields.retain(|key, held| !held.is_null() || KEPT_NULLS.contains(&key.as_str()));
            for held in fields.values_mut() {
                strip_nulls(held);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                strip_nulls(item);
            }
        }
        _ => {}
    }
}

/// **How long a value is once it is served**: the characters of its text without the nulls that
/// [`strip_nulls`] drops.
pub(crate) fn served_len(value: &serde_json::Value) -> usize {
    let mut served = value.clone();
    strip_nulls(&mut served);
    served.to_string().chars().count()
}

/// **What an answer says of the items it did not carry**: how many, and the one
/// argument that reads them. Every list that fills against the ceiling
/// (`search`, `list_sent`, `recall`) names what it left out in this one shape,
/// so a caller who has seen one has seen them all: repeat the same call with
/// the `offset` named. `what` is the plural noun for the items.
pub(crate) fn not_shown(count: usize, offset: usize, what: &str) -> serde_json::Value {
    serde_json::json!({
        "count": count,
        "offset": offset,
        "how_to_proceed": format!(
            "these {what} come after the ones above: repeat this call with offset: {offset} \
             to read them"
        ),
    })
}

/// The characters of that block and its key at their widest: with the largest numbers a count
/// and an offset can hold.
pub(crate) fn widest_not_shown(what: &str) -> usize {
    served_len(&serde_json::json!({"not_shown": not_shown(usize::MAX, usize::MAX, what)}))
}

// ── what a write says about itself ──────────────────────────────────────────

/// **A count and its noun, agreeing.** A real model read "1 entries long" off
/// a postcondition in a paid run. These lines are read by something that
/// reasons about what they say, so prose that announces itself as generated
/// spends the trust the line was added to build.
pub(crate) fn counted(n: usize, singular: &str, plural: &str) -> String {
    format!("{n} {}", if n == 1 { singular } else { plural })
}

/// **One field the store did not keep as the caller sent it**, or None when the two agree. A value the caller never sent was defaulted, and the receipt states
/// every default on its own key: a default is jojobot filling a gap, and a difference is jojobot
/// overruling a choice.
pub(crate) fn difference(
    field: impl Into<String>,
    sent: &str,
    stored: &str,
) -> Option<serde_json::Value> {
    (!sent.eq_ignore_ascii_case(stored))
        .then(|| serde_json::json!({"field": field.into(), "sent": sent, "stored": stored}))
}

/// **Name the values the store did not keep as they were sent.** Silent when nothing differs: a
/// line printed on every write is one a reader learns to skip.
pub(crate) fn delta_layers(differences: Vec<serde_json::Value>) -> Vec<compose::Layer> {
    if differences.is_empty() {
        return Vec::new();
    }
    // **The fields only.** `delta` already holds what was sent and what was kept,
    // whole, so a line that printed them again would put the caller's
    // own text in the answer twice.
    let fields = differences.iter().filter_map(|d| d["field"].as_str());
    let fields = fields.collect::<Vec<_>>().join(", ");
    let note = format!("stored differs from sent on: {fields}; see delta");
    vec![
        compose::Layer::core("delta", differences),
        compose::Layer::note("delta_note", note),
    ]
}

/// How many bytes of the removed or inserted words a receipt shows. Over this
/// the words are cut and the receipt says so, with their full length.
const TEXT_EDIT_SHOWN_BYTES: usize = 240;

/// **What a find/replace edit changed**, so a loss is visible in the answer to
/// the call that made it: the words taken out and the words put in, the bytes
/// before and after, and where the inserted words sit in the new text.
///
/// The words are cut at [`TEXT_EDIT_SHOWN_BYTES`] on a character boundary, and a
/// cut is marked with `removed_cut` (or `inserted_cut`) and the full length
/// beside it. A cut that marked nothing would read as the whole.
pub(crate) fn text_edit(edited: &jojobot_domain::memory::text_edit::TextEdited) -> compose::Layer {
    let mut shown = serde_json::json!({
        "field": edited.field.as_str(),
        "bytes_before": edited.bytes_before,
        "bytes_after": edited.bytes_after,
        "changed_span": {"start": edited.start, "end": edited.end},
    });
    for (key, words) in [("removed", &edited.removed), ("inserted", &edited.inserted)] {
        let end = words.floor_char_boundary(TEXT_EDIT_SHOWN_BYTES);
        shown[key] = words[..end].into();
        if end < words.len() {
            shown[format!("{key}_cut")] = true.into();
            shown[format!("{key}_bytes")] = words.len().into();
        }
    }
    compose::Layer::core("text_edit", shown)
}

/// **Say when an explicit `recorded_at` differs from the day this run is
/// in.** Call it only when both are true — the caller sent one and it does
/// not match the run's own stated day — so the note stays silent on an
/// omitted date, a matching one, and a run with no stated day to differ
/// from. A different question from [`delta_layers`]: that one is about what
/// the STORE kept versus what was sent; this is about the caller's own
/// argument versus the frame their run is already working in.
pub(crate) fn recorded_at_mismatch(
    run_day: jiff::civil::Date,
    recorded_at: jiff::civil::Date,
) -> compose::Layer {
    let note = format!(
        "recorded_at names {recorded_at}, which differs from the day this run is in, {run_day}. \
         Leaving recorded_at off would record this under {run_day}."
    );
    compose::Layer::note("recorded_at_note", note)
}

/// **Say which written fields equal what this build ships as their default
/// today.** Never a refusal and never a reason the write skipped storing
/// anything — the value lands exactly as sent either way; this only says
/// what the coincidence means. Silent when nothing echoes, which is every
/// ordinary call: most fields have no shipped default to echo, and most
/// callers are not sending one back.
pub(crate) fn echoes_defaults(keys: &[String]) -> Option<compose::Layer> {
    let notes = keys.iter().map(|key| {
        format!(
            "{key} equals what this build ships as its default today. Stored as you sent it, it \
             keeps this value through a later upgrade; left out, it would have followed the \
             shipped default instead."
        )
    });
    let notes: Vec<_> = notes.collect();
    (!notes.is_empty()).then(|| compose::Layer::note("echoes_defaults", notes))
}

/// **State what now stands, and what this write left alone.**
///
/// A fact about the CALLER'S OWN EFFECT on the store, derivable from the verb's
/// contract — never how the server went about it. *"Two accounts now stand on
/// this thing"* is where a caller stands; *"we read it back to check"* is the
/// server's business and does not appear here (rule 158).
///
/// **The line is computed per write and never a constant.** A write that
/// displaced something says so: *"nothing was removed"* on a write that removed
/// something is a false promise in the one place a caller has been taught to
/// trust, which is worse than saying nothing at all.
pub(crate) fn postcondition(line: String) -> compose::Layer {
    compose::Layer::core("postcondition", line)
}

/// **Which keys of a claim reached the thing it is about, and which stayed on
/// the record.** Two lists, always both when a claim carries keys, so a reader
/// never has to infer the second from the first.
pub(crate) fn reach_layers(reached: Vec<String>, stayed: Vec<String>) -> [compose::Layer; 2] {
    [
        compose::Layer::core("reached_the_thing", reached),
        compose::Layer::core("stayed_on_the_record", stayed),
    ]
}

/// **Tell a caller, first, that a key it sent as one of a claim's own fields did
/// not reach the thing**, in words that state what that costs and what to do.
///
/// The key's name sorts before every other key of a receipt, so the sentence is
/// the first thing in the text a reader gets: paid runs read the lists of keys
/// that stayed 465 to 790 characters in and kept going. One sentence per key.
pub(crate) fn keys_stayed_off_the_thing(
    thing: &jojobot_domain::memory::EntityId,
    keys: &[&String],
) -> Option<compose::Layer> {
    let said = keys.iter().map(|key| {
        format!(
            "{thing} does not hold {key}; a read or filter on {key} will not find it. If {key} is \
             a property of {thing}, send it in sets."
        )
    });
    let said = said.collect::<Vec<_>>().join(" ");
    (!said.is_empty()).then(|| compose::Layer::core("a_key_stayed_off_the_thing", said))
}

/// **A hint, for the release in which it is useful.** One sentence on the receipt
/// of the write that earned it, and absent from every other.
pub(crate) fn hint(words: String) -> compose::Layer {
    compose::Layer::note("hint", words).weighing(compose::Weight::Suggestion)
}

/// **Say what day a resumed run is in, when the resuming call named none of
/// its own.** A call that states its own day answers in that frame and needs
/// no note — this is for the caller who sent nothing and would otherwise
/// have no way to tell "the run already has a day" from "nothing has a day."
pub(crate) fn resumed_day(started_on: Option<jiff::civil::Date>) -> compose::Layer {
    let note = match started_on {
        Some(day) => format!("This run is in {day}, set by an earlier call."),
        None => "This run has no stated day. The server's clock is used.".to_string(),
    };
    compose::Layer::core("day_note", note)
}

/// This, or null when it holds nothing: an answer drops a key that holds null.
pub(crate) fn any(held: impl Into<serde_json::Value>) -> serde_json::Value {
    let held = held.into();
    let empty = held.as_array().is_some_and(Vec::is_empty)
        || held.as_object().is_some_and(serde_json::Map::is_empty);
    if empty { Default::default() } else { held }
}

/// What a key of a receipt means, told once a run.
pub(crate) fn receipt_note(
    name: &'static str,
    body: impl Into<serde_json::Value>,
) -> compose::Layer {
    compose::Layer::note(name, body)
        .weighing(compose::Weight::Told)
        .taught_once(format!("receipt-note:{name}"))
}

/// **Say when a type NAME this call resolved has a caller's own declaration
/// displaced underneath it.** A caller who names a type — in `answers_type`,
/// `fits_type`, or any other argument that resolves one — gets matched
/// against the type the software ships now, and if that used to be the
/// caller's own, with different keys, matching silently against the wrong
/// shape is the same silence `declare_type`'s own refusal used to carry
/// before it named this too.
///
/// **Once per name, never per object matched against it**, and silent when nothing was ever
/// displaced under this name.
pub(crate) fn type_displaced(name: &str, displaced: &Displaced) -> compose::Layer {
    let keys: Vec<_> = displaced.fields.iter().map(|f| f.key.as_str()).collect();
    let note = format!(
        "'{name}' held keys {}, declared by a caller, until {}, when the software's own \
         declaration took the name over. What follows is matched against the software's keys, \
         not those.",
        keys.join(", "),
        displaced.replaced_on,
    );
    compose::Layer::note("type_displaced", note).in_slot("type_displaced")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use serde_json::json;

    /// **The room reserved for the block that names what a list left out is the
    /// room the block takes WITH the key it rides under, at its widest.** A fill
    /// that measured the block alone passed the ceiling by the key whenever the
    /// items added up inside that window. The widest is measured with the largest
    /// numbers a count and an offset can hold, so no real block is wider, and a
    /// real block is shorter than it by at least the key.
    #[test]
    fn the_room_for_a_not_shown_block_counts_its_key_at_its_widest() {
        let keyed = |count: usize, offset: usize| {
            serde_json::json!({"not_shown": not_shown(count, offset, "hits")})
                .to_string()
                .chars()
                .count()
        };
        let widest = widest_not_shown("hits");
        assert_eq!(widest, keyed(usize::MAX, usize::MAX));
        for (count, offset) in [(1, 1), (37, 1_000), (12_345, 999_999), (usize::MAX, 0)] {
            assert!(
                keyed(count, offset) <= widest,
                "a block of {count} and {offset} is wider than the room kept for it"
            );
        }
        let bare = not_shown(usize::MAX, usize::MAX, "hits")
            .to_string()
            .chars()
            .count();
        assert!(
            widest >= bare + "\"not_shown\":".chars().count(),
            "the key is part of the room: {widest} against {bare}"
        );
    }

    /// 🚨 **An empty way forward cannot be built at all** (decision log 261,
    /// 262) — the constructor is the one door, and it panics rather than
    /// handing back a `WayForward` that says nothing. This is the mechanism
    /// itself, independent of any one refusal that uses it.
    #[test]
    #[should_panic(expected = "way forward")]
    fn a_blank_way_forward_cannot_be_built() {
        let _: WayForward = "   ".into();
    }

    /// The ordinary case: real prose survives the constructor unchanged, and a
    /// bare sentence means the call must change.
    #[test]
    fn a_real_way_forward_survives_construction() {
        let built: WayForward = "call add_entity first".into();
        let mut body = serde_json::json!({});
        built.write_into(&mut body);
        assert_eq!(body["how_to_proceed"], "call add_entity first");
        assert_eq!(body[FixBy::KEY], "change");
    }

    /// Protocol failures carry their metadata from construction.
    #[test]
    fn protocol_errors_keep_the_word_in_data() {
        let error = protocol_error(
            rmcp::model::ErrorCode::INTERNAL_ERROR,
            "the store failed",
            None,
            "ProtocolError",
            Some(FixBy::Retry),
        );
        assert_eq!(error.message, "the store failed");
        assert_eq!(error.data.expect("data")["fix_by"], "retry");
        assert_eq!(
            protocol_error(
                rmcp::model::ErrorCode::INTERNAL_ERROR,
                "x",
                None,
                "ProtocolError",
                None
            )
            .data,
            Some(serde_json::json!({"refusal_code": "ProtocolError"}))
        );
    }

    /// **Two different names can each carry a displaced record in one
    /// answer, and neither overwrites the other** — the same
    /// append-not-overwrite property of teaching slots. Mechanism level, independent of any one
    /// verb that calls this.
    #[test]
    fn note_type_displaced_appends_rather_than_overwrites() {
        use jiff::civil::date;
        use jojobot_domain::memory::types::{Displaced, Field, ValueType};

        let mut layers = Vec::new();
        layers.extend(type_displaced_layers(
            "type_displaced_answers",
            "roster-a",
            Some(&Displaced {
                name: "roster-a".into(),
                fields: vec![Field::new("shift_lead", ValueType::Reference)],
                replaced_on: date(2026, 4, 18),
            }),
            compose::Tier::Medium,
            "recall",
        ));
        layers.extend(type_displaced_layers(
            "type_displaced_fits",
            "roster-b",
            Some(&Displaced {
                name: "roster-b".into(),
                fields: vec![Field::new("cover", ValueType::Reference)],
                replaced_on: date(2026, 4, 18),
            }),
            compose::Tier::Medium,
            "recall",
        ));

        let body = compose::compose(
            &compose::Answer::new(serde_json::json!({}), layers),
            compose::Budget::of_setting(false),
            &Default::default(),
        )
        .served;
        let notes = body["type_displaced"]
            .as_array()
            .expect("both notes are recorded");
        assert_eq!(
            notes.len(),
            2,
            "the second call must not overwrite the first: {body}"
        );
        let joined = notes
            .iter()
            .filter_map(|n| n.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            joined.contains("roster-a") && joined.contains("shift_lead"),
            "{joined}"
        );
        assert!(
            joined.contains("roster-b") && joined.contains("cover"),
            "{joined}"
        );
    }

    /// **`None` adds nothing at all** — the positive above rests on this,
    /// and it is the ordinary case: most names were never displaced.
    #[test]
    fn note_type_displaced_is_silent_on_none() {
        assert!(
            type_displaced_layers(
                "type_displaced_answers",
                "never-displaced",
                None,
                compose::Tier::Medium,
                "recall",
            )
            .is_empty()
        );
    }

    /// **`misused` is wired to the mechanism, not merely beside it.** A
    /// refusal built through the actual verb-facing function — not the type
    /// in isolation — must panic on an empty way forward, or the type is a
    /// guarantee nobody is holding.
    #[test]
    #[should_panic(expected = "way forward")]
    fn misused_cannot_be_built_with_an_empty_way_forward() {
        misused(String::new());
    }

    /// **A session handed several answers totals them, and an untouched
    /// session reads zero — in the same read** (rule 264).
    ///
    /// Both cases matter together: a build that never called `add_served`
    /// would still pass the untouched half, and a build that always
    /// reported zero would still pass a case that never checked a positive
    /// total. Driven through `record_served` itself — the one seat every
    /// answer passes through via `finish` — rather than through `add_served`
    /// directly, which the domain and adapter suites already cover on their
    /// own layers.
    ///
    /// One real write materializes each session's card first — `finish` is
    /// not on the path a test calls a verb through directly, so neither
    /// materializing write is itself counted, exactly as production never
    /// counts the write that opens a session before `finish` runs on its
    /// own answer.
    #[tokio::test]
    async fn several_answers_total_and_an_untouched_session_reads_zero() {
        let jojobot = handler();
        crate::session::testing::stand_up_bot(&jojobot, "bot:milhouse").await;
        crate::session::testing::stand_up_bot(&jojobot, "bot:gamma").await;
        let handed_sid = key_of_a_run(&jojobot, "bot:milhouse");
        let untouched_sid = key_of_a_run(&jojobot, "bot:gamma");

        jojobot
            .call(
                "journal",
                json!({"entry": "first beat","sid": handed_sid.clone()}),
            )
            .await
            .expect("journal ok");
        jojobot
            .call(
                "journal",
                json!({"entry": "first beat","sid": untouched_sid.clone()}),
            )
            .await
            .expect("journal ok");

        let first: CallToolResponse =
            CallToolResult::success(vec![ContentBlock::text("a".repeat(120))]).into();
        let second: CallToolResponse =
            CallToolResult::success(vec![ContentBlock::text("b".repeat(340))]).into();
        let handed = jojobot
            .caller(Some(&handed_sid))
            .expect("resolved")
            .expect("bound");
        jojobot.record_served(&first, &handed).await;
        jojobot.record_served(&second, &handed).await;

        let handed_card = jojobot
            .caller(Some(&handed_sid))
            .expect("resolved")
            .expect("bound")
            .card
            .expect("materialized by the journal write above");
        let untouched_card = jojobot
            .caller(Some(&untouched_sid))
            .expect("resolved")
            .expect("bound")
            .card
            .expect("materialized by the journal write above");

        jojobot.counting.settle().await;
        let handed = jojobot.run_of_card(&handed_card).expect("read ok");
        let untouched = jojobot.run_of_card(&untouched_card).expect("read ok");
        assert_eq!(
            handed.served_chars, 460,
            "the two recorded answers total: {handed:?}"
        );
        assert_eq!(
            untouched.served_chars, 0,
            "a session record_served was never called for reads zero: {untouched:?}"
        );
    }

    /// Two native teaching candidates in one slot preserve both domains.
    #[test]
    fn two_teachings_on_one_body_both_survive() {
        let layers = [
            teaching_layer(
                "first",
                compose::Tier::Medium,
                "recall",
                "first domain's content",
            ),
            teaching_layer(
                "second",
                compose::Tier::Medium,
                "recall",
                "second domain's content",
            ),
        ];
        let body = compose::compose(
            &compose::Answer::new(serde_json::json!({}), layers.to_vec()),
            compose::Budget::of_setting(false),
            &Default::default(),
        )
        .served;
        assert_eq!(
            body["teaching"],
            serde_json::json!(["first domain's content", "second domain's content"]),
            "both teachings must be readable, in candidate order: {body}"
        );
    }
    /// **The refusals every lane shares**, built outside any error enum: a call
    /// whose arguments are each fine and wrong together, a call with no session,
    /// and a boot the door declined. Each is a call that has to change.
    #[test]
    fn the_refusals_every_lane_shares_wear_the_change_word() {
        assert_fix_by("misused", &misused("send one of the two"), "change");
        assert_fix_by(
            "session_unbound",
            &crate::caller::session_unbound(),
            "change",
        );
        assert_fix_by(
            "handle_declined",
            &crate::caller::handle_declined("zz99", "boot as a bot that exists".to_string()),
            "change",
        );
    }
    /// **A key whose value is null is not sent**, at every depth, in an answer
    /// and in a refusal alike: an absent key says the same as a null one and
    /// costs nothing. The few nulls that MEAN something stay, and stay by name
    /// (see [`KEPT_NULLS`]). A null inside an array is a position and stays.
    #[test]
    fn a_null_key_is_removed_at_every_depth_and_the_documented_ones_stay() {
        let mut body = serde_json::json!({
            "id": "x",
            "details": null,
            "claim": {"edge": null, "words": "kept", "deep": {"derived_from": null, "n": 1}},
            "rows": [{"happened_at": null, "k": 1}, null, {"sender_mail_waiting_at_send": null}],
            "overdue_by_days": null,
        });
        strip_nulls(&mut body);
        assert_eq!(
            body,
            serde_json::json!({
                "id": "x",
                "claim": {"words": "kept", "deep": {"n": 1}},
                "rows": [{"k": 1}, null, {"sender_mail_waiting_at_send": null}],
                "overdue_by_days": null,
            })
        );
        // The kept names are the documented ones, pinned as literals because
        // the spelling is served and a caller reads the difference.
        for kept in [
            "sender_mail_waiting_at_send",
            "overdue_by_days",
            "ended",
            "sid",
            "name",
        ] {
            assert!(KEPT_NULLS.contains(&kept), "{kept}");
        }
    }
}
