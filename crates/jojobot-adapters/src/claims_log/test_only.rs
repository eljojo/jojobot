//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

/// **The claims State an independent replay of the durable batches builds**: each claims member
/// decoded and applied to an empty State, in log order. It shares the codec and the domain
/// State's apply with the seam, and nothing else: not the seam's staging, its adapter apply, its
/// commit bookkeeping or its recovery, so a State the seam holds wrongly through any of those
/// cannot also be what a test compares it with.
pub(crate) async fn replayed_from(log: &dyn jojobot_domain::log::LogStore) -> State {
    let mut state = State::default();
    let mut head = Position(0);
    loop {
        let batches = log
            .read_from(head, crate::replica::READ_BOUND)
            .await
            .expect("the durable batches read");
        if batches.is_empty() {
            return state;
        }
        for batch in batches {
            for (index, member) in batch.members().iter().enumerate() {
                if let Some(event) =
                    crate::codec::decode_own(member).expect("a stored claims member reads")
                {
                    let position = Position(batch.range().first.0 + index as u64);
                    let _ = state.apply_at(&event, position);
                }
            }
            head = batch.range().last;
        }
    }
}
