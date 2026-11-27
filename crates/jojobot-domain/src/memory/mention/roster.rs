//! **The roster a text-taking write resolves against.**

use super::{Attempt, handle_at, named};
use crate::memory::{Entity, EntityId};

#[cfg(test)]
mod address_tests;

#[cfg(any(test, feature = "testing"))]
#[path = "roster/reference_tests.rs"]
mod reference;
#[cfg(any(test, feature = "testing"))]
pub use reference::{render_roster, roster_for_whole};

/// **Where a write reads the names its text mentions**: a store, or the claims State.
/// One step resolves a write's words whichever it reads (rule 498).
#[async_trait::async_trait]
pub trait NameSource: Sync {
    /// The things the wanted marks and handles name.
    async fn names(
        &self,
        wanted: &crate::memory::Wanted,
    ) -> Result<Option<crate::memory::Names>, crate::memory::MemoryError>;

    /// **The kinds this source's store declares**, the set a mention's handle is read
    /// against.
    async fn kind_set(&self) -> Result<crate::memory::kinds::KindSet, crate::memory::MemoryError>;

    /// The declarations that say which keys hold an expression.
    async fn declared_types(
        &self,
    ) -> Result<Vec<crate::memory::types::DeclaredType>, crate::memory::MemoryError>;

    /// **Every wording of one claim, as stored**: the marks a mention is kept as are not
    /// rendered, so an edit of the words a reader is served can be made over them.
    async fn stored_chain(
        &self,
        address: &crate::memory::FactAddress,
    ) -> Result<Vec<crate::memory::ClaimWrite>, crate::memory::MemoryError>;
}

#[async_trait::async_trait]
impl<'a> NameSource for dyn crate::memory::Memory + 'a {
    async fn names(
        &self,
        wanted: &crate::memory::Wanted,
    ) -> Result<Option<crate::memory::Names>, crate::memory::MemoryError> {
        crate::memory::Memory::names(self, wanted).await
    }

    async fn kind_set(&self) -> Result<crate::memory::kinds::KindSet, crate::memory::MemoryError> {
        Ok(crate::memory::kinds::KindSet::new(
            crate::memory::Memory::declared_kinds(self).await?,
        ))
    }

    async fn declared_types(
        &self,
    ) -> Result<Vec<crate::memory::types::DeclaredType>, crate::memory::MemoryError> {
        crate::memory::Memory::declared_types(self).await
    }

    async fn stored_chain(
        &self,
        address: &crate::memory::FactAddress,
    ) -> Result<Vec<crate::memory::ClaimWrite>, crate::memory::MemoryError> {
        crate::memory::Memory::claim_history(self, address).await
    }
}

#[async_trait::async_trait]
impl NameSource for crate::log::claims::Reads {
    async fn names(
        &self,
        wanted: &crate::memory::Wanted,
    ) -> Result<Option<crate::memory::Names>, crate::memory::MemoryError> {
        crate::log::claims::Reads::names(self, wanted).await
    }

    async fn kind_set(&self) -> Result<crate::memory::kinds::KindSet, crate::memory::MemoryError> {
        crate::log::claims::Reads::kind_set(self).await
    }

    async fn declared_types(
        &self,
    ) -> Result<Vec<crate::memory::types::DeclaredType>, crate::memory::MemoryError> {
        crate::log::claims::Reads::declared_types(self).await
    }

    async fn stored_chain(
        &self,
        address: &crate::memory::FactAddress,
    ) -> Result<Vec<crate::memory::ClaimWrite>, crate::memory::MemoryError> {
        crate::log::claims::Reads::stored_claim_chain(self, address).await
    }
}

/// **The numbered segments after a slug, and where they end.** A numbered
/// member's address ends in a slash and its number (`recall` takes
/// `<collection>/<N>` as a subject), and a member that numbers its own members
/// makes a chain, `<collection>/<N>/<M>`. The slug ends at the first slash, so
/// without this the collection was linked and `/N` stayed behind as words: a link
/// to the wrong thing that reads as the right one.
///
/// **A number is read only when its digits end the segment**: letters or a hyphen
/// after them make `/2abc` the words that follow the collection, never member 2.
/// The chain stops at the first segment that is no number, and what it read
/// before stays, so a whole chain is one address and is never cut at its first
/// number.
pub(super) fn number_chain(text: &str, after: usize) -> (String, usize) {
    let bytes = text.as_bytes();
    let (mut numbers, mut end) = (String::new(), after);
    while bytes.get(end) == Some(&b'/') {
        let digits = super::run_of(text, end + 1, |b| b.is_ascii_digit());
        let stop = end + 1 + digits.len();
        if digits.is_empty() || bytes.get(stop).is_some_and(|b| super::is_slug_byte(*b)) {
            break;
        }
        numbers.push_str(&text[end..stop]);
        end = stop;
    }
    (numbers, end)
}

