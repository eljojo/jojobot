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

impl Dolt {
    /// A pool onto a database of its own on this server, created if needed.
    ///
    /// **For tests that need isolation from each other**, which is a real need
    /// rather than a convenience: two contract cases sharing one database
    /// would let one case's rows satisfy another's assertions. Production uses
    /// [`pool`](Self::pool) and the one database.
    pub async fn database(&self, name: &str) -> Result<MySqlPool, StartError> {
        self.database_with(name, 4).await
    }

    /// [`database`](Self::database) with a pool of this many connections, for a
    /// case about what a caller does when it holds all of them.
    pub async fn database_with(
        &self,
        name: &str,
        max_connections: u32,
    ) -> Result<MySqlPool, StartError> {
        sqlx::query(AssertSqlSafe(format!(
            "CREATE DATABASE IF NOT EXISTS `{name}`"
        )))
        .execute(&self.pool)
        .await
        .map_err(|e| StartError::Spawn(e.to_string()))?;
        MySqlPoolOptions::new()
            .max_connections(max_connections)
            .connect_with((*self.pool.connect_options()).clone().database(name))
            .await
            .map_err(|e| StartError::Spawn(e.to_string()))
    }

    /// **The port this store serves on.** A test's start replaces a port another
    /// server took, so a caller that hands the port to a second consumer reads it
    /// here and not from the number it asked for.
    pub fn port(&self) -> u16 {
        self.pool.connect_options().get_port()
    }
}
