//! The job of the cases that run a store.

use super::*;

/// **A job for the cases that run a store**: the same constructor, with a size
/// measure that reports every claim within its room and no boot render. The store
/// refuses a claim whose size nobody measured, so a job that measured nothing
/// would refuse every capture onto a held thing. A case about a refusal the size,
/// the seats or the boot makes opens its own scope with its own measure.
pub fn test_job(actor: &Actor) -> CaptureJob {
    CaptureJob::new(
        actor,
        Arc::new(|state, claim| {
            let home = match claim {
                SizeOf::New(new) => &new.subject,
                SizeOf::Held(held) => &held.home,
            };
            state.thing_as_read(&home.0, &[])?;
            Some(ClaimSize {
                size: 1,
                room: usize::MAX,
                row: None,
            })
        }),
        None,
    )
}