/// **The member addresses a saved expression names as values**, each written as
/// a mention, for [`roster_for`] to enter in the roster: the one function that
/// builds it reads `@` mentions, and a `where` writes its handles bare. An
/// expression that does not read names none; the parser says why where it is
/// parsed.
pub fn expression_member_mentions(text: &str) -> Vec<String> {
    let Ok(values) = crate::memory::filter::expression::saved_value_words(text) else {
        return Vec::new();
    };
    values
        .iter()
        .map(|value| value.text.trim())
        .filter(|word| {
            crate::memory::numbered::numbered_handle(&EntityId(word.to_string())).is_some()
        })
        .map(|word| format!("@{word}"))
        .collect()
}

impl super::Mentioning {
    pub(super) async fn bind_where(
        &self,
        fields: &mut std::collections::BTreeMap<String, String>,
        known: &[Entity],
        owner: &EntityId,
    ) -> Result<(), crate::memory::MemoryError> {
        bind_where_in(&*self.beneath, fields, known, owner).await
    }
}

/// **[`bind_expression_fields`](super::bind_expression_fields) over a roster
/// that holds the member addresses the expressions name**, so a saved `where`
/// binds a member by its number as it binds a thing by its handle.
pub(super) async fn bind_where_in<S: NameSource + ?Sized>(
    source: &S,
    fields: &mut std::collections::BTreeMap<String, String>,
    known: &[Entity],
    owner: &EntityId,
) -> Result<(), crate::memory::MemoryError> {
    let declared = source.declared_types().await?;
    let mentions: Vec<String> = fields
        .iter()
        .filter(|(key, _)| super::holds_an_expression(key, &declared))
        .flat_map(|(_, value)| expression_member_mentions(value))
        .collect();
    let kinds = source.kind_set().await?;
    let mut roster = Roster {
        known: known.to_vec(),
        offers: Offers::new(),
        kinds,
    };
    // **The handles a saved expression writes bare**, which no text names: the roster
    // a write started from holds what its words name, so the expressions' own are
    // asked for here.
    let mut wanted = crate::memory::Wanted::default();
    for (key, value) in fields.iter() {
        if super::holds_an_expression(key, &declared) {
            wanted.extend(wanted_in_expression(&roster.kinds, value));
        }
    }
    if !wanted.is_empty() {
        for entity in known_of(source.names(&wanted).await?)? {
            if !roster.known.iter().any(|held| held.id == entity.id) {
                roster.known.push(entity);
            }
        }
    }
    if !mentions.is_empty() {
        let texts: Vec<&str> = mentions.iter().map(String::as_str).collect();
        let named = roster_from(source, &texts, crate::memory::Wanted::default()).await?;
        roster.known.extend(named.known);
        roster.offers = named.offers;
    }
    super::bind_expression_fields(fields, &declared, &roster, owner)
}

/// **A saved expression with each member's address in a value written as the
/// handle of the member**, for a reader that compares a value with what a field
/// serves, which is the handle. An address the roster does not hold is left as
/// written, and compares with nothing.
pub fn members_named(text: &str, known: &[Entity]) -> String {
    let Ok(values) = crate::memory::filter::expression::saved_value_words(text) else {
        return text.to_string();
    };
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut cut) = (String::new(), 0);
    for value in values {
        let address = EntityId(value.text.trim().to_string());
        let member = known
            .iter()
            .find(|e| e.id == address)
            .and_then(|held| held.badge.as_deref())
            .and_then(|badge| {
                known
                    .iter()
                    .find(|e| !is_synthetic(&e.id) && e.badge.as_deref() == Some(badge))
            });
        let Some(member) = member else { continue };
        out.extend(&chars[cut..value.start]);
        out.push_str(member.id.as_str());
        cut = value.end;
    }
    out.extend(&chars[cut..]);
    out
}

