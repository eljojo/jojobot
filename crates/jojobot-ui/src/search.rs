//! **The search page: the box in every page's bar asks the search the bots use.**
//!
//! The words go to the query handle's `search`, which builds the query the
//! `search` verb builds, for the operator, who is shown everything. Looking
//! writes nothing and takes no delivery: mail is not searched here, because
//! reading a message is not looking at it.

use axum::{
    extract::{Query, State},
    response::Response,
};
use jojobot_domain::actor::Actor;
use jojobot_domain::memory::search::Hit;
use jojobot_query_api::SearchQuestion;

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

pub(crate) async fn results(
    State(node): State<crate::PageState>,
    Query(asked): Query<Asked>,
) -> Response {
    let queries = node.queries;
    let words = asked.q.trim();
    let mut body = format!("<h1>Search</h1>\n{}", shell::search_form(words));
    if words.is_empty() {
        return pages::html(&shell::page("Search", "", &body));
    }
    let searched = match queries
        .search(
            &Actor::Operator,
            SearchQuestion {
                words: words.to_string(),
            },
        )
        .await
    {
        Ok(searched) => searched,
        Err(err) => return pages::unreadable(err),
    };
    let unseen = (&searched.index_note, &searched.matching_note);
    let now = match queries.moment() {
        Ok(now) => now,
        Err(err) => return pages::unreadable(err),
    };
    let mut rows = String::new();
    let mut not_listed = 0usize;
    for hit in &searched.hits {
        match hit {
            Hit::Entity { entity, .. } => {
                rows.push_str(&row(
                    &pages::link_to(&now, &entity.id),
                    &pages::escape(&entity.name),
                    entity.id.as_str(),
                ));
            }
            Hit::Fact { fact, subject, .. } => {
                let claim: String = fact.content.chars().take(CLAIM_CHARS).collect();
                rows.push_str(&row(
                    &pages::link_to(&now, &subject.id),
                    &pages::escape(&claim),
                    &fact.address().to_string(),
                ));
            }
            _ => not_listed += 1,
        }
    }
    if rows.is_empty() {
        // Hits counted below are something found: only a search that counted none says so.
        if not_listed == 0 {
            body.push_str("<p id=\"nothing-found\">Nothing found.</p>\n");
        }
    } else {
        body.push_str(&format!(
            "<table id=\"found\">\n<tr><th>Where</th><th>What</th><th>Address</th></tr>\n{rows}</table>\n"
        ));
    }
    if not_listed > 0 {
        body.push_str(&format!(
            "<p id=\"not-listed\">{}</p>\n",
            pages::escape(&jojobot_query_api::words::not_listed_note(not_listed))
        ));
    }
    if let Some(note) = unseen.0 {
        body.push_str(&format!(
            "<p id=\"search-behind\">{}</p>\n",
            pages::escape(note)
        ));
    }
    if let Some(note) = unseen.1 {
        body.push_str(&format!(
            "<p id=\"search-matching\">{}</p>\n",
            pages::escape(note)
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
