//! Ranking and the payload a search returns.

use super::*;

/// Disjoint questions share one corpus. The paired claims keep the same text and
/// dates as the individual ranking witnesses, so an order assertion still has a
/// competing match. Document ids deliberately differ from entity handles.
fn question_corpus() -> FullTextIndex {
    let alpha = "person:alpha";
    let day = date(2026, 8, 25);
    index_of(vec![
        scan(
            "doc-alpha",
            Some(entity(alpha, "Alpha")),
            "",
            vec![
                fact(alpha, "f1", "winter kayak trip", date(2024, 1, 1)),
                fact(alpha, "f2", "spring kayak trip", date(2026, 1, 1)),
                fact(alpha, "f3", "bakes sourdough bread", date(2026, 1, 1)),
                fact(alpha, "f4", "bakes almond cake", date(2026, 1, 2)),
                Fact {
                    happened_at: Some(date(2020, 1, 1)),
                    ..fact(alpha, "f5", "alpha bought the bike", day)
                },
                Fact {
                    happened_at: Some(date(2026, 8, 24)),
                    ..fact(alpha, "f6", "alpha bought the pump", day)
                },
            ],
        ),
        // The long label dilutes the entity's relevance; the pin must beat the
        // terse facts rather than merely agreeing with the text scorer.
        scan(
            "doc-guild",
            Some(entity(
                "org:contract-guild",
                "Guild of the Northern Riverside Makers and Menders",
            )),
            "",
            vec![
                fact("org:contract-guild", "f1", "guild", date(2026, 1, 1)),
                fact("org:contract-guild", "f2", "guild night", date(2026, 1, 2)),
            ],
        ),
        scan(
            "doc-homer",
            Some(Entity {
                aliases: vec!["Max Power".into()],
                ..entity("person:homer", "Homer Simpson")
            }),
            "",
            vec![fact(
                "person:homer",
                "f1",
                "plays the bass",
                date(2026, 1, 1),
            )],
        ),
        scan(
            "doc-milhouse",
            Some(entity("person:milhouse", "Milhouse")),
            "",
            vec![
                fact(
                    "person:milhouse",
                    "f1",
                    "the committee meets on Tuesdays",
                    date(2026, 8, 10),
                ),
                fact(
                    "person:milhouse",
                    "f2",
                    "the club meets upstairs",
                    date(2026, 8, 10),
                ),
                fact(
                    "person:milhouse",
                    "f3",
                    "rehearsals are on Tuesdays",
                    date(2026, 8, 10),
                ),
            ],
        ),
    ])
}

fn evidence_in(hits: &[Hit]) -> Vec<String> {
    hits.iter()
        .filter_map(|hit| match hit {
            Hit::Fact { fact, .. } => Some(fact.address().to_string()),
            Hit::Entity { entity, .. } => Some(entity.id.to_string()),
            _ => None,
        })
        .collect()
}

fn fact_order(hits: &[Hit]) -> Vec<String> {
    hits.iter()
        .filter_map(|hit| match hit {
            Hit::Fact { fact, .. } => Some(fact.address().to_string()),
            _ => None,
        })
        .collect()
}

struct Question {
    name: &'static str,
    query: SearchQuery,
    evidence: &'static [&'static str],
    check: fn(&[Hit]) -> bool,
}

