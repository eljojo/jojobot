//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

/// **What a failing run should show of the server's own words**, or nothing when
/// the run is not failing or the server said nothing. Separate from the drop so
/// it can be read without a panic.
pub(crate) fn the_servers_words_for_a_failure(failing: bool, tail: &str) -> Option<String> {
    (failing && !tail.is_empty()).then(|| format!("the store's own stderr, last lines:\n{tail}"))
}

/// **A test that fails with a store up shows what the store's server said.** The
/// harness prints what a failed test wrote to stderr beside its panic, so a
/// refused statement comes with the server's side of it, which the error a
/// caller gets leaves out. A store dropped on the way to a pass says nothing.
impl Drop for Dolt {
    fn drop(&mut self) {
        if let Some(words) =
            the_servers_words_for_a_failure(std::thread::panicking(), &self.stderr.snapshot())
        {
            eprintln!("{words}");
        }
    }
}