/// **The roster, with each numbered address the texts write answering to the
/// member that holds the number.** The member is entered under the address, as
/// the entity it is, so the one resolver that turns a handle into a badge links
/// it with no second path (rule 498). A collection that numbers also enters
/// under [`numbering_marker`], which is what lets a text read `/N` after it as an
/// address: a number nobody holds then names nothing and the write is refused as
/// any handle naming nothing is. After a collection that numbers nothing, `/N` is
/// words and the mention ends at the slash.
///
/// **This is the one function that builds the roster a text-taking write
/// resolves against**, for every store and every caller: the claim, the message,
/// the run's focus and beats, a document's sections. A write that resolves or
/// screens text over a plain list of entities finds no member for a numbered
/// address, so none builds its own.
pub async fn roster_for(
    memory: &dyn crate::memory::Memory,
    texts: &[&str],
) -> Result<Roster, crate::memory::MemoryError> {
    roster_for_wanted(memory, texts, crate::memory::Wanted::default()).await
}

/// **[`roster_for`], also asking for what `extra` names**, which is what a saved
/// expression's field values hold beyond the texts: bare handles and marks.
///
/// One read of State names, including the suggestions a miss needs.
pub async fn roster_for_wanted(
    memory: &dyn crate::memory::Memory,
    texts: &[&str],
    extra: crate::memory::Wanted,
) -> Result<Roster, crate::memory::MemoryError> {
    roster_from(memory, texts, extra).await
}

/// **[`roster_for_wanted`] over any source of names**: the one read a write's roster is
/// made by, whether it reads a store or the claims State.
pub async fn roster_from<S: NameSource + ?Sized>(
    source: &S,
    texts: &[&str],
    extra: crate::memory::Wanted,
) -> Result<Roster, crate::memory::MemoryError> {
    let kinds = source.kind_set().await?;
    let mut wanted = wanted_by(&kinds, texts);
    wanted.extend(extra);
    if wanted.is_empty() {
        return Ok(Roster {
            kinds,
            ..Roster::default()
        });
    }
    roster_of(kinds, source.names(&wanted).await?)
}

/// **[`roster_for`] over the claims State**, for a verb that reads through the handle.
pub async fn roster_for_reads(
    reads: &crate::log::claims::Reads,
    texts: &[&str],
) -> Result<Roster, crate::memory::MemoryError> {
    roster_from(reads, texts, crate::memory::Wanted::default()).await
}

/// The one place a read of names becomes a roster.
fn roster_of(
    kinds: crate::memory::kinds::KindSet,
    names: Option<crate::memory::Names>,
) -> Result<Roster, crate::memory::MemoryError> {
    let names = names.ok_or_else(|| {
        crate::memory::MemoryError::Store("the State cannot resolve these mentions".into())
    })?;
    let mut known = names.known;
    known.extend(names.members);
    Ok(Roster {
        known,
        offers: names.offers,
        kinds,
    })
}

/// **What these texts name, for a read**: the entities the stored marks they hold read
/// as, and the entities their handles wear. No stored rows are read.
pub async fn known_among(
    memory: &dyn crate::memory::Memory,
    texts: &[&str],
) -> Result<Vec<Entity>, crate::memory::MemoryError> {
    known_from(memory, texts).await
}

/// **[`known_among`] over any source of names.**
pub async fn known_from<S: NameSource + ?Sized>(
    source: &S,
    texts: &[&str],
) -> Result<Vec<Entity>, crate::memory::MemoryError> {
    let kinds = source.kind_set().await?;
    let wanted = wanted_by(&kinds, texts);
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    known_of(source.names(&wanted).await?)
}

/// [`known_among`] for what is already gathered.
pub async fn known_wanted(
    memory: &dyn crate::memory::Memory,
    wanted: crate::memory::Wanted,
) -> Result<Vec<Entity>, crate::memory::MemoryError> {
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    known_of(memory.names(&wanted).await?)
}

/// **[`known_among`] over the claims State**, for a caller that reads through the handle.
pub async fn known_among_reads(
    reads: &crate::log::claims::Reads,
    texts: &[&str],
) -> Result<Vec<Entity>, crate::memory::MemoryError> {
    known_from(reads, texts).await
}

