//! What a search says of claims that only an old log could have written.

use std::sync::{Arc, Mutex};

use super::Reads;
use super::tests::{Thing, apply, claim, created, record, state_of, write};
use crate::memory::FactStatus;
use crate::memory::search::{Hit, SearchQuery, SourceStanding};

const SUBJECT: &str = "person:milhouse";

fn found(reads: &Reads, status: Option<FactStatus>) -> Vec<(String, Option<SourceStanding>)> {
    let query = SearchQuery {
        text: Some("committee".into()),
        status,
        limit: 20,
        ..SearchQuery::default()
    };
    let page = reads.search(&query).expect("the search answers");
    let claims = page.hits.into_iter().filter_map(|hit| match hit {
        Hit::Fact { fact, source, .. } => Some((fact.id.0, source)),
        _ => None,
    });
    claims.collect()
}

/// The claims a case writes on one thing, and the reads over them.
fn reads_of(
    claims: &[(&str, &str, FactStatus, Option<&str>)],
    takes_back: &[(&str, &str)],
) -> Reads {
    let mut state = state_of(&[Thing {
        handle: SUBJECT,
        ..Thing::default()
    }]);
    for (label, content, status, source) in claims {
        let mut body = claim(label, SUBJECT, content, 2);
        body.status = *status;
        body.derived_from = source.map(|source| record(&format!("{SUBJECT}#{source}")));
        apply(&mut state, &created(&format!("{SUBJECT}#{label}"), body));
    }
    for (label, target) in takes_back {
        let on = format!("{SUBJECT}#{label}");
        let target = format!("{SUBJECT}#{target}");
        apply(&mut state, &write(&on, SUBJECT, "retracts", 1, &target));
    }
    Reads::new(Arc::new(Mutex::new(state)), Arc::new(|| Ok(())))
}

/// **A claim archived before a retraction named its target reads as archived**, not as taken
/// back: the search still serves it, below what stands. The key is written here as it is stored.
#[test]
fn an_archived_claim_that_nothing_takes_back_is_served_below_what_stands() {
    use FactStatus::{Active, Archived};
    let reads = reads_of(
        &[
            ("f2", "the committee meets", Active, None),
            ("f3", "the committee met weekly", Archived, None),
            ("f4", "the committee met daily", Archived, None),
            ("f5", "taken back: never true", Active, None),
        ],
        &[("f5", "f4")],
    );
    let ids =
        |status| -> Vec<String> { found(&reads, status).into_iter().map(|hit| hit.0).collect() };

    let default = ids(None);
    let place = |id: &str| default.iter().position(|seen| seen == id);
    assert!(
        place("f2").is_some() && place("f2") < place("f3"),
        "{default:?}"
    );
    assert_eq!(place("f4"), None, "{default:?}");
    let archived = ids(Some(Archived));
    assert!(
        archived.iter().any(|id| id == "f3") && archived.iter().any(|id| id == "f4"),
        "{archived:?}"
    );
}

/// **A claim worked out from another says whether that one still stands**, and one worked out
/// from none says nothing.
#[test]
fn a_derivation_says_whether_the_claim_under_it_still_stands() {
    use FactStatus::{Active, Archived};
    let reads = reads_of(
        &[
            ("f2", "the committee meets", Active, None),
            ("f3", "the committee is disbanded", Archived, None),
            ("f4", "the committee is weekly", Active, Some("f2")),
            ("f5", "the committee is over", Active, Some("f3")),
        ],
        &[],
    );
    let found = found(&reads, None);
    let source = |id: &str| {
        let hit = found.iter().find(|hit| hit.0 == id);
        hit.unwrap_or_else(|| panic!("{id} is not found: {found:?}"))
            .1
    };
    assert_eq!(
        [source("f2"), source("f4"), source("f5")],
        [
            None,
            Some(SourceStanding::Stands),
            Some(SourceStanding::Archived),
        ]
    );
}