/// Each row checks its complete obligation, not only membership within the
/// answer: exact fact order, a first hit, or a paired naming control. The printed
/// retrieval share is a reading; row failures alone decide the test's verdict.
#[test]
fn retrieval_questions_keep_their_order_and_controls() {
    use std::io::Write;
    let index = question_corpus();
    let rows = [
        Question {
            name: "equal relevance uses the recorded day",
            query: SearchQuery::text("kayak trip"),
            evidence: &["person:alpha#f2", "person:alpha#f1"],
            check: |hits| fact_order(hits) == ["person:alpha#f2", "person:alpha#f1"],
        },
        Question {
            name: "all terms precede a partial match",
            query: SearchQuery::text("bakes sourdough"),
            evidence: &["person:alpha#f3", "person:alpha#f4"],
            check: |hits| {
                fact_order(hits) == ["person:alpha#f3", "person:alpha#f4"]
                    && hits
                        .iter()
                        .filter_map(|hit| match hit {
                            Hit::Fact { fact, .. } => Some(fact.content.as_str()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        == ["bakes sourdough bread", "bakes almond cake"]
            },
        },
        Question {
            name: "a named entity precedes its stronger facts",
            query: SearchQuery::text("org:contract-guild"),
            evidence: &["org:contract-guild"],
            check: |hits| {
                matches!(hits.first(), Some(Hit::Entity { entity, .. }) if entity.id.as_str() == "org:contract-guild")
                    && hits.iter().any(|hit| matches!(hit, Hit::Fact { .. }))
            },
        },
        Question {
            name: "an alias pins the entity and finds its claim",
            query: SearchQuery::text("Max Power"),
            evidence: &["person:homer", "person:homer#f1"],
            check: |hits| {
                matches!(hits.first(), Some(Hit::Entity { entity, .. }) if entity.id.as_str() == "person:homer")
                && hits.iter().any(|hit| matches!(hit, Hit::Fact { fact, .. } if fact.content == "plays the bass"))
            },
        },
        Question {
            name: "the preferred label also finds claims",
            query: SearchQuery::text("Homer Simpson"),
            evidence: &["person:homer#f1"],
            check: |_| true,
        },
        // The extra word avoids the alias pin: the alias must be in postings.
        Question {
            name: "an alias inside a question is indexed",
            query: SearchQuery::text("Max Power person"),
            evidence: &["person:homer"],
            check: |_| true,
        },
        Question {
            name: "an old happened day does not hide a newly recorded claim",
            query: SearchQuery::text("alpha bought"),
            evidence: &["person:alpha#f5", "person:alpha#f6"],
            check: |hits| {
                ["bought the bike", "bought the pump"].iter().all(|words| {
                    hits.iter().any(|hit| match hit {
                        Hit::Fact { fact, .. } => fact.content.contains(*words),
                        _ => false,
                    })
                })
            },
        },
        Question {
            name: "the chosen happened clock orders events",
            query: SearchQuery {
                rank_clock: RankClock::HappenedAt,
                rank_clock_chosen: true,
                ..SearchQuery::text("alpha bought")
            },
            evidence: &["person:alpha#f6"],
            check: |hits| matches!(hits.first(), Some(Hit::Fact { fact, .. }) if fact.address().to_string() == "person:alpha#f6" && fact.content.contains("bought the pump")),
        },
        Question {
            name: "a singular query finds a plural claim",
            query: SearchQuery::text("Tuesday"),
            evidence: &["person:milhouse#f1"],
            check: |_| true,
        },
        Question {
            name: "the stored plural still finds itself",
            query: SearchQuery::text("Tuesdays"),
            evidence: &["person:milhouse#f1"],
            check: |_| true,
        },
        Question {
            name: "an exact handle still names its entity",
            query: SearchQuery::text("person:milhouse"),
            evidence: &["person:milhouse"],
            check: |_| true,
        },
        Question {
            name: "a missing handle does not name another entity",
            query: SearchQuery::text("person:ralph"),
            evidence: &[],
            check: |hits| {
                !hits.iter().any(|hit| matches!(hit, Hit::Entity { entity, .. } if entity.id.as_str() == "person:milhouse"))
            },
        },
        Question {
            name: "terms spread across records reach both claims",
            query: SearchQuery::text("club Tuesday"),
            evidence: &["person:milhouse#f2", "person:milhouse#f3"],
            check: |_| true,
        },
    ];
    let mut found = 0;
    let mut failures = Vec::new();
    for row in &rows {
        let hits = index.search(&row.query).expect("search answers");
        let evidence = evidence_in(&hits);
        let reached = row
            .evidence
            .iter()
            .all(|wanted| evidence.iter().any(|held| held.as_str() == *wanted));
        found += usize::from(reached);
        if !reached || !(row.check)(&hits) {
            failures.push(format!("{}: {hits:?}", row.name));
        }
    }
    writeln!(
        std::io::stdout(),
        "retrieval rows within the answer: {found}/{}",
        rows.len()
    )
    .expect("the retrieval reading is printed");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// **The hand-built doc holds what the store would hold.**
///
/// [`scan`] stands in for a store, so the day it stops folding the way the
/// store folds it is a fake telling the tests a story about a system that
/// does not exist. The records here are the awkward pair: one taken back,
/// and the account that took it back — which carries the marker key
/// jojobot writes itself and no thing holds.
#[tokio::test]
async fn a_hand_built_doc_holds_what_the_store_would_hold() {
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let who = EntityId::person("person:milhouse");
    world
        .writes
        .add_entity(NewEntity::new(who.clone(), "Milhouse", "user-named"))
        .await
        .expect("the entity lands")
        .written()
        .expect("nothing to disambiguate");
    let claim = world
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: [("crates".to_string(), "4".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(who.clone(), "four crates arrived", date(2026, 4, 18))
        }))
        .await
        .expect("the claim lands")
        .written()
        .expect("nothing to disambiguate");
    world
        .writes
        .retract(
            &claim.address(),
            Some("it was three"),
            date(2026, 4, 19),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("the retraction lands");

    let held = world.reads.scan().await.expect("scan ok");
    let stored = held
        .iter()
        .find(|d| d.entity.as_ref().is_some_and(|e| e.id == who))
        .expect("the thing has a doc");
    let built = scan(
        &stored.doc_id,
        stored.entity.clone(),
        &stored.prose,
        stored.facts.clone(),
    );
    assert_eq!(
        built.fields, stored.fields,
        "a doc built here holds what the store holds, or the fixture is teaching \
             the index a rule the store does not have: {:?}",
        stored.facts
    );
}

/// **The read-side leak, closed.** A detail that lives only in a doc's prose —
/// nobody filed it as a fact — comes back in the same ranked list as the fact
/// and entity hits. Without this, "it's in the doc" means "it is gone".
#[tokio::test]
async fn a_match_only_in_prose_comes_back_beside_the_other_hits() {
    let alpha = entity("person:alpha", "Alpha");
    let index = index_of(vec![scan(
        "doc-1",
        Some(alpha.clone()),
        "Alpha is allergic to penicillin, which came up once and never got filed.",
        vec![fact(
            "person:alpha",
            "f1",
            "plays go on Tuesdays",
            date(2026, 7, 1),
        )],
    )]);

    let hits = index
        .search(&SearchQuery::text("penicillin"))
        .expect("search ok");
    let prose: Vec<&Hit> = hits
        .iter()
        .filter(|h| matches!(h, Hit::Prose { .. }))
        .collect();
    assert_eq!(prose.len(), 1, "the prose match must be a hit: {hits:?}");
    let Some(Hit::Prose {
        doc_id,
        entity: owner,
        snippet,
        ..
    }) = prose.first().copied()
    else {
        unreachable!("filtered to prose");
    };
    assert_eq!(doc_id, "doc-1", "a prose hit says which doc to open");
    assert_eq!(
        owner.as_ref().map(|e| &e.id),
        Some(&alpha.id),
        "…and whose entity doc it is"
    );
    assert!(
        snippet.to_lowercase().contains("penicillin"),
        "the snippet must carry the match: {snippet:?}"
    );

    // …and the same query, in one list, still reaches the fact and the entity.
    let mixed = index
        .search(&SearchQuery::text("alpha"))
        .expect("search ok");
    assert!(
        mixed.iter().any(|h| matches!(h, Hit::Entity { .. })),
        "{mixed:?}"
    );
    assert!(
        mixed.iter().any(|h| matches!(h, Hit::Prose { .. })),
        "{mixed:?}"
    );
}

/// Prose in a doc that is nobody's entity is still searchable — a page the
/// user wrote by hand is exactly the page worth finding.
#[tokio::test]
async fn prose_in_a_doc_that_is_no_entity_is_still_found() {
    let index = index_of(vec![scan(
        "doc-loose",
        None,
        "Notes from the trip: the pass was closed on Tuesday.",
        Vec::new(),
    )]);
    let hits = index
        .search(&SearchQuery::text("pass closed"))
        .expect("search ok");
    assert!(
        matches!(hits.first(), Some(Hit::Prose { entity: None, doc_id, .. }) if doc_id == "doc-loose"),
        "{hits:?}"
    );
}

/// **Out of ordinary search, mirroring `list_entities`'s own default read
/// (rule 60): a browse never surfaces an archived entity.** An entity's
/// facts are a different question — archiving says the SUBJECT is out of
/// scope, never that anything said about it was wrong — so this leaves
/// them untouched and asks only about the entity document itself.
#[tokio::test]
async fn an_archived_entity_is_out_of_ordinary_search() {
    let bart = Entity {
        archived: Some(Archived {
            reason: "a mistaken write".into(),
            at: jiff::Timestamp::constant(1_780_000_000, 0),
        }),
        ..entity("person:bart", "Bart Simpson")
    };
    let milhouse = entity("person:milhouse", "Milhouse Van Houten");
    let index = index_of(vec![
        scan("doc-1", Some(bart.clone()), "", vec![]),
        scan("doc-2", Some(milhouse.clone()), "", vec![]),
    ]);

    let hits = index
        .search(&SearchQuery::text("Bart Simpson"))
        .expect("search ok");
    assert!(
        !hits
            .iter()
            .any(|h| matches!(h, Hit::Entity { entity, .. } if entity.id == bart.id)),
        "an archived entity must not surface as an ordinary search hit: {hits:?}"
    );

    // The pairing: a live entity in the same index still surfaces.
    let hits = index
        .search(&SearchQuery::text("Milhouse Van Houten"))
        .expect("search ok");
    assert!(
        hits.iter()
            .any(|h| matches!(h, Hit::Entity { entity, .. } if entity.id == milhouse.id)),
        "a live entity in the same index still surfaces: {hits:?}"
    );
}

/// **The two halves a fact hit has to keep apart.** A row about Beta written
/// on Alpha's page names both, resolved — that difference is precisely what a
/// reader has to be able to see, and it is invisible if either side comes
/// back as a bare handle.
///
/// And a subject naming nothing comes back with **no name rather than an
/// invented one**. Filling it with the handle would make the orphan look
/// exactly like a resolved hit, which is how the split brain stayed
/// undetected for a milestone.
#[tokio::test]
async fn a_fact_hit_resolves_a_home_and_a_subject_that_differ() {
    let alpha = entity("person:alpha", "Alpha");
    let beta = entity("person:beta", "Beta");
    let guest = Fact {
        subject: beta.id.clone(),
        ..fact(
            "person:alpha",
            "f1",
            "brought the sourdough",
            date(2026, 1, 1),
        )
    };
    let orphan = Fact {
        subject: EntityId("person:contract-ghost".into()),
        ..fact(
            "person:alpha",
            "f2",
            "brought the sourdough too",
            date(2026, 1, 2),
        )
    };
    let index = index_of(vec![
        scan("doc-1", Some(alpha.clone()), "", vec![guest, orphan]),
        scan("doc-2", Some(beta.clone()), "", vec![]),
    ]);

    let hits = index
        .search(&SearchQuery::text("sourdough"))
        .expect("search ok");
    let refs: Vec<(&EntityRef, &EntityRef)> = hits
        .iter()
        .filter_map(|h| match h {
            Hit::Fact { subject, home, .. } => Some((subject, home)),
            _ => None,
        })
        .collect();

    let resolved = refs
        .iter()
        .find(|(s, _)| s.id == beta.id)
        .expect("the row about beta must come back");
    assert_eq!(resolved.0.name.as_deref(), Some("Beta"), "who it is about");
    assert_eq!(resolved.1.id, alpha.id, "…and whose page it sits on");
    assert_eq!(resolved.1.name.as_deref(), Some("Alpha"));

    let ghost = refs
        .iter()
        .find(|(s, _)| s.id.as_str() == "person:contract-ghost")
        .expect("the orphaned row is indexed, not dropped");
    assert_eq!(
        ghost.0.kind,
        Some(EntityKind::PERSON),
        "the handle still declares a kind"
    );
    assert_eq!(
        ghost.0.name, None,
        "a subject that names nothing must read as unresolved, not as itself"
    );
    assert!(
        ghost.0.aliases.is_empty(),
        "…and it answers to nothing either: an unresolvable handle reports no \
             names rather than inventing one from its own slug"
    );
    assert_eq!(
        ghost.1.name.as_deref(),
        Some("Alpha"),
        "its home still resolves"
    );
}

/// An entity's edges are the ones its **facts** draw, wherever those rows are
/// homed — and only its own. A row about someone else, sitting on this page,
/// belongs to that someone else's neighborhood.
#[tokio::test]
async fn entity_hits_carry_the_edges_of_their_own_facts_only() {
    let alpha = entity("person:alpha", "Alpha");
    let beta = entity("person:beta", "Beta");
    let shelbyville = Edge::new(EdgeShape::Location, EntityId("place:shelbyville".into()));
    let guild = Edge::new(EdgeShape::Membership, EntityId("org:contract-guild".into()));
    let index = index_of(vec![
        scan(
            "doc-1",
            Some(alpha.clone()),
            "",
            vec![
                Fact {
                    edge: Some(shelbyville.clone()),
                    ..fact("person:alpha", "f1", "wintering", date(2026, 1, 1))
                },
                // Beta's row, homed on Alpha's page: Beta's edge, not Alpha's.
                Fact {
                    subject: beta.id.clone(),
                    edge: Some(guild.clone()),
                    ..fact("person:alpha", "f2", "joined up", date(2026, 1, 2))
                },
            ],
        ),
        scan("doc-2", Some(beta.clone()), "", vec![]),
    ]);

    let edges_for = |handle: &EntityId| -> Vec<Edge> {
        index
            .search(&SearchQuery::text(handle.as_str()))
            .expect("search ok")
            .iter()
            .find_map(|h| match h {
                Hit::Entity { entity, edges, .. } if &entity.id == handle => Some(edges.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{handle} must come back as an entity hit"))
    };

    assert_eq!(
        edges_for(&alpha.id),
        vec![shelbyville],
        "its own claim's edge"
    );
    assert_eq!(
        edges_for(&beta.id),
        vec![guild],
        "an edge follows the claim's SUBJECT, not the page the row happens to sit on"
    );
}

/// A prose hit carries its doc's entity's neighborhood too. Prose is where
/// this is easiest to lose: the stored payload holds a bare handle, so the
/// entity and its edges are assembled on the way out or not at all.
#[tokio::test]
async fn prose_hits_carry_the_edges_of_their_docs_entity() {
    let neighbor = entity("person:ned-flanders", "Ned Flanders");
    let shop = Edge::new(EdgeShape::Location, EntityId("place:leftorium".into()));
    let index = index_of(vec![scan(
        "doc-prose-edge",
        Some(neighbor.clone()),
        "Keeps a spare key under the third flowerpot; it came up once and never got filed.",
        vec![Fact {
            edge: Some(shop.clone()),
            ..fact(
                "person:ned-flanders",
                "f1",
                "opens on the first Sunday",
                date(2026, 1, 1),
            )
        }],
    )]);

    let hits = index
        .search(&SearchQuery::text("flowerpot"))
        .expect("search ok");
    let Some(Hit::Prose {
        entity: owner,
        edges,
        ..
    }) = hits.iter().find(|h| matches!(h, Hit::Prose { .. }))
    else {
        panic!("the prose match must come back: {hits:?}")
    };
    assert_eq!(owner.as_ref().map(|e| &e.id), Some(&neighbor.id));
    assert_eq!(
        edges,
        &vec![shop],
        "a prose hit sits in the graph too: {edges:?}"
    );
}

/// **The same rule over a log world.** A rename changes every hit that names the entity, not
/// only the hits whose own doc was re-indexed since: a fact homed on another page is not read
/// again by the rename, so a name stored at ingest would go on answering with the old one.
#[tokio::test]
async fn a_rename_reaches_a_hit_whose_own_doc_was_never_reindexed_over_the_log() {
    let renamed = entity("person:milhouse", "Milhouse Van Houten");
    let guest = Fact {
        subject: renamed.id.clone(),
        ..fact(
            "person:alpha",
            "f1",
            "brought the sourdough",
            date(2026, 1, 1),
        )
    };
    let (world, port, retrieval) = an_index_over_the_log().await;
    port.add_entity(NewEntity::new(
        renamed.id.clone(),
        "Milhouse Van Houten",
        "user-named",
    ))
    .await
    .expect("adds")
    .written()
    .expect("lands");
    // A page the State holds nothing for, whose row is about someone else: the shape a hand
    // edit leaves, which no write makes.
    world
        .indexed
        .index()
        .ingest_doc(
            &scan(
                "doc-alpha",
                Some(entity("person:alpha", "Alpha")),
                "",
                vec![guest],
            ),
            &Default::default(),
        )
        .expect("the page is indexed");

    // Asked for by the fact's own content: a row about someone else, sitting on this page, is
    // not indexed under their labels.
    async fn named(retrieval: &Retrieval, who: &EntityId) -> Option<String> {
        retrieval
            .search(&SearchQuery::text("sourdough"))
            .await
            .expect("search ok")
            .iter()
            .find_map(|h| match h {
                Hit::Fact { subject, .. } if &subject.id == who => subject.name.clone(),
                _ => None,
            })
    }
    assert_eq!(
        named(&retrieval, &renamed.id).await.as_deref(),
        Some("Milhouse Van Houten")
    );
    port.update_entity(
        &renamed.id,
        EntityPatch {
            name: Some("Thrillhouse".into()),
            ..Default::default()
        },
    )
    .await
    .expect("rename ok")
    .written()
    .expect("not blocked");
    assert_eq!(
        named(&retrieval, &renamed.id).await.as_deref(),
        Some("Thrillhouse"),
        "the row on the OTHER doc still names them, and must name them correctly"
    );
}

/// A `kind:slug` handle is an ordinary query, not query syntax. tantivy's own
/// parser reads `person:` as a field name and errors — which would make the
/// most natural query in this system a hard failure.
#[tokio::test]
async fn a_handle_shaped_query_is_not_query_syntax() {
    let index = index_of(vec![scan(
        "doc-1",
        Some(entity("person:alpha", "Alpha")),
        "",
        vec![fact("person:alpha", "f1", "plays go", date(2026, 1, 1))],
    )]);
    for query in ["person:alpha", "AND", "a(b", "\"unclosed", "-alpha"] {
        assert!(
            index.search(&SearchQuery::text(query)).is_ok(),
            "{query:?} must be treated as text, not syntax"
        );
    }
}

/// A fact-only filter narrows to facts. Asking for "archived" and getting an
/// entity back — entities have no lifecycle — would be noise dressed as a hit.
#[tokio::test]
async fn a_fact_only_filter_returns_facts_alone() {
    let index = index_of(vec![scan(
        "doc-1",
        Some(entity("person:alpha", "Alpha")),
        "Alpha writes about alpha things.",
        vec![fact("person:alpha", "f1", "alpha claim", date(2026, 1, 1))],
    )]);
    let hits = index
        .search(&SearchQuery {
            provenance: Some(Provenance::Inference),
            ..SearchQuery::text("alpha")
        })
        .expect("search ok");
    assert!(!hits.is_empty());
    assert!(
        hits.iter().all(|h| matches!(h, Hit::Fact { .. })),
        "a fact-only filter must not surface entities or prose: {hits:?}"
    );
}

/// 🚨 **The hedged ones can be asked for, and the settled ones stay out.**
///
/// `standing` was stored, served and documented as the axis answering *how
/// sure is anybody*, and nothing could query it: a store full of claims
/// somebody hedged could be read one claim at a time and never gathered.
/// **It is the question an agent asks about its own work** — which of the
/// things I wrote down am I not sure about.
///
/// **Paired, and the pair is the whole case.** Asking for `open` returns
/// the open one AND leaves the settled one out. ⛔️ **The positive alone
/// passes against a filter that ignores its argument**, which is exactly what
/// a field that is indexed and never clauses does.
#[tokio::test]
async fn asking_for_the_open_claims_returns_them_and_leaves_the_settled_ones_out() {
    let hedged = Fact {
        standing: Standing::Open,
        ..fact(
            "person:alpha",
            "f1",
            "alpha may be moving",
            date(2026, 1, 1),
        )
    };
    let settled = Fact {
        standing: Standing::Settled,
        ..fact("person:alpha", "f2", "alpha moved", date(2026, 1, 2))
    };
    let index = index_of(vec![scan(
        "doc-1",
        Some(entity("person:alpha", "Alpha")),
        "",
        vec![hedged, settled],
    )]);

    let open = index
        .search(&SearchQuery {
            standing: Some(Standing::Open),
            ..SearchQuery::text("alpha")
        })
        .expect("search ok");
    let said = format!("{open:?}");
    assert!(
        said.contains("may be moving"),
        "the hedged claim cannot be asked for: {said}",
    );
    assert!(
        !said.contains("alpha moved"),
        "a settled claim came back to a caller asking what is still in doubt: {said}",
    );
}

/// **A type query is answered from the whole corpus, not from a page of it.**
///
/// The corpus here is deliberately far bigger than the candidate depth the
/// limit buys, and the two things that answer are ordinary in every other
/// way — nothing about them ranks. A type filter that ran over an already
/// truncated page would answer `0` here and say nothing about it, which is
/// byte-identical to "nothing in memory answers this type".
///
/// The small limits are paired with a limit past the whole corpus, in the
/// same read: without the positive, a zero could just as well mean the
/// things were never indexed.
#[tokio::test]
async fn a_type_query_reaches_past_the_candidate_depth() {
    use jojobot_domain::memory::types::{Field as Key, ValueType};
    let declared = DeclaredType::new(
        "delivery",
        vec![
            Key::required("arrives", ValueType::Date),
            Key::required("crates", ValueType::Number),
        ],
    );

    // A crowd of documents carrying no keys, competing for the same page
    // the answering things have to reach, so the two that answer are buried
    // rather than merely present. Prose rather than more things, because
    // prose is collected by the same half of the query and needs no handle
    // of its own.
    let mut scans: Vec<DocScan> = (1..=200)
        .map(|n| {
            scan(
                &format!("doc-plain-{n}"),
                None,
                "an ordinary page with nothing typed on it",
                Vec::new(),
            )
        })
        .collect();
    for (handle, keys) in [
        (
            "person:milhouse",
            vec![("arrives", "2026-08-10"), ("crates", "4")],
        ),
        ("person:beta", vec![("arrives", "2026-08-11")]),
    ] {
        scans.push(scan(
            &format!("doc-{handle}"),
            Some(entity(handle, "Somebody Else")),
            "",
            vec![Fact {
                fields: keys
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                ..fact(
                    handle,
                    "f1",
                    "an ordinary claim, with keys on it",
                    date(2026, 1, 1),
                )
            }],
        ));
    }
    let index = index_of(scans);

    let answering = |limit: usize| -> Vec<String> {
        index
            .search(&SearchQuery {
                answers_type: Some(declared.clone()),
                limit,
                ..Default::default()
            })
            .expect("search ok")
            .iter()
            .filter_map(|h| match h {
                Hit::Entity {
                    entity,
                    answers: Some(_),
                    ..
                } => Some(entity.id.to_string()),
                _ => None,
            })
            .collect()
    };

    let mut past_the_corpus = answering(500);
    past_the_corpus.sort();
    assert_eq!(
        past_the_corpus,
        vec!["person:beta", "person:milhouse"],
        "the corpus holds exactly two things that answer",
    );
    for limit in [20, 50] {
        let mut found = answering(limit);
        found.sort();
        assert_eq!(
            found,
            vec!["person:beta", "person:milhouse"],
            "both things answer at limit {limit}, however deep in the corpus they sit",
        );
    }
}

/// 🚨 **The strict question selects before the depth cut, exactly as the
/// tolerant one does.** A thing answers a type when it carries any of its
/// keys, so the selecting clause is a disjunction, and the page cut after
/// ranking keeps the best few of everything that carries ONE key. A strict
/// question run over that page answers with whatever whole things happened to
/// rank into it — none, when many half-finished things outrank the finished
/// one — and an empty answer reads as "nothing fits this type".
///
/// The crowd here is wider than the depth a limit of one buys. Each member
/// carries two of the type's three keys, so no key is rare; the finished thing
/// carries all three among a great many others, which makes its key field long
/// and ranks it below every one of them. The same read asks the tolerant
/// question and the strict one at the same limit, and the positive the strict
/// one rests on is the finished thing coming back.
#[tokio::test]
async fn a_strict_type_query_reaches_a_whole_thing_ranked_below_the_partial_ones() {
    use jojobot_domain::memory::types::{Field as Key, ValueType};
    let declared = DeclaredType::new(
        "delivery",
        vec![
            Key::required("arrives", ValueType::Date),
            Key::required("crates", ValueType::Number),
            Key::required("driver", ValueType::Text),
        ],
    );
    let carrying = |handle: &str, keys: Vec<(String, String)>| {
        scan(
            &format!("doc-{handle}"),
            Some(entity(handle, "Somebody Else")),
            "",
            vec![Fact {
                fields: keys.into_iter().collect(),
                ..fact(
                    handle,
                    "f1",
                    "an ordinary claim, with keys on it",
                    date(2026, 1, 1),
                )
            }],
        )
    };
    let key = |k: &str, v: &str| (k.to_string(), v.to_string());

    // More half-finished things than a limit of one has depth for.
    let crowd = candidate_depth(1) * 3;
    let pairs = [
        ("arrives", "2026-08-11", "crates", "4"),
        ("crates", "4", "driver", "beta"),
        ("arrives", "2026-08-11", "driver", "beta"),
    ];
    let mut scans: Vec<DocScan> = (0..crowd)
        .map(|n| {
            let (a, av, b, bv) = pairs[n % pairs.len()];
            carrying(
                &format!("person:{}", "p".repeat(n + 1)),
                vec![key(a, av), key(b, bv)],
            )
        })
        .collect();
    // The finished one: every key, and so many others beside them that its
    // key field is long and each match counts for less.
    let mut whole = vec![
        key("arrives", "2026-08-10"),
        key("crates", "4"),
        key("driver", "beta"),
    ];
    whole.extend((0..300).map(|n| key(&format!("other-{n}"), "x")));
    scans.push(carrying("person:milhouse", whole));
    let index = index_of(scans);

    let ids = |query: SearchQuery| -> Vec<String> {
        index
            .search(&query)
            .expect("search ok")
            .iter()
            .filter_map(|h| match h {
                Hit::Entity { entity, .. } => Some(entity.id.to_string()),
                _ => None,
            })
            .collect()
    };

    // The positive the rest rests on: the tolerant question's whole answer
    // holds every thing, so the crowd and the finished thing are all indexed.
    let everything = ids(SearchQuery {
        answers_type: Some(declared.clone()),
        limit: 500,
        ..Default::default()
    });
    assert_eq!(
        everything.len(),
        crowd + 1,
        "every thing carrying a key of the type is in the corpus"
    );

    // The tolerant question at limit one answers with one of the crowd,
    // which is the ranking this case relies on: the finished thing is not
    // what the depth cut keeps first.
    let tolerant = ids(SearchQuery {
        answers_type: Some(declared.clone()),
        limit: 1,
        ..Default::default()
    });
    assert_eq!(tolerant.len(), 1);
    assert_ne!(
        tolerant,
        vec!["person:milhouse".to_string()],
        "the finished thing must rank below the crowd for this case to measure anything"
    );

    for limit in [1, 5] {
        assert_eq!(
            ids(SearchQuery {
                fits_type: Some(declared.clone()),
                limit,
                ..Default::default()
            }),
            vec!["person:milhouse".to_string()],
            "the one thing carrying every key fits at limit {limit}, however far down it ranks"
        );
    }
}

/// 🚨 **A crowd of things that hold every key with a value of the wrong kind
/// cannot hide a thing that holds them all well.** The strict question's
/// clause selects on the keys a thing carries and cannot see what a key
/// holds, so a mistyped thing passes it, takes a place in the depth cut, and
/// is dropped afterwards by the whole-match filter. A crowd wider than the cut
/// then leaves an empty answer while a well-typed thing exists.
///
/// The crowd here carries all three keys with `crates` holding words, and is
/// wider than the depth a limit of one buys. The finished thing carries them
/// all well, beside a great many others, which ranks it below every one of
/// them. The positive the strict question rests on is that thing coming back;
/// the paired negative is that none of the crowd does.
#[tokio::test]
async fn a_strict_type_query_reaches_a_well_typed_thing_behind_a_crowd_of_mistyped_ones() {
    use jojobot_domain::memory::types::{Field as Key, ValueType};
    let declared = DeclaredType::new(
        "delivery",
        vec![
            Key::required("arrives", ValueType::Date),
            Key::required("crates", ValueType::Number),
            Key::required("driver", ValueType::Text),
        ],
    );
    let carrying = |handle: &str, keys: Vec<(String, String)>| {
        scan(
            &format!("doc-{handle}"),
            Some(entity(handle, "Somebody Else")),
            "",
            vec![Fact {
                fields: keys.into_iter().collect(),
                ..fact(
                    handle,
                    "f1",
                    "an ordinary claim, with keys on it",
                    date(2026, 1, 1),
                )
            }],
        )
    };
    let key = |k: &str, v: &str| (k.to_string(), v.to_string());

    let crowd = candidate_depth(1) * 3;
    let mut scans: Vec<DocScan> = (0..crowd)
        .map(|n| {
            carrying(
                &format!("person:{}", "p".repeat(n + 1)),
                vec![
                    key("arrives", "2026-08-11"),
                    key("crates", "a great many"),
                    key("driver", "beta"),
                ],
            )
        })
        .collect();
    let mut whole = vec![
        key("arrives", "2026-08-10"),
        key("crates", "4"),
        key("driver", "beta"),
    ];
    whole.extend((0..300).map(|n| key(&format!("other-{n}"), "x")));
    scans.push(carrying("person:milhouse", whole));
    let index = index_of(scans);

    let ids = |query: SearchQuery| -> Vec<String> {
        index
            .search(&query)
            .expect("search ok")
            .iter()
            .filter_map(|h| match h {
                Hit::Entity { entity, .. } => Some(entity.id.to_string()),
                _ => None,
            })
            .collect()
    };

    // The tolerant question keeps the whole crowd, so the crowd really is in
    // the corpus and really is wider than the cut.
    assert_eq!(
        ids(SearchQuery {
            answers_type: Some(declared.clone()),
            limit: 500,
            ..Default::default()
        })
        .len(),
        crowd + 1,
    );
    for limit in [1, 5] {
        assert_eq!(
            ids(SearchQuery {
                fits_type: Some(declared.clone()),
                limit,
                ..Default::default()
            }),
            vec!["person:milhouse".to_string()],
            "the one thing that fits is found at limit {limit}, and none of the mistyped crowd is"
        );
    }
}

/// **A pinned hit is a hit, so the type filter governs it too.**
///
/// An exact naming of an entity is prepended to the answer, and that path
/// consults the text alone. Left ungoverned it defeats the whole strict
/// question: a caller asking *which of these ARE deliveries* gets back a
/// thing that is not one, and gets it with no answer attached, so the gap
/// is not even reported.
///
/// Three things all answer to the same name here and only one fits, so
/// every read below asserts both halves at once — the one that fits is
/// there, the ones that do not are gone. A bare absence would pass over an
/// empty answer.
#[tokio::test]
async fn a_type_filter_governs_the_pinned_hits_too() {
    use jojobot_domain::memory::types::{Field as Key, ValueType};
    let delivery = DeclaredType::new(
        "delivery",
        vec![
            Key::required("arrives", ValueType::Date),
            Key::required("crates", ValueType::Number),
        ],
    );

    let carrying = |home: &str, keys: &[(&str, &str)]| Fact {
        fields: keys
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        ..fact(
            home,
            "f1",
            "an ordinary claim, with keys on it",
            date(2026, 1, 1),
        )
    };
    // Every one of them answers to "Beta", so every one of them pins.
    let answers_to_beta = |id: &str, name: &str| Entity {
        aliases: vec!["Beta".into()],
        ..entity(id, name)
    };
    let index = index_of(vec![
        scan(
            "doc-milhouse",
            Some(answers_to_beta("person:milhouse", "Milhouse")),
            "",
            vec![carrying(
                "person:milhouse",
                &[("arrives", "2026-08-10"), ("crates", "4")],
            )],
        ),
        scan(
            "doc-beta",
            Some(entity("person:beta", "Beta")),
            "",
            vec![carrying("person:beta", &[("arrives", "2026-08-11")])],
        ),
        scan(
            "doc-maude",
            Some(answers_to_beta("person:maude", "Maude")),
            "",
            vec![fact(
                "person:maude",
                "f1",
                "an ordinary claim, with no keys on it",
                date(2026, 1, 1),
            )],
        ),
    ]);

    let things = |query: SearchQuery| -> Vec<(String, Option<Vec<String>>)> {
        let mut found: Vec<(String, Option<Vec<String>>)> = index
            .search(&query)
            .expect("search ok")
            .iter()
            .filter_map(|hit| match hit {
                Hit::Entity {
                    entity, answers, ..
                } => Some((
                    entity.id.to_string(),
                    answers.as_deref().map(|m| m.lacking.clone()),
                )),
                _ => None,
            })
            .collect();
        found.sort();
        found
    };

    assert_eq!(
        things(SearchQuery {
            fits_type: Some(delivery.clone()),
            ..SearchQuery::text("Beta")
        }),
        vec![("person:milhouse".to_string(), Some(Vec::new()))],
        "the strict question keeps only the thing carrying every key, \
             however it reached the answer",
    );

    assert_eq!(
        things(SearchQuery {
            answers_type: Some(delivery.clone()),
            ..SearchQuery::text("Beta")
        }),
        vec![
            ("person:beta".to_string(), Some(vec!["crates".to_string()])),
            ("person:milhouse".to_string(), Some(Vec::new())),
        ],
        "the tolerant question keeps the partial thing ONCE, saying what it \
             lacks, drops the thing carrying no key at all, and keeps the whole one",
    );
}

/// 🚨 **A retraction written before the `retracts` key existed reads as an
/// archived claim, not as a retracted one.**
///
/// The index marks a claim retracted only when a sibling record carries
/// `retracts` pointing at it. A claim archived by the old retraction has no such
/// partner, so the default search serves it, below the active claims. **The
/// literal key is written here on purpose**: it is stored on records, so a
/// rename of the constant would leave every older record unmarked and nothing
/// in this process would notice.
///
/// The partnered claim is in the same document, so the case moves when the key
/// is the only difference.
#[test]
fn a_retraction_with_no_retracts_partner_reads_as_archived_not_retracted() {
    let index = FullTextIndex::open().expect("index opens");
    let day = "2026-08-10".parse().expect("a civil date");
    let standing = fact("person:milhouse", "f1", "the committee meets", day);
    let old_shape = Fact {
        status: FactStatus::Archived,
        ..fact("person:milhouse", "f2", "the committee met weekly", day)
    };
    let partnered = Fact {
        status: FactStatus::Archived,
        ..fact("person:milhouse", "f3", "the committee met daily", day)
    };
    let partner = Fact {
        fields: [("retracts".to_string(), "person:milhouse#f3".to_string())].into(),
        ..fact("person:milhouse", "f4", "taken back: never true", day)
    };
    index
        .ingest_all(
            &[DocScan {
                doc_id: "outline-uuid-1".into(),
                title: "Milhouse".into(),
                prose: String::new(),
                entity: Some(entity("person:milhouse", "Milhouse")),
                facts: vec![standing, old_shape, partnered, partner],
                fields: Default::default(),
                owner: None,
                field_links: Default::default(),
                unmapped: Vec::new(),
            }],
            index.reading_begins(),
            &Default::default(),
        )
        .expect("memory ingested");

    let ids = |query: SearchQuery| -> Vec<String> {
        index
            .search(&query)
            .expect("search ok")
            .iter()
            .filter_map(|h| match h {
                Hit::Fact { fact, .. } => Some(fact.id.0.clone()),
                _ => None,
            })
            .collect()
    };
    let default = ids(SearchQuery {
        text: Some("committee".into()),
        ..SearchQuery::default()
    });
    let at = |id: &str| default.iter().position(|seen| seen == id);

    assert!(
        at("f1").is_some() && at("f1") < at("f2") && at("f2").is_some(),
        "the old-shape claim is served below the one that stands: {default:?}"
    );
    assert!(
        at("f3").is_none(),
        "the claim a `retracts` partner takes back is left out: {default:?}"
    );
    let archived = ids(SearchQuery {
        text: Some("committee".into()),
        status: Some(FactStatus::Archived),
        ..SearchQuery::default()
    });
    assert!(
        archived.contains(&"f3".to_string()) && archived.contains(&"f2".to_string()),
        "status archived reads both: {archived:?}"
    );
}

/// 🚨 **A summary never outranks the words it summarises.**
///
/// Measured in a paid run, not argued: an assistant filed the operator's
/// own message and wrote a gloss of it. **The gloss came back complete and
/// the words themselves came back truncated**, and on a later query the
/// gloss ranked first — five months after it had stopped being true.
///
/// ⛔️ **Not deletion and not hiding.** A derivation is a legitimate answer
/// and stays reachable; it just does not get to speak over its own source.
///
/// **The derivation is deliberately the STRONGER match here.** Without the
/// demotion it wins on relevance alone, so the ordering below is the
/// demotion's doing rather than the scorer's — the same trap the session
/// case had to design around.
#[test]
fn a_derivation_ranks_below_the_testimony_about_the_same_subject() {
    let index = FullTextIndex::open().expect("index opens");
    let day = "2026-08-10".parse().expect("a civil date");
    let spoken = Fact {
        provenance: Provenance::Testimony,
        standing: Standing::Settled,
        ..fact(
            "person:milhouse",
            "f1",
            "the committee meets on Tuesdays",
            day,
        )
    };
    let gloss = Fact {
        derived_from: Some(jojobot_domain::memory::FactAddress::new(
            EntityId("person:milhouse".into()),
            jojobot_domain::memory::FactId("f1".into()),
        )),
        ..fact(
            "person:milhouse",
            "f2",
            "committee committee committee — meets weekly, Tuesdays, per the note",
            day,
        )
    };
    index
        .ingest_all(
            &[DocScan {
                doc_id: "outline-uuid-1".into(),
                title: "Milhouse".into(),
                prose: String::new(),
                entity: Some(entity("person:milhouse", "Milhouse")),
                facts: vec![spoken, gloss],
                fields: Default::default(),
                owner: None,
                field_links: Default::default(),
                unmapped: Vec::new(),
            }],
            index.reading_begins(),
            &Default::default(),
        )
        .expect("memory ingested");

    let found = index
        .search(&SearchQuery {
            text: Some("committee".into()),
            ..SearchQuery::default()
        })
        .expect("search ok");

    let at = |id: &str| {
        found.iter().position(|h| match h {
            Hit::Fact { fact, .. } => fact.id.0 == id,
            _ => false,
        })
    };
    let words = at("f1").expect("the testimony matched, or there is nothing to rank against");
    let derived = at("f2").expect(
        "the derivation must stay reachable — this is a demotion, \
                                       never a filter",
    );
    assert!(
        words < derived,
        "a derivation outranked the testimony it was worked out from: {found:?}",
    );

    // **And it is a demotion, not a burial.** A derivation is still about
    // the world, where a run is about the work, so it keeps its place above
    // one. Without this, pushing the constant up until a gloss sits below
    // everything would pass the assertion above and quietly turn a ranking
    // rule into a filter.
    index
        .ingest_sessions(&[run(
            "s-gamma",
            "bot:gamma",
            "the committee slice",
            "committee committee committee committee",
        )])
        .expect("sessions ingested");
    let with_a_run = index
        .search(&SearchQuery {
            text: Some("committee".into()),
            asked_by: Some(EntityId("bot:gamma".into())),
            ..SearchQuery::default()
        })
        .expect("search ok");
    let derived_now = with_a_run
        .iter()
        .position(|h| matches!(h, Hit::Fact { fact, .. } if fact.derived_from.is_some()))
        .expect("the derivation is still reachable");
    let session_now = with_a_run
        .iter()
        .position(|h| matches!(h, Hit::Session { .. }))
        .expect("the session matched too, or there is nothing to rank against");
    assert!(
        derived_now < session_now,
        "a derivation was pushed below a session, so the demotion has become a burial: \
             {with_a_run:?}",
    );
}

/// 🚨 **A derivation says when the claim under it was archived.**
///
/// The ranking demotion is not enough on its own: a gloss that still ranks
/// is still served, and a reader has no way to tell one whose source
/// stands from one whose source was archived. **The store holds the
/// answer and no hit carried it.**
///
/// ⭐ **The signal is the source's own status.** One value now covers a
/// source taken back with no replacement and a source a later claim
/// replaced — two fixtures below reach `Archived` by different roads
/// (one directly, one through a claim that then names it as
/// [`Fact::derived_from`]) and both report the same standing, which is
/// the point: nothing downstream needs to tell them apart.
///
/// ⚠️ **A stale one and a fresh one in the SAME read**, because a marker
/// that always fires is noise and one that never fires is not measuring.
/// The plain claim is the third: not derived from anything is an absence,
/// never a verdict.
#[test]
fn a_derivation_says_whether_the_claim_under_it_still_stands() {
    let index = FullTextIndex::open().expect("index opens");
    let day = "2026-08-10".parse().expect("a civil date");
    let at = |home: &str, id: &str| {
        jojobot_domain::memory::FactAddress::new(
            EntityId(home.into()),
            jojobot_domain::memory::FactId(id.into()),
        )
    };
    let stands = fact("person:milhouse", "f1", "the committee meets", day);
    let withdrawn = Fact {
        status: FactStatus::Archived,
        ..fact("person:milhouse", "f2", "the committee is disbanded", day)
    };
    let on_solid_ground = Fact {
        derived_from: Some(at("person:milhouse", "f1")),
        ..fact("person:milhouse", "f3", "the committee is weekly", day)
    };
    let left_hanging = Fact {
        derived_from: Some(at("person:milhouse", "f2")),
        ..fact("person:milhouse", "f4", "the committee is over", day)
    };
    // **A source the index does not hold.** Not the same answer as a source
    // that stands: nobody read it, so nobody can vouch for it.
    let pointing_nowhere = Fact {
        derived_from: Some(at("person:ralph", "f9")),
        ..fact("person:milhouse", "f5", "the committee moved rooms", day)
    };
    // **Archived by replacement, not by being taken back.** A later
    // claim named this one as its source, so the source did not stand —
    // reaching `Archived` the other road from `withdrawn` above.
    let replaced = Fact {
        status: FactStatus::Archived,
        ..fact("person:milhouse", "f7", "the committee met monthly", day)
    };
    let read_off_it = Fact {
        derived_from: Some(at("person:milhouse", "f7")),
        ..fact("person:milhouse", "f8", "the committee is infrequent", day)
    };
    let plain = fact("person:milhouse", "f6", "the committee has a chair", day);
    index
        .ingest_all(
            &[DocScan {
                doc_id: "outline-uuid-1".into(),
                title: "Milhouse".into(),
                prose: String::new(),
                entity: Some(entity("person:milhouse", "Milhouse")),
                facts: vec![
                    stands,
                    withdrawn,
                    on_solid_ground,
                    left_hanging,
                    pointing_nowhere,
                    replaced,
                    read_off_it,
                    plain,
                ],
                fields: Default::default(),
                owner: None,
                field_links: Default::default(),
                unmapped: Vec::new(),
            }],
            index.reading_begins(),
            &Default::default(),
        )
        .expect("memory ingested");
    let found = index
        .search(&SearchQuery {
            text: Some("committee".into()),
            limit: 20,
            ..SearchQuery::default()
        })
        .expect("search ok");
    let standing_of = |id: &str| {
        found
            .iter()
            .find_map(|h| match h {
                Hit::Fact { fact, source, .. } if fact.id.0 == id => Some(*source),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{id} is not in the answer: {found:?}"))
    };

    assert_eq!(
        standing_of("f3"),
        Some(SourceStanding::Stands),
        "a derivation whose source stands was not said to stand",
    );
    assert_eq!(
        standing_of("f4"),
        Some(SourceStanding::Archived),
        "a derivation outlived the claim it was worked out from and said nothing",
    );
    assert_eq!(
        standing_of("f5"),
        Some(SourceStanding::Unreadable),
        "a source nobody has read was vouched for by silence",
    );
    assert_eq!(
        standing_of("f8"),
        Some(SourceStanding::Archived),
        "a derivation whose source was replaced was reported as resting on one that stands",
    );
    assert_eq!(
        standing_of("f6"),
        None,
        "a claim derived from nothing was given a verdict about a source it has not got",
    );
}

/// **The payload and the index agree about what is a link — checked, not
/// conventional.**
///
/// An event's references live in the payload and are projected into the
/// index; the row's own edge column knows nothing about them. That split is
/// the right one — the payload is the general form and the edge column the
/// special case left from before fields existed — but a split held together
/// by convention reads fine today and is a bug in eighteen months. So it is
/// an invariant with a test on it: every payload value that is an entity
/// handle is walkable, and every value that is not is not.
///
/// **Whatever its key.** `ref` is the unnamed member of a family, and
/// `mechanic=person:contract-x` is the same link with the key doing the annotating.
/// A projection keyed on the literal word `ref` passes every test written
/// against unnamed references and silently drops every named one.
#[tokio::test]
async fn every_payload_value_that_is_a_handle_is_walkable_and_nothing_else_is() {
    let event = Fact {
        fields: [
            // Named, and it must walk exactly as the unnamed one does.
            ("mechanic".to_string(), "person:milhouse".to_string()),
            // Not handles: these must NOT become edges.
            ("mood".to_string(), "delighted".to_string()),
            ("nearly".to_string(), "person:".to_string()),
        ]
        .into(),
        refs: vec![EntityId("place:daredevil-gorge".into())],
        field_links: [("mechanic".into(), vec![EntityId("person:milhouse".into())])].into(),
        ..fact("person:alpha", "f1", "the kiln was lit", date(2026, 1, 1))
    };
    let index = index_of(vec![scan(
        "doc-1",
        Some(entity("person:alpha", "Alpha")),
        "Alpha's page.",
        vec![event.clone()],
    )]);
    let walks = |object: &str| {
        !index
            .search(&SearchQuery {
                edge: Some(EdgeFilter {
                    shape: None,
                    object: EntityId(object.into()),
                }),
                ..Default::default()
            })
            .expect("search ok")
            .is_empty()
    };

    assert!(
        walks("place:daredevil-gorge"),
        "the unnamed reference is walkable"
    );
    assert!(
        walks("person:milhouse"),
        "…and so is the NAMED one, which is the case nothing else here covers"
    );
    // **The "and nothing else" half is asserted in the domain**, by
    // `any_value_that_is_a_handle_is_a_link_whatever_its_key`, and it has
    // to be: a value like "delighted" or "person:" is not a well-formed
    // handle, so the query layer refuses to be asked about it at all. That
    // refusal is the right behaviour and it means the index cannot be
    // interrogated for a link it should never have made — `linked()` is
    // where that boundary is observable.

    // …and they are `connection`s: the link is admitted, never asserted.
    assert!(
        index
            .search(&SearchQuery {
                edge: Some(EdgeFilter {
                    shape: Some(EdgeShape::About),
                    object: EntityId("person:milhouse".into()),
                }),
                ..Default::default()
            })
            .expect("search ok")
            .is_empty(),
        "an event's link must not answer a query for an asserted `about`"
    );
}

/// **A shape and an object are asked about together, because a fact can now
/// carry several edges.**
///
/// The two were independent fields, which was harmless while a fact had at
/// most one edge and is not any more: a fact located at one place and
/// linked by its payload to a person would match `shape=location AND
/// object=that person`. Neither half is wrong on its own, which is exactly
/// why the pair is what gets indexed.
#[tokio::test]
async fn a_shape_filter_does_not_match_a_different_edges_object() {
    let mixed = Fact {
        // **`about`, deliberately.** The kind-constrained shapes cannot
        // demonstrate this: `location` + a person is refused by the query
        // guard before any matching happens, so the confusion is
        // unreachable there. `about` and `connection` both take any kind,
        // which is exactly where an uncorrelated shape and object would
        // quietly answer the wrong question.
        edge: Some(Edge::new(
            EdgeShape::About,
            EntityId("topic:widgets".into()),
        )),
        fields: Default::default(),
        refs: vec![EntityId("person:milhouse".into())],
        ..fact("person:alpha", "f1", "the kiln was lit", date(2026, 1, 1))
    };
    let index = index_of(vec![scan(
        "doc-1",
        Some(entity("person:alpha", "Alpha")),
        "Alpha's page.",
        vec![mixed],
    )]);
    let ask = |shape, object: &str| {
        index
            .search(&SearchQuery {
                edge: Some(EdgeFilter {
                    shape: Some(shape),
                    object: EntityId(object.into()),
                }),
                ..Default::default()
            })
            .expect("search ok")
    };

    assert!(
        !ask(EdgeShape::About, "topic:widgets").is_empty(),
        "the pair that exists is found"
    );
    assert!(
        !ask(EdgeShape::Connection, "person:milhouse").is_empty(),
        "…and so is the other one"
    );
    assert!(
        ask(EdgeShape::About, "person:milhouse").is_empty(),
        "a shape from one edge must not combine with an object from another"
    );
    assert!(
        ask(EdgeShape::Connection, "topic:widgets").is_empty(),
        "…in either direction"
    );
}

/// **An untyped edge is walkable, or rule 98 is unimplemented.**
///
/// The whole claim of the fifth shape is that deferring what a link MEANS
/// does not defer that it EXISTS. A `connection` that could not be followed
/// would be a note-to-self rather than an edge, and "the pointer is real,
/// only its nature is deferred" would be a sentence with nothing under it.
///
/// **Both ways of asking**, because they fail differently. Asking for the
/// shape by name proves it was indexed under its own token; asking with no
/// shape at all proves it is in the general connected-to answer rather than
/// only findable by somebody who already knew to ask for `connection` —
/// which is the query a reader actually writes when the question is "what
/// touches this?".
#[tokio::test]
async fn an_untyped_edge_is_walkable_like_any_other() {
    let linked = Fact {
        edge: Some(Edge::new(
            EdgeShape::Connection,
            EntityId("place:shelbyville".into()),
        )),
        ..fact(
            "person:alpha",
            "f1",
            "was there when it happened",
            date(2026, 1, 1),
        )
    };
    let index = index_of(vec![scan(
        "doc-1",
        Some(entity("person:alpha", "Alpha")),
        "Alpha's page.",
        vec![linked.clone()],
    )]);
    let alpha = EntityRef::resolved(&entity("person:alpha", "Alpha"));
    let expected = vec![Hit::Fact {
        fact: Box::new(linked),
        subject: alpha.clone(),
        home: alpha,
        source: None,
        superseded_by: None,
    }];

    for shape in [Some(EdgeShape::Connection), None] {
        let hits = index
            .search(&SearchQuery {
                edge: Some(EdgeFilter {
                    shape,
                    object: EntityId("place:shelbyville".into()),
                }),
                ..Default::default()
            })
            .expect("search ok");
        assert_eq!(hits, expected, "shape filter {shape:?} did not walk it");
    }

    // **And it is not quietly an `about`.** Asking for the asserted shape
    // must not return the admitted one, or the distinction the fifth shape
    // exists for is erased at exactly the point somebody reads it.
    let as_about = index
        .search(&SearchQuery {
            edge: Some(EdgeFilter {
                shape: Some(EdgeShape::About),
                object: EntityId("place:shelbyville".into()),
            }),
            ..Default::default()
        })
        .expect("search ok");
    assert!(
        as_about.is_empty(),
        "an admitted link answered a query for an asserted one: {as_about:?}"
    );
}

/// An edge filter is a filter, not a text match: it finds the fact carrying
/// the edge and not the one that merely names the object.
#[tokio::test]
async fn an_edge_filter_beats_a_prose_mention() {
    let edged = Fact {
        edge: Some(Edge::new(
            EdgeShape::Location,
            EntityId("place:shelbyville".into()),
        )),
        ..fact(
            "person:alpha",
            "f1",
            "spending the winter away",
            date(2026, 1, 1),
        )
    };
    let index = index_of(vec![scan(
        "doc-1",
        Some(entity("person:alpha", "Alpha")),
        "Alpha talks about shelbyville constantly and has never been.",
        vec![
            edged.clone(),
            fact(
                "person:alpha",
                "f2",
                "wants to visit shelbyville someday",
                date(2026, 1, 2),
            ),
        ],
    )]);

    let hits = index
        .search(&SearchQuery {
            edge: Some(EdgeFilter {
                shape: Some(EdgeShape::Location),
                object: EntityId("place:shelbyville".into()),
            }),
            ..Default::default()
        })
        .expect("search ok");
    let alpha = EntityRef::resolved(&entity("person:alpha", "Alpha"));
    assert_eq!(
        hits,
        vec![Hit::Fact {
            fact: Box::new(edged),
            subject: alpha.clone(),
            home: alpha,
            source: None,
            superseded_by: None,
        }],
        "got {hits:?}"
    );
}
