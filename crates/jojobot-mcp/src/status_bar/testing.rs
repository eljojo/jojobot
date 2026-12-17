//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl Jojobot {
    /// How many messages are waiting for whoever is asking, when that is worth
    /// saying.
    ///
    /// `None` covers every case where there is nothing to report, and they are
    /// deliberately one answer: no session handle, a handle that addresses no
    /// session, a caller whose box holds nothing new, and a board that could
    /// not be read. **A caller cannot act differently on any of them**, and
    /// spelling them apart here would be this block explaining jojobot to
    /// somebody who asked about something else.
    pub(crate) async fn mail_waiting(&self, sid: Option<&str>) -> Option<usize> {
        let asking = self.caller(sid).ok()??;
        let (waiting, _) = self.own_mail_counts(&asking).await?;
        (waiting > 0).then_some(waiting)
    }
}
