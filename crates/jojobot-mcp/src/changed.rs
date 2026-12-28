//! **What a write changed** — the one `changed` block every write verb's
//! receipt carries (rule 133, rule 180, card 1333).
//!
//! A caller that writes knows what it sent. It does not know what the write
//! did: which names, keys, claims or states moved, and from what. The server
//! holds both sides at the moment of the write, so the receipt says it, and a
//! caller never reads the thing again to find out.
//!
//! **One shape on every write verb, built here and nowhere else** (rule 498).
//! `changed` is a list of entries, each `{on, what, key?, from?, to?,
//! bytes_before?, bytes_after?}`, or the word `nothing` when the call changed
//! nothing. An entry with no `from` names something that was not there before;
//! one with no `to` names something that is gone. Text — a claim's words, its
//! details, a page's prose — is named by its size and never by its words,
//! because the caller wrote those words and an echo teaches it nothing.
//!
//! **The limit: the block is a before-read and an after-read, not a lock.** The
//! thing is read just before the write and just after it. A write by another
//! session to the same thing between the two reads can appear in this call's
//! block, and a write this call made can appear in theirs. Only a merge holds a
//! per-thing lock (`Jojobot::hold_placing_both`); no other write holds one across
//! its reads, and widening that lock to every write is a design question of its
//! own rather than part of the receipt.

use std::collections::{BTreeMap, BTreeSet};

use jojobot_domain::memory::search::DocScan;
use jojobot_domain::memory::types::{DeclaredType, Field};
use jojobot_domain::memory::{Edge, Entity, EntityId, Fact};

/// **How many entries one receipt lists.** A merge moves every claim of the
/// thing it folds, so a list with no bound would grow with the thing. Past
/// this the list is cut and the receipt says how many it left out.
const CHANGES_SHOWN: usize = 20;

/// **The longest value an entry shows as itself.** A longer one is named by
/// its size, as text is.
const VALUE_SHOWN_BYTES: usize = 240;

/// What changed on a message or a run: its state.
pub(crate) const STATE: &str = "state";

/// What changed on a message: the notes it was retired with.
pub(crate) const NOTES: &str = "notes";

/// What changed on a run: a chronology entry.
pub(crate) const ENTRY: &str = "entry";

/// What changed on a run: its focus.
pub(crate) const FOCUS: &str = "focus";

/// What changed on a message: the message that replaced it.
pub(crate) const SUPERSEDED_BY: &str = "superseded_by";

/// The part of a bot a box is, when a creation names the box it opened.
pub(crate) const MAILBOX: &str = "mailbox";

/// What changed on a claim or an entry: its words.
pub(crate) const WORDS: &str = "words";

/// The word `changed` holds when the call changed nothing.
pub(crate) const NOTHING: &str = "nothing";

/// The word `changed` holds when the server could not read what the call
/// changed.
pub(crate) const NOT_READ: &str = "not_read";

/// **One thing the call changed.**
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct Change {
    /// The handle, the claim address or the message id the change is on.
    on: String,
    /// One word for what changed on it.
    what: &'static str,
    /// The key, when `what` is a key on a thing or a field of a claim.
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<serde_json::Value>,
    /// Derivations need the value even when the display only names its size.
    #[serde(skip)]
    value_after: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bytes_before: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bytes_after: Option<usize>,
}

/// **What one side holds in one place.** Text is named by its size alone.
#[derive(Clone, PartialEq)]
enum Told {
    Value(serde_json::Value),
    Text(String),
}

