//! Retrieval — the vocabulary of the `search` verb, and the port behind it.
//!
//! Ask-across ("which friends are in Shelbyville?", "what's connected to Duff Fest?") is
//! the retrieval jojobot exists to serve, and it is served by **one ranked list**
//! over four things at once: entities, facts, the **prose** a human wrote, and
//! the **messages** left in mailboxes. Mixing them is the point — a detail
//! demoted into a paragraph, or filed in a report to another session, must be
//! findable without anyone having remembered to file it as a fact.
//!
//! **This is the one place the two bounded contexts meet, and it meets them as a
//! reader.** Memory and Mailboxes share no type anywhere else and must not; here
//! what is [`Found`] may be a [`Message`] because the requirement is one ranked list and
//! one front door, not two search verbs a caller has to know to call both of. It
//! is a read-side union: nothing here writes to either context, and neither
//! context learns anything about the other from it.
//!
//! This module is the vocabulary. The index of the words is one more index of the log's memory
//! (`log/words`), and a question brings it level with the moment it answers from, so a fact
//! captured a moment ago is found.

use super::{
    Edge, EdgeShape, Entity, EntityId, EntityKind, Fact, FactStatus, MemoryError, Provenance,
    Standing, types, validate_edge, validate_form,
};
use crate::mailbox::{Message, visibility::MailReader};
use crate::session::SessionId;

/// One document as the index needs it: its prose, the entity it is (if it is
/// one), and the facts in its table. This is the shape a **full re-scan** yields,
/// and the unit an incremental update re-reads — so the index is always built
/// from the store's own text, never from a diff the writer guessed at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocScan {
    /// The store's id for the document. Opaque to the domain; it is what a hit
    /// hands back so a human can open the page.
    pub doc_id: String,
    /// The document's title — human, renamable, never used to resolve anything.
    pub title: String,
    /// The human-written prose: everything that is neither jojobot's machine
    /// block nor its fact table.
    pub prose: String,
    /// The entity this doc *is*, or `None` for a doc carrying no id marker — a
    /// page the user wrote themselves. Those are still searchable prose.
    pub entity: Option<Entity>,
    /// Every fact the doc's table holds.
    pub facts: Vec<Fact>,
    /// **What the thing this doc IS holds now** — one value per key, folded
    /// from its writes ([`super::folded_fields`]).
    ///
    /// **It travels with the scan because it cannot be worked out from
    /// [`DocScan::facts`].** A record projects its own fields from its own
    /// newest writes, so the records have already thrown away which of them was
    /// written last and which key was taken off; a reader folding them for
    /// itself gets a stale answer that no other read of the store agrees with.
    /// The store is what holds the order, so the store is what says this.
    ///
    /// Empty on a doc that is no entity, and on a thing nobody has written a
    /// key on.
    pub fields: std::collections::BTreeMap<String, String>,
    /// The marked targets of the held values, resolved before their words are
    /// served. Like `fields`, this comes from the store's one fold of the writes.
    pub field_links: std::collections::BTreeMap<String, Vec<crate::memory::EntityId>>,
    /// **Who may read this document** — `None` for everything the whole
    /// instance can see, which is every stored row.
    ///
    /// ⚠️ **A PROPERTY, never a field.** `owner` is an ordinary key a caller
    /// may write on anything, so reading visibility out of the fields map
    /// would let a caller change what somebody else can see by writing a key.
    /// This is set by whatever projects the document and a caller never
    /// constructs one.
    pub owner: Option<crate::memory::EntityId>,
    /// **Claims stored under a key that was folded into this thing and listed in
    /// no merge event**, so the thing cannot serve them. They are named, never
    /// dropped without a word. Empty on every thing nobody merged into.
    pub unmapped: Vec<crate::memory::unmapped::UnmappedClaim>,
}

/// Match facts by the edge they draw. `shape: None` means **any** shape pointing
/// at this object — "what's connected to X".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeFilter {
    /// Narrow to one shape, or `None` for any.
    pub shape: Option<EdgeShape>,
    /// The entity the edge must point at.
    pub object: EntityId,
}

/// How many results a question that names no number is answered with.
pub const DEFAULT_LIMIT: usize = 5;

pub mod excerpt;
pub mod relevance;

/// The best hits, as many as the question asks for, and how many match in all.
pub struct RankedPage {
    pub hits: Vec<Hit>,
    pub total: usize,
}

/// **The day a question ranks by** (the operator's ruling names these two). Not
/// [`super::graph::Clock`], whose third day is the one jojobot took a claim in on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RankClock {
    /// The day the claim was made.
    RecordedAt,
    /// The day the thing itself happened, and for a claim that says none, the day it was made.
    HappenedAt,
}