fn known_of(
    names: Option<crate::memory::Names>,
) -> Result<Vec<Entity>, crate::memory::MemoryError> {
    match names {
        // **No synthetic member rides along**: a render reads a collection's numbering
        // from its marker, which `known` holds, and a typed address in stored text is
        // marked as the whole listing marks it, whether or not a member holds the number.
        Some(names) => Ok(names.known),
        None => Err(crate::memory::MemoryError::Store(
            "the State cannot resolve these mentions".into(),
        )),
    }
}

/// **Names a layer carries beside its texts** (a message's sender, a run's bot): each is
/// a stored badge or a plain handle, so each is asked for as both.
pub fn wanted_names(names: &[&str]) -> crate::memory::Wanted {
    let mut wanted = crate::memory::Wanted::default();
    for name in names {
        wanted.badges.insert((*name).to_string());
        let id = EntityId((*name).to_string());
        if id.kind().is_some() {
            wanted.handles.insert(id);
        }
    }
    wanted
}

/// [`known_among`], and the entities these names read as.
pub async fn known_among_with<S: NameSource + ?Sized>(
    source: &S,
    texts: &[&str],
    names: &[&str],
) -> Result<Vec<Entity>, crate::memory::MemoryError> {
    let kinds = source.kind_set().await?;
    let mut wanted = wanted_by(&kinds, texts);
    wanted.extend(wanted_names(names));
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    known_of(source.names(&wanted).await?)
}

/// [`roster_for`], and the entities these names resolve to.
pub async fn roster_for_with<S: NameSource + ?Sized>(
    source: &S,
    texts: &[&str],
    names: &[&str],
) -> Result<Roster, crate::memory::MemoryError> {
    let mut roster = roster_from(source, texts, wanted_names(names)).await?;
    // **A name a rename retired still keys the thing that wore it.** The roster of a text keeps
    // a typed former handle as the words it was, so the name answers with no row of its own;
    // a name asked for as a key (a session's bot, a mail sender) answers with a forwarding row
    // that wears the survivor's badge, which is the key the runs of the thing are stored under.
    for name in names {
        if roster.known.iter().any(|entity| entity.id.0 == *name) {
            continue;
        }
        let id = EntityId((*name).to_string());
        if id.kind().is_none() {
            continue;
        }
        let asked = crate::memory::Wanted {
            handles: [id.clone()].into(),
            ..Default::default()
        };
        let Some(answered) = source.names(&asked).await? else {
            continue;
        };
        if !answered.missed.is_empty() {
            continue;
        }
        if let Some(survivor) = answered.known.into_iter().find(|entity| entity.id != id) {
            roster.known.push(Entity {
                id,
                merged_into: Some(survivor.id.clone()),
                ..survivor
            });
        }
    }
    Ok(roster)
}

/// **Each adjacent pair of texts, joined the way a claim's content and details are.**
/// A claim's words are read as one text, so what is code, and a handle outside it, can
/// differ from either read alone. Every walk that gathers names from texts reads these
/// pairs too, so what a gather asks for and what a fallback finds are the same names;
/// a name only one reading finds is asked for and harms none.
fn joined_pairs(texts: &[&str]) -> Vec<String> {
    texts
        .windows(2)
        .filter_map(|pair| super::words_joined(pair[0], Some(pair[1])))
        .collect()
}

/// **What a set of texts holds**: the badge of every stored mark, read wherever it sits
/// (the mark is jojobot's own), and every handle written outside code, typed after an
/// at sign, a numbered address included.
pub fn wanted_by(kinds: &crate::memory::kinds::KindSet, texts: &[&str]) -> crate::memory::Wanted {
    let mut wanted = crate::memory::Wanted::default();
    let joined = joined_pairs(texts);
    for text in texts
        .iter()
        .copied()
        .chain(joined.iter().map(String::as_str))
    {
        for (at, _) in text.match_indices('@') {
            if text[at..].starts_with(super::MARK) {
                let badge = super::run_of(text, at + super::MARK.len(), super::is_badge_byte);
                if !badge.is_empty() {
                    wanted.badges.insert(badge.to_string());
                }
            }
        }
        for handle in named(kinds, text) {
            // A slash and digits that are no whole number (a leading zero, a number too
            // long to count) end the mention at the slash, so the render reads the
            // collection before it: that is asked for too.
            if crate::memory::numbered::numbered_handle(&handle).is_none()
                && let Some((collection, _)) = handle.as_str().rsplit_once('/')
            {
                wanted.handles.insert(EntityId(collection.to_string()));
            }
            wanted.handles.insert(handle);
        }
    }
    wanted
}

