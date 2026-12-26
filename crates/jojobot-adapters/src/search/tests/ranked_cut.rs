//! What a page is cut from: the raw score cuts the candidates, the day settles
//! near ties after the cut, repeated run passages count once before it, and the
//! total counts every hit that is eligible.

use super::*;

/// The kinds this process parses handles against arrive as a boot delivers them.
async fn booted() -> crate::testing::log_harness::LogHarness {
    crate::testing::log_harness::LogHarness::boot(
        &jojobot_domain::memory::owned::Provisions::default(),
        &jojobot_domain::memory::kinds::shipped_declarations(),
    )
    .await
}

/// The claim a one-hit page serves, and the total it states, over `older` claims
/// of one day and one newer claim whose score is a millionth lower than theirs.
fn one_hit_over(older: usize) -> (String, usize) {
    let mut claims: Vec<Fact> = (0..older)
        .map(|at| {
            fact(
                "person:alpha",
                &format!("f{at}"),
                "marmalade",
                date(2026, 1, 5),
            )
        })
        .collect();
    claims.push(fact(
        "person:alpha",
        "newest",
        "marmalade",
        date(2026, 3, 15),
    ));
    let index = index_of(vec![scan(
        "doc-1",
        entity("person:alpha", "Alpha"),
        "",
        claims,
    )]);

    // The days are encoded in calendar order: 2026-03-01 is 120_260_301.
    let _noise = super::super::ranked::ScoreNoise::apply(|score, day| {
        if day < 120_260_301 {
            score
        } else {
            score * 0.999_999
        }
    });
    let page = index
        .search_page(&SearchQuery {
            limit: 1,
            ..SearchQuery::text("marmalade")
        })
        .expect("search answers");
    let [Hit::Fact { fact, .. }] = page.hits.as_slice() else {
        panic!("one claim: {:?}", page.hits);
    };
    (fact.id.as_str().to_string(), page.total)
}

/// **A page of one is cut from thirteen candidates** (three times the limit, and
/// ten). The day settles a near tie only among those: the newer claim wins from
/// the thirteenth place and loses from the fourteenth. The total counts both.
#[tokio::test]
async fn a_near_tie_is_settled_by_the_day_only_inside_the_candidate_cut() {
    let _booted = booted().await;

    assert_eq!(one_hit_over(12), ("newest".to_string(), 13));
    assert_eq!(one_hit_over(13).1, 14);
    assert_ne!(one_hit_over(13).0, "newest");
}

/// **Runs that say the same thing are one candidate**, so twenty copies of a
/// passage do not push a different one out of a page of two, whose cut is
/// sixteen candidates. The total counts the two passages.
#[tokio::test]
async fn repeated_run_passages_count_once_before_the_cut() {
    let _booted = booted().await;
    let index = index_of(Vec::new());
    let mut worked: Vec<Told> = (0..20)
        .map(|at| {
            run(
                &format!("s-{at:02}"),
                "bot:gamma",
                "the kiln slice",
                "the damper is hand-cut",
            )
        })
        .collect();
    worked.push(run(
        "s-spare",
        "bot:gamma",
        "the kiln slice",
        "a spare damper arrived last spring, after a long argument about the flue",
    ));
    index.runs(&worked).expect("the runs are taken in");

    let page = index
        .search_page(&SearchQuery {
            text: Some("damper".into()),
            asked_by: Some(EntityId("bot:gamma".into())),
            limit: 2,
            ..SearchQuery::default()
        })
        .expect("search answers");
    let said: Vec<bool> = page
        .hits
        .iter()
        .map(|hit| format!("{hit:?}").contains("spare"))
        .collect();
    assert_eq!(
        (said, page.total),
        (vec![false, true], 2),
        "{:?}",
        page.hits
    );
}

/// The ids of the claims a text finds, among claims on one thing.
fn found(claims: &[(&str, &str)], text: &str) -> Vec<String> {
    let claims = claims
        .iter()
        .map(|(id, said)| fact("person:alpha", id, said, date(2026, 1, 5)))
        .collect();
    let index = index_of(vec![scan(
        "doc-1",
        entity("person:alpha", "Alpha"),
        "",
        claims,
    )]);
    let mut ids: Vec<String> = index
        .search(&SearchQuery::text(text))
        .expect("search answers")
        .iter()
        .filter_map(|hit| match hit {
            Hit::Fact { fact, .. } => Some(fact.id.as_str().to_string()),
            _ => None,
        })
        .collect();
    ids.sort();
    ids
}

/// **Words need half of the terms, rounded up; a handle needs every term.**
/// Three words ask for two. A handle splits into its kind and the parts of its
/// slug, and a claim that holds only some of them is not the thing named.
#[tokio::test]
async fn words_need_half_rounded_up_and_a_handle_needs_every_term() {
    let _booted = booted().await;

    assert_eq!(
        found(
            &[("two", "kiln damper"), ("one", "kiln")],
            "kiln damper flue"
        ),
        ["two"]
    );
    assert_eq!(
        found(
            &[
                ("all", "person contract bellringer"),
                ("most", "person contract"),
            ],
            "person:contract-bellringer"
        ),
        ["all"]
    );
}