/// **What to search for.** The words are optional as long as a filter narrows the field: "who is
/// in Shelbyville" has no keyword.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchQuery {
    /// Free text, matched over entity handles/names, fact content/details, and
    /// prose. At least half of the terms must match, rounded up, not all of them.
    pub text: Option<String>,
    /// Narrow to one entity kind: an entity's own kind, a fact's subject's kind,
    /// or the kind of the entity whose doc the prose sits in.
    pub kind: Option<EntityKind>,
    /// Narrow to one lifecycle state. **`None` means active and archived, with
    /// the archived ones ranked below every active one and the retracted ones
    /// left out**: a claim that was true once is found, never ahead of what is
    /// true now. `Active` is current truth only; `Archived` reads every
    /// archived claim, the retracted ones too.
    pub status: Option<FactStatus>,
    /// Narrow to testimony, observation or inference.
    pub provenance: Option<Provenance>,
    /// Narrow to what is settled or to what is open: which of these is nobody sure about.
    pub standing: Option<Standing>,
    /// Facts about one entity.
    pub subject: Option<EntityId>,
    /// Facts drawing a matching edge.
    pub edge: Option<EdgeFilter>,
    /// **The things that hold keys of a type**: some of its keys, or every one of them when this
    /// says `true`. It is asked of what a thing holds in all, and never of what somebody declared
    /// the thing to be. The surface asks the tolerant one unless a caller says otherwise: a thing
    /// that is not in an answer reads like a thing that is not there (rule 62).
    pub typed: Option<(types::DeclaredType, bool)>,
    /// **Whose mail is searched too.** No mail is, unless the caller asks: a session that was
    /// told to leave a box alone must be able to use the front door without switching something
    /// off (rule 62).
    pub mail: Option<MailReader>,
    /// Whether matching also reaches the earlier wordings of a claim. What it finds is the claim
    /// as it stands now.
    pub include_history: bool,
    /// Whether jojobot's own bookkeeping is among the claims, a thing's
    /// [review mark](super::review::REVIEW_MARK) for one. It is left out of the ranking itself,
    /// so the pages still tile.
    pub include_review_marks: bool,
    /// **The bot that asks**, which finds what its own runs wrote and no other bot's. With none,
    /// no run is found at all. It scopes nothing else.
    pub asked_by: Option<EntityId>,
    /// How many results to return, [`DEFAULT_LIMIT`] when it says none.
    pub limit: Option<usize>,
    /// The day that ranks before how well the words match. With none, the day a claim was made
    /// breaks the ties.
    pub clock: Option<RankClock>,
}

impl SearchQuery {
    /// A query for free text, everything else defaulted.
    pub fn text(text: impl Into<String>) -> Self {
        SearchQuery {
            text: Some(text.into()),
            ..Default::default()
        }
    }

    /// The trimmed text, or `None` if there is none worth matching.
    pub fn terms(&self) -> Option<&str> {
        let text = self.text.as_deref().map(str::trim);
        text.filter(|text| !text.is_empty())
    }

    /// Whether the words are the address of a thing, which is matched whole.
    pub fn names_a_handle(&self) -> bool {
        let whole = |text: &str| EntityId(text.to_string()).kind().is_some();
        self.terms().is_some_and(whole)
    }

    /// Whether it asks about claims alone: it filters by what only a claim has.
    pub fn is_fact_scoped(&self) -> bool {
        self.status.is_some()
            || self.provenance.is_some()
            || self.standing.is_some()
            || self.subject.is_some()
            || self.edge.is_some()
    }

    /// Reject a query that cannot be served, before any index work: no text and
    /// no filter is a request for "everything", which is not a search; and the
    /// entity references it carries must be well-formed ids.
    pub fn validate(&self) -> Result<(), MemoryError> {
        let refused = |why: &str| Err(MemoryError::InvalidQuery(why.into()));
        let narrowed = self.kind.is_some() || self.is_fact_scoped() || self.typed.is_some();
        if self.terms().is_none() && !narrowed {
            return refused(
                "give a query, or at least one filter (kind, status, provenance, standing, \
                 subject, edge, answers_type, fits_type)",
            );
        }
        if self.limit == Some(0) {
            return refused("limit must be at least 1");
        }
        // **A reference in a filter is judged by form**: a query has no store of its
        // own to ask, and a handle of a kind nobody declared names nothing the
        // read then finds.
        self.subject.iter().try_for_each(validate_form)?;
        // The same rule the write path applies, reused rather than restated: a
        // filter combination no write could ever produce must read as the
        // caller's mistake, not as an honest empty answer.
        match &self.edge {
            Some(EdgeFilter {
                shape: Some(shape),
                object,
            }) => validate_edge(&Edge::new(*shape, object.clone())),
            Some(EdgeFilter { object, .. }) => validate_form(object),
            None => Ok(()),
        }
    }
}

/// **One result**: what was found, whole, and the words around the match. What surrounds it an
/// answer reads from the same moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub found: Found,
    /// Empty for a thing, which is found by its names.
    pub passage: String,
}

/// What a search finds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Thing(Entity),
    Claim(Box<Fact>),
    /// What somebody wrote on the page of a thing.
    Page(Entity),
    Letter(Message),
    /// An entry of a run. It ranks below all else, because a run is context and seldom the answer.
    Beat {
        run: SessionId,
        bot: EntityId,
        /// What the run says it is working on, which tells two runs apart.
        working_on: Option<String>,
    },
}

