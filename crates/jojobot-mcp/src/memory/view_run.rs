//! **The read handle the pages and the app's surface are given**: the memory of one moment,
//! and the search the verb asks.

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Reads;
use jojobot_domain::memory::MemoryError;
use jojobot_domain::memory::search::Search;
use jojobot_query_api::{Answerer, Moment, QueryHandle};

/// The handle, over the two reads it needs and nothing else of the application.
pub fn handle(reads: Reads, search: std::sync::Arc<dyn Search>) -> QueryHandle {
    handle_on(reads, search, Clock::default())
}

/// [`handle`] on the clock the server runs on, which says when a run went quiet.
pub fn handle_on(reads: Reads, search: std::sync::Arc<dyn Search>, clock: Clock) -> QueryHandle {
    struct Reader {
        clock: Clock,
        reads: Reads,
        search: std::sync::Arc<dyn Search>,
    }
    #[async_trait::async_trait]
    impl Answerer for Reader {
        fn moment(&self) -> Result<Moment, MemoryError> {
            self.reads.moment(self.clock.now(), None)
        }

        async fn search(
            &self,
            asker: &jojobot_domain::actor::Actor,
            question: jojobot_query_api::SearchQuestion,
        ) -> Result<jojobot_query_api::Searched, MemoryError> {
            let args = super::search::SearchArgs {
                query: Some(question.words),
                ..Default::default()
            };
            let kinds = self.reads.kind_set();
            let query = super::search::prepared_query(
                &kinds,
                &args,
                asker.bot().cloned(),
                jojobot_domain::mailbox::visibility::MailReader::Nobody,
                None,
                None,
            )
            .map_err(|refused| MemoryError::InvalidQuery(refused.message.to_string()))?;
            query.validate()?;
            let hits = self.search.search(&query).await?;
            // What this search could not see, read after the search: the refresh it
            // took is what the coverage describes.
            let unseen = super::search::unseen_by(&query, &*self.search, hits.len());
            Ok(jojobot_query_api::Searched {
                hits,
                index_note: unseen.index,
                matching_note: unseen.matching,
            })
        }
    }
    QueryHandle::from(std::sync::Arc::new(Reader {
        clock,
        reads,
        search,
    }) as std::sync::Arc<dyn Answerer>)
}