/// **One side of a comparison**: each part a thing or a claim holds, by its place in the order a
/// reader takes them, then by its key. A part it does not hold is not in it.
type Side = BTreeMap<(usize, Option<String>), (&'static str, Told)>;

/// The parts in the order given, then one part for each key.
fn side(
    parts: impl IntoIterator<Item = (&'static str, Option<Told>)>,
    (what, keys): (&'static str, &BTreeMap<String, String>),
) -> Side {
    let placed = parts.into_iter().enumerate();
    let parts = placed.filter_map(|(at, (what, told))| Some(((at, None), (what, told?))));
    let place = |key: &String| (usize::MAX, Some(key.clone()));
    let keys = keys.iter();
    let keys = keys.map(|(key, held)| (place(key), (what, Told::Value(held.as_str().into()))));
    parts.chain(keys).collect()
}

fn value(value: impl Into<serde_json::Value>) -> Option<Told> {
    Some(Told::Value(value.into()))
}

fn text(text: &str) -> Option<Told> {
    Some(Told::Text(text.to_string()))
}

impl Change {
    fn on(on: impl Into<String>, what: &'static str) -> Self {
        Self {
            on: on.into(),
            what,
            key: None,
            from: None,
            to: None,
            value_after: None,
            bytes_before: None,
            bytes_after: None,
        }
    }

    fn keyed(mut self, key: Option<&str>) -> Self {
        self.key = key.map(str::to_string);
        self
    }

    /// **What one part was and is**, either of them absent. A value too long to show is named by
    /// its size, as text is. Zero is a real size: text that was empty before.
    fn between(mut self, was: Option<&Told>, is: Option<&Told>) -> Self {
        let shown = |told: &Told| match told {
            Told::Value(value) => Some(value.clone()),
            Told::Text(_) => None,
        };
        let size = |told: &Told| match told {
            Told::Value(value) => shown_len(value),
            Told::Text(text) => text.len(),
        };
        let long = |told: &Told| shown(told).is_none() || size(told) > VALUE_SHOWN_BYTES;
        self.value_after = is.and_then(shown);
        if was.is_some_and(long) || is.is_some_and(long) {
            (self.bytes_before, self.bytes_after) = (was.map(size), is.map(size));
        } else {
            (self.from, self.to) = (was.and_then(shown), is.and_then(shown));
        }
        self
    }
}

fn shown_len(value: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::String(s) => s.len(),
        other => other.to_string().len(),
    }
}

/// **Everything one call changed**, in the order a reader takes it: the thing
/// first, then its keys, then its claims.
#[derive(Debug, Default)]
pub(crate) struct Changed {
    changes: Vec<Change>,
    /// Set when what the call changed could not be read.
    unread: bool,
}

impl Changed {
    /// **What the server could not read.** Said as such, never as `nothing`:
    /// a write that landed and a write that changed nothing read alike to a
    /// caller who is told only that the list is empty.
    pub(crate) fn not_read() -> Self {
        Self {
            changes: Vec::new(),
            unread: true,
        }
    }

    /// One thing created: a message, a session entry.
    pub(crate) fn created(on: impl Into<String>) -> Self {
        Self {
            changes: vec![Change::on(on, "created")],
            unread: false,
        }
    }

    /// **One thing created beside the thing the call is about**, named by what
    /// it is for: the box a new bot owns. `key` says which part of the call's
    /// subject it is.
    pub(crate) fn created_for(on: impl Into<String>, key: &str) -> Self {
        Self {
            changes: vec![Change::on(on, "created").keyed(Some(key))],
            unread: false,
        }
    }

    /// One value moved, or nothing when the two sides are equal.
    pub(crate) fn value(
        on: impl Into<String>,
        what: &'static str,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Self {
        Self::part(on, what, None, from.and_then(value), to.and_then(value))
    }

    /// **Text, named by its size on each side** and never by its words, or
    /// nothing when the two sides are the same text. `key` names the part of
    /// `on` the text sits in, such as the entry a run's words belong to. A side
    /// that is `None` is text that was not there.
    pub(crate) fn text(
        on: impl Into<String>,
        what: &'static str,
        key: Option<&str>,
        before: Option<&str>,
        after: Option<&str>,
    ) -> Self {
        Self::part(on, what, key, before.and_then(text), after.and_then(text))
    }

    fn part(
        on: impl Into<String>,
        what: &'static str,
        key: Option<&str>,
        was: Option<Told>,
        is: Option<Told>,
    ) -> Self {
        let change = |_| {
            Change::on(on, what)
                .keyed(key)
                .between(was.as_ref(), is.as_ref())
        };
        Self {
            changes: (was != is).then_some(()).map(change).into_iter().collect(),
            unread: false,
        }
    }

    /// Every part of `on` that differs between two sides of it.
    fn moved(on: &str, was: Side, is: Side) -> Self {
        let places: BTreeSet<_> = was.keys().chain(is.keys()).collect();
        let part = |place: &(usize, Option<String>)| {
            let (before, after) = (was.get(place), is.get(place));
            let (what, _) = after.or(before).expect("a side holds the place");
            let told = |side: Option<&(_, Told)>| side.map(|(_, told)| told.clone());
            Self::part(on, what, place.1.as_deref(), told(before), told(after))
        };
        places
            .into_iter()
            .map(part)
            .fold(Self::default(), Self::and)
    }

    /// **What one call changed in a type's declaration**, from the declaration
    /// as it stood before the call (`None` when the name was new) and as it
    /// stands after. A new type is one `created` entry. A redeclaration is one
    /// `key` entry for each key added, removed or changed, each side a short
    /// token for what the key holds; the same declaration again is nothing.
    pub(crate) fn of_type(before: Option<&DeclaredType>, after: &DeclaredType) -> Self {
        let on = after.name.as_str();
        let Some(before) = before else {
            return Self::created(on);
        };
        let told = |declared: &DeclaredType| {
            let fields = declared.fields.iter();
            let tokens = fields.map(|field| (field.key.clone(), field_token(field)));
            side([], ("key", &tokens.collect()))
        };
        // **The rule is text, so it is named by its size and never its words.**
        let (was, is) = (before.must.as_deref(), after.must.as_deref());
        Self::moved(on, told(before), told(after)).and(Self::text(on, "must", None, was, is))
    }

    /// **Both lists, in order.** What could not be read stays unread.
    pub(crate) fn and(mut self, other: Changed) -> Self {
        self.changes.extend(other.changes);
        self.unread |= other.unread;
        self
    }

    /// **What one call changed on one thing**, from the thing as it stood
    /// before the call and as it stands after. `None` on a side is a thing
    /// that was not there.
    pub(crate) fn of_thing(before: Option<&DocScan>, after: Option<&DocScan>) -> Self {
        let entity = |scan: Option<&DocScan>| scan.and_then(|scan| scan.entity.clone());
        // **A write landed and its thing cannot be found.** An empty list would
        // read as a call that changed nothing.
        let Some(is) = entity(after) else {
            return Self::not_read();
        };
        let on = is.id.as_str();
        let named = match entity(before) {
            None => Self::created(on),
            Some(was) => Self::moved(on, of_entity(&was), of_entity(&is)),
        };
        let mut changed = named.and(Self::moved(on, held(before), held(after)));
        // A claim is told apart by its number: its address follows the name of its thing.
        let (was, mut is) = (kept_facts(before), kept_facts(after));
        is.sort_by_key(|fact| fact.address().to_string());
        for fact in &is {
            let address = fact.address().to_string();
            changed = changed.and(match numbered(&was, fact.id.as_str()) {
                None => Self::created(address),
                Some(old) => Self::moved(&address, of_claim(old), of_claim(fact)),
            });
        }
        let gone = was
            .iter()
            .filter(|fact| numbered(&is, fact.id.as_str()).is_none());
        let gone = gone.map(|fact| Change::on(fact.address().to_string(), "moved"));
        changed.changes.extend(gone);
        changed
    }
}

/// **A key of a type as one short token**: what it holds, how its writes fold,
/// then `required` and the closed set when it has them. Two keys with the same
/// token declare the same thing.
fn field_token(field: &Field) -> String {
    let mut token = format!("{}, {}", field.holds_token(), field.folds.as_token());
    if field.required {
        token.push_str(", required");
    }
    if let Some(values) = &field.one_of {
        token.push_str(", one_of ");
        token.push_str(&values.join("|"));
    }
    token
}

/// **A side that was not there holds nothing**: no prose and no keys, so
/// everything the call made shows as made.
fn held(scan: Option<&DocScan>) -> Side {
    let mut keys = scan.map(|scan| scan.fields.clone()).unwrap_or_default();
    // **The ledger of release notes is jojobot's own bookkeeping**, kept
    // with a bot from its creation; a receipt reports what the caller's
    // write did.
    keys.remove(jojobot_domain::memory::RELEASE_NOTES_TOLD);
    let prose = scan.map_or("", |scan| scan.prose.as_str());
    side([("prose", text(prose))], ("key", &keys))
}

/// **The claims a receipt reports**: all but the record that carries a bot's
/// ledger of release notes, which is jojobot's own, as its key is.
fn kept_facts(scan: Option<&DocScan>) -> Vec<&Fact> {
    let facts = scan.map_or(&[][..], |scan| scan.facts.as_slice()).iter();
    facts
        .filter(|f| !jojobot_domain::memory::review::is_release_notes_record(&f.fields))
        .collect()
}

fn numbered<'a>(held: &[&'a Fact], id: &str) -> Option<&'a Fact> {
    held.iter().rfind(|fact| fact.id.as_str() == id).copied()
}

