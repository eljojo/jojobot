//! **What a session holds, and telling it when that changed.**
//!
//! Every answer a session is handed names things: entities, claims, messages.
//! The ledger ([`crate::seen`]) keeps, per session, how each stood when it was
//! served. The call owner samples the held data once. Its pure finish checks
//! each complete selection inside the composer: each thing the session
//! holds is read as it stands now, and one that moved since, by a write the
//! session did not make itself, is named under `held_changed`.
//!
//! **A version is one value that moves when the thing is written** ([`Version`]):
//! an entity's is the moment the store took in its newest write about it, a
//! claim's is how many times it was written and its status, a message's is its
//! state. **What changed is read from the stores' own histories**, not kept in
//! the ledger: the claims written since, the row versions written since, each
//! with the session that made it. That is also how a session's own writes stay
//! silent.
//!
//! **A thing's prose and its own row move its version; a link another thing
//! holds to it does not**, because the pointer is a record of the other thing.
//!
//! **A thing the session holds, unchanged, comes back as its handle alone**
//! ([`collapse`]), and the answer says how many and how to have them whole
//! (`reship`). Nothing is stored: the ledger lives in the process and a restart
//! empties it (a missed notice, and everything shipped whole, never a wrong one).

use super::*;

mod collapse;
#[cfg(any(test, feature = "testing"))]
mod room_harness;

use crate::seen::{Held, Version};
use jiff::Timestamp;
use jojobot_domain::mailbox::{Message, MessageEvent, MessageEventKind, MessageId};
use jojobot_domain::memory::FactAddress;
use serde_json::{Map, Value};

fn entity_version(version: jojobot_domain::log::claims::EntityHeld) -> Version {
    Version::Entity {
        own: version.own,
        around: version.around,
        children: (
            version.children.live + version.children.archived,
            version.all_descendants,
        ),
    }
}

pub(crate) fn mark_read_revisions(
    mut result: Answer,
    versions: std::collections::BTreeMap<String, u64>,
) -> Answer {
    result.meta.get_or_insert_with(Default::default).0.insert(
        ENTITY_VERSIONS.into(),
        serde_json::to_value(versions).expect("read revisions serialize"),
    );
    result
}

/// Revisions carried privately from the native document to the held join.
const ENTITY_VERSIONS: &str = "jojobot/read-revisions";

/// The key a notice rides under.
pub(crate) const HELD_CHANGED: &str = "held_changed";

/// An internal mark, consumed before the answer reaches the transport.
const SEARCH_ANSWER: &str = "jojobot/search-answer";
/// **The verbs whose answers may collapse**: those that publish `reship`, so a
/// collapsed answer always has a call that returns it whole.
const OFFERS_RESHIP: [&str; 3] = ["recall", "search", "list_entities"];

/// Refused searches defer unrelated news just as successful searches do.
pub(crate) fn search_answer(mut result: Answer) -> Answer {
    result
        .meta
        .get_or_insert_with(Default::default)
        .0
        .insert(SEARCH_ANSWER.into(), Value::Bool(true));
    result
}

#[derive(Default)]
pub(crate) struct HeldMarks {
    search: bool,
    reship: bool,
    collapsible: bool,
    versions: std::collections::BTreeMap<String, u64>,
    #[cfg(any(test, feature = "testing"))]
    verb: String,
}

pub(crate) fn native_call_marks(answer: &mut Answer, verb: &str, reship: bool) -> HeldMarks {
    let versions = answer
        .meta
        .as_mut()
        .and_then(|meta| meta.0.remove(ENTITY_VERSIONS))
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default();
    let search = answer
        .meta
        .as_mut()
        .and_then(|meta| meta.0.remove(SEARCH_ANSWER))
        .is_some();
    if answer.meta.as_ref().is_some_and(|meta| meta.0.is_empty()) {
        answer.meta = None;
    }
    HeldMarks {
        versions,
        search,
        reship,
        collapsible: OFFERS_RESHIP.contains(&verb),
        #[cfg(any(test, feature = "testing"))]
        verb: verb.to_string(),
    }
}

/// The state a quarantined message is told as.
const QUARANTINED: &str = "quarantined";

/// **What reading a held thing's history said.**
enum Changed {
    /// Another session wrote after the version the session holds.
    Told(Value),
    /// Every write after the held version was the session's own.
    Own,
    /// A history read failed, so nothing is known: the held version stays where
    /// it was, and the next answer reads again.
    Unread,
    /// A failed read with a notice, without advancing the held version.
    UnreadWithNotice(Value),
}

/// **The one rule for what is news** (rule 498): the writes after the version a
/// session holds, named by the session that made each, include one the session
/// did not make. Things, claims and messages all ask it, so none of them can
/// answer "my write was the last" for a write that came after another's.
fn another_wrote<'a>(sessions: impl IntoIterator<Item = Option<&'a str>>, me: &str) -> bool {
    sessions.into_iter().any(|session| session != Some(me))
}

/// **The events of a message after the one that made the state a session
/// holds.** A change of state is an event: delivery makes `read`, a retirement
/// makes `processed`, and a message that was never delivered has made none. The
/// events after the last one that made the held state are the writes since.
fn events_after<'a>(events: &'a [MessageEvent], held: &str) -> &'a [MessageEvent] {
    let made = match held {
        "read" => Some(MessageEventKind::Read),
        "processed" => Some(MessageEventKind::Processed),
        _ => None,
    };
    let start = made
        .and_then(|kind| events.iter().rposition(|event| event.kind == kind))
        .map_or(0, |at| at + 1);
    &events[start..]
}

/// **A read of a held thing's history failed**: said in the log, and the thing's
/// held version is not moved, so the next answer tries again.
fn unread(what: &Held, error: &dyn std::fmt::Display) {
    tracing::warn!(
        error = %error,
        held = ?what,
        "a held thing could not be read; its held version stays and the next answer reads again"
    );
}

/// **The claim notices that stand beside the entity notices an answer carries.**
/// A claim on an entity that is named is part of that notice only when the
/// notice lists it: the entity notice counts the claims written since the
/// entity's own held version, and an edit made before that version is not among
/// them. A claim the entity's notice leaves out is told on its own.
fn notices_to_send(told: &[(Held, Value)]) -> Vec<Value> {
    let listed: Vec<&str> = told
        .iter()
        .filter(|(what, _)| matches!(what, Held::Entity(_)))
        .flat_map(|(_, notice)| ["claims_new", "claims_edited"].map(|key| notice.get(key)))
        .flatten()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    told.iter()
        .filter(|(what, _)| match what {
            Held::Claim(address) => !listed.contains(&address.as_str()),
            _ => true,
        })
        .map(|(_, notice)| notice.clone())
        .collect()
}

/// **The address an object names itself by, when the object is a claim**: an
/// `address` with a `#`, beside the claim's words and provenance (a receipt of a
/// write names an address and carries neither).
pub(crate) fn claim_address_of(fields: &Map<String, Value>) -> Option<&str> {
    let text = |key: &str| fields.get(key).and_then(Value::as_str);
    let address = text("address")?;
    (address.contains('#') && text("content").is_some() && text("provenance").is_some())
        .then_some(address)
}

