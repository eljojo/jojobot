//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

/// **Search one store through the real port**, for tests that hold only the
/// Memory decorator.
///
/// The decorator is not the port and must not become one: a search spans both
/// halves of the index, and a port over the memory half alone would answer
/// without ever refreshing mail. So a test that wants to search builds the
/// [`Retrieval`] a caller builds, rather than calling a method the production
/// path does not have.
#[async_trait]
pub(crate) trait SearchViaPort {
    async fn search_via_port(&self, query: &SearchQuery) -> Result<Vec<Hit>, MemoryError>;

    /// **The coverage the port reports, not the coverage the projection holds.**
    /// [`Retrieval`] is the object `main.rs` hands the MCP layer, so an
    /// assertion that reads [`FullTextIndex::memory_coverage`] straight off the
    /// projection holds identically on a port that answers something else
    /// entirely. The word a caller acts on is this one.
    fn memory_coverage_via_port(&self) -> Coverage;
}

#[async_trait]
impl SearchViaPort for Arc<IndexedMemory> {
    async fn search_via_port(&self, query: &SearchQuery) -> Result<Vec<Hit>, MemoryError> {
        Retrieval::new(self.index(), vec![self.clone()])
            .search(query)
            .await
    }

    fn memory_coverage_via_port(&self) -> Coverage {
        Retrieval::new(self.index(), vec![self.clone()]).memory_coverage()
    }
}
