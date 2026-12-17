//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl Ledger {
    pub(crate) fn hold_values(&mut self, sid: &str, values: Vec<(Held, PartValues)>) {
        let Some(session) = self.sessions.get_mut(sid) else {
            return;
        };
        for (what, values) in values {
            if session.held.iter().any(|(held, _)| *held == what) {
                session.values.insert(what, values);
            }
        }
    }

    pub(crate) fn values_by(&self, sid: &str) -> HashMap<Held, PartValues> {
        self.sessions
            .get(sid)
            .map(|session| session.values.clone())
            .unwrap_or_default()
    }
}
