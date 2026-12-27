//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl Answer {
    /// The finish belongs to the complete selection, outside the layer ranking.
    pub(crate) fn with_finish(
        mut self,
        finish: impl Fn(&mut Map<String, Value>) + Send + Sync + std::panic::RefUnwindSafe + 'static,
    ) -> Self {
        self.finish = Some(Finish::new(move |body, _| {
            finish(body);
            HeldDelivery::default()
        }));
        self
    }
}