/// **What a saved expression's value holds**: its stored marks, and each value word a
/// handle shape, written bare. A write binds the second, and a read unbinds the first.
pub fn wanted_in_expression(
    kinds: &crate::memory::kinds::KindSet,
    text: &str,
) -> crate::memory::Wanted {
    let mut wanted = wanted_by(kinds, &[text]);
    if let Ok(values) = crate::memory::filter::expression::saved_value_words(text) {
        for value in values {
            let word = EntityId(value.text.trim().to_string());
            if word.kind().is_some() {
                wanted.handles.insert(word);
            }
        }
    }
    wanted
}

/// **The suggestions of each missed numbered address**, as the matches the
/// domain's one answer ([`crate::memory::numbered::nearest_numbers`]) gives.
pub type Offers = Vec<(EntityId, Vec<crate::memory::guard::EntityMatch>)>;

/// **What exists, and what a miss offers.** It reads as the list of entities.
#[derive(Debug, Default)]
pub struct Roster {
    pub known: Vec<Entity>,
    pub offers: Offers,
    /// **The kinds of the store the roster was read from**: what an `@kind:slug`
    /// is read against, so a mention of a kind that store lacks is words.
    pub kinds: crate::memory::kinds::KindSet,
}

#[cfg(test)]
impl<const N: usize> From<[Entity; N]> for Roster {
    fn from(known: [Entity; N]) -> Self {
        Roster {
            known: known.into(),
            offers: Offers::new(),
            kinds: crate::memory::kinds::KindSet::shipped(),
        }
    }
}

impl std::ops::Deref for Roster {
    type Target = Vec<Entity>;
    fn deref(&self) -> &Vec<Entity> {
        &self.known
    }
}

impl std::ops::DerefMut for Roster {
    fn deref_mut(&mut self) -> &mut Vec<Entity> {
        &mut self.known
    }
}

/// Whether an id is one this module entered in the roster beside the real
/// things: a collection's numbering marker or a member's numbered address.
fn is_synthetic(id: &EntityId) -> bool {
    id.as_str().ends_with("/#") || crate::memory::numbered::numbered_handle(id).is_some()
}

/// The id a collection that numbers its members enters the roster under, beside
/// its members. It holds no badge, so it links nothing.
fn numbering_marker(collection: &EntityId) -> EntityId {
    EntityId(format!("{collection}/#"))
}

/// Whether `/N` after `collection` is a member address where `holds` answers for
/// the roster: it holds the member, or says the collection numbers.
fn numbers(address: &EntityId, collection: &EntityId, holds: &dyn Fn(&EntityId) -> bool) -> bool {
    holds(address) || holds(&numbering_marker(collection))
}

/// [`handle_at`], reading `/N` as a member address only where `holds` says the
/// collection numbers. A page holds no roster and asks with `|_| true`: a whole
/// number is then an address it links to the collection, and digits that are no
/// number still end the mention at the slash. Anywhere else the mention ends at the slash and `/N`
/// stays words, as before numbered addresses existed.
pub(super) fn mention_among(
    kinds: &crate::memory::kinds::KindSet,
    text: &str,
    at: usize,
    holds: &dyn Fn(&EntityId) -> bool,
) -> Attempt {
    match handle_at(kinds, text, at) {
        Attempt::Mention(handle, end) => {
            // A slash and digits no whole number (a leading zero, a number too
            // long to count) is no address at all: the mention ends at the slash.
            let (collection, address) = match crate::memory::numbered::numbered_handle(&handle) {
                Some((collection, _)) => {
                    let address = numbers(&handle, &collection, holds);
                    (collection, address)
                }
                None => match handle.as_str().rsplit_once('/') {
                    Some((collection, _)) => (EntityId(collection.to_string()), false),
                    None => return Attempt::Mention(handle, end),
                },
            };
            match address {
                true => Attempt::Mention(handle, end),
                false => {
                    let end = end - (handle.as_str().len() - collection.as_str().len());
                    Attempt::Mention(collection, end)
                }
            }
        }
        other => other,
    }
}