fn of_entity(entity: &Entity) -> Side {
    let standing = match entity.archived {
        Some(_) => "archived",
        None => "active",
    };
    let handle = |id: &EntityId| value(id.as_str());
    side(
        [
            ("handle", handle(&entity.id)),
            ("name", value(entity.name.as_str())),
            ("aliases", value(entity.aliases.clone())),
            ("source", value(entity.source.as_str())),
            ("crm", entity.crm.as_deref().and_then(value)),
            ("parent", entity.parent.as_ref().and_then(handle)),
            ("boot", value(entity.boot.as_token())),
            ("status", value(standing)),
            ("merged_into", entity.merged_into.as_ref().and_then(handle)),
        ],
        ("key", &BTreeMap::new()),
    )
}

fn of_claim(fact: &Fact) -> Side {
    let edge = |edge: &Edge| {
        value(serde_json::json!({"shape": edge.shape.as_token(), "object": edge.object.as_str()}))
    };
    let refs: Vec<_> = fact.refs.iter().map(|id| id.as_str()).collect();
    let sources: Vec<_> = fact.stands_for.iter().map(ToString::to_string).collect();
    let words = [
        (WORDS, text(&fact.content)),
        ("details", fact.details.as_deref().and_then(text)),
        ("status", value(fact.status.as_token())),
        ("provenance", value(fact.provenance.as_token())),
        ("standing", value(fact.standing.as_token())),
        ("recorded_at", value(fact.recorded_at.to_string())),
    ];
    let given = crate::memory::wire::attribute_values(&fact.attributes).into_iter();
    let given = given.map(|(what, held)| (what, held.map(Told::Value)));
    let names = [
        ("edge", fact.edge.as_ref().and_then(edge)),
        ("refs", value(refs)),
        (
            "derived_from",
            fact.derived_from
                .as_ref()
                .and_then(|a| value(a.to_string())),
        ),
        ("stands_for", value(sources)),
    ];
    side(
        words.into_iter().chain(given).chain(names),
        ("field", &fact.fields),
    )
}