impl Hit {
    pub fn thing(&self) -> Option<&Entity> {
        match &self.found {
            Found::Thing(thing) => Some(thing),
            _ => None,
        }
    }

    pub fn claim(&self) -> Option<&Fact> {
        match &self.found {
            Found::Claim(claim) => Some(claim),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_with_neither_text_nor_a_filter_is_refused() {
        let empty = SearchQuery::default();
        assert!(matches!(
            empty.validate(),
            Err(MemoryError::InvalidQuery(_))
        ));
        // Whitespace is not a query either.
        assert!(SearchQuery::text("   ").validate().is_err());
    }

    /// A structural filter is enough on its own: "every archived fact" and
    /// "which people are in Shelbyville" carry no keyword.
    #[test]
    fn a_structural_filter_alone_is_a_valid_query() {
        // **This case runs in a booted process.** It parses a handle and asserts
        // about something else, so the set is setup — and setup comes from
        // standing a store up, filled from what that store holds.
        let archived = SearchQuery {
            status: Some(FactStatus::Archived),
            ..Default::default()
        };
        assert!(archived.validate().is_ok());
        let edged = SearchQuery {
            kind: Some(EntityKind::PERSON),
            edge: Some(EdgeFilter {
                shape: Some(EdgeShape::Location),
                object: EntityId("place:far-country".into()),
            }),
            ..Default::default()
        };
        assert!(edged.validate().is_ok());
    }

    /// The fact-only filters say "facts, please"; `kind` and free text do not.
    #[test]
    fn only_the_fact_properties_scope_a_query_to_facts() {
        assert!(!SearchQuery::text("shelbyville").is_fact_scoped());
        assert!(
            !SearchQuery {
                kind: Some(EntityKind::PERSON),
                ..Default::default()
            }
            .is_fact_scoped(),
            "a kind filter applies to entities and prose too"
        );
        for scoped in [
            SearchQuery {
                status: Some(FactStatus::Archived),
                ..Default::default()
            },
            SearchQuery {
                provenance: Some(Provenance::Testimony),
                ..Default::default()
            },
            SearchQuery {
                subject: Some(EntityId::person("person:alpha")),
                ..Default::default()
            },
            SearchQuery {
                edge: Some(EdgeFilter {
                    shape: None,
                    object: EntityId("place:contract-x".into()),
                }),
                ..Default::default()
            },
        ] {
            assert!(
                scoped.is_fact_scoped(),
                "{scoped:?} names a fact-only property"
            );
        }
    }

    /// A malformed entity reference in a filter is refused, exactly as it is on a
    /// write: an id is structured, never free text.
    #[test]
    fn a_malformed_reference_in_a_filter_is_refused() {
        let bad_subject = SearchQuery {
            subject: Some(EntityId("not-an-id".into())),
            ..Default::default()
        };
        assert!(matches!(
            bad_subject.validate(),
            Err(MemoryError::InvalidSubject(_))
        ));
        let bad_object = SearchQuery {
            edge: Some(EdgeFilter {
                shape: None,
                object: EntityId("place:contract-a|b".into()),
            }),
            ..Default::default()
        };
        assert!(matches!(
            bad_object.validate(),
            Err(MemoryError::InvalidSubject(_))
        ));
    }

    /// The shape→kind rule binds the **read** path as hard as the write path.
    /// `{shape: location, object: person:contract-x}` is a combination no write can
    /// produce, so serving it returns zero hits — and zero hits reads as "nobody
    /// is there", not "you asked something impossible". The caller's mis-drawn
    /// filter has to come back as their mistake.
    #[test]
    fn an_edge_filter_whose_object_is_wrong_for_its_shape_is_refused() {
        // **The set is this case's subject, not its setup.** The object's kind
        // is what makes the filter wrong, and the set answers it.
        let impossible = SearchQuery {
            edge: Some(EdgeFilter {
                shape: Some(EdgeShape::Location),
                object: EntityId::person("person:alpha"),
            }),
            ..Default::default()
        };
        assert!(
            matches!(impossible.validate(), Err(MemoryError::InvalidEdge(_))),
            "a location edge points at a place, on the query path too"
        );
        // A shapeless filter is "what's connected to X" — every kind is fair game.
        let any_shape = SearchQuery {
            edge: Some(EdgeFilter {
                shape: None,
                object: EntityId::person("person:alpha"),
            }),
            ..Default::default()
        };
        assert!(any_shape.validate().is_ok());
        // …and `about` is the open shape, so it accepts a person too.
        let open = SearchQuery {
            edge: Some(EdgeFilter {
                shape: Some(EdgeShape::About),
                object: EntityId::person("person:alpha"),
            }),
            ..Default::default()
        };
        assert!(open.validate().is_ok());
    }

    #[test]
    fn a_zero_limit_is_refused() {
        let query = SearchQuery {
            limit: Some(0),
            ..SearchQuery::text("shelbyville")
        };
        assert!(matches!(
            query.validate(),
            Err(MemoryError::InvalidQuery(_))
        ));
    }
}
