//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl StderrTail {
    /// Start reading `stderr` in the background. The returned value stays
    /// live and current for as long as the caller holds it; nothing needs to
    /// be polled or awaited to keep it filling.
    pub(crate) fn capture(stderr: tokio::process::ChildStderr) -> Self {
        Self::capture_streams(stderr, None::<tokio::process::ChildStdout>)
    }
}
impl Dolt {
    /// The same boot with its boundary marked somewhere else, **so a boot
    /// whose mark cannot be written can be watched coming up anyway**. Every
    /// boot marks now, so the mark sits on the steady-state path and a mark
    /// that failed the boot would take the server down with it.
    pub(crate) async fn ready_marking_over(
        data_dir: &Path,
        port: u16,
        marks: MySqlPool,
    ) -> Result<(Self, Vec<String>), migrate::MigrateError> {
        Self::brought_up(data_dir, port, Some(marks)).await
    }
}