pub(crate) struct ReceiptChanges {
    pub(crate) changed: serde_json::Value,
    pub(crate) values: Vec<(String, serde_json::Value)>,
    pub(crate) left_out: usize,
    pub(crate) unread: bool,
}

impl Changed {
    pub(crate) fn receipt(self) -> ReceiptChanges {
        if self.unread {
            return ReceiptChanges {
                changed: NOT_READ.into(),
                values: Vec::new(),
                left_out: 0,
                unread: true,
            };
        }
        let values = self
            .changes
            .iter()
            .filter_map(|change| Some((change.key.clone()?, change.value_after.clone()?)))
            .collect();
        let left_out = self.changes.len().saturating_sub(CHANGES_SHOWN);
        let changed = if self.changes.is_empty() {
            NOTHING.into()
        } else {
            self.changes
                .into_iter()
                .take(CHANGES_SHOWN)
                .map(|change| serde_json::to_value(change).unwrap_or_default())
                .collect::<Vec<_>>()
                .into()
        };
        ReceiptChanges {
            changed,
            values,
            left_out,
            unread: false,
        }
    }

    /// **The block a receipt carries**, whole under any budget. The list, or
    /// `nothing`, or `not_read` with a line saying why; a list past
    /// [`CHANGES_SHOWN`] is cut and says how many it left out.
    pub(crate) fn layers(self) -> Vec<crate::answer::compose::Layer> {
        use crate::answer::compose::Layer;
        let parts = self.receipt();
        let mut layers = vec![Layer::core("changed", parts.changed)];
        if parts.unread {
            layers.push(Layer::core("changed_note", CHANGE_NOT_READ));
        }
        if parts.left_out > 0 {
            layers.push(Layer::core(
                "changed_left_out",
                serde_json::json!({
                    "count": parts.left_out, "how_to_read": CHANGES_HOW_TO_READ,
                }),
            ));
        }
        layers
    }
}

impl ReceiptChanges {
    /// **One entry for each thing written on**: the keys that moved on it, and what else did.
    pub(crate) fn grouped(&self) -> serde_json::Value {
        let Some(changes) = self.changed.as_array() else {
            return self.changed.clone();
        };
        type Moved<'a> = [Vec<&'a str>; 2];
        let mut things: std::collections::BTreeMap<&str, Moved<'_>> = Default::default();
        for change in changes {
            let word = |key: &str| change[key].as_str();
            let moved = things.entry(word("on").unwrap_or_default()).or_default();
            let what = word("what").filter(|what| !matches!(*what, "key" | "field"));
            for (told, new) in moved.iter_mut().zip([word("key"), what]) {
                told.extend(new.filter(|new| !told.contains(new)));
            }
        }
        let entry = |(on, [keys, what]): (&str, Moved<'_>)| {
            let mut entry = serde_json::json!({"on": on});
            for (name, words) in [("keys", keys), ("what", what)] {
                if !words.is_empty() {
                    entry[name] = serde_json::json!(words);
                }
            }
            entry
        };
        things.into_iter().map(entry).collect::<Vec<_>>().into()
    }

    /// Whether the words of the claim at `address` changed.
    pub(crate) fn rewords(&self, address: &str) -> bool {
        let changes = self.changed.as_array();
        changes.is_some_and(|all| {
            all.iter()
                .any(|change| change["on"] == address && change["what"] == WORDS)
        })
    }
}