/// [`mention_among`] over a roster.
pub(super) fn mention_at(
    kinds: &crate::memory::kinds::KindSet,
    text: &str,
    at: usize,
    known: &[Entity],
) -> Attempt {
    mention_among(kinds, text, at, &|id| known.iter().any(|e| e.id == *id))
}

/// **The entities a claim's served words name**, for a walk over the graph. The
/// graph holds no numbered address and no marker, so `/N` after a handle is words
/// there and the mention is the thing.
pub fn served_names(
    kinds: &crate::memory::kinds::KindSet,
    content: &str,
    details: Option<&str>,
) -> Vec<EntityId> {
    super::named_words(kinds, content, details, &|_| false)
}

/// **The near-miss candidates of a handle that names nothing.** A missing
/// numbered member offers held member addresses; a marker is never offered.
pub(super) fn screened(
    handle: &EntityId,
    known: &[Entity],
    offers: &[(EntityId, Vec<crate::memory::guard::EntityMatch>)],
) -> Vec<crate::memory::guard::EntityMatch> {
    // **A collection that holds no number offers none**, and the ordinary
    // screen answers, as the store's own miss does.
    if let Some((_, offered)) = offers.iter().find(|(address, _)| address == handle) {
        return offered.clone();
    }
    let real: Vec<Entity> = known
        .iter()
        .filter(|e| !e.id.as_str().ends_with("/#"))
        .cloned()
        .collect();
    crate::memory::guard::screen(handle, &[], &real)
}

/// A reason a write carries (`drop_because`), resolved as its content is.
pub(super) fn resolved_reason(
    reason: Option<&str>,
    known: &Roster,
) -> Result<Option<String>, crate::memory::MemoryError> {
    reason
        .map(|reason| super::resolved(&known.kinds, reason, known))
        .transpose()
        .map_err(super::unloaded)
}

