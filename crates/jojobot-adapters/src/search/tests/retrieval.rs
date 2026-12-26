//! Ranking and the payload a search returns.

use super::*;

/// Disjoint questions share one corpus. The paired claims keep the same text and
/// dates as the individual ranking witnesses, so an order assertion still has a
/// competing match. Document ids deliberately differ from entity handles.
fn question_corpus() -> IndexOver {
    let alpha = "person:alpha";
    let day = date(2026, 8, 25);
    index_of(vec![
        scan(
            "doc-alpha",
            entity(alpha, "Alpha"),
            "",
            vec![
                fact(alpha, "f1", "winter kayak trip", date(2024, 1, 1)),
                fact(alpha, "f2", "spring kayak trip", date(2026, 1, 1)),
                fact(alpha, "f3", "bakes sourdough bread", date(2026, 1, 1)),
                fact(alpha, "f4", "bakes almond cake", date(2026, 1, 2)),
                fact(alpha, "f5", "alpha bought the bike", day).with_attributes(ClaimAttributes {
                    happened_at: Some(date(2020, 1, 1)),
                    ..Default::default()
                }),
                fact(alpha, "f6", "alpha bought the pump", day).with_attributes(ClaimAttributes {
                    happened_at: Some(date(2026, 8, 24)),
                    ..Default::default()
                }),
            ],
        ),
        // The long label dilutes the entity's relevance; the pin must beat the
        // terse facts rather than merely agreeing with the text scorer.
        scan(
            "doc-guild",
            entity(
                "org:contract-guild",
                "Guild of the Northern Riverside Makers and Menders",
            ),
            "",
            vec![
                fact("org:contract-guild", "f1", "guild", date(2026, 1, 1)),
                fact("org:contract-guild", "f2", "guild night", date(2026, 1, 2)),
            ],
        ),
        scan(
            "doc-homer",
            Entity {
                aliases: vec!["Max Power".into()],
                ..entity("person:homer", "Homer Simpson")
            },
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
            entity("person:milhouse", "Milhouse"),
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

/// **The read-side leak, closed.** A detail that lives only in a doc's prose —
/// nobody filed it as a fact — comes back in the same ranked list as the fact
/// and entity hits. Without this, "it's in the doc" means "it is gone".
#[tokio::test]
async fn a_match_only_in_prose_comes_back_beside_the_other_hits() {
    let alpha = entity("person:alpha", "Alpha");
    let index = index_of(vec![scan(
        "doc-1",
        alpha.clone(),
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
        scan("doc-1", bart.clone(), "", vec![]),
        scan("doc-2", milhouse.clone(), "", vec![]),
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

/// An entity's edges are the ones its **facts** draw, wherever those rows are
/// homed — and only its own.
#[tokio::test]
async fn entity_hits_carry_the_edges_of_their_own_facts_only() {
    let alpha = entity("person:alpha", "Alpha");
    let beta = entity("person:beta", "Beta");
    let shelbyville = Edge::new(EdgeShape::Location, EntityId("place:shelbyville".into()));
    let guild = Edge::new(EdgeShape::Membership, EntityId("org:contract-guild".into()));
    let index = index_of(vec![
        scan(
            "doc-1",
            alpha.clone(),
            "",
            vec![
                fact("person:alpha", "f1", "wintering", date(2026, 1, 1))
                    .with_edge(Some(shelbyville.clone())),
            ],
        ),
        scan(
            "doc-2",
            beta.clone(),
            "",
            vec![
                fact("person:beta", "f1", "joined up", date(2026, 1, 2))
                    .with_edge(Some(guild.clone())),
            ],
        ),
    ]);

    let edges_for = |handle: &EntityId| -> Vec<Edge> {
        index
            .search(&SearchQuery {
                include_links: true,
                ..SearchQuery::text(handle.as_str())
            })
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
    assert_eq!(edges_for(&beta.id), vec![guild], "and no other thing's");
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
        neighbor.clone(),
        "Keeps a spare key under the third flowerpot; it came up once and never got filed.",
        vec![
            fact(
                "person:ned-flanders",
                "f1",
                "opens on the first Sunday",
                date(2026, 1, 1),
            )
            .with_edge(Some(shop.clone())),
        ],
    )]);

    let hits = index
        .search(&SearchQuery {
            include_links: true,
            ..SearchQuery::text("flowerpot")
        })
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

/// **A hit is what the State holds when the search answers, not what the index was written
/// from.** The State moves on and nothing tells the index: the thing answers with its new
/// name, the claim with its new words, and a claim no longer served at its address is no hit.
#[test]
fn a_hit_is_filled_from_the_state_as_it_stands() {
    let alpha = |name: &str, claims: &[(&str, &str)]| {
        scan(
            "doc-alpha",
            entity("person:alpha", name),
            "",
            claims
                .iter()
                .map(|(id, words)| fact("person:alpha", id, words, date(2026, 1, 1)))
                .collect(),
        )
    };
    let index = index_of(vec![alpha(
        "Alpha",
        &[("f1", "brought sourdough"), ("f2", "sourdough twice")],
    )]);
    let found = || -> Vec<(Option<String>, String)> {
        index
            .search(&SearchQuery::text("sourdough"))
            .expect("search ok")
            .iter()
            .filter_map(|hit| match hit {
                Hit::Fact { home, fact, .. } => Some((home.name.clone(), fact.content.clone())),
                _ => None,
            })
            .collect()
    };
    assert_eq!(found().len(), 2, "both claims answer: {:?}", found());

    index.moves_to(&[alpha("Thrillhouse", &[("f1", "brought rye")])]);
    assert_eq!(
        found(),
        vec![(Some("Thrillhouse".to_string()), "brought rye".to_string())]
    );
}

/// A `kind:slug` handle is an ordinary query, not query syntax. tantivy's own
/// parser reads `person:` as a field name and errors — which would make the
/// most natural query in this system a hard failure.
#[tokio::test]
async fn a_handle_shaped_query_is_not_query_syntax() {
    let index = index_of(vec![scan(
        "doc-1",
        entity("person:alpha", "Alpha"),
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
        entity("person:alpha", "Alpha"),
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
    let hedged = fact(
        "person:alpha",
        "f1",
        "alpha may be moving",
        date(2026, 1, 1),
    )
    .with_standing(Standing::Open);
    let settled = fact("person:alpha", "f2", "alpha moved", date(2026, 1, 2))
        .with_standing(Standing::Settled);
    let index = index_of(vec![scan(
        "doc-1",
        entity("person:alpha", "Alpha"),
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
                entity(
                    &format!(
                        "thing:{}-{}",
                        "q".repeat(n / 20 + 1),
                        "r".repeat(n % 20 + 1)
                    ),
                    "Plain",
                ),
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
            entity(handle, "Somebody Else"),
            "",
            vec![
                fact(
                    handle,
                    "f1",
                    "an ordinary claim, with keys on it",
                    date(2026, 1, 1),
                )
                .with_fields(
                    keys.into_iter()
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .collect(),
                ),
            ],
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
            entity(handle, "Somebody Else"),
            "",
            vec![
                fact(
                    handle,
                    "f1",
                    "an ordinary claim, with keys on it",
                    date(2026, 1, 1),
                )
                .with_fields(keys.into_iter().collect()),
            ],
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
            entity(handle, "Somebody Else"),
            "",
            vec![
                fact(
                    handle,
                    "f1",
                    "an ordinary claim, with keys on it",
                    date(2026, 1, 1),
                )
                .with_fields(keys.into_iter().collect()),
            ],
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

    let carrying = |home: &str, keys: &[(&str, &str)]| {
        fact(
            home,
            "f1",
            "an ordinary claim, with keys on it",
            date(2026, 1, 1),
        )
        .with_fields(
            keys.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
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
            answers_to_beta("person:milhouse", "Milhouse"),
            "",
            vec![carrying(
                "person:milhouse",
                &[("arrives", "2026-08-10"), ("crates", "4")],
            )],
        ),
        scan(
            "doc-beta",
            entity("person:beta", "Beta"),
            "",
            vec![carrying("person:beta", &[("arrives", "2026-08-11")])],
        ),
        scan(
            "doc-maude",
            answers_to_beta("person:maude", "Maude"),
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
    let day = "2026-08-10".parse().expect("a civil date");
    let standing = fact("person:milhouse", "f1", "the committee meets", day);
    let old_shape = fact("person:milhouse", "f2", "the committee met weekly", day)
        .with_status(FactStatus::Archived);
    let partnered = fact("person:milhouse", "f3", "the committee met daily", day)
        .with_status(FactStatus::Archived);
    let partner = fact("person:milhouse", "f4", "taken back: never true", day)
        .with_fields([("retracts".to_string(), "person:milhouse#f3".to_string())].into());
    let index = index_of(vec![scan(
        "doc-1",
        entity("person:milhouse", "Milhouse"),
        "",
        vec![standing, old_shape, partnered, partner],
    )]);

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
    let day = "2026-08-10".parse().expect("a civil date");
    let spoken = fact(
        "person:milhouse",
        "f1",
        "the committee meets on Tuesdays",
        day,
    )
    .with_provenance(Provenance::Testimony)
    .with_standing(Standing::Settled);
    let gloss = fact(
        "person:milhouse",
        "f2",
        "committee committee committee — meets weekly, Tuesdays, per the note",
        day,
    )
    .with_derived_from(Some(jojobot_domain::memory::FactAddress::new(
        EntityId("person:milhouse".into()),
        jojobot_domain::memory::FactId("f1".into()),
    )));
    let index = index_of(vec![scan(
        "doc-1",
        entity("person:milhouse", "Milhouse"),
        "",
        vec![spoken, gloss],
    )]);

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
        .runs(&[run(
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
    let day = "2026-08-10".parse().expect("a civil date");
    let at = |home: &str, id: &str| {
        jojobot_domain::memory::FactAddress::new(
            EntityId(home.into()),
            jojobot_domain::memory::FactId(id.into()),
        )
    };
    let stands = fact("person:milhouse", "f1", "the committee meets", day);
    let withdrawn = fact("person:milhouse", "f2", "the committee is disbanded", day)
        .with_status(FactStatus::Archived);
    let on_solid_ground = fact("person:milhouse", "f3", "the committee is weekly", day)
        .with_derived_from(Some(at("person:milhouse", "f1")));
    let left_hanging = fact("person:milhouse", "f4", "the committee is over", day)
        .with_derived_from(Some(at("person:milhouse", "f2")));
    // **A source the State does not hold**, which an imported claim can name. Nobody can
    // vouch for it.
    let pointing_nowhere = fact("person:milhouse", "f5", "the committee moved rooms", day)
        .with_derived_from(Some(at("person:ralph", "f9")));
    // **Archived by replacement, not by being taken back.** A later
    // claim named this one as its source, so the source did not stand —
    // reaching `Archived` the other road from `withdrawn` above.
    let replaced = fact("person:milhouse", "f7", "the committee met monthly", day)
        .with_status(FactStatus::Archived);
    let read_off_it = fact("person:milhouse", "f8", "the committee is infrequent", day)
        .with_derived_from(Some(at("person:milhouse", "f7")));
    let plain = fact("person:milhouse", "f6", "the committee has a chair", day);
    let index = index_of(vec![scan(
        "doc-1",
        entity("person:milhouse", "Milhouse"),
        "",
        vec![
            stands,
            withdrawn,
            on_solid_ground,
            left_hanging,
            pointing_nowhere,
            replaced,
            read_off_it,
            plain,
        ],
    )]);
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
    let event = fact("person:alpha", "f1", "the kiln was lit", date(2026, 1, 1))
        .with_fields(
            [
                // Named, and it must walk exactly as the unnamed one does.
                ("mechanic".to_string(), "person:milhouse".to_string()),
                // Not handles: these must NOT become edges.
                ("mood".to_string(), "delighted".to_string()),
                ("nearly".to_string(), "person:".to_string()),
            ]
            .into(),
        )
        .with_refs(vec![EntityId("place:daredevil-gorge".into())])
        .with_field_links([("mechanic".into(), vec![EntityId("person:milhouse".into())])].into());
    let index = index_of(vec![scan(
        "doc-1",
        entity("person:alpha", "Alpha"),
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
    let mixed = fact("person:alpha", "f1", "the kiln was lit", date(2026, 1, 1))
        // **`about`, deliberately.** The kind-constrained shapes cannot
        // demonstrate this: `location` + a person is refused by the query
        // guard before any matching happens, so the confusion is
        // unreachable there. `about` and `connection` both take any kind,
        // which is exactly where an uncorrelated shape and object would
        // quietly answer the wrong question.
        .with_edge(Some(Edge::new(
            EdgeShape::About,
            EntityId("topic:widgets".into()),
        )))
        .with_fields(Default::default())
        .with_refs(vec![EntityId("person:milhouse".into())]);
    let index = index_of(vec![scan(
        "doc-1",
        entity("person:alpha", "Alpha"),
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
    let linked = fact(
        "person:alpha",
        "f1",
        "was there when it happened",
        date(2026, 1, 1),
    )
    .with_edge(Some(Edge::new(
        EdgeShape::Connection,
        EntityId("place:shelbyville".into()),
    )));
    let index = index_of(vec![scan(
        "doc-1",
        entity("person:alpha", "Alpha"),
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
    let edged = fact(
        "person:alpha",
        "f1",
        "spending the winter away",
        date(2026, 1, 1),
    )
    .with_edge(Some(Edge::new(
        EdgeShape::Location,
        EntityId("place:shelbyville".into()),
    )));
    let index = index_of(vec![scan(
        "doc-1",
        entity("person:alpha", "Alpha"),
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

#[test]
fn related_uses_rare_active_words_only() {
    let mut wrong = Vec::new();
    let fair = "event:wagstaff-fair";
    let college = "org:quahog-community-college";
    for (word, copies, active, archived, expected) in [
        ("certificate", 1, true, false, 1),
        ("certificate", 0, true, false, 0),
        ("certificate", 2, true, false, 2),
        ("certificate", 3, true, false, 0),
        ("certificate", 4, true, false, 0),
        ("certificate", 1, false, false, 0),
        ("certificate", 1, true, true, 0),
    ] {
        let mut scans = vec![scan(
            "fair",
            entity(fair, "Wagstaff Fair"),
            "",
            vec![fact(fair, "f1", word, date(2026, 4, 1))],
        )];
        for (n, id) in [college, "person:alpha", "person:beta", "person:gamma"]
            .into_iter()
            .take(copies)
            .enumerate()
        {
            let mut claim = fact(id, "f1", word, date(2026, 6, 1));
            if !active {
                claim.status = FactStatus::Archived;
            }
            let mut target = entity(id, "Alpha");
            if archived {
                target.archived = Some(Archived {
                    reason: "a mistaken write".into(),
                    at: jiff::Timestamp::constant(1_780_000_000, 0),
                });
            }
            scans.push(scan(&format!("doc-{n}"), target, "", vec![claim]));
        }
        let index = index_of(scans);
        let hits = index.related(&EntityId(fair.into())).unwrap();
        let named = hits.first().map(|hit| hit.id.as_str());
        if hits.len() != expected || (expected == 1 && named != Some(college)) {
            wrong.push(format!(
                "copies={copies} active={active} archived={archived}: {named:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "rows that went wrong: {wrong:?}");
}

/// A thing that is joined to the subject from its own end, or by the tree, is already linked.
#[test]
fn related_skips_what_is_joined_from_the_other_end() {
    let mut wrong = Vec::new();
    let fair = "event:wagstaff-fair";
    let other = "person:alpha";
    for (how, expected) in ["unlinked", "refers", "parent", "child"]
        .into_iter()
        .zip([1, 0, 0, 0])
    {
        let mut fair_entity = entity(fair, "Wagstaff Fair");
        let mut peer = entity(other, "Alpha");
        let mut claim = fact(other, "f1", "certificate", date(2026, 6, 1));
        match how {
            "refers" => claim.refs = vec![EntityId(fair.into())],
            "parent" => fair_entity.parent = Some(EntityId(other.into())),
            "child" => peer.parent = Some(EntityId(fair.into())),
            _ => {}
        }
        let index = index_of(vec![
            scan(
                "fair",
                fair_entity,
                "",
                vec![fact(fair, "f1", "certificate", date(2026, 4, 1))],
            ),
            scan("peer", peer, "", vec![claim]),
        ]);
        let hits = index.related(&EntityId(fair.into())).unwrap();
        if hits.len() != expected {
            wrong.push(format!("{how}: {} named", hits.len()));
        }
    }
    assert!(wrong.is_empty(), "rows that went wrong: {wrong:?}");
}

/// **The same question of the same index answers the same things every time**, when
/// there are more equally rare words than the lookup asks for and each is shared
/// with another thing.
#[test]
fn related_answers_the_same_things_for_equally_rare_words() {
    let fair = "event:wagstaff-fair";
    let shared = [
        ("person:alpha", "kettle"),
        ("person:beta", "lantern"),
        ("person:gamma", "walrus"),
        ("person:delta", "ukulele"),
        ("person:epsilon", "trombone"),
        ("person:zeta", "igloo"),
        ("person:eta", "pelican"),
        ("person:theta", "cactus"),
        ("person:iota", "magnet"),
        ("person:kappa", "harpoon"),
        ("person:lambda", "bagpipe"),
        ("person:omega", "volcano"),
    ];
    let words: Vec<_> = shared.iter().map(|(_, word)| *word).collect();
    let mut scans = vec![scan(
        "fair",
        entity(fair, "Wagstaff Fair"),
        "",
        vec![fact(fair, "f1", &words.join(" "), date(2026, 4, 1))],
    )];
    for (n, (id, word)) in shared.iter().enumerate() {
        scans.push(scan(
            &format!("doc-{n}"),
            entity(id, "Alpha"),
            "",
            vec![fact(id, "f1", word, date(2026, 6, 1))],
        ));
    }
    let index = index_of(scans);
    let ask = || {
        let named = index.related(&EntityId(fair.into())).unwrap();
        named.into_iter().map(|hit| hit.id.0).collect::<Vec<_>>()
    };
    let first = ask();
    assert_eq!(first.len(), 3, "{first:?}");
    for _ in 0..50 {
        assert_eq!(ask(), first);
    }
}

/// **A thing asks with its nine heaviest rare words**, the count of each one first:
/// what the ninth finds is served, and what only the tenth finds is not.
#[test]
fn related_asks_with_nine_words_the_heaviest_first() {
    let fair = "event:wagstaff-fair";
    let words = [
        "kettle", "lantern", "walrus", "ukulele", "trombone", "igloo", "pelican", "cactus",
        "magnet", "harpoon",
    ];
    let said: Vec<_> = words
        .iter()
        .zip((1..=words.len()).rev())
        .flat_map(|(word, times)| std::iter::repeat_n(*word, times))
        .collect();
    let mut scans = vec![scan(
        "fair",
        entity(fair, "Wagstaff Fair"),
        "",
        vec![fact(fair, "f1", &said.join(" "), date(2026, 4, 1))],
    )];
    let holders = [
        ("person:alpha", words[..8].join(" ")),
        ("person:beta", words[8].to_string()),
        ("person:gamma", words[9].to_string()),
    ];
    for (n, (id, held)) in holders.iter().enumerate() {
        scans.push(scan(
            &format!("doc-{n}"),
            entity(id, "Alpha"),
            "",
            vec![fact(id, "f1", held, date(2026, 6, 1))],
        ));
    }
    let named = index_of(scans).related(&EntityId(fair.into())).unwrap();
    let mut named: Vec<_> = named.into_iter().map(|hit| hit.id.0).collect();
    named.sort();
    assert_eq!(named, ["person:alpha", "person:beta"]);
}

/// **Two hits of equal rank are served in the order of what was found**, not of
/// where the index holds them.
#[test]
fn related_serves_equal_hits_in_the_order_of_what_was_found() {
    let fair = "event:wagstaff-fair";
    let mut scans = vec![scan(
        "fair",
        entity(fair, "Wagstaff Fair"),
        "",
        vec![fact(fair, "f1", "kettle lantern", date(2026, 4, 1))],
    )];
    for (n, (id, word)) in [("person:beta", "kettle"), ("person:alpha", "lantern")]
        .iter()
        .enumerate()
    {
        scans.push(scan(
            &format!("doc-{n}"),
            entity(id, "Alpha"),
            "",
            vec![fact(id, "f1", word, date(2026, 6, 1))],
        ));
    }
    // Each thing's claim in turn is written after the index is built, so it lands
    // behind the other one.
    for late in [1, 2] {
        let mut before = scans.clone();
        let written = before[late].entity.as_ref().unwrap().id.0.clone();
        before[late].facts.clear();
        let index = index_of(before);
        index.write(&scans, &written).unwrap();
        let named = index.related(&EntityId(fair.into())).unwrap();
        let named: Vec<_> = named.into_iter().map(|hit| hit.id.0).collect();
        assert_eq!(
            named,
            ["person:alpha", "person:beta"],
            "{written} written late"
        );
    }
}

/// What `related` offers for a subject saying `words`, beside things that each
/// hold what `holders` says.
fn offered(words: &str, holders: &[(&str, &str)]) -> Vec<String> {
    let fair = "event:wagstaff-fair";
    let mut scans = vec![scan(
        "fair",
        entity(fair, "Wagstaff Fair"),
        "",
        vec![fact(fair, "f1", words, date(2026, 4, 1))],
    )];
    for (n, (id, held)) in holders.iter().enumerate() {
        scans.push(scan(
            &format!("doc-{n}"),
            entity(id, "Alpha"),
            "",
            vec![fact(id, "f1", held, date(2026, 6, 1))],
        ));
    }
    let named = index_of(scans).related(&EntityId(fair.into())).unwrap();
    let mut named: Vec<_> = named.into_iter().map(|hit| hit.id.0).collect();
    named.sort();
    named
}

/// **Rarity weighs a word, not only its count**: said once each, the word three
/// things hold gives way to nine words that two hold, though it sorts before them.
#[test]
fn related_asks_with_the_rarer_word_first() {
    let nine = "cactus igloo kettle lantern magnet pelican trombone ukulele walrus";
    let holders = [
        ("person:alpha", nine),
        ("person:gamma", "bagpipe"),
        ("person:delta", "bagpipe"),
    ];
    assert_eq!(
        offered(&format!("bagpipe {nine}"), &holders),
        ["person:alpha"]
    );
}

/// **Among words of one weight the first in word order is asked**: the tenth of
/// ten is the one left out.
#[test]
fn related_takes_words_of_one_weight_in_word_order() {
    let nine = "cactus igloo kettle lantern magnet pelican trombone ukulele walrus";
    let holders = [("person:alpha", nine), ("person:beta", "zeppelin")];
    assert_eq!(
        offered(&format!("zeppelin {nine}"), &holders),
        ["person:alpha"]
    );
}

/// **Scores a float's rounding apart are one score**, so the newer day leads,
/// whichever way the rounding fell.
#[test]
fn related_serves_nearly_equal_scores_by_the_day() {
    let fair = "event:wagstaff-fair";
    let mut scans = vec![scan(
        "fair",
        entity(fair, "Wagstaff Fair"),
        "",
        vec![fact(fair, "f1", "kettle lantern", date(2026, 4, 1))],
    )];
    for (id, word, day) in [("person:alpha", "kettle", 2), ("person:beta", "lantern", 1)] {
        scans.push(scan(
            id,
            entity(id, "Alpha"),
            "",
            vec![fact(id, "f1", word, date(2026, 6, day))],
        ));
    }
    // The days are encoded in calendar order: 2026-06-02 is 120_260_602.
    let _noise = crate::search::ranked::ScoreNoise::apply(|score, day| {
        if day < 120_260_602 {
            score * 1.000_001
        } else {
            score
        }
    });
    let named = index_of(scans).related(&EntityId(fair.into())).unwrap();
    let named: Vec<_> = named.into_iter().map(|hit| hit.id.0).collect();
    assert_eq!(named, ["person:alpha", "person:beta"]);
}

/// **A rewritten claim offers what a fresh index offers**: the copies a rewrite
/// replaced hold its words no longer.
#[test]
fn related_after_rewrites_offers_what_a_fresh_index_offers() {
    let fair = "event:wagstaff-fair";
    // What the two others say, beside the fair and Alpha, who keep the word.
    let held = |others: &str| {
        [
            (fair, "kettle"),
            ("person:alpha", "kettle"),
            ("person:beta", others),
            ("person:gamma", others),
        ]
        .iter()
        .enumerate()
        .map(|(n, (id, said))| {
            scan(
                &format!("doc-{n}"),
                entity(id, "Alpha"),
                "",
                vec![fact(id, "f1", said, date(2026, 6, 1))],
            )
        })
        .collect::<Vec<_>>()
    };
    // Four say the word at first, which is too many to be rare. The two others
    // then drop it, and their replaced copies stay beside live documents.
    let index = index_of(held("kettle"));
    let after = held("lantern");
    for touched in ["person:beta", "person:gamma"] {
        index.write(&after, touched).unwrap();
    }
    let offered = |index: &IndexOver| {
        let named = index.related(&EntityId(fair.into())).unwrap();
        named.into_iter().map(|hit| hit.id.0).collect::<Vec<_>>()
    };
    let fresh = offered(&index_of(after));
    assert_eq!(fresh, ["person:alpha"]);
    assert_eq!(offered(&index), fresh);
}

/// **Hits of one rank are served in the order of what was found**, so a question gets the
/// same page however the index was written.
#[test]
fn equal_hits_of_a_search_are_served_in_the_order_of_what_was_found() {
    let names = [
        "alpha", "beta", "chi", "delta", "epsilon", "eta", "gamma", "iota", "kappa", "lambda",
        "mu", "nu", "omega", "omicron", "phi", "pi", "psi", "rho", "sigma", "tau",
    ];
    let scans: Vec<_> = names
        .iter()
        .map(|name| {
            let id = format!("person:{name}");
            scan(
                name,
                entity(&id, "Guest"),
                "",
                vec![fact(&id, "f1", "kettle", date(2026, 6, 1))],
            )
        })
        .collect();
    let mut without_claims = scans.clone();
    for held in &mut without_claims {
        held.facts.clear();
    }
    let index = index_of(without_claims);
    // The first in name order is written last, so the index holds it behind the others.
    for held in scans.iter().rev() {
        let written = held.entity.as_ref().expect("a thing").id.0.clone();
        index.write(&scans, &written).expect("a write");
    }
    let expected: Vec<String> = names
        .iter()
        .map(|name| format!("person:{name}#f1"))
        .collect();
    // Both walks take every one of the twenty, so the page is cut from the ordered hits.
    for limit in [5, 20] {
        let found: Vec<String> = index
            .search(&SearchQuery {
                limit,
                ..SearchQuery::text("kettle")
            })
            .expect("search ok")
            .iter()
            .filter_map(|hit| match hit {
                Hit::Fact { fact, .. } => Some(fact.address().to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(found, expected[..limit], "a page of {limit}");
    }
}