pub(crate) const CHANGE_NOT_READ: &str = "the write landed, and what it changed could not be read back; recall what \
    it names to see where it stands";
pub(crate) const CHANGES_HOW_TO_READ: &str = "recall each thing this call wrote on, with facts: true, to \
    read where the rest stand";

impl crate::Jojobot {
    /// **A thing as it stands, for one side of a `changed` block.** `Ok(None)`
    /// is a thing that is not there; `Err` is a read that failed, which makes
    /// the block `not_read` rather than a guess.
    pub(crate) async fn as_it_stands(
        &self,
        id: &jojobot_domain::memory::EntityId,
    ) -> Result<Option<DocScan>, ()> {
        // **A member's number is read as the member**: the store's scan answers
        // for a thing's own handle, and a write that was sent a number would
        // otherwise see no thing before it and report an edit as a creation.
        let id = self.row_handle(id).await.map_err(|_| ())?;
        self.reads.scan_entity(&id).map_err(|_| ())
    }

    /// **What a call changed on one thing**, given its state before the call.
    pub(crate) async fn changed_on(
        &self,
        before: &Result<Option<DocScan>, ()>,
        after: &jojobot_domain::memory::EntityId,
    ) -> Changed {
        match (before, self.as_it_stands(after).await) {
            (Ok(before), Ok(after)) => Changed::of_thing(before.as_ref(), after.as_ref()),
            _ => Changed::not_read(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Jojobot;
    use crate::harness::with_args;
    use crate::harness::*;
    use crate::memory::testing::*;
    use serde_json::json;

    /// **The verbs that only read.** Every other tool is a write and must
    /// carry `changed`, so a tool added later is a write until it is named
    /// here. A verb listed here either reads only or reports what it changed
    /// in its own fields.
    const READS: &[&str] = &[
        "list_entities",
        "list_runs",
        "list_sent",
        "ping",
        "read_document",
        // Delivery: each message in `messages` carries its `state` (now `read`)
        // and `seen_before`, which tells a move from new to read from a re-delivery.
        "read_mailbox",
        // Delivery: the message's `state` (now `read`) and `seen_before`; a
        // history read sets `taken` to false and moves nothing.
        "read_message",
        "recall",
        "search",
        // Boot: `identity.owned_mailbox.healed` says a missing box was opened, and
        // `session.claim.status` says whether the role was taken.
        "start_here",
    ];

    /// **One successful call of every write verb**, in an order where each
    /// call has what it needs, with the answer each gave.
    async fn every_write(
        jojobot: &Jojobot,
    ) -> std::collections::BTreeMap<String, serde_json::Value> {
        let sid = writing_as(jojobot);
        let mut answers = std::collections::BTreeMap::new();
        let mut keep = |verb: &str, result: crate::Answer| {
            let body = json_of(&result);
            assert_ne!(body["status"], "blocked", "{verb} was refused: {body}");
            answers.insert(verb.to_string(), body);
        };

        keep(
            "add_entity",
            jojobot
                .call("add_entity", add_args("person", "milhouse", "Milhouse"))
                .await
                .expect("add_entity answers"),
        );
        make_bot(jojobot, "gamma").await;
        let captured = capture_ok(jojobot, capture_args("person:milhouse", "likes comics")).await;
        let address = captured["address"]
            .as_str()
            .expect("an address")
            .to_string();
        let mut capture = capture_args("person:milhouse", "plays the oboe");
        capture["sid"] = serde_json::json!(sid.clone());
        keep(
            "capture",
            jojobot
                .call("capture", capture)
                .await
                .expect("capture answers"),
        );
        keep(
            "update_fact",
            jojobot
                .call(
                    "update_fact",
                    with_args(
                        update_args(&address),
                        json!({"content": "likes comic books"}),
                    ),
                )
                .await
                .expect("update_fact answers"),
        );
        keep(
            "update_entity",
            jojobot
                .call(
                    "update_entity",
                    renaming("person:milhouse", "Milhouse Van Houten"),
                )
                .await
                .expect("update_entity answers"),
        );
        ensure(jojobot, "thing:red-bike").await;
        keep(
            "rename_entity",
            jojobot
                .call(
                    "rename_entity",
                    json!({"handle": "thing:red-bike","to": "thing:road-bike","sid": sid.clone()}),
                )
                .await
                .expect("rename_entity answers"),
        );
        keep(
            "archive_entity",
            jojobot
                .call(
                    "archive_entity",
                    json!({"handle": "thing:road-bike","reason": "sold","sid": sid.clone()}),
                )
                .await
                .expect("archive_entity answers"),
        );
        keep(
            "set_charter",
            jojobot
                .call(
                    "set_charter",
                    json!({"bot": "gamma","prose": "Holds the plan.","sid": sid.clone()}),
                )
                .await
                .expect("set_charter answers"),
        );
        keep(
            "declare_type",
            jojobot
                .call("declare_type", json!({"name": "rota","fields": [{"key": "starts","required": false}],"sid": sid.clone()}))
                .await
                .expect("declare_type answers"),
        );
        ensure(jojobot, "person:homer").await;
        ensure(jojobot, "person:lisa").await;
        keep(
            "merge_entities",
            jojobot
                .call("merge_entities", json!({"duplicate": "person:homer","survivor": "person:lisa","reason": "one person","sid": sid.clone()}))
                .await
                .expect("merge_entities answers"),
        );
        keep(
            "retract",
            jojobot
                .call(
                    "retract",
                    json!({"address": address.clone(),"reason": "never said","sid": sid.clone()}),
                )
                .await
                .expect("retract answers"),
        );
        ensure(jojobot, "document:krusty").await;
        keep(
            "put_document",
            jojobot
                .call("put_document", json!({"document": "document:krusty","markdown": "# One\n\nThe first part.\n","sid": sid.clone()}))
                .await
                .expect("put_document answers"),
        );
        crate::mailboxes::testing::ensure_bot(jojobot, "otto").await;
        let posted = jojobot
            .call(
                "post_message",
                json!({"to": "gamma","body": "the plan is ready","sid": sid.clone()}),
            )
            .await
            .expect("post_message answers");
        assert_ne!(
            json_of(&posted)["status"],
            "blocked",
            "{}",
            text_of(&posted)
        );
        let message = json_of(&posted)["id"].as_str().expect("an id").to_string();
        keep("post_message", posted);
        keep(
            "mark_processed",
            jojobot
                .call("mark_processed", json!({"message_id": message,"notes": "read it","sid": as_bot(jojobot, "gamma")}))
                .await
                .expect("mark_processed answers"),
        );
        make_bot(jojobot, "delta").await;
        let run = booted(jojobot, "delta").await;
        keep(
            "journal",
            jojobot
                .call(
                    "journal",
                    json!({"entry": "Read the plan.","focus": "the plan","sid": run.clone()}),
                )
                .await
                .expect("journal answers"),
        );
        keep(
            "amend_journal",
            jojobot
                .call(
                    "amend_journal",
                    json!({"entry": "Read the whole plan.","sid": run.clone()}),
                )
                .await
                .expect("amend_journal answers"),
        );
        keep(
            "wrap_session",
            jojobot
                .call(
                    "wrap_session",
                    json!({"story": "Read the plan and stopped.","sid": run}),
                )
                .await
                .expect("wrap_session answers"),
        );
        answers
    }

    /// **A write verb's receipt is composed under the budget the dispatch
    /// sets.** With a ceiling no receipt fits, every verb that builds its
    /// receipt through `composed_receipt` serves it whole and says it is over;
    /// a verb that skipped the composer would say nothing.
    #[tokio::test]
    async fn the_receipt_of_each_write_verb_on_the_composer_says_when_it_is_over() {
        use crate::answer::compose::{Budget, OVER_BUDGET_KEY};
        let jojobot = handler();
        let answers = crate::settings::CALL_BUDGET
            .scope(
                crate::settings::TokenSaving::with_budget(Budget {
                    layers: 2400,
                    ceiling: 10,
                }),
                every_write(&jojobot),
            )
            .await;
        for verb in [
            "add_entity",
            "update_fact",
            "update_entity",
            "rename_entity",
            "archive_entity",
            "merge_entities",
            "retract",
            "put_document",
            "declare_type",
            "set_charter",
        ] {
            assert!(
                answers[verb].get(OVER_BUDGET_KEY).is_some(),
                "{verb} did not compose its receipt: {}",
                answers[verb]
            );
        }
    }

    /// 🚨 **Every write verb's receipt carries `changed`**, a list or the word
    /// `nothing`. The verbs are read off the served surface, so a write verb
    /// added later with no case here, or with no block, fails this.
    #[tokio::test]
    async fn every_write_verb_answers_with_what_it_changed() {
        let jojobot = handler();
        let answers = every_write(&jojobot).await;
        let tools = crate::Jojobot::tool_router().list_all();
        let writes: Vec<&str> = tools
            .iter()
            .map(|t| t.name.as_ref())
            .filter(|name| !READS.contains(name))
            .collect();
        assert!(
            writes.len() >= 16,
            "the served surface has its write verbs: {writes:?}"
        );
        for verb in writes {
            // **A caller finds the block where it reads about the verb**: the
            // description names it, once.
            let description = tools
                .iter()
                .find(|t| t.name.as_ref() == verb)
                .and_then(|t| t.description.as_deref())
                .unwrap_or_default();
            assert_eq!(
                description.matches("`changed`").count(),
                1,
                "{verb}'s description names the block once: {description}",
            );
            let body = answers
                .get(verb)
                .unwrap_or_else(|| panic!("{verb} writes and has no case in every_write"));
            let changed = &body["changed"];
            assert!(
                changed.as_array().is_some_and(|list| !list.is_empty())
                    || changed == crate::changed::NOTHING,
                "{verb} answers without what it changed: {body}",
            );
        }
    }

    fn renaming(handle: &str, name: &str) -> serde_json::Value {
        json!({"handle": handle,"name": name,"sid": TEST_SID})
    }

    /// **A new display name is named**, and the same call again changes nothing
    /// and says so.
    #[tokio::test]
    async fn a_new_display_name_is_named_and_the_same_name_again_is_nothing() {
        let jojobot = handler();
        writing_as(&jojobot);
        ensure(&jojobot, "person:milhouse").await;

        let renamed = with_stored_entity(
            &jojobot,
            json_of(
                &jojobot
                    .call(
                        "update_entity",
                        renaming("person:milhouse", "Milhouse Van Houten"),
                    )
                    .await
                    .expect("update_entity answers"),
            ),
            "claim",
        );
        let changed = renamed["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {renamed}"));
        assert_eq!(changed.len(), 1, "{renamed}");
        assert_eq!(changed[0]["on"], "person:milhouse", "{renamed}");
        assert_eq!(changed[0]["what"], serde_json::json!(["name"]), "{renamed}");
        assert_eq!(renamed["name"], "Milhouse Van Houten", "{renamed}");

        let again = with_stored_entity(
            &jojobot,
            json_of(
                &jojobot
                    .call(
                        "update_entity",
                        renaming("person:milhouse", "Milhouse Van Houten"),
                    )
                    .await
                    .expect("update_entity answers"),
            ),
            "claim",
        );
        assert_eq!(again["changed"], "nothing", "{again}");
    }

    /// **A receipt carries the block the way a verb puts it there.**
    fn receipt(changed: crate::changed::Changed) -> serde_json::Value {
        crate::answer::compose::compose(
            &crate::Answer::new(serde_json::json!({}), changed.layers()),
            crate::answer::compose::Budget::of_setting(false),
            &Default::default(),
            None,
        )
        .served
    }

    /// 🚨 **A write that landed and whose thing cannot be found afterwards is
    /// `not_read`**, never `nothing`: an empty list reads as a call that
    /// changed nothing. Two scans that differ are a list, which is the positive
    /// the refusal to guess is held against.
    #[tokio::test]
    async fn a_thing_missing_after_the_write_is_not_read_and_two_scans_that_differ_are_a_list() {
        use crate::changed::{Changed, NOT_READ};
        let jojobot = handler();
        writing_as(&jojobot);
        ensure(&jojobot, "person:lisa").await;
        let id = jojobot_domain::memory::EntityId("person:lisa".into());
        let before = jojobot
            .as_it_stands(&id)
            .await
            .expect("the read answers")
            .expect("the thing is there");
        jojobot
            .call("update_entity", renaming("person:lisa", "Lisa Simpson"))
            .await
            .expect("update_entity answers");
        let after = jojobot
            .as_it_stands(&id)
            .await
            .expect("the read answers")
            .expect("the thing is there");

        for (side, changed) in [
            ("no scan on either side", Changed::of_thing(None, None)),
            (
                "a thing before and none after",
                Changed::of_thing(Some(&before), None),
            ),
        ] {
            let body = receipt(changed);
            assert_eq!(body["changed"], NOT_READ, "{side}: {body}");
            assert!(body.get("changed_note").is_some(), "{side}: {body}");
        }

        let body = receipt(Changed::of_thing(Some(&before), Some(&after)));
        let list = body["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {body}"));
        assert!(list.iter().any(|c| c["what"] == "name"), "{body}");
        assert!(body.get("changed_note").is_none(), "{body}");

        let body = receipt(Changed::of_thing(None, Some(&after)));
        assert_eq!(body["changed"][0]["what"], "created", "{body}");
    }

    /// **A list is cut at `CHANGES_SHOWN`, and says how many it left out.** Exactly
    /// that many entries ship whole, with no left-out block.
    #[test]
    fn a_list_past_the_cut_ships_the_cut_and_counts_the_rest() {
        use crate::changed::Changed;
        let moved = |count: usize| {
            (0..count).fold(Changed::default(), |all, n| {
                all.and(Changed::value(
                    "person:lisa",
                    "name",
                    Some("before"),
                    Some(&format!("after {n}")),
                ))
            })
        };

        let at_the_cut = receipt(moved(20));
        assert_eq!(at_the_cut["changed"].as_array().map(Vec::len), Some(20));
        assert!(at_the_cut.get("changed_left_out").is_none(), "{at_the_cut}");

        let past = receipt(moved(27));
        assert_eq!(past["changed"].as_array().map(Vec::len), Some(20));
        assert_eq!(past["changed_left_out"]["count"], 7, "{past}");
        assert!(
            past["changed_left_out"]["how_to_read"].is_string(),
            "{past}"
        );
        assert_eq!(past["changed"][19]["to"], "after 19", "{past}");
    }

    /// **A value past `VALUE_SHOWN_BYTES` is named by its size on each side**
    /// and shows no words; one of exactly that size shows as itself.
    #[test]
    fn a_value_past_the_shown_size_is_named_by_bytes_and_one_at_it_is_shown() {
        use crate::changed::Changed;
        let at_the_limit = "x".repeat(240);
        let past = "y".repeat(241);

        let shown = receipt(Changed::value(
            "person:lisa",
            "name",
            Some("short"),
            Some(&at_the_limit),
        ));
        assert_eq!(shown["changed"][0]["from"], "short", "{shown}");
        assert_eq!(shown["changed"][0]["to"], at_the_limit, "{shown}");
        assert!(shown["changed"][0].get("bytes_after").is_none(), "{shown}");

        let sized = receipt(Changed::value(
            "person:lisa",
            "name",
            Some("short"),
            Some(&past),
        ));
        let entry = &sized["changed"][0];
        assert_eq!(entry["bytes_before"], 5, "{sized}");
        assert_eq!(entry["bytes_after"], 241, "{sized}");
        assert!(
            entry.get("from").is_none() && entry.get("to").is_none(),
            "{sized}"
        );
    }

    /// **A rename over a store that reads answers the list**, and the thing under its
    /// new name. The `not_read` answer is held by
    /// `a_thing_missing_after_the_write_is_not_read_and_two_scans_that_differ_are_a_list`.
    #[tokio::test]
    async fn a_rename_over_a_readable_thing_answers_the_list_and_the_new_name() {
        let jojobot = handler();
        writing_as(&jojobot);
        ensure(&jojobot, "person:lisa").await;
        jojobot
            .call("update_entity", renaming("person:lisa", "Lisa Simpson"))
            .await
            .expect("update_entity answers");
        let reading = with_stored_entity(
            &jojobot,
            json_of(
                &jojobot
                    .call(
                        "update_entity",
                        renaming("person:lisa", "Lisa Marie Simpson"),
                    )
                    .await
                    .expect("update_entity answers"),
            ),
            "claim",
        );
        assert_eq!(
            reading["changed"][0]["what"],
            serde_json::json!(["name"]),
            "{reading}"
        );
        assert_eq!(reading["name"], "Lisa Marie Simpson", "{reading}");
    }

    /// **A charter written twice in the same words changes nothing the second
    /// time**, and the first write names the prose by its size alone: the
    /// caller wrote the words and is not handed them back.
    #[tokio::test]
    async fn the_same_charter_again_is_nothing_and_a_new_one_is_named_by_size() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let charter = |prose: &str| json!({"bot": "gamma","prose": prose,"sid": TEST_SID});

        let first = json_of(
            &jojobot
                .call("set_charter", charter("Holds the plan."))
                .await
                .expect("set_charter answers"),
        );
        let changed = first["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {first}"));
        let prose = changed
            .iter()
            .find(|c| c["what"] == "prose")
            .unwrap_or_else(|| panic!("the prose is named: {first}"));
        assert_eq!(prose["on"], "bot:gamma", "{first}");
        assert_eq!(prose["bytes_after"], "Holds the plan.".len(), "{first}");
        assert!(prose.get("to").is_none(), "no words come back: {first}");

        let again = json_of(
            &jojobot
                .call("set_charter", charter("Holds the plan."))
                .await
                .expect("set_charter answers"),
        );
        assert_eq!(again["changed"], "nothing", "{again}");
    }
}
