//! What a search says of claims that only an old log could have written.

use std::sync::{Arc, Mutex};

use super::Reads;
use super::tests::{Thing, apply, claim, created, state_of, write};
use crate::memory::FactStatus;
use crate::memory::search::{Found, SearchQuery};

const SUBJECT: &str = "person:milhouse";

fn found(reads: &Reads, status: Option<FactStatus>) -> Vec<String> {
    let query = SearchQuery {
        text: Some("committee".into()),
        status,
        limit: Some(20),
        ..SearchQuery::default()
    };
    let page = reads.search(&query).expect("the search answers");
    let claims = page.hits.into_iter().filter_map(|hit| match hit.found {
        Found::Claim(fact) => Some(fact.id.0),
        _ => None,
    });
    claims.collect()
}

/// The claims a case writes on one thing, and the reads over them.
fn reads_of(claims: &[(&str, &str, FactStatus)], takes_back: &[(&str, &str)]) -> Reads {
    let mut state = state_of(&[Thing {
        handle: SUBJECT,
        ..Thing::default()
    }]);
    for (label, content, status) in claims {
        let mut body = claim(label, SUBJECT, content, 2);
        body.status = *status;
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
            ("f2", "the committee meets", Active),
            ("f3", "the committee met weekly", Archived),
            ("f4", "the committee met daily", Archived),
            ("f5", "taken back: never true", Active),
        ],
        &[("f5", "f4")],
    );
    let default = found(&reads, None);
    let place = |id: &str| default.iter().position(|seen| seen == id);
    assert!(
        place("f2").is_some() && place("f2") < place("f3"),
        "{default:?}"
    );
    assert_eq!(place("f4"), None, "{default:?}");
    let archived = found(&reads, Some(Archived));
    assert!(
        archived.iter().any(|id| id == "f3") && archived.iter().any(|id| id == "f4"),
        "{archived:?}"
    );
}