impl super::Mentioning {
    /// **Render the reason an archived thing was archived for**, which is free
    /// text a caller wrote and so carries mentions like any other. Reads the
    /// roster only when a reason holds the stored mark.
    pub(super) async fn render_reasons(
        &self,
        entities: &mut [Entity],
    ) -> Result<(), crate::memory::MemoryError> {
        let marked = |e: &Entity| {
            e.archived
                .as_ref()
                .is_some_and(|a| a.reason.contains(super::MARK))
        };
        if entities.iter().any(marked) {
            let reasons: Vec<&str> = entities
                .iter()
                .filter_map(|e| e.archived.as_ref().map(|a| a.reason.as_str()))
                .collect();
            let known = self.known_among(&reasons).await?;
            for entity in entities.iter_mut() {
                super::render_archive_reason(&known.kinds, entity, &known);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Boot;

    fn thing(handle: &str, badge: Option<&str>) -> Entity {
        Entity {
            folded_names: Vec::new(),
            id: EntityId(handle.into()),
            kind: EntityId(handle.into()).kind().expect("a test handle"),
            name: handle.into(),
            aliases: Vec::new(),
            source: "the roster".into(),
            crm: None,
            parent: None,
            boot: Boot::OnDemand,
            merged_into: None,
            badge: badge.map(str::to_string),
            archived: None,
        }
    }

    /// **A number nobody holds renders as unresolved only where the roster says
    /// its collection numbers**, and the same words after a collection the roster
    /// does not say numbers read as the collection with `/N` as words. Both sides,
    /// so a read over the plain list cannot pass for the one that knows.
    #[test]
    fn an_unheld_number_renders_unresolved_only_after_a_collection_that_numbers() {
        let collection = thing("topic:contract-ordinances-story", Some("k7h2mn"));
        let plain = vec![collection.clone()];
        let mut numbering = plain.clone();
        numbering.push(Entity {
            id: numbering_marker(&collection.id),
            badge: None,
            ..collection
        });
        let kinds = crate::memory::kinds::KindSet::shipped();
        let typed = "see @topic:contract-ordinances-story/999 now";
        assert_eq!(
            crate::memory::mention::rendered(&kinds, typed, &numbering),
            "see @topic:contract-ordinances-story/999 (no such handle) now"
        );
        assert_eq!(
            crate::memory::mention::rendered(&kinds, typed, &plain),
            typed
        );
        // Old stored prose, a badge followed by words that read as a number, serves
        // the same over either roster and is followed to the collection.
        let stored = "see @#k7h2mn/2 now";
        for known in [&plain, &numbering] {
            assert_eq!(
                crate::memory::mention::rendered(&kinds, stored, known),
                "see @topic:contract-ordinances-story/2 now"
            );
        }
    }

    async fn nested_numbering() -> (
        crate::log::claims::Reads,
        std::sync::Arc<crate::memory::testing::state_log::StateLog>,
    ) {
        use crate::memory::{NewEntity, NewFact};
        let (memory, reads, log) = crate::memory::testing::state_log::state_log();
        let put = |handle: &str, name: &str, parent: Option<&str>, keys: &[(&str, &str)]| {
            let id = EntityId(handle.into());
            let new = NewEntity {
                parent: parent.map(|p| EntityId(p.into())),
                ..NewEntity::new(id.clone(), name, "contract-fixture")
            };
            let fact = NewFact {
                sets: keys.iter().map(|(key, _)| key.to_string()).collect(),
                fields: keys
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
                ..NewFact::about(id, "sets its numbering", jiff::civil::date(2026, 10, 23))
            };
            (new, fact, keys.is_empty())
        };
        for (new, fact, bare) in [
            put(
                "topic:contract-ordinances-story",
                "Town ordinances",
                None,
                &[("numbers_by", "number")],
            ),
            put(
                "topic:contract-ordinances-guard",
                "Guard ordinances",
                Some("topic:contract-ordinances-story"),
                &[("numbers_by", "subnumber")],
            ),
            put(
                "work:zeta",
                "Zeta",
                Some("topic:contract-ordinances-guard"),
                &[("number", "2"), ("subnumber", "1")],
            ),
        ] {
            memory
                .add_entity(new)
                .await
                .expect("the fixture is added")
                .written()
                .expect("nothing collides with it");
            if !bare {
                memory
                    .capture(fact)
                    .await
                    .expect("the fixture is written")
                    .written()
                    .expect("nothing collides with it");
            }
        }
        (reads, log)
    }

    /// **A numbering marker is no member, so it never stands between a number and
    /// the thing that holds it.** The town's collection numbers, and a guard
    /// collection under it numbers on its own: the guard's marker is a child of
    /// the town's collection in the roster, and sorts before a `work` member below
    /// it. The member is found, and a number nobody holds leaves the roster
    /// without an address entry instead of failing on the marker.
    #[tokio::test]
    async fn a_numbering_marker_is_not_read_for_a_number() {
        let (reads, _log) = nested_numbering().await;
        let found = roster_for_reads(&reads, &["see @topic:contract-ordinances-story/2"])
            .await
            .expect("the number is found below the guard collection");
        let held = found
            .iter()
            .find(|e| e.id.as_str() == "topic:contract-ordinances-story/2")
            .expect("the address names a member");
        assert_eq!(held.name, "Zeta");
        let missing = roster_for_reads(&reads, &["see @topic:contract-ordinances-story/9"])
            .await
            .expect("a number nobody holds is a miss and not a failure");
        assert!(
            missing
                .iter()
                .all(|e| e.id.as_str() != "topic:contract-ordinances-story/9"),
            "no member holds 9"
        );
    }

    /// **A miss enters no stand-in for the numbers it offers in the roster.** The
    /// offers come back beside the roster as the matches the domain's one answer
    /// gives, so nothing converts a stand-in into a match afterwards.
    #[tokio::test]
    async fn a_missed_number_adds_no_stand_in_member_to_the_roster() {
        let (reads, _log) = nested_numbering().await;
        let missing = roster_for_reads(&reads, &["see @topic:contract-ordinances-story/9"])
            .await
            .expect("a number nobody holds is a miss and not a failure");
        assert!(
            missing
                .iter()
                .all(|e| crate::memory::numbered::numbered_handle(&e.id).is_none()),
            "the roster holds a stand-in for a held number: {:?}",
            missing.iter().map(|e| e.id.to_string()).collect::<Vec<_>>()
        );
    }
}
