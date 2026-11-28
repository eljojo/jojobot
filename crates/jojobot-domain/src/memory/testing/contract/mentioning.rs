use super::*;

mod parent_follows_rename;
pub use parent_follows_rename::a_childs_parent_pointer_follows_a_rename;

/// **A store this suite can rename a handle in.**
///
/// Each backend keeps its rows and claims State together when it stages the
/// move. The case that reads the resulting permanent-id binding is written once.
#[async_trait::async_trait]
pub trait Rehandles: Send + Sync {
    /// Move a row from one handle to another, keeping the badge it wears.
    async fn rehandle(&self, from: &EntityId, to: &EntityId);
    /// Stage the rename event a real verb would leave behind, so a lookup
    /// on the old handle can be proved to fall through to the new one.
    async fn note_former_handle(&self, event: FormerHandle);
}

/// The mention contract cases that still run over a store that resolves and renders mentions
/// and the same store read bare. The cases of this file moved to the log world in the adapters
/// (`ledger_seam::mention_contract_tests`).
pub async fn run_all_mentioning<M: Memory + ?Sized, B: Memory + ?Sized>(
    mentioning: &M,
    bare: &B,
    rehandles: &dyn Rehandles,
) {
    super::list_entry_edge::a_list_entry_naming_one_thing_draws_a_connection_edge(mentioning).await;
    super::list_entry_edge::a_list_entry_naming_two_things_draws_no_edge(mentioning).await;
    super::list_entry_edge::a_list_entry_with_an_object_keeps_it(mentioning).await;
    super::list_entry_edge::a_claim_that_is_not_a_list_entry_draws_no_edge_from_its_words(
        mentioning,
    )
    .await;
    super::mentioning_numbered::a_mention_written_as_a_numbered_address_links_the_member(
        mentioning, bare,
    )
    .await;
    super::mentioning_archive_reason::the_reason_an_archive_records_is_served_with_its_mentions_as_handles(
        mentioning, bare,
    )
    .await;
    a_childs_parent_pointer_follows_a_rename(bare, rehandles).await;
}
