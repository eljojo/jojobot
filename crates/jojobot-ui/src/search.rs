//! **The search page: the box in every page's bar asks the search the bots use.**
//!
//! The words are asked with every default the `search` verb has, for the operator, who is
//! shown everything. Looking writes nothing and takes no delivery: mail is not searched
//! here, because reading a message is not looking at it.

use axum::{
    extract::{Query, State},
    response::Response,
};
use jojobot_domain::memory::search::{Found, SearchQuery};
use jojobot_query_api::words;

use crate::{pages, shell};

/// Where the box sends its words.
pub const PATH: &str = "/ui/search";

/// The one field the box sends.
#[derive(Debug, serde::Deserialize)]
pub struct Asked {
    #[serde(default)]
    q: String,
}

/// A hit's claim, cut for a listing line.
const CLAIM_CHARS: usize = 160;

/// Fewer hits than this say beside them that the words are matched loosely.
const THIN: usize = 3;

pub(crate) async fn results(
    State(node): State<crate::PageState>,
    Query(asked): Query<Asked>,
) -> Response {
    let queries = node.queries;
    let asked = asked.q.trim();
    let mut body = format!("<h1>Search</h1>\n{}", shell::search_form(asked));
    if asked.is_empty() {
        return pages::html(&shell::page("Search", "", &body));
    }
    let query = SearchQuery::text(asked);
    let now = queries.moment();
    let (hits, total) = now
        .search(&query)
        .map_or_else(|_| (Vec::new(), 0), |found| (found.hits, found.total));
    let mut rows = String::new();
    let mut not_listed = 0usize;
    for hit in &hits {
        match &hit.found {
            Found::Thing(thing) => {
                rows.push_str(&row(
                    &pages::link_to(&now, &thing.id),
                    &pages::escape(&thing.name),
                    thing.id.as_str(),
                ));
            }
            Found::Claim(claim) => {
                let said: String = claim.content.chars().take(CLAIM_CHARS).collect();
                rows.push_str(&row(
                    &pages::link_to(&now, &claim.home),
                    &pages::escape(&said),
                    &claim.address().to_string(),
                ));
            }
            _ => not_listed += 1,
        }
    }
    // The answer holds the first hits and `total` counts every one.
    let past_the_answer = total.saturating_sub(hits.len());
    if rows.is_empty() {
        // Hits counted below are something found: only a search that counted none says so.
        if total == 0 {
            body.push_str("<p id=\"nothing-found\">Nothing found.</p>\n");
        }
    } else {
        body.push_str(&format!(
            "<table id=\"found\">\n<tr><th>Where</th><th>What</th><th>Address</th></tr>\n{rows}</table>\n"
        ));
    }
    let held_back = if past_the_answer > 0 {
        Some(words::more_found_note(not_listed + past_the_answer))
    } else {
        (not_listed > 0).then(|| words::not_listed_note(not_listed))
    };
    if let Some(note) = held_back {
        body.push_str(&format!(
            "<p id=\"not-listed\">{}</p>\n",
            pages::escape(&note)
        ));
    }
    let matching = words::matching_note(query.names_a_handle());
    if hits.len() < THIN {
        body.push_str(&format!(
            "<p id=\"search-matching\">{}</p>\n",
            pages::escape(matching)
        ));
    }
    pages::html(&shell::page("Search", "", &body))
}

fn row(link: &str, what: &str, address: &str) -> String {
    format!(
        "<tr><td>{link}</td><td>{what}</td><td>{}</td></tr>\n",
        pages::escape(address)
    )
}
