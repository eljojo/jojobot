//! **What a session already holds, unchanged, is not served again.**
//!
//! Each entity and claim in an answer that the session held before the call, at the version
//! it stands at now, becomes its handle or address alone. **A version says the thing has not
//! moved, not that the session received every part of it**: prose, details, facts, a history
//! window the session never asked for are parts it was not handed. So a thing shortens only when
//! every value its object now carries, and all that stands inside it, was served at this version
//! ([`Shape`]). Only its name is never compared, because no rendering goes without it.
//! Messages do not shorten: the mailbox says which messages were delivered.

use std::hash::{DefaultHasher, Hash, Hasher};

use jojobot_domain::memory::EntityKind;
use serde_json::{Map, Value, json};

use super::{Held, Shelf};
use crate::seen::Shape;

/// The key the count rides under, at the top of an answer that collapsed.
pub(crate) const COLLAPSED: &str = "held_collapsed";

/// What an answer that shortened `count` things says once, at its top.
pub(super) fn said(count: usize) -> Value {
    json!({
        "count": count,
        "held": UNCHANGED,
        "reship": "send the same call with reship true to have them whole",
    })
}

/// What a collapsed thing says in place of its body.
const UNCHANGED: &str = "unchanged since served";

/// **The parts no version of the thing can follow**: a thing that carries one
/// is served whole every time. A plan reads what is due, overdue and ready from
/// today's date, which no write moves. A walk (`connected`) reads every claim
/// anywhere that names the thing, and the version reads no such claim. **A part
/// that says nothing** (`null` is the placeholder of a plan not asked for, `[]` is
/// a walk that was not asked for or found nothing) hides no text, so it does not
/// count.
const NEVER_WITHHELD: [&str; 2] = ["plan", "connected"];

/// The key an empty search offers the things under that share a word with it. An offer is a name
/// to ask for: nothing of the thing is served with it.
const OFFERED: &str = "shares_a_word";

/// The key a claim that was found names its thing under.
const PARENT: &str = "parent";

/// **What an object of an answer is**, told by the keys it carries: an entity has its handle and
/// a name, a claim its address, its words and who backs it, a message its box and its state. A
/// receipt names an address and carries no words, and a handle that was merged away answers as
/// a status that names its survivor, so neither is a thing.
fn thing_of(fields: &Map<String, Value>) -> Option<Held> {
    let text = |key: &str| fields.get(key).and_then(Value::as_str);
    if let Some(address) = text("address")
        && address.contains('#')
        && text("content").and(text("provenance")).is_some()
    {
        return Some(Held::Claim(address.to_string()));
    }
    let id = text("id")?.to_string();
    let Some((kind, slug)) = id.split_once(':') else {
        return (text("mailbox").and(text("state")).is_some()).then_some(Held::Message(id));
    };
    let known = EntityKind::ALL.iter().any(|known| known.as_token() == kind);
    let handle = known && !slug.is_empty() && !slug.contains('#');
    let stands = text("name").is_some() && text("status") != Some("merged");
    (handle && stands).then_some(Held::Entity(id))
}

/// **The keys that say which thing it is and how a hit frames it.** Serving them is not serving a
/// part.
const BARE: [&str; 4] = ["id", "name", "hit", "address"];

/// **What an object of an answer says of the thing it is about**: each value under its key, as
/// one number. The values under `fields` count one by one, because a read narrowed by `keys`
/// serves some of them, and so do the paragraphs of a claim, because a hit shows a passage of its
/// words and its details in one. An answer drops a key that holds null, and only details say by it that
/// what was asked for is not there.
fn own_parts(fields: &Map<String, Value>, owner: &str) -> Shape {
    let part = |of: &str, key: &str, value: &Value| {
        let mut hasher = DefaultHasher::new();
        (owner, of, key, value).hash(&mut hasher);
        hasher.finish()
    };
    let mut parts = Shape::new();
    for (key, value) in fields {
        match value {
            Value::Null if key != "details" => {}
            _ if BARE.contains(&key.as_str()) => {}
            Value::Object(_) if key == PARENT => {}
            Value::String(words) if key == "content" || key == "details" => {
                parts.extend(
                    words
                        .split("\n\n")
                        .map(|said| part("words", "", &said.into())),
                );
            }
            Value::Object(each) if key == "fields" => {
                parts.extend(each.iter().map(|(field, value)| part(key, field, value)));
            }
            _ => drop(parts.insert(part("", key, value))),
        }
    }
    parts
}

/// One thing, claim or message an answer names.
pub(super) struct Named {
    pub what: Held,
    /// The parts the answer carries of it, with those of what stands inside it.
    pub parts: Shape,
    /// It came whole, and not as a handle or inside one.
    pub whole: bool,
}

/// What an answer names, in its order.
#[derive(Default)]
pub(super) struct Handed {
    pub named: Vec<Named>,
    /// The places of those that came as their handle alone.
    pub hidden: Vec<usize>,
}

impl Shelf {
    pub(super) fn shorten(&self, value: &mut Value) -> Handed {
        let mut handed = Handed::default();
        self.visit(value, self.offers_reship() && !self.reship, &mut handed);
        handed
    }

    /// Whether everything in `value` is held unchanged.
    fn visit(&self, value: &mut Value, may_hide: bool, handed: &mut Handed) -> bool {
        let Value::Object(fields) = value else {
            let mut held = true;
            for item in value.as_array_mut().into_iter().flatten() {
                held &= self.visit(item, may_hide, handed);
            }
            return held;
        };
        let (at, hidden_before) = (handed.named.len(), handed.hidden.len());
        let what = thing_of(fields);
        if let Some(what) = &what {
            let (what, parts, whole) = (what.clone(), own_parts(fields, what.name()), true);
            handed.named.push(Named { what, parts, whole });
        }
        let says = |part: &&str| fields.get(*part).is_some_and(says_something);
        let may_hide = may_hide && (what.is_none() || !NEVER_WITHHELD.iter().any(says));
        let (mut held, mut inside) = (true, Shape::new());
        for (key, child) in fields.iter_mut() {
            let from = handed.named.len();
            held &= key == OFFERED || self.visit(child, may_hide, handed);
            // The thing a found claim is on stands around it, and was judged by itself.
            if key != PARENT {
                let named = handed.named[from..].iter();
                inside.extend(named.flat_map(|one| one.parts.iter().copied()));
            }
        }
        let Some(what) = what else {
            return held;
        };
        let parts = &mut handed.named[at].parts;
        parts.extend(inside);
        let key = match what {
            Held::Entity(_) => "id",
            Held::Claim(_) => "address",
            // Mail has a delivery state of its own. It cannot hide under a held parent.
            Held::Message(_) => return false,
        };
        // A held version alone is not enough: every part has to have been served at it. One that
        // moved for a name it carries was not, so nothing around it is held either.
        let had = self
            .unchanged(&what)
            .and_then(|served| served.parts.as_ref());
        held &= had.is_some_and(|had| parts.is_subset(had));
        if may_hide && held {
            *fields = Map::from_iter([
                (key.to_string(), what.name().into()),
                ("held".to_string(), UNCHANGED.into()),
            ]);
            let hidden = handed.named[at..].iter_mut();
            hidden.for_each(|one| one.whole = false);
            handed.hidden.truncate(hidden_before);
            handed.hidden.push(at);
        }
        held
    }
}

/// Whether a part holds anything a reader could be handed.
fn says_something(read: &Value) -> bool {
    match read {
        Value::Null => false,
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
        _ => true,
    }
}
