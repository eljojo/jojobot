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
use jojobot_domain::memory::EntityId;
use jojobot_domain::memory::search::Hit;
use jojobot_query_api::SearchQuestion;

use crate::{pages, shell, tree};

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
    let about: Vec<EntityId> = searched
        .hits
        .iter()
        .filter_map(|hit| match hit {
            Hit::Entity { entity, .. } => Some(entity.id.clone()),
            Hit::Fact { subject, .. } => Some(subject.id.clone()),
            _ => None,
        })
        .collect();
    let paths = match tree::paths(&queries, &about).await {
        Ok(paths) => paths,
        Err(err) => return pages::unreadable(err),
    };
    let mut rows = String::new();
    let mut not_listed = 0usize;
    for hit in &searched.hits {
        match hit {
            Hit::Entity { entity, .. } => {
                rows.push_str(&row(
                    &pages::link_to(&paths, &entity.id),
                    &pages::escape(&entity.name),
                    entity.id.as_str(),
                ));
            }
            Hit::Fact { fact, subject, .. } => {
                let claim: String = fact.content.chars().take(CLAIM_CHARS).collect();
                rows.push_str(&row(
                    &pages::link_to(&paths, &subject.id),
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

#[cfg(test)]
mod tests {
    use super::*;
    use jojobot_domain::memory::{Entity, MemoryError};
    use jojobot_query_api::{Answered, Answerer, Counts, Failed, QueryHandle, Question, Searched};
    use std::collections::HashMap;
    use std::sync::Arc;

    fn down<T>() -> Result<T, MemoryError> {
        Err(MemoryError::Store("the store is down".into()))
    }

    /// A handle whose every read fails, as it does while the State is not filled.
    struct Failing;

    #[async_trait::async_trait]
    impl Answerer for Failing {
        async fn ask(&self, _: &Actor, _: Question) -> Result<Answered, Failed> {
            down().map_err(Failed::Selection)
        }

        async fn search(&self, _: &Actor, _: SearchQuestion) -> Result<Searched, MemoryError> {
            down()
        }

        async fn entity_index(&self, _: &Actor) -> Result<Vec<Entity>, MemoryError> {
            down()
        }

        async fn counted(
            &self,
            _: &Actor,
            _: &[EntityId],
        ) -> Result<HashMap<EntityId, Counts>, MemoryError> {
            down()
        }

        async fn ancestries(
            &self,
            _: &Actor,
            _: &[EntityId],
        ) -> Result<HashMap<EntityId, Vec<EntityId>>, MemoryError> {
            down()
        }
    }

    #[tokio::test]
    async fn a_failed_read_of_a_hits_path_is_an_error_and_an_unknown_thing_has_none() {
        let id = EntityId("work:sigma".into());
        let queries = QueryHandle::from(Arc::new(Failing) as Arc<dyn Answerer>);
        let failed = tree::paths(&queries, std::slice::from_ref(&id)).await;
        assert!(
            matches!(failed, Err(MemoryError::Store(_))),
            "a failed read is the page's failure: {failed:?}"
        );
        assert_eq!(
            pages::link_to(&HashMap::new(), &id),
            "work:sigma",
            "a thing nobody answers to is its handle and no link"
        );
    }
}