/// **Every entity, claim and message an answer names**, in the order the answer
/// has them. An entity is what [`crate::seen::entities_in`] reads. A claim is an
/// object with an `address` and the words and provenance of a claim (a receipt
/// of a write names an address and carries neither). A message is an object with
/// an `id`, a `mailbox` and a `state`.
pub(crate) fn served_in(body: &Value) -> Vec<Held> {
    fn walk(value: &Value, out: &mut Vec<Held>) {
        match value {
            Value::Object(fields) => {
                let text = |key: &str| fields.get(key).and_then(Value::as_str);
                if let Some(address) = claim_address_of(fields) {
                    out.push(Held::Claim(address.to_string()));
                }
                if let Some(id) = text("id")
                    && !id.contains(':')
                    && text("mailbox").is_some()
                    && text("state").is_some()
                {
                    out.push(Held::Message(id.to_string()));
                }
                for held in fields.values() {
                    walk(held, out);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| walk(item, out)),
            _ => {}
        }
    }
    let mut out: Vec<Held> = crate::seen::entities_in(body)
        .into_iter()
        .map(|shown| Held::Entity(shown.handle))
        .collect();
    walk(body, &mut out);
    out
}

/// **Take the notice out of an answer**, so a receipt stored for a repeat holds
/// the answer to the write and nothing a later reader would take for news.
pub(crate) fn without_notice(result: &mut CallToolResult) {
    for block in &mut result.content {
        let Some(text) = block.as_text() else {
            continue;
        };
        let Ok(mut body) = serde_json::from_str::<Value>(&text.text) else {
            continue;
        };
        if body
            .as_object_mut()
            .and_then(|fields| fields.remove(HELD_CHANGED))
            .is_some()
        {
            *block = ContentBlock::text(body.to_string());
        }
    }
}

/// **The messages one answer's check reads**, by id, asked of the store once
/// ([`Jojobot::held_messages`]). Every version and every notice of a message in
/// that answer is taken from here, so no message is read twice.
#[derive(Default)]
pub(crate) struct HeldMessages(std::collections::HashMap<String, Message>);

type SearchClaims = std::collections::HashMap<Held, Vec<Held>>;

fn search_news_scope(results: &Value, served: &[Held], claims: &SearchClaims) -> Vec<Held> {
    let mut scope = served.to_vec();
    scope.extend(
        crate::seen::entities_in(results)
            .into_iter()
            .filter_map(|shown| shown.parent)
            .map(Held::Entity),
    );
    for what in scope.clone() {
        if let Some(related) = claims.get(&what) {
            scope.extend(related.iter().cloned());
        }
    }
    scope
}

/// The store reads needed to render held effects without changing the ledger.
pub(crate) struct HeldProjection {
    search_claims: Option<SearchClaims>,
    reship: bool,
    collapsible: bool,
    held_before: Vec<(Held, Version)>,
    served_now: Vec<(Held, Version)>,
    told: Vec<(Held, Value)>,
    moved: Vec<(Held, Version)>,
    held_shapes: std::collections::HashMap<Held, crate::seen::Shape>,
    #[cfg(any(test, feature = "testing"))]
    held_values: std::collections::HashMap<Held, crate::seen::PartValues>,
    #[cfg(any(test, feature = "testing"))]
    verb: String,
}

impl HeldProjection {
    pub(crate) fn finish(
        self,
    ) -> (
        crate::answer::compose::Finish,
        std::sync::Arc<std::sync::Mutex<Option<HeldDelivery>>>,
    ) {
        let receipt = std::sync::Arc::new(std::sync::Mutex::new(None));
        let retained = receipt.clone();
        let finish = crate::answer::compose::Finish::new(move |root| {
            let mut body = Value::Object(std::mem::take(root));
            let delivery = self.project(&mut body);
            *root = std::mem::take(body.as_object_mut().expect("a finished answer"));
            *retained.lock().expect("a held delivery is poisoned") = Some(delivery);
        });
        (finish, receipt)
    }

    fn project(&self, body: &mut Value) -> HeldDelivery {
        let Self {
            search_claims,
            reship,
            collapsible,
            held_before,
            served_now,
            told,
            moved,
            held_shapes,
            #[cfg(any(test, feature = "testing"))]
            held_values,
            #[cfg(any(test, feature = "testing"))]
            verb,
        } = self;
        let shapes_before_collapse = collapse::shapes_in(body);
        #[cfg(any(test, feature = "testing"))]
        let values_before_collapse = collapse::oracle::values_in(body);
        let results = if search_claims.is_some() {
            &body["results"]
        } else {
            &*body
        };
        let served = served_in(results);
        let scope = search_claims
            .as_ref()
            .map(|claims| search_news_scope(results, &served, claims));
        let can_tell = |what: &Held| {
            !served.contains(what) && scope.as_ref().is_none_or(|scope| scope.contains(what))
        };
        let served_now: Vec<_> = served_now
            .iter()
            .filter(|(what, _)| served.contains(what))
            .cloned()
            .collect();
        let told: Vec<_> = told
            .iter()
            .filter(|(what, _)| can_tell(what))
            .cloned()
            .collect();
        let mut moved: Vec<_> = moved
            .iter()
            .filter(|(what, _)| can_tell(what))
            .cloned()
            .collect();
        // **Decided before the answer is held in turn**: what the session held
        // before this call, at the version it stands at now, is not shipped again.
        if !*reship && *collapsible {
            let unchanged = collapse::unchanged(held_before, &served_now);
            #[cfg(any(test, feature = "testing"))]
            collapse::oracle::assert_received(body, &unchanged, held_shapes, held_values, verb);
            collapse::collapse(body, &unchanged, held_shapes);
        }
        let received = collapse::received(
            held_before,
            held_shapes,
            &served_now,
            shapes_before_collapse,
        );
        // **A held thing that moved without being served has new text the session
        // was not handed**, whether another session or this one wrote it, so what
        // it had received of it starts again.
        let received: Vec<_> = moved
            .iter()
            .map(|(what, _)| (what.clone(), crate::seen::Shape::new()))
            .chain(received)
            .collect();
        #[cfg(any(test, feature = "testing"))]
        let values = moved
            .iter()
            .map(|(what, _)| (what.clone(), crate::seen::PartValues::new()))
            .chain(collapse::oracle::received_values(
                &collapse::unchanged(held_before, &served_now),
                held_values,
                values_before_collapse,
            ))
            .collect();
        moved.extend(served_now.iter().cloned());
        let notices = notices_to_send(&told);
        if !notices.is_empty() {
            body[HELD_CHANGED] = Value::Array(notices);
        }
        HeldDelivery {
            versions: moved,
            shapes: received,
            #[cfg(any(test, feature = "testing"))]
            values,
        }
    }
}

/// A prepared answer changes the held ledger only when it is delivered.
pub(crate) struct HeldDelivery {
    versions: Vec<(Held, Version)>,
    shapes: Vec<(Held, crate::seen::Shape)>,
    #[cfg(any(test, feature = "testing"))]
    values: Vec<(Held, crate::seen::PartValues)>,
}

impl HeldDelivery {
    pub(crate) fn acknowledge(self, jojobot: &Jojobot, me: &str) {
        jojobot.registry.note_held(me, self.versions);
        jojobot.registry.note_shapes(me, self.shapes);
        #[cfg(any(test, feature = "testing"))]
        jojobot.registry.note_values(me, self.values);
    }
}

impl Jojobot {
    /// Recall knows a claim's subject and home; an address alone only names its home.
    async fn sample_search_claims(&self, results: &Value, served: &[Held]) -> SearchClaims {
        let mut claims = SearchClaims::new();
        for what in search_news_scope(results, served, &claims) {
            if let Held::Entity(handle) = what {
                match self.reads.recall(&EntityId(handle.clone())).await {
                    Ok(facts) => {
                        claims.insert(
                            Held::Entity(handle),
                            facts
                                .into_iter()
                                .map(|fact| Held::Claim(fact.address().to_string()))
                                .collect(),
                        );
                    }
                    Err(error) => unread(&Held::Entity(handle), &error),
                }
            }
        }
        claims
    }

    /// **The one place held messages are read** (rule 498): the messages among
    /// `wanted`, in a single query however many there are, and no query at all
    /// when none is a message. A store that cannot answer reads as no message
    /// found, and a version nobody can read is no change.
    async fn held_messages<'a>(&self, wanted: impl Iterator<Item = &'a Held>) -> HeldMessages {
        let mut ids: Vec<MessageId> = wanted
            .filter_map(|what| match what {
                Held::Message(id) => Some(MessageId(id.clone())),
                _ => None,
            })
            .collect();
        ids.sort();
        ids.dedup();
        if ids.is_empty() {
            return HeldMessages::default();
        }
        match self.mailboxes.messages_by_id(&ids).await {
            Ok(found) => HeldMessages(
                found
                    .into_iter()
                    .map(|message| (message.id.0.clone(), message))
                    .collect(),
            ),
            Err(e) => {
                tracing::warn!(error = %e, "held messages could not be read; their held versions stay");
                HeldMessages::default()
            }
        }
    }

    /// **The version to hold for a thing that moved without being served.** A
    /// claim's `around` and `source` are worked out from other things, so a move
    /// of theirs hands the session no new words, and the session holds the version
    /// it was served: the claim is served again on its next read. A search hit
    /// carries its words under a key every rendering carries, which no received
    /// part guards, so the version is the only guard it has.
    fn held_after_moving(was: &Version, now: Version) -> Version {
        match (was, now) {
            (Version::Claim { source, around, .. }, Version::Claim { writes, status, .. }) => {
                Version::Claim {
                    writes,
                    status,
                    source: source.clone(),
                    around: *around,
                }
            }
            (_, now) => now,
        }
    }

    /// **How a held thing stands now**, or `None` when it cannot be read (a
    /// thing that is gone, a store that cannot answer): a version nobody can read
    /// is no change. A message stands as `messages` read it.
    pub(crate) async fn version_of(&self, what: &Held, messages: &HeldMessages) -> Option<Version> {
        match what {
            Held::Entity(handle) => self
                .reads
                .entity_held(&EntityId(handle.clone()))
                .await
                .inspect_err(|error| unread(what, error))
                .ok()
                .map(entity_version),
            Held::Claim(address) => self
                .reads
                .claim_held(&FactAddress::parse(address).ok()?)
                .await
                .inspect_err(|error| unread(what, error))
                .ok()
                .map(|version| Version::Claim {
                    writes: version.writes,
                    status: version.status,
                    source: version.source,
                    around: version.around,
                }),
            Held::Message(id) => {
                let message = messages.0.get(id)?;
                Some(Version::Message(
                    format!("{:?}", message.state).to_lowercase(),
                ))
            }
        }
    }

    /// Sample the held versions and histories once before rendering the answer.
    pub(crate) async fn sample_held_changed(
        &self,
        body: &Value,
        me: &str,
        marks: HeldMarks,
    ) -> HeldProjection {
        let HeldMarks {
            versions,
            search,
            reship,
            collapsible,
            #[cfg(any(test, feature = "testing"))]
            verb,
        } = marks;
        let served = served_in(if search { &body["results"] } else { body });
        let search_claims = if search {
            Some(self.sample_search_claims(&body["results"], &served).await)
        } else {
            None
        };
        let scope = search_claims
            .as_ref()
            .map(|claims| search_news_scope(&body["results"], &served, claims));
        let held_before = self.registry.held_by(me);
        let held: Vec<_> = held_before
            .iter()
            .filter(|(what, _)| scope.as_ref().is_none_or(|scope| scope.contains(what)))
            .cloned()
            .collect();
        let messages = self
            .held_messages(held.iter().map(|(what, _)| what).chain(served.iter()))
            .await;
        let mut current = std::collections::HashMap::new();
        for what in held.iter().map(|(what, _)| what).chain(served.iter()) {
            if !current.contains_key(what) {
                let version = match what {
                    Held::Entity(handle) if versions.contains_key(handle) => self
                        .reads
                        .entity_held_at(&EntityId(handle.clone()), versions[handle])
                        .await
                        .inspect_err(|error| unread(what, error))
                        .ok()
                        .map(|version| version.map_or(Version::EntityStale, entity_version)),
                    _ => self.version_of(what, &messages).await,
                };
                current.insert(what.clone(), version);
            }
        }
        let mut told: Vec<(Held, Value)> = Vec::new();
        let mut moved: Vec<(Held, Version)> = Vec::new();
        for (what, was) in &held {
            let Some(now) = current.get(what).cloned().flatten() else {
                // **A held message no card answers for may have been quarantined**:
                // its history still answers, and the session must stop believing
                // it is owed.
                match self.quarantine_news(what, was, me).await {
                    Some(Some(notice)) => {
                        told.push((what.clone(), notice));
                        moved.push((what.clone(), Version::Message(QUARANTINED.into())));
                    }
                    Some(None) => moved.push((what.clone(), Version::Message(QUARANTINED.into()))),
                    None => {}
                }
                continue;
            };
            if now == *was {
                continue;
            }
            match self.what_changed(what, was, &now, me).await {
                Changed::Told(notice) => {
                    told.push((what.clone(), notice));
                    moved.push((what.clone(), Self::held_after_moving(was, now)));
                }
                Changed::Own => moved.push((what.clone(), Self::held_after_moving(was, now))),
                // The version stays, so the next answer reads again.
                Changed::Unread => {}
                Changed::UnreadWithNotice(notice) => told.push((what.clone(), notice)),
            }
        }
        let mut served_now: Vec<(Held, Version)> = Vec::new();
        for what in served {
            let Some(version) = current.get(&what).cloned().flatten() else {
                continue;
            };
            served_now.push((what, version));
        }
        HeldProjection {
            search_claims,
            reship,
            collapsible,
            held_before,
            served_now,
            told,
            moved,
            held_shapes: self.registry.shapes_by(me),
            #[cfg(any(test, feature = "testing"))]
            held_values: self.registry.values_by(me),
            #[cfg(any(test, feature = "testing"))]
            verb,
        }
    }

    /// **The notice for a held message that has been quarantined since it was
    /// served**: `Some(Some(notice))` when another session did it, `Some(None)`
    /// when the session did it itself, `None` when no quarantine is known.
    /// A quarantined card is not readable, so the notice names the state and
    /// nothing the message said. A message already told as quarantined is not
    /// read again, and a history that cannot be read leaves the held version
    /// where it was, so the next answer asks again.
    async fn quarantine_news(&self, what: &Held, was: &Version, me: &str) -> Option<Option<Value>> {
        let (Held::Message(id), Version::Message(held)) = (what, was) else {
            return None;
        };
        if held == QUARANTINED {
            return None;
        }
        let mut events = self
            .mailboxes
            .message_history(&MessageId(id.clone()))
            .await
            .inspect_err(|e| unread(what, e))
            .ok()?;
        events.sort_by_key(|event| event.ordinal);
        let since = events_after(&events, held);
        let mut quarantines = since
            .iter()
            .filter(|event| event.kind == MessageEventKind::Quarantined)
            .peekable();
        quarantines.peek()?;
        let news = quarantines
            .any(|event| event.by_session.as_deref() != Some(me))
            .then(|| serde_json::json!({"message": id, "state": QUARANTINED}));
        Some(news)
    }

    /// **What another session did to a held thing since it was served.**
    async fn what_changed(&self, what: &Held, was: &Version, now: &Version, me: &str) -> Changed {
        match (what, was, now) {
            (Held::Entity(handle), Version::EntityStale, _) => {
                self.entity_changed(handle, None, me).await
            }
            (Held::Entity(handle), Version::Entity { own: since, .. }, _) => {
                self.entity_changed(handle, *since, me).await
            }
            (Held::Claim(address), Version::Claim { writes, .. }, _) => {
                let Ok(parsed) = FactAddress::parse(address) else {
                    return Changed::Own;
                };
                let chain = match self.reads.claim_history(&parsed).await {
                    Ok(chain) => chain,
                    Err(e) => {
                        unread(what, &e);
                        return Changed::Unread;
                    }
                };
                let since = chain.iter().skip(*writes);
                if !another_wrote(since.map(|write| write.session.as_deref()), me) {
                    return Changed::Own;
                }
                let Some(last) = chain.last() else {
                    return Changed::Own;
                };
                Changed::Told(serde_json::json!({
                    "address": address,
                    "claim": if format!("{:?}", last.status).to_lowercase() == "active" {
                        "edited"
                    } else {
                        "archived"
                    },
                }))
            }
            (Held::Message(id), Version::Message(held), Version::Message(state)) => {
                let mut events = match self.mailboxes.message_history(&MessageId(id.clone())).await
                {
                    Ok(events) => events,
                    Err(e) => {
                        unread(what, &e);
                        return Changed::Unread;
                    }
                };
                events.sort_by_key(|event| event.ordinal);
                let since = events_after(&events, held);
                if !another_wrote(since.iter().map(|event| event.by_session.as_deref()), me) {
                    return Changed::Own;
                }
                Changed::Told(serde_json::json!({
                    "message": id,
                    "state": state,
                }))
            }
            _ => Changed::Own,
        }
    }

    /// The writes other sessions made to an entity since `since`.
    async fn entity_changed(&self, handle: &str, since: Option<Timestamp>, me: &str) -> Changed {
        let id = EntityId(handle.to_string());
        let after = |at: Option<Timestamp>| match (at, since) {
            (Some(at), Some(since)) => at > since,
            (Some(_), None) => true,
            (None, _) => false,
        };
        let mut notice = Map::new();
        notice.insert("handle".into(), handle.into());

        let histories = match self.reads.claim_histories(&id).await {
            Ok(histories) => histories,
            Err(e) => {
                unread(&Held::Entity(handle.to_string()), &e);
                return Changed::Unread;
            }
        };
        let (mut new, mut edited): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        for (fact, writes) in &histories {
            let theirs = another_wrote(
                writes
                    .iter()
                    .filter(|write| after(write.written_at))
                    .map(|write| write.session.as_deref()),
                me,
            );
            if !theirs {
                continue;
            }
            let address = format!("{handle}#{}", fact.0);
            if writes.first().is_some_and(|first| after(first.written_at)) {
                new.push(address);
            } else {
                edited.push(address);
            }
        }
        new.sort();
        edited.sort();
        let claims_moved = !new.is_empty() || !edited.is_empty();
        if !new.is_empty() {
            notice.insert("claims_new".into(), new.into());
        }
        if !edited.is_empty() {
            notice.insert("claims_edited".into(), edited.into());
        }
        if claims_moved && let Ok(ages) = self.reads.field_ages(&id).await {
            let keys: Vec<&String> = ages
                .keys
                .iter()
                .filter(|(_, at)| since.is_none_or(|since| **at > since))
                .map(|(key, _)| key)
                .collect();
            if !keys.is_empty() {
                notice.insert("fields".into(), serde_json::json!(keys));
            }
        }

        let versions = match self.reads.entity_history(&id).await {
            Ok(versions) => versions,
            Err(error) => {
                unread(&Held::Entity(handle.to_string()), &error);
                return Changed::UnreadWithNotice(serde_json::json!({
                    "handle": handle,
                    "read": false,
                    "note": "The entity history could not be read. The next answer will try again.",
                }));
            }
        };
        {
            let mut versions = versions;
            versions.sort_by_key(|version| version.ordinal);
            let mut before = None;
            for version in &versions {
                if let (Some(now), true) = (
                    &version.snapshot,
                    after(version.written_at)
                        && another_wrote(std::iter::once(version.session.as_deref()), me),
                ) && let Some(Some(was)) = before.as_ref().map(|b: &Option<_>| b.as_ref())
                {
                    let was: &jojobot_domain::memory::EntitySnapshot = was;
                    if now.name != was.name {
                        notice.insert("name".into(), now.name.clone().into());
                    }
                    if now.archived_at.is_some() != was.archived_at.is_some() {
                        notice.insert(
                            if now.archived_at.is_some() {
                                "archived"
                            } else {
                                "restored"
                            }
                            .into(),
                            true.into(),
                        );
                    }
                    if now.prose != was.prose {
                        notice.insert("page".into(), true.into());
                    }
                    if now.parent != was.parent {
                        notice.insert("moved".into(), true.into());
                    }
                    if now.aliases != was.aliases {
                        notice.insert("aliases".into(), true.into());
                    }
                }
                before = Some(version.snapshot.clone());
            }
        }

        if notice.len() > 1 {
            Changed::Told(Value::Object(notice))
        } else {
            Changed::Own
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use crate::memory::testing::*;

    /// Sampling an answer's held claims needs versions, not rendered histories or homes.
    #[tokio::test]
    async fn held_claim_versions_render_no_chains_or_home_per_answer() {
        use jojobot_domain::memory::mention::testing::take_claim_writes_rendered;
        use rmcp::handler::server::wrapper::Parameters;
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        let mut jojobot = handler();
        let sid = crate::mailboxes::testing::owning(&jojobot, "gamma").await;
        ensure(&jojobot, "person:homer").await;
        let source =
            address_of(&capture_ok(&jojobot, capture_args("person:homer", "likes donuts")).await);
        let derived = address_of(
            &capture_ok(
                &jojobot,
                CaptureArgs {
                    derived_from: Some(source.clone()),
                    ..capture_args("person:homer", "visits the diner")
                },
            )
            .await,
        );
        let args = || RecallArgs {
            sid: Some(sid.clone()),
            facts: Some(true),
            ..recall_args("person:homer")
        };
        let homes = Arc::new(AtomicUsize::new(0));
        jojobot.reads = jojobot.reads.clone().with_subject_fault({
            let homes = homes.clone();
            move |read, _| {
                if read == "recall" {
                    homes.fetch_add(1, Ordering::SeqCst);
                }
                Ok(())
            }
        });
        jojobot
            .reads
            .recall(&EntityId("person:homer".into()))
            .await
            .unwrap();
        assert_eq!(
            homes.load(Ordering::SeqCst),
            1,
            "the home-read counter observes the real read"
        );
        for _ in 0..2 {
            let native = jojobot.recall(Parameters(args())).await.unwrap();
            assert_eq!(
                json_of(&native)["objects"][0]["facts"]
                    .as_array()
                    .unwrap()
                    .len(),
                2
            );
            take_claim_writes_rendered();
            homes.store(0, Ordering::SeqCst);
            let mut answer =
                CallToolResponse::from(CallToolResult::success(vec![ContentBlock::text(text_of(
                    &native,
                ))]));
            jojobot
                .add_held_changed(&mut answer, Some(&sid), "recall", false)
                .await;
            let writes = take_claim_writes_rendered();
            let home_reads = homes.load(Ordering::SeqCst);
            let run = jojobot.caller(Some(&sid)).unwrap().unwrap().sid;
            assert!(jojobot.registry.held_by(run.as_str()).iter().any(|(what, version)|
                what == &Held::Claim(derived.clone()) && matches!(version, Version::Claim { writes: 1, source: Some((1, status)), .. } if status == "active")));
            assert_eq!(
                (writes, home_reads),
                (0, 0),
                "held pass rendered claim wordings or read whole homes"
            );
        }
        let history = jojobot
            .reads
            .claim_history(&FactAddress::parse(&source).unwrap())
            .await
            .unwrap();
        assert_eq!(
            take_claim_writes_rendered(),
            history.len(),
            "explicit history still renders every write"
        );
    }

    async fn missing_in_domain(
        reads: &jojobot_domain::log::claims::Reads,
        subject: &str,
    ) -> MemoryError {
        use jojobot_domain::memory::graph::{self, GraphQuery};
        graph::walk(reads, &[], &GraphQuery::subject(EntityId(subject.into())))
            .await
            .unwrap_err()
    }

    impl Jojobot {
        /// Direct-call tests use the same finished composition as the call owner.
        pub(crate) async fn add_held_changed(
            &self,
            answered: &mut CallToolResponse,
            sid: Option<&str>,
            verb: &str,
            reship: bool,
        ) {
            let CallToolResponse::Complete(result) = answered else {
                return;
            };
            let Ok(Some(caller)) = self.caller(sid) else {
                return;
            };
            let Some(at) = result
                .content
                .iter()
                .position(|block| block.as_text().is_some())
            else {
                return;
            };
            let Some(text) = result.content[at].as_text() else {
                return;
            };
            let Ok(body) = serde_json::from_str::<Value>(&text.text) else {
                return;
            };
            if !body.is_object() {
                return;
            }
            let mut native = Answer::new(body, Vec::new());
            native.meta = result.meta.take();
            let marks = native_call_marks(&mut native, verb, reship);
            result.meta = native.meta.take();
            let (finish, receipt) = self
                .sample_held_changed(&native.candidates(), caller.sid.as_str(), marks)
                .await
                .finish();
            let body = crate::answer::compose::compose(
                &native.with_finisher(Some(&finish)),
                crate::settings::budget(),
                &Default::default(),
            )
            .served;
            receipt
                .lock()
                .expect("a held delivery is poisoned")
                .take()
                .expect("the final finish retains its delivery")
                .acknowledge(self, caller.sid.as_str());
            result.content[at] = ContentBlock::text(body.to_string());
        }

        /// Read versions and build the notice without acknowledging an unsent answer.
        async fn prepare_held_changed(
            &self,
            body: &mut Value,
            me: &str,
            marks: HeldMarks,
        ) -> HeldDelivery {
            self.sample_held_changed(body, me, marks)
                .await
                .project(body)
        }
    }

    async fn linked_project_fixture(status: &str) -> Jojobot {
        let jojobot = handler();
        for handle in ["work:alpha", "project:atlas", "work:phi"] {
            ensure(&jojobot, handle).await;
        }
        jojobot
            .writes
            .add_entity(NewEntity {
                parent: Some(EntityId("work:alpha".into())),
                ..NewEntity::new(EntityId("list:checklist".into()), "checklist", "fixture")
            })
            .await
            .unwrap()
            .written()
            .unwrap();
        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some(
                    [
                        ("status".into(), status.into()),
                        ("depends_on".into(), "work:phi".into()),
                    ]
                    .into(),
                ),
                ..capture_args("project:atlas", "has a dependency")
            },
        )
        .await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                shape: Some("about".into()),
                object: Some("project:atlas".into()),
                ..capture_args("list:checklist", "finish the project")
            },
        )
        .await;
        jojobot
    }

    #[tokio::test]
    async fn one_position_linked_projects_watch_their_dependencies() {
        use rmcp::handler::server::wrapper::Parameters;
        let jojobot = linked_project_fixture("next").await;
        let body = jojobot
            .recall(Parameters(RecallArgs {
                subject: Some("list:checklist".into()),
                ..Default::default()
            }))
            .await
            .unwrap();
        assert_eq!(
            crate::harness::json_of(&body)["objects"][0]["progress"]["of"],
            1
        );
        let before = [
            version(&jojobot, "list:checklist").await,
            version(&jojobot, "work:alpha").await,
        ];
        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some([("status".into(), "done".into())].into()),
                ..capture_args("work:phi", "is finished")
            },
        )
        .await;
        let after = [
            version(&jojobot, "list:checklist").await,
            version(&jojobot, "work:alpha").await,
        ];
        assert!(
            before.iter().zip(&after).all(|(was, now)| was != now),
            "both the list and its bundle watch the project's dependency: {before:?} -> {after:?}"
        );
    }

    #[tokio::test]
    async fn one_position_linked_projects_watch_status_word_mappings() {
        use rmcp::handler::server::wrapper::Parameters;
        let jojobot = linked_project_fixture("finished").await;
        let recall = || RecallArgs {
            subject: Some("list:checklist".into()),
            ..Default::default()
        };
        let body = jojobot.recall(Parameters(recall())).await.unwrap();
        assert_eq!(
            crate::harness::json_of(&body)["objects"][0]["progress"]["done"],
            0
        );
        let before = [
            version(&jojobot, "list:checklist").await,
            version(&jojobot, "work:alpha").await,
        ];
        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some([("status_word/finished".into(), "done".into())].into()),
                ..capture_args(
                    jojobot_domain::memory::INSTANCE_RECORD,
                    "maps a status word",
                )
            },
        )
        .await;
        let body = jojobot.recall(Parameters(recall())).await.unwrap();
        assert_eq!(
            crate::harness::json_of(&body)["objects"][0]["progress"]["done"],
            1
        );
        let after = [
            version(&jojobot, "list:checklist").await,
            version(&jojobot, "work:alpha").await,
        ];
        assert!(
            before.iter().zip(&after).all(|(was, now)| was != now),
            "both the list and its bundle watch the instance mapping: {before:?} -> {after:?}"
        );
    }

    #[tokio::test]
    async fn one_position_a_raced_first_read_still_owes_later_news() {
        use rmcp::handler::server::wrapper::Parameters;
        let jojobot = handler();
        let reader = crate::mailboxes::testing::owning(&jojobot, "gamma").await;
        let writer = crate::mailboxes::testing::owning(&jojobot, "delta").await;
        for handle in ["work:alpha", "work:beta"] {
            ensure(&jojobot, handle).await;
        }
        capture_ok(
            &jojobot,
            CaptureArgs {
                sid: Some(writer.clone()),
                sets: Some([("status".into(), "next".into())].into()),
                ..capture_args("work:alpha", "is queued")
            },
        )
        .await;
        let recall = || RecallArgs {
            sid: Some(reader.clone()),
            subject: Some("work:alpha".into()),
            ..Default::default()
        };
        let first = jojobot.recall(Parameters(recall())).await.unwrap();
        let queued = jojobot.recall(Parameters(recall())).await.unwrap();
        capture_ok(
            &jojobot,
            CaptureArgs {
                sid: Some(writer.clone()),
                ..capture_args("work:beta", "changes independently")
            },
        )
        .await;
        let _ = jojobot
            .answer_call(first, &jojobot.call_context(Some(&reader), "recall", false))
            .await;
        let queued = jojobot
            .answer_call(
                queued,
                &jojobot.call_context(Some(&reader), "recall", false),
            )
            .await;
        assert_eq!(
            body_in(&queued)["objects"][0]["fields"]["status"],
            "next",
            "a raced version cannot collapse another queued document"
        );
        capture_ok(
            &jojobot,
            CaptureArgs {
                sid: Some(writer),
                sets: Some([("status".into(), "done".into())].into()),
                ..capture_args("work:alpha", "is finished")
            },
        )
        .await;
        let mut unrelated = answered(serde_json::json!({"status": "ok"}));
        jojobot
            .add_held_changed(&mut unrelated, Some(&reader), "unknown", false)
            .await;
        let body = body_in(&unrelated);
        assert!(
            body[HELD_CHANGED].as_array().is_some_and(|notices| notices
                .iter()
                .any(|notice| notice["handle"] == "work:alpha")),
            "a first-time read remains tracked across an unrelated write: {body}"
        );
    }

    #[tokio::test]
    async fn one_position_card_miss_preserves_served_damage() {
        use jojobot_domain::log::{Event, claims::ClaimEvent};
        use rmcp::handler::server::wrapper::Parameters;
        let healthy = handler();
        for handle in ["work:alpha", "work:beta"] {
            ensure(&healthy, handle).await;
        }
        let mut state = healthy.reads.at(Clone::clone).unwrap();
        let alpha = state
            .stored_object_named(&EntityId("work:alpha".into()))
            .unwrap()
            .clone();
        let beta = state
            .stored_object_named(&EntityId("work:beta".into()))
            .unwrap()
            .clone();
        for (folded, survivor) in [(alpha.clone(), beta.clone()), (beta, alpha)] {
            state.apply(&Event {
                event_kind: String::new(),
                meaning_version: 1,
                actor: None,
                run: None,
                session_card: None,
                request: None,
                part: None,
                occurred_at: None,
                written_at: None,
                imported_source_time: None,
                payload: ClaimEvent::ObjectsMerged {
                    folded,
                    survivor,
                    records: Vec::new(),
                    writes: Vec::new(),
                },
            });
        }
        let reads = jojobot_domain::log::claims::Reads::new(
            Arc::new(std::sync::Mutex::new(state)),
            Arc::new(|| Ok(())),
        );
        let reader = healthy.with_reads(reads);
        for parent in [false, true] {
            let answer = reader
                .recall(Parameters(RecallArgs {
                    subject: (!parent).then(|| "work:q-2742".into()),
                    parent: parent.then(|| "work:q-2742".into()),
                    ..Default::default()
                }))
                .await;
            let error = answer.expect_err("a damaged card lookup keeps its refusal");
            let data = error.data.expect("the refusal is classified");
            assert_eq!(data["refusal_code"], "StoredDamage", "{data}");
            assert_eq!(data["fix_by"], "person", "{data}");
        }
    }

    #[tokio::test]
    async fn one_position_only_delivered_entities_sample_dependencies() {
        use jojobot_domain::log::claims::State;
        use rmcp::handler::server::wrapper::Parameters;
        let jojobot = handler();
        for (handle, status) in [("work:alpha", "next"), ("work:beta", "done")] {
            ensure(&jojobot, handle).await;
            capture_ok(
                &jojobot,
                CaptureArgs {
                    sets: Some([("status".to_string(), status.to_string())].into()),
                    ..capture_args(handle, "has a status")
                },
            )
            .await;
        }
        State::reset_held_reads();
        let anonymous = jojobot
            .recall(Parameters(RecallArgs {
                kind: Some("work".into()),
                expression: Some("status = next".into()),
                ..Default::default()
            }))
            .await
            .unwrap();
        assert_eq!(
            crate::harness::json_of(&anonymous)["objects"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            State::held_reads(),
            0,
            "anonymous reads do not build held dependencies"
        );
        let sid = crate::mailboxes::testing::owning(&jojobot, "gamma").await;
        State::reset_held_reads();
        let result = jojobot
            .recall(Parameters(RecallArgs {
                sid: Some(sid.clone()),
                kind: Some("work".into()),
                expression: Some("status = next".into()),
                ..Default::default()
            }))
            .await
            .unwrap();
        assert_eq!(
            State::held_reads(),
            0,
            "scanning and filtering do not build held dependencies"
        );
        let already_held = jojobot
            .registry
            .held_by(&sid)
            .iter()
            .filter(|(what, _)| matches!(what, Held::Entity(_)))
            .count();
        let _ = jojobot
            .answer_call(result, &jojobot.call_context(Some(&sid), "recall", false))
            .await;
        assert!(
            State::held_reads() <= already_held + 1,
            "only the returned work and held objects: {}",
            State::held_reads()
        );
        assert!(
            State::held_reads() > 0,
            "the returned work is sampled for the caller"
        );
    }

    #[tokio::test]
    async fn one_position_named_counts_use_the_document_after_inventory_write() {
        use rmcp::handler::server::wrapper::Parameters;
        use std::sync::atomic::{AtomicBool, Ordering};
        let healthy = handler();
        ensure(&healthy, "work:alpha").await;
        let leaf = healthy
            .recall(Parameters(RecallArgs {
                subject: Some("work:alpha".into()),
                counted: Some(true),
                ..Default::default()
            }))
            .await
            .unwrap();
        let leaf = crate::harness::json_of(&leaf);
        assert!(leaf["objects"][0]["children"].is_null(), "{leaf}");
        let wrote = Arc::new(AtomicBool::new(false));
        let observed = wrote.clone();
        let writer = healthy.writes.clone();
        let inventory = Arc::new(AtomicBool::new(false));
        let which_listing = inventory.clone();
        // Preparation lists bots first; the graph inventory asks for every kind.
        let reads = healthy
            .reads
            .clone()
            .with_subject_fault(move |read, subject| {
                if read == "list_entities" {
                    which_listing.store(subject.is_empty(), Ordering::SeqCst);
                }
                Ok(())
            })
            .with_after_read(move |read| {
                let wrote = wrote.clone();
                let writer = writer.clone();
                let inventory = inventory.clone();
                async move {
                    if read == "list_entities"
                        && inventory.load(Ordering::SeqCst)
                        && !wrote.swap(true, Ordering::SeqCst)
                    {
                        writer
                            .add_entity(NewEntity {
                                parent: Some(EntityId("work:alpha".into())),
                                ..NewEntity::new(EntityId("work:beta".into()), "beta", "fixture")
                            })
                            .await
                            .unwrap()
                            .written()
                            .unwrap();
                    }
                }
            });
        let reader = healthy.with_reads(reads);
        let read = reader
            .recall(Parameters(RecallArgs {
                subject: Some("work:alpha".into()),
                ..Default::default()
            }))
            .await
            .unwrap();
        let body = crate::harness::json_of(&read);
        assert!(
            observed.load(Ordering::SeqCst),
            "the write landed after the inventory read"
        );
        assert_eq!(body["objects"][0]["children"]["count"], 1, "{body}");
    }

    #[tokio::test]
    async fn one_position_card_candidates_survive_an_older_inventory() {
        use rmcp::handler::server::wrapper::Parameters;
        use std::sync::atomic::{AtomicBool, Ordering};
        let healthy = handler();
        ensure(&healthy, "work:alpha").await;
        let wrote = Arc::new(AtomicBool::new(false));
        let observed = wrote.clone();
        let inventory = Arc::new(AtomicBool::new(false));
        let which_listing = inventory.clone();
        let writer = healthy.clone();
        let reads = healthy
            .reads
            .clone()
            .with_subject_fault(move |read, subject| {
                if read == "list_entities" {
                    which_listing.store(subject.is_empty(), Ordering::SeqCst);
                }
                Ok(())
            })
            .with_after_read(move |read| {
                let wrote = wrote.clone();
                let inventory = inventory.clone();
                let writer = writer.clone();
                async move {
                    if read == "list_entities"
                        && inventory.load(Ordering::SeqCst)
                        && !wrote.swap(true, Ordering::SeqCst)
                    {
                        ensure(&writer, "work:beta").await;
                        capture_ok(
                            &writer,
                            CaptureArgs {
                                sets: Some([("card".into(), "2742".into())].into()),
                                ..capture_args("work:beta", "numbered card")
                            },
                        )
                        .await;
                    }
                }
            });
        let reader = healthy.clone().with_reads(reads);
        let read = reader
            .recall(Parameters(RecallArgs {
                subject: Some("work:q-2742".into()),
                ..Default::default()
            }))
            .await
            .unwrap();
        let body = crate::harness::json_of(&read);
        assert!(observed.load(Ordering::SeqCst));
        let error = missing_in_domain(&healthy.reads, "work:q-2742").await;
        let MemoryError::UnknownEntity { nearest, .. } = error else {
            panic!("{error}")
        };
        assert!(
            nearest
                .iter()
                .any(|candidate| candidate.handle.as_str() == "work:beta"
                    && candidate.reason == guard::MatchReason::CardNumber),
            "{nearest:?}"
        );
        assert_eq!(body["candidates"][0]["handle"], "work:beta", "{body}");
        assert_eq!(body["candidates"][0]["reason"], "card-number", "{body}");
    }

    #[tokio::test]
    async fn one_position_unknown_parent_offers_the_card_holder() {
        use rmcp::handler::server::wrapper::Parameters;
        let reader = handler();
        ensure(&reader, "work:alpha").await;
        capture_ok(
            &reader,
            CaptureArgs {
                sets: Some([("card".into(), "2742".into())].into()),
                ..capture_args("work:alpha", "numbered card")
            },
        )
        .await;
        let answer = reader
            .recall(Parameters(RecallArgs {
                parent: Some("work:q-2742".into()),
                ..Default::default()
            }))
            .await
            .unwrap();
        let body = crate::harness::json_of(&answer);
        assert_eq!(body["candidates"][0]["handle"], "work:alpha", "{body}");
        assert_eq!(body["candidates"][0]["reason"], "card-number", "{body}");
        let advice = body["how_to_proceed"].as_str().unwrap();
        assert!(
            advice.contains("work:alpha") && advice.contains("2742"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn one_position_numbered_candidates_survive_an_older_inventory() {
        use rmcp::handler::server::wrapper::Parameters;
        use std::sync::atomic::{AtomicBool, Ordering};
        let healthy = handler();
        ensure(&healthy, "topic:alpha").await;
        capture_ok(
            &healthy,
            CaptureArgs {
                sets: Some([("numbers_by".into(), "number".into())].into()),
                ..capture_args("topic:alpha", "numbered collection")
            },
        )
        .await;
        let wrote = Arc::new(AtomicBool::new(false));
        let observed = wrote.clone();
        let inventory = Arc::new(AtomicBool::new(false));
        let which_listing = inventory.clone();
        let writer = healthy.clone();
        let reads = healthy
            .reads
            .clone()
            .with_subject_fault(move |read, subject| {
                if read == "list_entities" {
                    which_listing.store(subject.is_empty(), Ordering::SeqCst);
                }
                Ok(())
            })
            .with_after_read(move |read| {
                let wrote = wrote.clone();
                let inventory = inventory.clone();
                let writer = writer.clone();
                async move {
                    if read == "list_entities"
                        && inventory.load(Ordering::SeqCst)
                        && !wrote.swap(true, Ordering::SeqCst)
                    {
                        writer
                            .writes
                            .add_entity(NewEntity {
                                parent: Some(EntityId("topic:alpha".into())),
                                ..NewEntity::new(EntityId("work:beta".into()), "beta", "fixture")
                            })
                            .await
                            .unwrap()
                            .written()
                            .unwrap();
                        capture_ok(
                            &writer,
                            CaptureArgs {
                                sets: Some([("number".into(), "1".into())].into()),
                                ..capture_args("work:beta", "numbered member")
                            },
                        )
                        .await;
                    }
                }
            });
        let reader = healthy.with_reads(reads);
        let answer = reader
            .recall(Parameters(RecallArgs {
                subject: Some("topic:alpha/9".into()),
                ..Default::default()
            }))
            .await
            .unwrap();
        let body = crate::harness::json_of(&answer);
        assert!(observed.load(Ordering::SeqCst));
        assert_eq!(body["candidates"][0]["handle"], "topic:alpha/1", "{body}");
        assert_eq!(body["candidates"][0]["reason"], "held-number", "{body}");
    }

    #[tokio::test]
    async fn one_position_former_collection_miss_offers_current_numbers() {
        use rmcp::handler::server::wrapper::Parameters;
        let reader = handler();
        ensure(&reader, "topic:alpha").await;
        capture_ok(
            &reader,
            CaptureArgs {
                sets: Some([("numbers_by".into(), "number".into())].into()),
                ..capture_args("topic:alpha", "numbered collection")
            },
        )
        .await;
        reader
            .writes
            .add_entity(NewEntity {
                parent: Some(EntityId("topic:alpha".into())),
                ..NewEntity::new(EntityId("work:beta".into()), "beta", "fixture")
            })
            .await
            .unwrap()
            .written()
            .unwrap();
        capture_ok(
            &reader,
            CaptureArgs {
                sets: Some([("number".into(), "1".into())].into()),
                ..capture_args("work:beta", "numbered member")
            },
        )
        .await;
        reader
            .writes
            .rename_entity(
                &EntityId("topic:alpha".into()),
                &EntityId("topic:gamma".into()),
                None,
                jiff::civil::date(2026, 9, 1),
                jojobot_domain::memory::Override::none(),
                None,
            )
            .await
            .unwrap()
            .written()
            .unwrap();
        let fields = reader
            .reads
            .fields(&EntityId("topic:gamma".into()))
            .await
            .unwrap();
        assert_eq!(fields.get("numbers_by").map(String::as_str), Some("number"));
        let answer = reader
            .recall(Parameters(RecallArgs {
                subject: Some("topic:alpha/9".into()),
                ..Default::default()
            }))
            .await
            .unwrap();
        let body = crate::harness::json_of(&answer);
        assert_eq!(body["candidates"][0]["handle"], "topic:gamma/1", "{body}");
        assert_eq!(body["candidates"][0]["reason"], "held-number", "{body}");
    }

    #[tokio::test]
    async fn one_position_other_reads_do_not_add_card_offers() {
        use rmcp::handler::server::wrapper::Parameters;
        let reader = handler();
        ensure(&reader, "work:alpha").await;
        capture_ok(
            &reader,
            CaptureArgs {
                sets: Some([("card".into(), "2742".into())].into()),
                ..capture_args("work:alpha", "numbered card")
            },
        )
        .await;
        let answer = reader
            .capture(Parameters(capture_args("work:q-2742", "new claim")))
            .await
            .unwrap();
        let body = crate::harness::json_of(&answer);
        assert_eq!(body["refusal_code"], "UnknownEntity", "{body}");
        assert!(
            body["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .all(|candidate| candidate["reason"] != "card-number"),
            "{body}"
        );
        let error = reader
            .reads
            .fields(&EntityId("work:q-2742".into()))
            .await
            .unwrap_err();
        let MemoryError::UnknownEntity { nearest, .. } = error else {
            panic!("{error}")
        };
        assert!(
            nearest
                .iter()
                .all(|candidate| candidate.reason != guard::MatchReason::CardNumber),
            "{nearest:?}"
        );
    }

    #[tokio::test]
    async fn one_position_unknown_card_candidates_come_from_the_domain() {
        let jojobot = handler();
        ensure(&jojobot, "work:alpha").await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some([("card".into(), "2742".into())].into()),
                ..capture_args("work:alpha", "numbered card")
            },
        )
        .await;
        let error = missing_in_domain(&jojobot.reads, "work:q-2742").await;
        let MemoryError::UnknownEntity { nearest, .. } = error else {
            panic!("{error}")
        };
        assert!(
            nearest
                .iter()
                .any(|candidate| candidate.handle.as_str() == "work:alpha"
                    && candidate.reason == guard::MatchReason::CardNumber),
            "{nearest:?}"
        );
    }

    /// Put the card number 2742 on a work item, as a claim's field.
    async fn holding_card_2742(jojobot: &Jojobot, handle: &str) {
        ensure(jojobot, handle).await;
        let sets = Some([("card".into(), "2742".into())].into());
        capture_ok(
            jojobot,
            CaptureArgs {
                sets,
                ..capture_args(handle, "numbered card")
            },
        )
        .await;
    }

    /// What a recall of `subject` answers, found or refused.
    async fn recalled_body(jojobot: &Jojobot, subject: &str) -> serde_json::Value {
        use rmcp::handler::server::wrapper::Parameters;
        let args = RecallArgs {
            subject: Some(subject.into()),
            ..Default::default()
        };
        crate::harness::json_of(&jojobot.recall(Parameters(args)).await.unwrap())
    }

    #[tokio::test]
    async fn one_position_an_existing_card_number_handle_reads_itself() {
        let jojobot = handler();
        holding_card_2742(&jojobot, "work:alpha").await;
        ensure(&jojobot, "work:q-2742").await;
        let exact = recalled_body(&jojobot, "work:q-2742").await;
        assert_eq!(exact["objects"][0]["id"], "work:q-2742", "{exact}");
    }

    #[tokio::test]
    async fn one_position_an_archived_card_number_holder_is_not_suggested() {
        use crate::memory::archive_entity::ArchiveEntityArgs;
        use rmcp::handler::server::wrapper::Parameters;
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        holding_card_2742(&jojobot, "work:alpha").await;
        let before = recalled_body(&jojobot, "work:q-2742").await;
        assert_eq!(before["candidates"][0]["handle"], "work:alpha", "{before}");
        jojobot
            .archive_entity(Parameters(ArchiveEntityArgs {
                request_id: None,
                handle: "work:alpha".into(),
                reason: "the item is retired".into(),
                restore: None,
                sid: Some(sid),
            }))
            .await
            .expect("archive ok");
        let held = recalled_body(&jojobot, "work:alpha").await;
        assert!(held["objects"][0]["archived"].is_object(), "{held}");
        assert_eq!(held["objects"][0]["fields"]["card"], "2742", "{held}");
        let after = recalled_body(&jojobot, "work:q-2742").await;
        assert!(
            after["candidates"]
                .as_array()
                .expect("candidates")
                .iter()
                .all(|candidate| candidate["handle"] != "work:alpha"
                    && candidate["reason"] != "card-number"),
            "{after}"
        );
    }

    #[tokio::test]
    async fn one_position_live_card_number_holders_precede_ordinary_candidates() {
        let jojobot = handler();
        holding_card_2742(&jojobot, "work:alpha").await;
        holding_card_2742(&jojobot, "work:beta").await;
        ensure(&jojobot, "work:q-2743").await;
        let answer = recalled_body(&jojobot, "work:q-2742").await;
        let candidates = answer["candidates"].as_array().expect("candidates");
        let handles: Vec<_> = candidates
            .iter()
            .map(|candidate| candidate["handle"].as_str().expect("handle"))
            .collect();
        assert_eq!(
            handles,
            ["work:alpha", "work:beta", "work:q-2743"],
            "{answer}"
        );
        assert!(
            candidates[..2]
                .iter()
                .all(|candidate| candidate["reason"] == "card-number"),
            "{answer}"
        );
        assert_ne!(candidates[2]["reason"], "card-number", "{answer}");
    }

    /// A field rendered before another session's write cannot acknowledge the
    /// version of that write: the next read still owes the new value.
    #[tokio::test]
    async fn one_position_read_does_not_hold_a_field_at_a_later_version() {
        use rmcp::handler::server::wrapper::Parameters;

        let jojobot = handler();
        let reader = crate::mailboxes::testing::owning(&jojobot, "gamma").await;
        let writer = crate::mailboxes::testing::owning(&jojobot, "delta").await;
        ensure(&jojobot, "work:alpha").await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                sid: Some(writer.clone()),
                sets: Some([("status".into(), "next".into())].into()),
                ..capture_args("work:alpha", "queued")
            },
        )
        .await;
        let read = || RecallArgs {
            sid: Some(reader.clone()),
            subject: Some("work:alpha".into()),
            ..Default::default()
        };
        let first = jojobot.recall(Parameters(read())).await.unwrap();
        assert_eq!(json_of(&first)["objects"][0]["fields"]["status"], "next");
        capture_ok(
            &jojobot,
            CaptureArgs {
                sid: Some(writer),
                sets: Some([("status".into(), "done".into())].into()),
                ..capture_args("work:alpha", "finished")
            },
        )
        .await;
        let _ = jojobot
            .answer_call(first, &jojobot.call_context(Some(&reader), "recall", false))
            .await;
        let second = jojobot.recall(Parameters(read())).await.unwrap();
        let second = jojobot
            .answer_call(
                second,
                &jojobot.call_context(Some(&reader), "recall", false),
            )
            .await;
        assert_eq!(body_in(&second)["objects"][0]["fields"]["status"], "done");
    }

    #[tokio::test]
    async fn s6_search_projection_defers_news_outside_the_selected_results() {
        use rmcp::handler::server::wrapper::Parameters;

        let jojobot = handler_indexed();
        let reader = as_bot(&jojobot, "otto");
        let writer = as_bot(&jojobot, "gamma");
        let run = jojobot.caller(Some(&reader)).unwrap().unwrap().sid;
        let mut addresses = Vec::new();
        for home in ["person:alpha", "person:beta"] {
            let claim = capture_as(&jojobot, &writer, capture_args(home, "damper before")).await;
            addresses.push(address_of(&claim));
            let read = jojobot
                .recall(Parameters(crate::memory::recall::RecallArgs {
                    sid: Some(reader.clone()),
                    ..recall_args(home)
                }))
                .await
                .unwrap();
            let _ = jojobot
                .answer_call(read, &jojobot.call_context(Some(&reader), "recall", false))
                .await;
        }
        let before = jojobot.registry.held_by(run.as_str());
        for address in &addresses {
            assert!(
                before
                    .iter()
                    .any(|(what, _)| what == &Held::Claim(address.clone()))
            );
            let updated = jojobot
                .update_fact(Parameters(crate::memory::UpdateFactArgs {
                    sid: Some(writer.clone()),
                    content: Some("damper after".into()),
                    provenance: Some("inference".into()),
                    ..update_args(address)
                }))
                .await
                .unwrap();
            assert_eq!(json_of(&updated)["address"], address.as_str());
        }
        let mut candidates = jojobot
            .search(Parameters(crate::memory::search::SearchArgs {
                query: Some("damper".into()),
                sid: Some(reader.clone()),
                limit: Some(2),
                ..search_args()
            }))
            .await
            .unwrap();
        let marks = native_call_marks(&mut candidates, "search", false);
        assert!(marks.search);
        let candidates = candidates.candidates();
        assert_eq!(candidates["results"].as_array().map(Vec::len), Some(2));
        for address in &addresses {
            assert!(served_in(&candidates["results"]).contains(&Held::Claim(address.clone())));
        }
        let selected = json_of(
            &jojobot
                .search(Parameters(crate::memory::search::SearchArgs {
                    query: Some("damper".into()),
                    sid: Some(reader.clone()),
                    limit: Some(1),
                    ..search_args()
                }))
                .await
                .unwrap(),
        );
        assert_eq!(selected["results"].as_array().map(Vec::len), Some(1));
        let selected_address = selected["results"][0]["address"].as_str().unwrap();
        let omitted = addresses
            .iter()
            .find(|address| *address != selected_address)
            .unwrap();
        assert!(!served_in(&selected["results"]).contains(&Held::Claim(omitted.clone())));
        let projection = jojobot
            .sample_held_changed(&candidates, run.as_str(), marks)
            .await;
        let mut trial = selected.clone();
        let discarded = projection.project(&mut trial);
        assert!(
            !trial[HELD_CHANGED].to_string().contains(omitted),
            "news outside the selected search scope stays deferred: {trial}"
        );
        assert_eq!(jojobot.registry.held_by(run.as_str()), before);
        drop(discarded);
        let mut delivered = selected.clone();
        projection
            .project(&mut delivered)
            .acknowledge(&jojobot, run.as_str());
        let after = jojobot.registry.held_by(run.as_str());
        let version = |held: &Vec<(Held, Version)>, address: &str| {
            held.iter()
                .find(|(what, _)| what == &Held::Claim(address.into()))
                .unwrap()
                .1
                .clone()
        };
        assert_eq!(version(&after, omitted), version(&before, omitted));
        assert_ne!(
            version(&after, selected_address),
            version(&before, selected_address)
        );
        ensure(&jojobot, "person:delta").await;
        let unrelated = jojobot
            .recall(Parameters(crate::memory::recall::RecallArgs {
                sid: Some(reader.clone()),
                ..recall_args("person:delta")
            }))
            .await
            .unwrap();
        let unrelated = jojobot
            .answer_call(
                unrelated,
                &jojobot.call_context(Some(&reader), "recall", false),
            )
            .await;
        assert!(
            body_in(&unrelated)[HELD_CHANGED]
                .to_string()
                .contains(omitted)
        );
    }

    #[tokio::test]
    async fn s6_held_projection_uses_only_selected_messages_and_delivered_news() {
        use crate::mailboxes::testing::{mailbox_world, owning, send};
        use rmcp::handler::server::wrapper::Parameters;

        let (jojobot, _) = mailbox_world();
        let reader = owning(&jojobot, "otto").await;
        let recipient = owning(&jojobot, "gamma").await;
        let run = jojobot.caller(Some(&reader)).unwrap().unwrap().sid;
        let older = send(&jojobot, "gamma", "otto", "first errand").await;
        let newer = send(&jojobot, "gamma", "otto", "second errand").await;
        let old_ids = [
            older["id"].as_str().unwrap().to_string(),
            newer["id"].as_str().unwrap().to_string(),
        ];
        let first = jojobot
            .list_sent(Parameters(
                serde_json::from_value(serde_json::json!({
                    "sid": reader, "include_bodies": true,
                }))
                .unwrap(),
            ))
            .await
            .unwrap();
        let _ = jojobot
            .answer_call(
                first,
                &jojobot.call_context(Some(&reader), "list_sent", false),
            )
            .await;
        let before = jojobot.registry.held_by(run.as_str());
        for id in &old_ids {
            assert!(before.iter().any(|(what, version)| {
                what == &Held::Message(id.clone()) && version == &Version::Message("new".into())
            }));
        }
        let read = jojobot
            .read_mailbox(Parameters(
                serde_json::from_value(serde_json::json!({"sid": recipient})).unwrap(),
            ))
            .await
            .unwrap();
        assert_eq!(json_of(&read)["count"], 2);
        for id in &old_ids {
            let processed = jojobot
                .mark_processed(Parameters(
                    serde_json::from_value(serde_json::json!({
                        "sid": recipient, "message_id": id,
                    }))
                    .unwrap(),
                ))
                .await
                .unwrap();
            assert_eq!(json_of(&processed)["state"], "processed");
        }
        let fresh = send(&jojobot, "gamma", "otto", "third errand").await;
        let candidates = json_of(
            &jojobot
                .list_sent(Parameters(
                    serde_json::from_value(serde_json::json!({
                        "sid": reader, "include_bodies": true,
                    }))
                    .unwrap(),
                ))
                .await
                .unwrap(),
        );
        assert_eq!(candidates["messages"].as_array().map(Vec::len), Some(3));
        assert_eq!(candidates["messages"][0]["id"], fresh["id"]);
        for id in &old_ids {
            assert!(
                candidates["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|row| {
                        row["id"].as_str() == Some(id.as_str()) && row["state"] == "processed"
                    })
            );
        }
        let selected = json_of(
            &jojobot
                .list_sent(Parameters(
                    serde_json::from_value(serde_json::json!({
                        "sid": reader, "include_bodies": true, "offset": 1, "limit": 1,
                    }))
                    .unwrap(),
                ))
                .await
                .unwrap(),
        );
        assert_eq!(selected["messages"].as_array().map(Vec::len), Some(1));
        let selected_id = selected["messages"][0]["id"].as_str().unwrap();
        assert!(old_ids.iter().any(|id| id == selected_id));
        let omitted = old_ids.iter().find(|id| *id != selected_id).unwrap();
        assert!(!served_in(&selected).contains(&Held::Message(omitted.clone())));
        assert!(
            !served_in(&selected).contains(&Held::Message(fresh["id"].as_str().unwrap().into()))
        );
        assert_eq!(jojobot.registry.held_by(run.as_str()), before);
        let projection = jojobot
            .sample_held_changed(&candidates, run.as_str(), HeldMarks::default())
            .await;
        let mut trial = selected.clone();
        let discarded = projection.project(&mut trial);
        assert!(
            trial[HELD_CHANGED].as_array().is_some_and(|notices| {
                notices.iter().any(|notice| {
                    notice["message"].as_str() == Some(omitted.as_str())
                        && notice["state"] == "processed"
                })
            }),
            "the omitted candidate still owes its notice: {trial}"
        );
        assert!(
            !trial[HELD_CHANGED]
                .as_array()
                .unwrap()
                .iter()
                .any(|notice| { notice["message"].as_str() == Some(selected_id) })
        );
        assert_eq!(jojobot.registry.held_by(run.as_str()), before);
        drop(discarded);
        let mut delivered = selected.clone();
        let delivery = projection.project(&mut delivered);
        assert_eq!(delivered[HELD_CHANGED], trial[HELD_CHANGED]);
        assert_eq!(jojobot.registry.held_by(run.as_str()), before);
        delivery.acknowledge(&jojobot, run.as_str());
        let after = jojobot.registry.held_by(run.as_str());
        assert!(
            !after
                .iter()
                .any(|(what, _)| { what == &Held::Message(fresh["id"].as_str().unwrap().into()) }),
            "the unseen candidate must not be held: {after:?}"
        );
        for id in &old_ids {
            assert!(after.iter().any(|(what, version)| {
                what == &Held::Message(id.clone())
                    && version == &Version::Message("processed".into())
            }));
        }
    }

    #[tokio::test]
    async fn s6_preparing_a_held_notice_does_not_acknowledge_an_unsent_answer() {
        use rmcp::handler::server::wrapper::Parameters;

        let jojobot = handler();
        let reader = crate::mailboxes::testing::owning(&jojobot, "otto").await;
        let writer = crate::mailboxes::testing::owning(&jojobot, "gamma").await;
        let run = jojobot.caller(Some(&reader)).unwrap().unwrap().sid;
        ensure(&jojobot, "person:homer").await;
        let claim =
            address_of(&capture_ok(&jojobot, capture_args("person:homer", "likes donuts")).await);
        let read = jojobot
            .recall(Parameters(RecallArgs {
                sid: Some(reader.clone()),
                ..recall_args("person:homer")
            }))
            .await
            .unwrap();
        let read = jojobot
            .answer_call(read, &jojobot.call_context(Some(&reader), "recall", false))
            .await;
        jojobot
            .update_fact(Parameters(UpdateFactArgs {
                sid: Some(writer),
                content: Some("likes donuts and beer".into()),
                provenance: Some("inference".into()),
                ..update_args(&claim)
            }))
            .await
            .unwrap();
        let quiet = jojobot
            .read_mailbox(Parameters(
                serde_json::from_value(serde_json::json!({
                    "sid": reader, "counts_only": true,
                }))
                .unwrap(),
            ))
            .await
            .unwrap();
        let before = jojobot.registry.held_by(run.as_str());
        assert!(
            before
                .iter()
                .any(|(what, _)| what == &Held::Claim(claim.clone())),
            "the recall must actually serve the claim: held={before:?}; recall={}",
            body_in(&read),
        );
        let mut first = json_of(&quiet);
        let unsent = jojobot
            .prepare_held_changed(&mut first, run.as_str(), HeldMarks::default())
            .await;
        assert!(
            first[HELD_CHANGED].as_array().is_some_and(|notices| {
                notices.iter().any(|notice| {
                    notice["claims_edited"]
                        .as_array()
                        .is_some_and(|claims| claims.contains(&Value::String(claim.clone())))
                })
            }),
            "the actual edited claim is named: {first}"
        );
        assert_eq!(
            jojobot.registry.held_by(run.as_str()),
            before,
            "preparing an unsent notice must not advance the held ledger"
        );
        drop(unsent);
        let mut next = json_of(&quiet);
        let delivered = jojobot
            .prepare_held_changed(&mut next, run.as_str(), HeldMarks::default())
            .await;
        assert_eq!(
            next[HELD_CHANGED], first[HELD_CHANGED],
            "a discarded answer leaves its notice for the next one"
        );
        delivered.acknowledge(&jojobot, run.as_str());
        assert_ne!(jojobot.registry.held_by(run.as_str()), before);
        let mut after = json_of(&quiet);
        let acknowledged = jojobot
            .prepare_held_changed(&mut after, run.as_str(), HeldMarks::default())
            .await;
        assert!(after.get(HELD_CHANGED).is_none(), "{after}");
        acknowledged.acknowledge(&jojobot, run.as_str());
    }

    #[tokio::test]
    async fn collapse_guard_accepts_both_received_forms_of_each_graph_root() {
        async fn read(jojobot: &Jojobot, sid: &str) -> CallToolResponse {
            let native = jojobot
                .recall(rmcp::handler::server::wrapper::Parameters(
                    serde_json::from_value(serde_json::json!({
                        "kind":"person", "facts":false, "sid":sid,
                        "follow":{"shape":"connection", "direction":"out", "depth":1}
                    }))
                    .expect("recall arguments"),
                ))
                .await
                .expect("the graph read answers");
            jojobot
                .answer_call(native, &jojobot.call_context(Some(sid), "recall", false))
                .await
        }

        let jojobot = handler();
        let sid = crate::mailboxes::testing::owning(&jojobot, "gamma").await;
        for (subject, object, content) in [
            ("person:homer", "person:marge", "saw the neighbor"),
            ("person:marge", "person:homer", "met at the assembly"),
        ] {
            capture_ok(
                &jojobot,
                CaptureArgs {
                    sid: Some(sid.clone()),
                    shape: Some("connection".into()),
                    object: Some(object.into()),
                    ..capture_args(subject, content)
                },
            )
            .await;
        }

        let first = read(&jojobot, &sid).await;
        let CallToolResponse::Complete(result) = &first else {
            panic!("the graph read completes");
        };
        let body = json_of(result);
        let roots = body["objects"].as_array().expect("the real graph roots");
        assert_eq!(roots.len(), 2, "{body}");
        for root in roots {
            let children = root["connected"].as_array().expect("the root's walk");
            assert_eq!(children.len(), 1, "{root}");
            assert_ne!(root["id"], children[0]["id"]);
            assert_eq!(children[0]["connected"], serde_json::json!([]));
        }

        // Each person was received both as a root with a neighbor and as a
        // depth-limited child. Repeating that read withholds no unseen form.
        let again = read(&jojobot, &sid).await;
        let CallToolResponse::Complete(result) = again else {
            panic!("the repeated graph read completes");
        };
        // A walk that found a neighbor reads every claim that names the thing,
        // which no version follows, so a person carrying one is served whole.
        assert!(
            json_of(&result).get(collapse::COLLAPSED).is_none(),
            "{}",
            json_of(&result)
        );
    }

    #[tokio::test]
    async fn collapse_guard_catches_a_changed_part_at_an_unchanged_version() {
        fn answer(prose: &str) -> CallToolResponse {
            CallToolResponse::from(CallToolResult::success(vec![ContentBlock::text(
                serde_json::json!({"objects":[{
                    "id":"person:homer", "name":"Homer", "prose":prose
                }]})
                .to_string(),
            )]))
        }

        let jojobot = handler();
        let sid = crate::mailboxes::testing::owning(&jojobot, "gamma").await;
        ensure(&jojobot, "homer").await;
        let mut first = answer("received page");
        jojobot
            .add_held_changed(&mut first, Some(&sid), "recall", false)
            .await;
        let mut same = answer("received page");
        jojobot
            .add_held_changed(&mut same, Some(&sid), "recall", false)
            .await;
        let CallToolResponse::Complete(same) = same else {
            panic!("the unchanged control completes");
        };
        assert_eq!(json_of(&same)[collapse::COLLAPSED]["count"], 1);

        // A missed stamp or a derived read can change a part while its owner's
        // store version stays put. The guard must catch the text it would hide.
        let caught = tokio::spawn(async move {
            let mut changed = answer("unreceived page");
            jojobot
                .add_held_changed(&mut changed, Some(&sid), "recall", false)
                .await;
        })
        .await
        .expect_err("the guard must catch unseen prose at the same version");
        assert!(caught.is_panic());
        let payload = caught.into_panic();
        let diagnostic = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or_default();
        for identifier in ["person:homer", "prose", "recall"] {
            assert!(diagnostic.contains(identifier), "{diagnostic}");
        }
    }

    /// **An answer reads the messages a session holds with one query to the
    /// store, however many it holds.** The check rides on every answer, so a
    /// query for each held message is a query for each message on every call. The
    /// positives that make the count mean something: what the answer served is
    /// held (a later change to the four is named, all four), and the change is
    /// found from the same one query.
    #[tokio::test]
    async fn an_answer_reads_the_held_messages_in_one_query_not_one_each() {
        use crate::mailboxes::testing::{counting_handler, owning, send};
        let (jojobot, board) = counting_handler();
        let otto = owning(&jojobot, "otto").await;
        owning(&jojobot, "gamma").await;
        let mut ids = Vec::new();
        for n in 0..4 {
            let sent = send(&jojobot, "otto", "gamma", &format!("errand {n}")).await;
            ids.push(sent["id"].as_str().expect("an id").to_string());
        }
        let answer = |body: Value| -> CallToolResponse {
            CallToolResult::success(vec![ContentBlock::text(body.to_string())]).into()
        };
        let body_of = |answered: &CallToolResponse| -> Value {
            let CallToolResponse::Complete(result) = answered else {
                panic!("a completed call");
            };
            let text = result.content[0]
                .as_text()
                .expect("a text block")
                .text
                .clone();
            serde_json::from_str(&text).expect("the answer is JSON")
        };

        // ── serving four messages reads them in one query ───────────────────
        let mut served = answer(serde_json::json!({
            "messages": ids.iter()
                .map(|id| serde_json::json!({"id": id, "mailbox": "otto", "state": "new"}))
                .collect::<Vec<_>>(),
        }));
        let before = board.reads();
        jojobot
            .add_held_changed(&mut served, Some(&otto), "unknown", false)
            .await;
        assert_eq!(
            board.reads() - before,
            1,
            "four served messages are read with one query"
        );

        // ── another run of the box takes delivery, so the four have moved ───
        let other = crate::harness::as_bot(&jojobot, "otto");
        jojobot
            .read_mailbox(rmcp::handler::server::wrapper::Parameters(
                crate::mailboxes::ReadMailboxArgs {
                    counts_only: None,
                    new_only: None,
                    sid: Some(other),
                },
            ))
            .await
            .expect("the other run takes delivery");

        // ── an answer that serves none of them checks the four in one query,
        //    and finds that all four moved ───────────────────────────────────
        let mut quiet = answer(serde_json::json!({"status": "ok"}));
        let before = board.reads();
        jojobot
            .add_held_changed(&mut quiet, Some(&otto), "unknown", false)
            .await;
        assert_eq!(
            board.reads() - before,
            ids.len() + 1,
            "one batch read and one history read for each changed message"
        );
        let told = body_of(&quiet);
        assert_eq!(
            told["held_changed"].as_array().map(Vec::len),
            Some(4),
            "all four are named as moved: {told}"
        );
    }

    /// The moment of the newest write about a thing, as a version holds it.
    async fn newest(jojobot: &Jojobot, handle: &str) -> Option<Timestamp> {
        match jojobot
            .version_of(&Held::Entity(handle.into()), &HeldMessages::default())
            .await
        {
            Some(Version::Entity { own, .. }) => own,
            other => panic!("an entity has an entity version: {other:?}"),
        }
    }

    /// **A thing's prose moves its version, and a link another thing holds to it
    /// does not.** The page is part of the thing's own row, so a write to it is a
    /// write about the thing. A claim on another thing that points at it is a
    /// record of that other thing, and the pointed-at thing was not written.
    #[tokio::test]
    async fn a_things_prose_moves_its_version_and_a_link_held_on_another_thing_does_not() {
        let jojobot = handler();
        ensure(&jojobot, "person:homer").await;
        ensure(&jojobot, "person:lisa").await;
        capture_ok(&jojobot, capture_args("person:homer", "likes donuts")).await;
        let before = newest(&jojobot, "person:homer").await;
        assert!(before.is_some(), "a written thing has a version");

        capture_ok(
            &jojobot,
            CaptureArgs {
                shape: Some("about".into()),
                object: Some("person:homer".into()),
                ..capture_args("person:lisa", "is proud of her father")
            },
        )
        .await;
        assert_eq!(
            newest(&jojobot, "person:homer").await,
            before,
            "a link held on another thing does not move the version of the thing it names"
        );

        jojobot
            .writes
            .set_prose(
                &EntityId::person("person:homer"),
                "A page about Homer.",
                None,
            )
            .await
            .expect("the page is set");
        assert!(
            newest(&jojobot, "person:homer").await > before,
            "a write to the page moves the version"
        );
    }

    /// How a held thing stands now, as the held pass reads it.
    async fn version(jojobot: &Jojobot, handle: &str) -> Version {
        jojobot
            .version_of(&Held::Entity(handle.into()), &HeldMessages::default())
            .await
            .expect("a written thing has a version")
    }

    /// **A thing's version moves when the things its text is worked out from
    /// move**, and holds when something it does not derive from does. One row per
    /// way a read derives text: a field that names another thing follows that
    /// thing's rename; a list's progress reads the work its entries link; the held
    /// block reads the records that point at the thing.
    #[tokio::test]
    async fn a_things_version_moves_when_what_its_text_derives_from_moves() {
        let jojobot = handler();
        for handle in [
            "thing:omega",
            "thing:alpha",
            "list:checklist",
            "work:sigma",
            "person:bart",
            "person:lisa",
        ] {
            ensure(&jojobot, handle).await;
        }
        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some([("ruled_by".to_string(), "thing:alpha".to_string())].into()),
                ..capture_args("thing:omega", "is ruled by alpha")
            },
        )
        .await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                shape: Some("about".into()),
                object: Some("work:sigma".into()),
                ..capture_args("list:checklist", "finish sigma")
            },
        )
        .await;
        capture_ok(&jojobot, capture_args("work:sigma", "has begun")).await;
        let (omega, list) = (
            version(&jojobot, "thing:omega").await,
            version(&jojobot, "list:checklist").await,
        );

        capture_ok(&jojobot, capture_args("person:bart", "skates")).await;
        assert_eq!(
            version(&jojobot, "thing:omega").await,
            omega,
            "a write to a thing it does not name moves nothing"
        );
        assert_eq!(version(&jojobot, "list:checklist").await, list);

        jojobot
            .writes
            .rename_entity(
                &EntityId::person("thing:alpha"),
                &EntityId::person("thing:beta"),
                None,
                jiff::civil::date(2026, 9, 1),
                jojobot_domain::memory::Override::none(),
                None,
            )
            .await
            .expect("the rename lands");
        assert_ne!(
            version(&jojobot, "thing:omega").await,
            omega,
            "a field that names a renamed thing is served under its new handle"
        );

        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some([("status".to_string(), "done".to_string())].into()),
                ..capture_args("work:sigma", "is finished")
            },
        )
        .await;
        assert_ne!(
            version(&jojobot, "list:checklist").await,
            list,
            "a list's progress reads the state of the work its entries link"
        );

        // Readiness reads the linked work's own dependencies, and progress reads
        // the status words the instance maps: a write to either, and to neither
        // the list nor the work it links, still changes what the list says.
        ensure(&jojobot, "work:phi").await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some([("depends_on".to_string(), "work:phi".to_string())].into()),
                ..capture_args("work:sigma", "waits for the slab")
            },
        )
        .await;
        let list = version(&jojobot, "list:checklist").await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some([("status".to_string(), "done".to_string())].into()),
                ..capture_args("work:phi", "is poured")
            },
        )
        .await;
        assert_ne!(
            version(&jojobot, "list:checklist").await,
            list,
            "a list's readiness reads what the linked work depends on"
        );
        let list = version(&jojobot, "list:checklist").await;
        capture_ok(
            &jojobot,
            capture_args(
                jojobot_domain::memory::INSTANCE_RECORD,
                "maps a status word",
            ),
        )
        .await;
        assert_ne!(
            version(&jojobot, "list:checklist").await,
            list,
            "a list's progress reads the status words the instance maps"
        );

        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some([("looks_after".to_string(), "person:lisa".to_string())].into()),
                ..capture_args("person:bart", "looks after lisa")
            },
        )
        .await;
        let lisa = version(&jojobot, "person:lisa").await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some([("mood".to_string(), "proud".to_string())].into()),
                ..capture_args("person:bart", "is proud")
            },
        )
        .await;
        assert_ne!(
            version(&jojobot, "person:lisa").await,
            lisa,
            "the held block reads the records that point at the thing"
        );
    }

    /// **A claim's version follows the claim it was derived from.** A claim built
    /// on another reads that claim's standing, so taking the source back changes
    /// what the derived claim says with no write to the derived claim.
    #[tokio::test]
    async fn a_claims_version_moves_when_the_claim_it_derives_from_does() {
        let jojobot = handler();
        ensure(&jojobot, "person:homer").await;
        ensure(&jojobot, "bot:sigma").await;
        let source =
            capture_ok(&jojobot, capture_args("person:homer", "likes donuts")).await["address"]
                .as_str()
                .expect("an address")
                .to_string();
        let derived = capture_ok(
            &jojobot,
            CaptureArgs {
                derived_from: Some(source.clone()),
                ..capture_args("person:homer", "so he is often at the diner")
            },
        )
        .await["address"]
            .as_str()
            .expect("an address")
            .to_string();
        let held = Held::Claim(derived);
        let version = || async {
            jojobot
                .version_of(&held, &HeldMessages::default())
                .await
                .expect("a written claim has a version")
        };
        let before = version().await;

        ensure(&jojobot, "person:lisa").await;
        capture_ok(&jojobot, capture_args("person:lisa", "plays the saxophone")).await;
        assert_eq!(version().await, before, "an unrelated write moves nothing");

        jojobot
            .writes
            .retract(
                &FactAddress::parse(&source).expect("an address"),
                Some("never true"),
                jiff::civil::date(2026, 9, 2),
                &EntityId::person("bot:sigma"),
                None,
            )
            .await
            .expect("the source is taken back");
        assert_ne!(
            version().await,
            before,
            "the derived claim reads its source's standing"
        );
    }

    /// **A parent's version follows its children.** The children count a read
    /// of the parent carries moves when a child is added or taken away, with no
    /// write to the parent.
    #[tokio::test]
    async fn a_parents_version_moves_when_a_child_is_added_or_archived() {
        let jojobot = handler();
        ensure(&jojobot, "project:atlas").await;
        capture_ok(&jojobot, capture_args("project:atlas", "is the campaign")).await;
        let held = Held::Entity("project:atlas".into());
        let version = || async {
            jojobot
                .version_of(&held, &HeldMessages::default())
                .await
                .expect("a written project has a version")
        };
        let before = version().await;

        jojobot
            .writes
            .add_entity(NewEntity {
                parent: Some(EntityId::person("project:atlas")),
                ..NewEntity::new(EntityId::person("work:sigma"), "sigma", "fixture")
            })
            .await
            .expect("the child is created");
        let with_child = version().await;
        assert_ne!(with_child, before, "a child added to the parent");

        jojobot
            .writes
            .archive_entity(&EntityId::person("work:sigma"), "done with it", None)
            .await
            .expect("the child is archived");
        let archived = version().await;
        assert_ne!(archived, with_child, "a child taken away from the parent");
        let Version::Entity { children, .. } = archived else {
            panic!("an entity has an entity version");
        };
        assert_eq!(
            children,
            (1, 1),
            "an archived child still stands under its parent in the count"
        );
    }

    /// **A bundle's version follows the work its direct lists link, and no list
    /// further down.** The progress rows of a read of the work count the lists
    /// directly under it, so the version watches the same lists: the work a list
    /// under a child work links moves no row of the bundle. Paired with a list
    /// directly under the bundle, whose linked work moves the version.
    #[tokio::test]
    async fn a_bundles_version_follows_the_work_its_direct_lists_link_and_no_deeper() {
        let jojobot = handler();
        let alpha = EntityId::person("work:alpha");
        ensure(&jojobot, "work:alpha").await;
        for (handle, parent) in [
            ("work:omega", "work:alpha"),
            ("list:packing", "work:omega"),
            ("list:errands", "work:alpha"),
        ] {
            jojobot
                .writes
                .add_entity(NewEntity {
                    parent: Some(EntityId::person(parent)),
                    ..NewEntity::new(EntityId::person(handle), handle, "fixture")
                })
                .await
                .expect("the entity is created")
                .written()
                .expect("nothing blocks it");
        }
        for linked in ["work:sigma", "work:phi"] {
            ensure(&jojobot, linked).await;
            capture_ok(&jojobot, capture_args(linked, "has begun")).await;
        }
        for (list, linked) in [("list:packing", "work:sigma"), ("list:errands", "work:phi")] {
            capture_ok(
                &jojobot,
                CaptureArgs {
                    shape: Some("about".into()),
                    object: Some(linked.into()),
                    ..capture_args(list, "finish it")
                },
            )
            .await;
        }
        let before = version(&jojobot, alpha.as_str()).await;

        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some([("status".to_string(), "done".to_string())].into()),
                ..capture_args("work:sigma", "is finished")
            },
        )
        .await;
        assert_eq!(
            version(&jojobot, alpha.as_str()).await,
            before,
            "the work a list under a child work links is no part of the bundle's rows"
        );

        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some([("status".to_string(), "done".to_string())].into()),
                ..capture_args("work:phi", "is finished")
            },
        )
        .await;
        assert_ne!(
            version(&jojobot, alpha.as_str()).await,
            before,
            "the work a list directly under the bundle links moves its rows"
        );
    }

    /// A read rendered before another session's write must not be held at the
    /// version that write made. The second read has to carry the changed row.
    #[tokio::test]
    async fn a_bundle_progress_read_is_not_held_at_a_newer_version_than_its_rows() {
        use rmcp::handler::server::wrapper::Parameters;

        let jojobot = handler();
        let reader = crate::mailboxes::testing::owning(&jojobot, "gamma").await;
        let writer = crate::mailboxes::testing::owning(&jojobot, "delta").await;
        ensure(&jojobot, "work:alpha").await;
        ensure(&jojobot, "work:beta").await;
        jojobot
            .writes
            .add_entity(NewEntity {
                parent: Some(EntityId::person("work:alpha")),
                ..NewEntity::new(EntityId::person("list:errands"), "Errands", "fixture")
            })
            .await
            .expect("the list is created")
            .written()
            .expect("nothing blocks it");
        capture_ok(
            &jojobot,
            CaptureArgs {
                shape: Some("about".into()),
                object: Some("work:beta".into()),
                ..capture_args("list:errands", "finish beta")
            },
        )
        .await;

        // The router renders the read before its shared held pass runs.
        let first = jojobot
            .recall(Parameters(RecallArgs {
                sid: Some(reader.clone()),
                subject: Some("work:alpha".into()),
                ..Default::default()
            }))
            .await
            .expect("the first recall answers");
        assert_eq!(first.candidates()["objects"][0]["progress"][0]["done"], 0);
        assert_eq!(first.candidates()["objects"][0]["progress"][0]["of"], 1);

        capture_ok(
            &jojobot,
            CaptureArgs {
                sid: Some(writer),
                sets: Some([("status".to_string(), "done".to_string())].into()),
                ..capture_args("work:beta", "is finished")
            },
        )
        .await;

        let first = jojobot
            .answer_call(first, &jojobot.call_context(Some(&reader), "recall", false))
            .await;
        assert_eq!(body_in(&first)["objects"][0]["progress"][0]["done"], 0);

        let second = jojobot
            .recall(Parameters(RecallArgs {
                sid: Some(reader.clone()),
                subject: Some("work:alpha".into()),
                ..Default::default()
            }))
            .await
            .expect("the second recall answers");
        let second = jojobot
            .answer_call(
                second,
                &jojobot.call_context(Some(&reader), "recall", false),
            )
            .await;
        assert_eq!(body_in(&second)["objects"][0]["progress"][0]["done"], 1);
        assert_eq!(body_in(&second)["objects"][0]["progress"][0]["of"], 1);
    }

    /// Native versions use the descendant index even for deep parents. Count
    /// State listings so a scan hidden behind the facade cannot pass.
    #[tokio::test]
    async fn one_position_parent_versions_use_the_state_index_without_inventory_reads() {
        use jojobot_domain::log::claims::State;
        let jojobot = handler();
        ensure(&jojobot, "project:atlas").await;
        ensure(&jojobot, "thing:kettle").await;
        let mut parent = EntityId::person("project:atlas");
        for slug in [
            "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta",
        ] {
            let child = EntityId::person(format!("work:{slug}"));
            jojobot
                .writes
                .add_entity(NewEntity {
                    parent: Some(parent.clone()),
                    ..NewEntity::new(child.clone(), slug, "fixture")
                })
                .await
                .expect("the child is created");
            parent = child;
        }
        let listings_of = |handle: &'static str| {
            let jojobot = &jojobot;
            async move {
                let before = State::listings_examined();
                jojobot
                    .version_of(&Held::Entity(handle.into()), &HeldMessages::default())
                    .await
                    .expect("a version");
                State::listings_examined() - before
            }
        };
        let leaf = listings_of("thing:kettle").await;
        let parent = listings_of("project:atlas").await;
        assert_eq!((leaf, parent), (0, 0), "versions use the State index");

        // Each parent uses the State index without a per-answer copy.
        ensure(&jojobot, "project:sigma").await;
        let carrier = HeldMessages::default();
        let mut cost = Vec::new();
        for handle in ["project:atlas", "project:sigma"] {
            let before = State::listings_examined();
            jojobot
                .version_of(&Held::Entity(handle.into()), &carrier)
                .await
                .expect("a version");
            cost.push(State::listings_examined() - before);
        }
        assert_eq!(cost, [0, 0], "neither parent needs an inventory");
    }

    /// **Two handlers over one world, the second failing the Nth read of a history**: the
    /// counter holds the number of the read to fail, counts down with each history read
    /// (a claim's, an entity's) and is zero once the failing one has run, so a case that
    /// sets it can say the failure happened.
    fn healthy_and_failing_history_read(
        counter: Arc<std::sync::atomic::AtomicUsize>,
    ) -> (Jojobot, Jojobot) {
        use std::sync::atomic::Ordering;
        let (healthy, blind) = healthy_and_down(Down::Nothing);
        let blind = blind.with_reads(healthy.reads.clone().with_read_fault(move |read| {
            if !matches!(
                read,
                "claim_held" | "claim_history" | "claim_histories" | "entity_history"
            ) {
                return Ok(());
            }
            match counter.load(Ordering::SeqCst) {
                0 => Ok(()),
                1 => {
                    counter.store(0, Ordering::SeqCst);
                    Err(jojobot_domain::memory::MemoryError::Store(
                        "a read fails".into(),
                    ))
                }
                n => {
                    counter.store(n - 1, Ordering::SeqCst);
                    Ok(())
                }
            }
        }));
        (healthy, blind)
    }

    /// **A history read that fails once does not lose the notice.** Otto holds a
    /// claim; another session edits it; the read of the claim's history that
    /// would tell Otto fails once. That answer says nothing, and Otto's held
    /// version stays where it was, so the next answer reads again and names the
    /// edit. The counter says the failure happened, so the case cannot pass on a
    /// read that never failed.
    #[tokio::test]
    async fn a_history_read_that_fails_once_keeps_the_held_version_for_the_next_answer() {
        use rmcp::handler::server::wrapper::Parameters;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let counter = Arc::new(AtomicUsize::new(0));
        let (healthy, blind) = healthy_and_failing_history_read(counter.clone());
        ensure(&healthy, "person:homer").await;
        make_bot(&healthy, "otto").await;
        make_bot(&healthy, "gamma").await;
        let claim =
            address_of(&capture_ok(&healthy, capture_args("person:homer", "likes donuts")).await);
        let otto = as_bot(&blind, "otto");
        let other = as_bot(&healthy, "gamma");

        // Otto is served the claim, so he holds it as written once.
        let mut served = answered(serde_json::json!({
            "claims": [{"address": claim, "content": "likes donuts", "provenance": "inference"}],
        }));
        blind
            .add_held_changed(&mut served, Some(&otto), "unknown", false)
            .await;

        // Another session edits it.
        healthy
            .update_fact(Parameters(UpdateFactArgs {
                sid: Some(other),
                content: Some("likes donuts and beer".into()),
                provenance: Some("inference".into()),
                ..update_args(&claim)
            }))
            .await
            .expect("the other session edits the claim");

        // The second history read of the next answer fails, the first does not.
        counter.store(2, Ordering::SeqCst);
        let mut first = answered(serde_json::json!({"status": "ok"}));
        blind
            .add_held_changed(&mut first, Some(&otto), "unknown", false)
            .await;
        assert_eq!(counter.load(Ordering::SeqCst), 0, "the read failed");
        assert!(
            body_in(&first).get(HELD_CHANGED).is_none(),
            "a failed read tells nothing: {first:?}"
        );

        // The next answer reads again and names the edit.
        let mut next = answered(serde_json::json!({"status": "ok"}));
        blind
            .add_held_changed(&mut next, Some(&otto), "unknown", false)
            .await;
        let told = body_in(&next);
        assert_eq!(
            told[HELD_CHANGED][0]["address"], claim,
            "the edit is told on the answer after the failed read: {told}"
        );
        assert_eq!(told[HELD_CHANGED][0]["claim"], "edited", "{told}");
    }

    /// **An entity's history read that fails once does not lose the notice.**
    /// Otto holds Homer; another session adds a claim; the read of Homer's
    /// claims that would tell Otto fails once. That answer says nothing, and the
    /// next answer, with the read healthy, names the new claim. The entity path
    /// reads claim histories through the claim-history read, so the counter that
    /// fails it says the failure happened.
    #[tokio::test]
    async fn an_entity_history_read_that_fails_once_keeps_the_held_version_for_the_next_answer() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let counter = Arc::new(AtomicUsize::new(0));
        let (healthy, blind) = healthy_and_failing_history_read(counter.clone());
        ensure(&healthy, "person:homer").await;
        make_bot(&healthy, "otto").await;
        make_bot(&healthy, "gamma").await;
        capture_ok(&healthy, capture_args("person:homer", "likes donuts")).await;
        let otto = as_bot(&blind, "otto");
        let other = as_bot(&healthy, "gamma");

        let mut served = answered(serde_json::json!({
            "objects": [{"id": "person:homer", "name": "Homer"}],
        }));
        blind
            .add_held_changed(&mut served, Some(&otto), "unknown", false)
            .await;

        let added = capture_ok(
            &healthy,
            CaptureArgs {
                sid: Some(other),
                ..capture_args("person:homer", "likes beer")
            },
        )
        .await;
        let new_claim = address_of(&added);

        counter.store(1, Ordering::SeqCst);
        let mut failed = answered(serde_json::json!({"status": "ok"}));
        blind
            .add_held_changed(&mut failed, Some(&otto), "unknown", false)
            .await;
        assert_eq!(counter.load(Ordering::SeqCst), 0, "the read failed");
        assert!(
            body_in(&failed).get(HELD_CHANGED).is_none(),
            "a failed read tells nothing: {failed:?}"
        );

        let mut next = answered(serde_json::json!({"status": "ok"}));
        blind
            .add_held_changed(&mut next, Some(&otto), "unknown", false)
            .await;
        let told = body_in(&next);
        assert_eq!(told[HELD_CHANGED][0]["handle"], "person:homer", "{told}");
        assert_eq!(
            told[HELD_CHANGED][0]["claims_new"][0], new_claim,
            "the claim is told on the answer after the failed read: {told}"
        );
    }

    #[tokio::test]
    async fn an_unread_entity_history_reports_the_failure_and_retries_the_archive_notice() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let healthy = handler();
        ensure(&healthy, "person:homer").await;
        make_bot(&healthy, "otto").await;
        make_bot(&healthy, "gamma").await;
        capture_ok(&healthy, capture_args("person:homer", "likes donuts")).await;
        let armed = Arc::new(AtomicBool::new(false));
        let failures = Arc::new(AtomicUsize::new(0));
        let flag = armed.clone();
        let count = failures.clone();
        let blind = healthy
            .clone()
            .with_reads(healthy.reads.clone().with_read_fault(move |read| {
                if read == "entity_history" && flag.swap(false, Ordering::SeqCst) {
                    count.fetch_add(1, Ordering::SeqCst);
                    return Err(jojobot_domain::memory::MemoryError::Store(
                        "entity history unavailable".into(),
                    ));
                }
                Ok(())
            }));
        let otto = as_bot(&blind, "otto");
        let other = as_bot(&healthy, "gamma");
        let mut served =
            answered(serde_json::json!({"objects": [{"id": "person:homer", "name": "Homer"}]}));
        blind
            .add_held_changed(&mut served, Some(&otto), "unknown", false)
            .await;
        healthy
            .writes
            .archive_entity(&EntityId("person:homer".into()), "duplicate", Some(&other))
            .await
            .unwrap();
        armed.store(true, Ordering::SeqCst);
        let mut failed = answered(serde_json::json!({"status": "ok"}));
        blind
            .add_held_changed(&mut failed, Some(&otto), "unknown", false)
            .await;
        assert_eq!(failures.load(Ordering::SeqCst), 1);
        assert_eq!(
            body_in(&failed)["held_changed"][0]["handle"],
            "person:homer"
        );
        assert_eq!(body_in(&failed)["held_changed"][0]["read"], false);
        let mut next = answered(serde_json::json!({"status": "ok"}));
        blind
            .add_held_changed(&mut next, Some(&otto), "unknown", false)
            .await;
        assert_eq!(body_in(&next)["held_changed"][0]["handle"], "person:homer");
        assert_eq!(body_in(&next)["held_changed"][0]["archived"], true);
    }

    /// **A list that a read rendered before another session's write is not held at
    /// the version that write made.** The list's own progress and the state of the
    /// work an entry links both moved; the second read has to carry them.
    #[tokio::test]
    async fn a_list_read_is_not_held_at_a_newer_version_than_its_blocks() {
        use rmcp::handler::server::wrapper::Parameters;

        let jojobot = handler();
        let reader = crate::mailboxes::testing::owning(&jojobot, "gamma").await;
        let writer = crate::mailboxes::testing::owning(&jojobot, "delta").await;
        ensure(&jojobot, "work:alpha").await;
        ensure(&jojobot, "work:beta").await;
        jojobot
            .writes
            .add_entity(NewEntity {
                parent: Some(EntityId::person("work:alpha")),
                ..NewEntity::new(EntityId::person("list:errands"), "Errands", "fixture")
            })
            .await
            .expect("the list is created")
            .written()
            .expect("nothing blocks it");
        capture_ok(
            &jojobot,
            CaptureArgs {
                shape: Some("about".into()),
                object: Some("work:beta".into()),
                ..capture_args("list:errands", "finish beta")
            },
        )
        .await;
        let read = |sid: String| RecallArgs {
            sid: Some(sid),
            subject: Some("list:errands".into()),
            ..Default::default()
        };

        let first = jojobot
            .recall(Parameters(read(reader.clone())))
            .await
            .expect("the first recall answers");
        let list = |answer: &Value| answer["objects"][0].clone();
        assert_eq!(list(&first.candidates())["progress"]["done"], 0);
        assert_eq!(list(&first.candidates())["progress"]["of"], 1);
        assert_ne!(
            list(&first.candidates())["entries"][0]["linked"]["status"],
            "done",
            "the linked work is open as rendered"
        );

        capture_ok(
            &jojobot,
            CaptureArgs {
                sid: Some(writer),
                sets: Some([("status".to_string(), "done".to_string())].into()),
                ..capture_args("work:beta", "is finished")
            },
        )
        .await;

        let first = jojobot
            .answer_call(first, &jojobot.call_context(Some(&reader), "recall", false))
            .await;
        assert_eq!(list(&body_in(&first))["progress"]["done"], 0);

        let second = jojobot
            .recall(Parameters(read(reader.clone())))
            .await
            .expect("the second recall answers");
        let second = jojobot
            .answer_call(
                second,
                &jojobot.call_context(Some(&reader), "recall", false),
            )
            .await;
        assert_eq!(list(&body_in(&second))["progress"]["done"], 1, "{second:?}");
        assert_eq!(
            list(&body_in(&second))["entries"][0]["linked"]["status"],
            "done",
            "the entry carries the work as it stands now"
        );
    }

    /// **A list nobody wrote to is held**: the guard compares the blocks the answer
    /// carries with the ones it reads again, and when nothing moved they are the
    /// same, so the second read is collapsed. A guard that never agreed with the
    /// render would leave every list unheld, and no case above would notice.
    #[tokio::test]
    async fn a_list_read_twice_with_no_write_between_is_held() {
        use rmcp::handler::server::wrapper::Parameters;
        let jojobot = handler();
        let reader = crate::mailboxes::testing::owning(&jojobot, "gamma").await;
        errands_over(&jojobot, &["work:beta"], false).await;
        let read = || RecallArgs {
            sid: Some(reader.clone()),
            subject: Some("list:errands".into()),
            ..Default::default()
        };
        let first = jojobot
            .recall(Parameters(read()))
            .await
            .expect("the first recall answers");
        let first = jojobot
            .answer_call(first, &jojobot.call_context(Some(&reader), "recall", false))
            .await;
        assert!(body_in(&first)["held_collapsed"].is_null(), "{first:?}");
        let second = jojobot
            .recall(Parameters(read()))
            .await
            .expect("the second recall answers");
        let second = jojobot
            .answer_call(
                second,
                &jojobot.call_context(Some(&reader), "recall", false),
            )
            .await;
        assert_eq!(body_in(&second)["held_collapsed"]["count"], 1, "{second:?}");
    }

    /// **A list over the work its entries link, and the writes another session
    /// makes to that work between a read's render and its held pass.** `works`
    /// are linked in order, each as an entry; `leave` makes a done tick take an
    /// entry out of the open view, which still counts it in `progress`. Returns
    /// each entry's address and the first reader's session.
    async fn errands_over(jojobot: &Jojobot, works: &[&str], leave: bool) -> Vec<String> {
        ensure(jojobot, "work:alpha").await;
        jojobot
            .writes
            .add_entity(NewEntity {
                parent: Some(EntityId::person("work:alpha")),
                ..NewEntity::new(EntityId::person("list:errands"), "Errands", "fixture")
            })
            .await
            .expect("the list is created")
            .written()
            .expect("nothing blocks it");
        if leave {
            capture_ok(
                jojobot,
                CaptureArgs {
                    sets: Some([("tick".to_string(), "leave".to_string())].into()),
                    ..capture_args("list:errands", "done entries leave the view")
                },
            )
            .await;
        }
        let mut addresses = Vec::new();
        for work in works {
            ensure(jojobot, work).await;
            let entry = capture_ok(
                jojobot,
                CaptureArgs {
                    shape: Some("about".into()),
                    object: Some((*work).into()),
                    ..capture_args("list:errands", "finish it")
                },
            )
            .await;
            addresses.push(address_of(&entry));
        }
        addresses
    }

    /// **Render a read of the list for `reader`, let `write` happen, then run the
    /// held pass on the first answer and read again**: the two answers.
    async fn list_read_around(
        jojobot: &Jojobot,
        reader: &str,
        write: impl std::future::Future<Output = ()>,
    ) -> (Value, Value) {
        use rmcp::handler::server::wrapper::Parameters;
        let read = || RecallArgs {
            sid: Some(reader.to_string()),
            subject: Some("list:errands".into()),
            ..Default::default()
        };
        let first = jojobot
            .recall(Parameters(read()))
            .await
            .expect("the first recall answers");
        let rendered = first.candidates()["objects"][0].clone();
        write.await;

        let _ = jojobot
            .answer_call(first, &jojobot.call_context(Some(reader), "recall", false))
            .await;
        let second = jojobot
            .recall(Parameters(read()))
            .await
            .expect("the second recall answers");
        let second = jojobot
            .answer_call(second, &jojobot.call_context(Some(reader), "recall", false))
            .await;
        (rendered, body_in(&second)["objects"][0].clone())
    }

    /// **An entry's own work moves and the list's progress does not**: the work
    /// goes from one open status to another. The second read has to carry the
    /// entry's new state, so the entry is compared as well as the count.
    #[tokio::test]
    async fn a_list_read_is_not_held_past_a_move_of_the_work_an_entry_links() {
        let jojobot = handler();
        let reader = crate::mailboxes::testing::owning(&jojobot, "gamma").await;
        let writer = crate::mailboxes::testing::owning(&jojobot, "delta").await;
        errands_over(&jojobot, &["work:beta"], false).await;
        let (rendered, after) = list_read_around(&jojobot, &reader, async {
            capture_ok(
                &jojobot,
                CaptureArgs {
                    sid: Some(writer.clone()),
                    sets: Some([("status".to_string(), "now".to_string())].into()),
                    ..capture_args("work:beta", "is started")
                },
            )
            .await;
        })
        .await;
        assert_ne!(rendered["entries"][0]["linked"]["status"], "now");
        assert_eq!(
            after["progress"], rendered["progress"],
            "the count did not move"
        );
        assert_eq!(after["entries"][0]["linked"]["status"], "now", "{after}");
    }

    /// **A list's progress moves while every entry in view stands**: the entry for
    /// the finished work left the open view when it was ticked, and the count still
    /// holds it. The second read has to carry the new count, so the count is
    /// compared as well as the entries.
    #[tokio::test]
    async fn a_list_read_is_not_held_past_a_move_of_work_no_entry_in_view_shows() {
        use crate::memory::capture::TickArg;
        let jojobot = handler();
        let reader = crate::mailboxes::testing::owning(&jojobot, "gamma").await;
        let writer = crate::mailboxes::testing::owning(&jojobot, "delta").await;
        let entries = errands_over(&jojobot, &["work:beta", "work:sigma"], true).await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                tick: Some(TickArg {
                    entry: entries[0].clone(),
                    act: "done".into(),
                }),
                ..capture_args("list:errands", "ticked it")
            },
        )
        .await;
        let (rendered, after) = list_read_around(&jojobot, &reader, async {
            capture_ok(
                &jojobot,
                CaptureArgs {
                    sid: Some(writer.clone()),
                    sets: Some([("status".to_string(), "done".to_string())].into()),
                    ..capture_args("work:beta", "is finished")
                },
            )
            .await;
        })
        .await;
        assert_eq!(rendered["progress"]["done"], 0, "{rendered}");
        assert_eq!(
            rendered["entries"].as_array().map(|all| all
                .iter()
                .filter(|entry| entry["link"]["object"] == "work:beta")
                .count()),
            Some(0),
            "the ticked entry left the view: {rendered}"
        );
        assert_eq!(after["progress"]["done"], 1, "{after}");
    }

    /// Dispatch marks do not reach a strict write receipt.
    #[tokio::test]
    async fn a_strict_write_receipt_carries_no_collapse_mark() {
        let jojobot = handler();
        let answer = Answer::new(
            serde_json::json!({"id": "person:homer", "status": "ok"}),
            Vec::new(),
        );
        let answer = search_answer(mark_read_revisions(
            answer,
            [("person:homer".to_string(), 7)].into(),
        ));
        let marks = &answer.meta.as_ref().expect("the seeded marks").0;
        assert_eq!(marks.len(), 2);
        assert!(marks.keys().all(|key| key.starts_with("jojobot/")));
        let receipt = crate::settings::CALL_BUDGET
            .scope(
                crate::settings::TokenSaving::on(),
                jojobot.finish_answer(answer, &jojobot.call_context(None, "capture", false)),
            )
            .await;
        let CallToolResponse::Complete(result) = &receipt else {
            panic!("a completed call");
        };
        assert_eq!(
            body_in(&receipt),
            serde_json::json!({"id": "person:homer", "status":"ok"}),
            "the strict budget preserves the core"
        );
        assert!(
            result
                .meta
                .as_ref()
                .is_none_or(|meta| !meta.0.keys().any(|key| key.starts_with("jojobot/"))),
            "no jojobot mark is left on the answer: {:?}",
            result.meta
        );
    }

    fn answered(body: Value) -> CallToolResponse {
        CallToolResult::success(vec![ContentBlock::text(body.to_string())]).into()
    }

    fn body_in(answered: &CallToolResponse) -> Value {
        let CallToolResponse::Complete(result) = answered else {
            panic!("a completed call");
        };
        serde_json::from_str(&result.content[0].as_text().expect("text").text)
            .expect("the answer is JSON")
    }

    /// **A held message another run took delivery of, read while the store
    /// cannot answer, is told on a later answer.** `arm` makes the one read the
    /// case names fail once. The answer that meets the failure says nothing and
    /// the held state stays `new`; the next answer, with the store healthy, names
    /// the state `read`. The board says the failure was spent, so the case cannot
    /// pass on a read that never failed.
    async fn a_failed_message_read_is_told_after_it_recovers(
        arm: impl Fn(&crate::mailboxes::testing::MailFaults),
    ) {
        use crate::mailboxes::testing::{counting_handler, owning, send};
        let (jojobot, board) = counting_handler();
        let otto = owning(&jojobot, "otto").await;
        owning(&jojobot, "gamma").await;
        let sent = send(&jojobot, "otto", "gamma", "an errand").await;
        let id = sent["id"].as_str().expect("an id").to_string();

        let mut served = answered(serde_json::json!({
            "messages": [{"id": id, "mailbox": "otto", "state": "new"}],
        }));
        jojobot
            .add_held_changed(&mut served, Some(&otto), "unknown", false)
            .await;

        let other = crate::harness::as_bot(&jojobot, "otto");
        jojobot
            .read_mailbox(rmcp::handler::server::wrapper::Parameters(
                crate::mailboxes::ReadMailboxArgs {
                    counts_only: None,
                    new_only: None,
                    sid: Some(other),
                },
            ))
            .await
            .expect("the other run takes delivery");

        arm(&board);
        assert!(board.failure_pending(), "the failure is armed");
        let mut failed = answered(serde_json::json!({"status": "ok"}));
        jojobot
            .add_held_changed(&mut failed, Some(&otto), "unknown", false)
            .await;
        assert!(!board.failure_pending(), "the read failed");
        assert!(
            body_in(&failed).get(HELD_CHANGED).is_none(),
            "a failed read tells nothing: {failed:?}"
        );

        let mut next = answered(serde_json::json!({"status": "ok"}));
        jojobot
            .add_held_changed(&mut next, Some(&otto), "unknown", false)
            .await;
        let told = body_in(&next);
        assert_eq!(told[HELD_CHANGED][0]["message"], id, "{told}");
        assert_eq!(told[HELD_CHANGED][0]["state"], "read", "{told}");
    }

    /// The read of the held message's history fails.
    #[tokio::test]
    async fn a_message_history_read_that_fails_once_keeps_the_held_version_for_the_next_answer() {
        a_failed_message_read_is_told_after_it_recovers(|board| board.fail_after_reads(2)).await;
    }

    /// The read of the held messages by id fails.
    #[tokio::test]
    async fn a_read_of_held_messages_that_fails_once_keeps_their_versions_for_the_next_answer() {
        a_failed_message_read_is_told_after_it_recovers(|board| board.fail_after_reads(1)).await;
    }

    fn event(ordinal: usize, kind: MessageEventKind, by: &str) -> MessageEvent {
        MessageEvent {
            ordinal,
            kind,
            at: Timestamp::UNIX_EPOCH,
            by_session: Some(by.to_string()),
            by_box: None,
            prior_state: jojobot_domain::mailbox::MessageState::New,
            notes: None,
            reason: None,
        }
    }

    /// **News is any write after the held version by another session, not only
    /// the last one.** The paired negatives are the same writes made by the
    /// session alone, and no writes at all.
    #[test]
    fn another_wrote_asks_about_every_write_since_and_not_the_last() {
        assert!(another_wrote([Some("bart"), Some("homer")], "homer"));
        assert!(another_wrote(
            [Some("homer"), Some("bart"), Some("homer")],
            "homer"
        ));
        assert!(!another_wrote([Some("homer"), Some("homer")], "homer"));
        assert!(!another_wrote([], "homer"));
        // A write no run was known for is not the session's own.
        assert!(another_wrote([None], "homer"));
    }

    /// **The writes since a message's held state are the events after the one
    /// that made it.** A message held as `new` has made none, so every event is
    /// since; held as `read`, those after delivery; held as `processed`, those
    /// after the last retirement.
    #[test]
    fn the_events_of_a_message_since_its_held_state_follow_the_event_that_made_it() {
        let events = [
            event(1, MessageEventKind::Read, "bart"),
            event(2, MessageEventKind::Processed, "homer"),
            event(3, MessageEventKind::Processed, "lisa"),
        ];
        let ordinals = |held: &str| -> Vec<usize> {
            events_after(&events, held)
                .iter()
                .map(|e| e.ordinal)
                .collect()
        };
        assert_eq!(ordinals("new"), [1, 2, 3]);
        assert_eq!(ordinals("read"), [2, 3]);
        assert_eq!(ordinals("processed"), Vec::<usize>::new());
    }

    /// **A claim notice stands beside the entity's unless that notice lists the
    /// claim.** The entity's lists the claims written since its own held
    /// version; an older edit is not among them and must be told on its own. The
    /// paired negative is the claim it does list, which is not told twice.
    #[test]
    fn a_claim_notice_is_dropped_only_when_the_entity_notice_lists_that_claim() {
        let entity = (
            Held::Entity("person:homer".into()),
            serde_json::json!({
                "handle": "person:homer",
                "claims_new": ["person:homer#f1"],
                "claims_edited": ["person:homer#f3"],
            }),
        );
        let claim = |address: &str| {
            (
                Held::Claim(address.into()),
                serde_json::json!({"address": address, "claim": "edited"}),
            )
        };
        let new = claim("person:homer#f1");
        let older = claim("person:homer#f2");
        let edited = claim("person:homer#f3");
        // Each key lists one claim: dropping either list from the reading keeps a
        // notice that the entity's own notice already carries.
        let sent = notices_to_send(&[entity.clone(), new, older.clone(), edited]);
        assert_eq!(sent, vec![entity.1, older.1]);
    }
}
